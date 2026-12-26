//! PostgreSQL 15–19: one transaction per migration, a polled advisory lock
//! (D8), concurrent index builds journaled one statement at a time with an
//! `indisvalid` check (D10), and `SET LOCAL lock_timeout` (D11).
mod inspect;
mod lock;
mod outside_tx;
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
use sqlx::postgres::{PgConnectOptions, PgConnection, PgSslMode};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection};

use crate::common::{Classify, lock_key};
use crate::render::Dialect;
use crate::render::postgres::Postgres as Dialect_;

type Outcome<T> = Result<T, DriverError>;

/// A PostgreSQL database, the project scope and optionally a schema.
#[derive(Debug, Clone)]
pub struct Postgres {
    options: PgConnectOptions,
    target: String,
    project: String,
    schema: Option<String>,
    lock_timeout: Duration,
}

impl Postgres {
    /// From a URL kept secret. TLS with certificate verification is
    /// required for remote hosts unless `tls` is `Disabled`.
    pub fn connect(url: &Secret, project: &str, tls: Tls) -> Result<Self, DriverError> {
        let options = PgConnectOptions::from_str(url.expose()).map_err(|error| {
            ConfigurationError(format!(
                "invalid PostgreSQL URL: {}",
                redact(&error.to_string(), url)
            ))
        })?;
        let mode = match tls {
            Tls::Disabled => PgSslMode::Disable,
            _ if crate::common::is_local(options.get_host()) => PgSslMode::Prefer,
            _ => PgSslMode::VerifyFull,
        };
        Ok(Self {
            options: options.ssl_mode(mode).application_name("migrater"),
            target: RedactedTarget::from_url(url).to_string(),
            project: project.to_owned(),
            schema: None,
            lock_timeout: Duration::from_secs(5),
        })
    }

    /// Qualifies every table, index and bookkeeping table with `schema`.
    #[must_use]
    pub fn schema(mut self, schema: Option<&str>) -> Self {
        self.schema = schema.map(str::to_owned);
        self
    }

    /// `SET LOCAL lock_timeout` for transactional steps (D11).
    #[must_use]
    pub fn lock_timeout(mut self, timeout: Duration) -> Self {
        self.lock_timeout = timeout;
        self
    }

    pub fn from_config(config: &ResolvedConfig) -> migrater_core::Result<Self> {
        let url = config.connection.url()?;
        Ok(Self::connect(&url, &config.project, config.connection.tls)
            .map_err(Error::Driver)?
            .schema(config.connection.schema.as_deref())
            .lock_timeout(
                config
                    .connection
                    .statement_lock_timeout
                    .unwrap_or(Duration::from_secs(5)),
            ))
    }

    fn dialect(&self) -> Dialect_ {
        Dialect_ {
            schema: self.schema.clone(),
        }
    }

    /// A connection for reads: every transaction on it is read-only.
    async fn reader(&self) -> Outcome<(PgConnection, String)> {
        let mut conn = self
            .options
            .clone()
            .options([("default_transaction_read_only", "on")])
            .connect()
            .await
            .classified()?;
        let schema = resolve_schema(&mut conn, self.schema.as_deref()).await?;
        Ok((conn, schema))
    }
}

/// Removes the password from a message that might echo the URL.
fn redact(message: &str, url: &Secret) -> String {
    message.replace(url.expose(), "<redacted>")
}

async fn resolve_schema(conn: &mut PgConnection, configured: Option<&str>) -> Outcome<String> {
    match configured {
        Some(schema) => Ok(schema.to_owned()),
        None => sqlx::query_scalar("SELECT current_schema()")
            .fetch_one(&mut *conn)
            .await
            .classified(),
    }
}

/// Whether `operation` must run outside a transaction here.
fn outside(operation: &Operation) -> bool {
    matches!(
        operation,
        Operation::CreateIndex(index) if index.concurrently
    ) || matches!(
        operation,
        Operation::DropIndex {
            concurrently: true,
            ..
        }
    )
}

impl Driver for Postgres {
    type Session = PostgresSession;

    fn backend(&self) -> Backend {
        Backend::Postgres
    }

    fn target(&self) -> String {
        self.target.clone()
    }

    fn capability(&self, operation: &Operation) -> Capability {
        match operation {
            Operation::RawSql(raw)
                if !raw.backends.is_empty() && !raw.backends.contains(&Backend::Postgres) =>
            {
                Capability::Skip
            }
            operation if crate::render::is_document(operation) => {
                Capability::Unsupported("document operations need MongoDB")
            }
            operation if outside(operation) => Capability::OutsideTransaction,
            _ => Capability::Transactional,
        }
    }

    fn batch_atomic(&self) -> bool {
        false
    }

    fn preview(&self, operation: &Operation) -> Outcome<Vec<String>> {
        match operation {
            Operation::Custom { label } => Ok(vec![format!("-- native step `{label}`")]),
            Operation::RawSql(raw) => Ok(crate::split_statements(
                &raw.sql,
                migrater_schema::Backend::Postgres,
            )),
            operation => self.dialect().render(operation),
        }
    }

    async fn read_snapshot(&self) -> Outcome<Snapshot> {
        let (mut conn, schema) = self.reader().await?;
        let snapshot = store::snapshot(&mut conn, &schema, &self.project).await;
        conn.close().await.classified()?;
        snapshot
    }

    async fn read_inventory(&self) -> Outcome<Vec<ManagedObject>> {
        let (mut conn, schema) = self.reader().await?;
        let inventory = store::inventory(&mut conn, &schema, &self.project).await;
        conn.close().await.classified()?;
        inventory
    }

    async fn read_schema(&self) -> Outcome<SchemaSnapshot> {
        let (mut conn, schema) = self.reader().await?;
        let inspected = inspect::inspect(&mut conn, &schema).await;
        conn.close().await.classified()?;
        inspected
    }

    async fn session(&self) -> Outcome<PostgresSession> {
        let mut conn = self.options.connect().await.classified()?;
        let schema = resolve_schema(&mut conn, self.schema.as_deref()).await?;
        Ok(PostgresSession {
            conn,
            key: lock_key(&self.project, &self.target),
            project: self.project.clone(),
            schema,
            dialect: self.dialect(),
            lock_timeout: self.lock_timeout,
            owner: None,
        })
    }
}

/// The run's one connection, holding the advisory lock while locked.
pub struct PostgresSession {
    conn: PgConnection,
    key: i64,
    project: String,
    schema: String,
    dialect: Dialect_,
    lock_timeout: Duration,
    owner: Option<String>,
}

impl PostgresSession {
    fn run_id(&self) -> String {
        self.owner.clone().unwrap_or_else(|| "unlocked".into())
    }
}

impl HistoryStore for PostgresSession {
    async fn snapshot(&mut self) -> Outcome<Snapshot> {
        store::snapshot(&mut self.conn, &self.schema, &self.project).await
    }

    async fn record(&mut self, change: &HistoryChange) -> Outcome<()> {
        let run_id = self.run_id();
        sqlx::raw_sql("BEGIN")
            .execute(&mut self.conn)
            .await
            .classified()?;
        match store::record(&mut self.conn, &self.schema, &self.project, &run_id, change).await {
            Ok(()) => sqlx::raw_sql("COMMIT")
                .execute(&mut self.conn)
                .await
                .classified()
                .map(|_| ()),
            Err(error) => {
                sqlx::raw_sql("ROLLBACK")
                    .execute(&mut self.conn)
                    .await
                    .classified()?;
                Err(error)
            }
        }
    }

    async fn seeds(&mut self) -> Outcome<Vec<SeedRecord>> {
        store::seeds(&mut self.conn, &self.schema, &self.project).await
    }

    async fn record_seed(&mut self, name: &str, checksum: &Checksum) -> Outcome<()> {
        store::record_seed(&mut self.conn, &self.schema, &self.project, name, checksum).await
    }
}

impl JournalStore for PostgresSession {
    async fn journal(&mut self, entry: &JournalEntry) -> Outcome<()> {
        store::journal(&mut self.conn, &self.schema, &self.project, entry).await
    }
}

impl SchemaInspector for PostgresSession {
    async fn inspect(&mut self) -> Outcome<SchemaSnapshot> {
        inspect::inspect(&mut self.conn, &self.schema).await
    }
}

impl Session for PostgresSession {
    type Tx<'s> = PostgresTx<'s>;

    async fn lock(&mut self, owner: &RunId, policy: &LockPolicy) -> Outcome<LockOutcome> {
        let waited = lock::acquire(&mut self.conn, self.key, policy).await?;
        self.owner = Some(owner.as_str().to_owned());
        if let Err(error) = store::bookkeeping(&mut self.conn, &self.schema).await {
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

    async fn begin(&mut self) -> Outcome<PostgresTx<'_>> {
        sqlx::raw_sql("BEGIN")
            .execute(&mut self.conn)
            .await
            .classified()?;
        let timeout = format!(
            "SET LOCAL lock_timeout = '{}ms'",
            self.lock_timeout.as_millis().max(1)
        );
        sqlx::raw_sql(AssertSqlSafe(timeout))
            .execute(&mut self.conn)
            .await
            .classified()?;
        Ok(PostgresTx {
            run_id: self.run_id(),
            conn: &mut self.conn,
            schema: &self.schema,
            project: &self.project,
            dialect: &self.dialect,
        })
    }

    async fn statements(&mut self, operation: &Operation) -> Outcome<Vec<String>> {
        match operation {
            Operation::RawSql(raw) => Ok(crate::split_statements(
                &raw.sql,
                migrater_schema::Backend::Postgres,
            )),
            operation => self.dialect.render(operation),
        }
    }

    /// One statement per call, in autocommit (D10).
    async fn run(&mut self, statement: &str) -> Outcome<()> {
        outside_tx::run(&mut self.conn, &self.schema, statement).await
    }

    async fn inventory(&mut self) -> Outcome<Vec<ManagedObject>> {
        store::inventory(&mut self.conn, &self.schema, &self.project).await
    }

    async fn close(self) -> Outcome<()> {
        self.conn.close().await.classified()
    }
}

/// A transaction with `lock_timeout` set (D11).
pub struct PostgresTx<'s> {
    conn: &'s mut PgConnection,
    schema: &'s str,
    project: &'s str,
    dialect: &'s Dialect_,
    run_id: String,
}

impl HistoryStore for PostgresTx<'_> {
    async fn snapshot(&mut self) -> Outcome<Snapshot> {
        store::snapshot(self.conn, self.schema, self.project).await
    }

    async fn record(&mut self, change: &HistoryChange) -> Outcome<()> {
        store::record(self.conn, self.schema, self.project, &self.run_id, change).await
    }

    async fn seeds(&mut self) -> Outcome<Vec<SeedRecord>> {
        store::seeds(self.conn, self.schema, self.project).await
    }

    async fn record_seed(&mut self, name: &str, checksum: &Checksum) -> Outcome<()> {
        store::record_seed(self.conn, self.schema, self.project, name, checksum).await
    }
}

impl JournalStore for PostgresTx<'_> {
    async fn journal(&mut self, entry: &JournalEntry) -> Outcome<()> {
        store::journal(self.conn, self.schema, self.project, entry).await
    }
}

impl Tx for PostgresTx<'_> {
    async fn execute(&mut self, operation: &Operation) -> Outcome<()> {
        for statement in self.dialect.render(operation)? {
            sqlx::raw_sql(AssertSqlSafe(statement.clone()))
                .execute(&mut *self.conn)
                .await
                .classified_in(&statement)?;
        }
        Ok(())
    }

    async fn run(&mut self, statement: &str) -> Outcome<()> {
        sqlx::raw_sql(AssertSqlSafe(statement.to_owned()))
            .execute(&mut *self.conn)
            .await
            .classified_in(statement)?;
        Ok(())
    }

    async fn insert_rows(&mut self, table: &Identifier, rows: &[SeedRow]) -> Outcome<()> {
        store::insert_rows(self.conn, self.schema, table, rows).await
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
