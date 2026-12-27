//! MySQL 8.4 and 9.x: every DDL statement commits implicitly, so every
//! migration with DDL is journaled one statement at a time (D14); runs are
//! serialised with a polled `GET_LOCK` (D13).
mod inspect;
mod lock;
mod store;

use std::str::FromStr;
use std::time::Duration;

use migrater_core::config::Tls;
use migrater_core::{
    Capability, Checksum, ConfigurationError, Driver, DriverError, Error, HistoryChange,
    HistoryStore, JournalEntry, JournalStore, LockOutcome, LockPolicy, ManagedObject,
    RedactedTarget, ResolvedConfig, RunId, SchemaInspector, SchemaSnapshot, Secret, SeedRecord,
    SeedRow, Session, Snapshot, Tx,
};
use migrater_schema::{Backend, Identifier, Operation};
use sqlx::mysql::{MySqlConnectOptions, MySqlConnection, MySqlSslMode};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection};

use crate::common::{Classify, lock_key};
use crate::render::Dialect;
use crate::render::mysql::Mysql as Dialect_;

type Outcome<T> = Result<T, DriverError>;

/// A MySQL database and the project scope.
#[derive(Debug, Clone)]
pub struct Mysql {
    options: MySqlConnectOptions,
    target: String,
    project: String,
    lock_wait_timeout: Duration,
}

impl Mysql {
    /// From a URL kept secret. Remote servers need TLS with identity
    /// verification unless `tls` is `Disabled`, which also keeps the RSA
    /// password exchange unnecessary (R5, R8).
    pub fn connect(url: &Secret, project: &str, tls: Tls) -> Result<Self, DriverError> {
        let options = MySqlConnectOptions::from_str(url.expose()).map_err(|error| {
            ConfigurationError(format!(
                "invalid MySQL URL: {}",
                error.to_string().replace(url.expose(), "<redacted>")
            ))
        })?;
        let mode = match tls {
            Tls::Disabled => MySqlSslMode::Disabled,
            _ if crate::common::is_local(options.get_host()) => MySqlSslMode::Preferred,
            _ => MySqlSslMode::VerifyIdentity,
        };
        Ok(Self {
            options: options.ssl_mode(mode).charset("utf8mb4"),
            target: RedactedTarget::from_url(url).to_string(),
            project: project.to_owned(),
            lock_wait_timeout: Duration::from_secs(10),
        })
    }

    /// Bounds metadata-lock waits for every statement of the run.
    #[must_use]
    pub fn lock_wait_timeout(mut self, timeout: Duration) -> Self {
        self.lock_wait_timeout = timeout;
        self
    }

    pub fn from_config(config: &ResolvedConfig) -> migrater_core::Result<Self> {
        let url = config.connection.url()?;
        Ok(Self::connect(&url, &config.project, config.connection.tls)
            .map_err(Error::Driver)?
            .lock_wait_timeout(
                config
                    .connection
                    .statement_lock_timeout
                    .unwrap_or(config.connection.lock_wait),
            ))
    }

    async fn reader(&self) -> Outcome<MySqlConnection> {
        let mut conn = self.options.connect().await.classified()?;
        sqlx::raw_sql("SET SESSION TRANSACTION READ ONLY")
            .execute(&mut conn)
            .await
            .classified()?;
        Ok(conn)
    }
}

/// Whether an object that raw SQL names exists; `None` when an ordinary
/// account cannot see it.
async fn present(
    conn: &mut MySqlConnection,
    object: &crate::leftovers::Created,
) -> Outcome<Option<bool>> {
    let query = match object.kind {
        "schema" => {
            "SELECT COUNT(*) FROM information_schema.schemata WHERE schema_name = ? AND ? IS NULL"
        }
        "function" | "procedure" => {
            "SELECT COUNT(*) FROM information_schema.routines WHERE routine_name = ? AND routine_schema = COALESCE(?, DATABASE())"
        }
        "event" => {
            "SELECT COUNT(*) FROM information_schema.events WHERE event_name = ? AND event_schema = COALESCE(?, DATABASE())"
        }
        "table" | "view" => {
            "SELECT COUNT(*) FROM information_schema.tables WHERE table_name = ? AND table_schema = COALESCE(?, DATABASE())"
        }
        // An ordinary account cannot see the server's accounts.
        _ => return Ok(None),
    };
    let found: i64 = sqlx::query_scalar(query)
        .bind(&object.name)
        .bind(object.schema.as_deref())
        .fetch_one(&mut *conn)
        .await
        .classified()?;
    Ok(Some(found > 0))
}

impl Driver for Mysql {
    type Session = MysqlSession;

    fn backend(&self) -> Backend {
        Backend::Mysql
    }

    fn target(&self) -> String {
        self.target.clone()
    }

    fn capability(&self, operation: &Operation) -> Capability {
        match operation {
            Operation::RawSql(raw)
                if !raw.backends.is_empty() && !raw.backends.contains(&Backend::Mysql) =>
            {
                Capability::Skip
            }
            operation if crate::render::is_document(operation) => {
                Capability::Unsupported("document operations need MongoDB")
            }
            // DDL commits implicitly; raw SQL and native code may hold DDL.
            _ => Capability::OutsideTransaction,
        }
    }

    /// A procedure may commit and then fail.
    fn fails_cleanly(&self, _operation: &Operation, statement: &str) -> bool {
        !crate::words::starts_with(statement, &["CALL"])
    }

    fn batch_atomic(&self) -> bool {
        false
    }

    fn transaction_control(&self, operation: &Operation) -> Vec<(usize, String)> {
        crate::outside::transaction_control(operation, Backend::Mysql)
    }

    async fn read_missing(&self, operations: &[Operation]) -> Outcome<Vec<String>> {
        let lasting = crate::leftovers::lasting(operations, Backend::Mysql);
        let mut missing = Vec::new();
        if lasting.is_empty() {
            return Ok(missing);
        }
        let mut conn = self.reader().await?;
        for object in lasting {
            if present(&mut conn, &object).await? == Some(false) {
                missing.push(object.to_string());
            }
        }
        conn.close().await.classified()?;
        Ok(missing)
    }

    async fn read_leftovers(
        &self,
        replay: &[Operation],
        reset: &[Operation],
    ) -> Outcome<Vec<String>> {
        let created = crate::leftovers::created(replay, Backend::Mysql);
        if created.is_empty() {
            return Ok(Vec::new());
        }
        let dropped = crate::leftovers::dropped(reset);
        let mut conn = self.reader().await?;
        let mut left = Vec::new();
        for object in created {
            if object.schema.is_none() && dropped.contains(&object.name.to_lowercase()) {
                continue;
            }
            if present(&mut conn, &object).await? == Some(true) {
                left.push(object.to_string());
            }
        }
        conn.close().await.classified()?;
        Ok(left)
    }

    fn preview(&self, operation: &Operation) -> Outcome<Vec<String>> {
        match operation {
            Operation::Custom { label } => Ok(vec![format!("-- native step `{label}`")]),
            Operation::RawSql(raw) => Ok(crate::split_statements(
                &raw.sql,
                migrater_schema::Backend::Mysql,
            )),
            operation => Dialect_.render(operation),
        }
    }

    async fn read_snapshot(&self) -> Outcome<Snapshot> {
        let mut conn = self.reader().await?;
        let snapshot = store::snapshot(&mut conn, &self.project).await;
        conn.close().await.classified()?;
        snapshot
    }

    async fn read_inventory(&self) -> Outcome<Vec<ManagedObject>> {
        let mut conn = self.reader().await?;
        let inventory = store::inventory(&mut conn, &self.project).await;
        conn.close().await.classified()?;
        inventory
    }

    async fn read_schema(&self) -> Outcome<SchemaSnapshot> {
        let mut conn = self.reader().await?;
        let inspected = inspect::inspect(&mut conn).await;
        conn.close().await.classified()?;
        inspected
    }

    async fn session(&self) -> Outcome<MysqlSession> {
        let mut conn = self.options.connect().await.classified()?;
        let timeout = format!(
            "SET SESSION lock_wait_timeout = {}",
            self.lock_wait_timeout.as_secs().max(1)
        );
        sqlx::raw_sql(AssertSqlSafe(timeout))
            .execute(&mut conn)
            .await
            .classified()?;
        Ok(MysqlSession {
            conn,
            key: lock_key(&self.project, &self.target),
            project: self.project.clone(),
            owner: None,
        })
    }
}

/// The run's one connection, holding the named lock while locked.
pub struct MysqlSession {
    conn: MySqlConnection,
    key: i64,
    project: String,
    owner: Option<String>,
}

impl MysqlSession {
    fn run_id(&self) -> String {
        self.owner.clone().unwrap_or_else(|| "unlocked".into())
    }

    /// Ends the transaction around one bookkeeping write.
    async fn finish(&mut self, written: Outcome<()>) -> Outcome<()> {
        let end = if written.is_ok() {
            "COMMIT"
        } else {
            "ROLLBACK"
        };
        let ended = sqlx::raw_sql(end)
            .execute(&mut self.conn)
            .await
            .classified();
        // The write's own error is the one worth reporting.
        written?;
        ended.map(|_| ())
    }
}

impl HistoryStore for MysqlSession {
    async fn snapshot(&mut self) -> Outcome<Snapshot> {
        store::snapshot(&mut self.conn, &self.project).await
    }

    async fn record(&mut self, change: &HistoryChange) -> Outcome<()> {
        let run_id = self.run_id();
        sqlx::raw_sql("START TRANSACTION")
            .execute(&mut self.conn)
            .await
            .classified()?;
        let written = store::record(&mut self.conn, &self.project, &run_id, change).await;
        self.finish(written).await
    }

    async fn seeds(&mut self) -> Outcome<Vec<SeedRecord>> {
        store::seeds(&mut self.conn, &self.project).await
    }

    async fn record_seed(&mut self, name: &str, checksum: &Checksum) -> Outcome<()> {
        store::record_seed(&mut self.conn, &self.project, name, checksum).await
    }
}

impl JournalStore for MysqlSession {
    async fn journal(&mut self, entry: &JournalEntry) -> Outcome<()> {
        sqlx::raw_sql("START TRANSACTION")
            .execute(&mut self.conn)
            .await
            .classified()?;
        let written = store::journal(&mut self.conn, &self.project, entry).await;
        self.finish(written).await
    }
}

impl SchemaInspector for MysqlSession {
    async fn inspect(&mut self) -> Outcome<SchemaSnapshot> {
        inspect::inspect(&mut self.conn).await
    }
}

impl Session for MysqlSession {
    type Tx<'s> = MysqlTx<'s>;

    async fn lock(&mut self, owner: &RunId, policy: &LockPolicy) -> Outcome<LockOutcome> {
        let waited = lock::acquire(&mut self.conn, self.key, policy).await?;
        self.owner = Some(owner.as_str().to_owned());
        if let Err(error) = store::bookkeeping(&mut self.conn).await {
            let _ = lock::release(&mut self.conn, self.key).await;
            self.owner = None;
            return Err(error);
        }
        Ok(LockOutcome { waited })
    }

    async fn unlock(&mut self) -> Outcome<()> {
        if self.owner.take().is_some() {
            lock::release(&mut self.conn, self.key).await?;
        }
        Ok(())
    }

    /// For data only: journal rows, history and seeds. DDL never runs here.
    async fn begin(&mut self) -> Outcome<MysqlTx<'_>> {
        sqlx::raw_sql("START TRANSACTION")
            .execute(&mut self.conn)
            .await
            .classified()?;
        Ok(MysqlTx {
            run_id: self.run_id(),
            conn: &mut self.conn,
            project: &self.project,
        })
    }

    async fn statements(&mut self, operation: &Operation) -> Outcome<Vec<String>> {
        match operation {
            Operation::RawSql(raw) => Ok(crate::split_statements(
                &raw.sql,
                migrater_schema::Backend::Mysql,
            )),
            operation => Dialect_.render(operation),
        }
    }

    async fn run(&mut self, statement: &str) -> Outcome<()> {
        sqlx::raw_sql(AssertSqlSafe(statement.to_owned()))
            .execute(&mut self.conn)
            .await
            .classified_in(statement)?;
        Ok(())
    }

    async fn inventory(&mut self) -> Outcome<Vec<ManagedObject>> {
        store::inventory(&mut self.conn, &self.project).await
    }

    async fn close(self) -> Outcome<()> {
        self.conn.close().await.classified()
    }
}

/// A transaction for journal, history and seed rows.
pub struct MysqlTx<'s> {
    conn: &'s mut MySqlConnection,
    project: &'s str,
    run_id: String,
}

impl HistoryStore for MysqlTx<'_> {
    async fn snapshot(&mut self) -> Outcome<Snapshot> {
        store::snapshot(self.conn, self.project).await
    }

    async fn record(&mut self, change: &HistoryChange) -> Outcome<()> {
        store::record(self.conn, self.project, &self.run_id, change).await
    }

    async fn seeds(&mut self) -> Outcome<Vec<SeedRecord>> {
        store::seeds(self.conn, self.project).await
    }

    async fn record_seed(&mut self, name: &str, checksum: &Checksum) -> Outcome<()> {
        store::record_seed(self.conn, self.project, name, checksum).await
    }
}

impl JournalStore for MysqlTx<'_> {
    async fn journal(&mut self, entry: &JournalEntry) -> Outcome<()> {
        store::journal(self.conn, self.project, entry).await
    }
}

impl Tx for MysqlTx<'_> {
    async fn execute(&mut self, operation: &Operation) -> Outcome<()> {
        Err(format!(
            "MySQL commits {} implicitly; it runs journaled, outside a transaction (D14)",
            operation.kind()
        )
        .into())
    }

    async fn run(&mut self, statement: &str) -> Outcome<()> {
        sqlx::raw_sql(AssertSqlSafe(statement.to_owned()))
            .execute(&mut *self.conn)
            .await
            .classified_in(statement)?;
        Ok(())
    }

    async fn insert_rows(&mut self, table: &Identifier, rows: &[SeedRow]) -> Outcome<()> {
        store::insert_rows(self.conn, table, rows).await
    }

    async fn commit(self) -> Outcome<()> {
        sqlx::raw_sql("COMMIT")
            .execute(&mut *self.conn)
            .await
            .classified()?;
        Ok(())
    }

    async fn rollback(self) -> Outcome<()> {
        sqlx::raw_sql("ROLLBACK")
            .execute(&mut *self.conn)
            .await
            .classified()?;
        Ok(())
    }
}
