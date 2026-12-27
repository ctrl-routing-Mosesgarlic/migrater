//! SQLite: one file, `BEGIN IMMEDIATE`, a lease for the run, reads that
//! create nothing (D1, D4, D5, D6, D7).
mod inspect;
mod read;
mod rebuild;
pub(crate) mod store;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use migrater_core::config::Location;
use migrater_core::{
    Capability, Checksum, ConfigurationError, Driver, DriverError, HistoryChange, HistoryStore,
    JournalEntry, JournalStore, LockBusy, LockOutcome, LockPolicy, ManagedObject, RedactedTarget,
    ResolvedConfig, RunId, SchemaInspector, SchemaSnapshot, SeedRecord, SeedRow, Session, Snapshot,
    StatementError, Tx,
};
use migrater_schema::{Backend, Identifier, Operation};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection};

use crate::bookkeeping;
use crate::common::Classify;
use crate::render::Dialect;
use crate::render::sqlite::Sqlite as Dialect_;

type Outcome<T> = Result<T, DriverError>;

/// A SQLite database file and the project whose rows it reads and writes.
///
/// ```no_run
/// # async fn run() -> Result<(), migrater_core::DriverError> {
/// use migrater_core::Driver;
/// let driver = migrater_sql::Sqlite::file("var/app.db").project("shop");
/// let history = driver.read_snapshot().await?; // creates nothing (D1)
/// # let _ = history; Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct Sqlite {
    path: PathBuf,
    project: String,
    busy_timeout: Duration,
}

impl Sqlite {
    /// The `default` project in a file.
    pub fn file(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_owned(),
            project: "default".into(),
            busy_timeout: Duration::from_secs(10),
        }
    }

    /// Scopes every bookkeeping row to `project`.
    #[must_use]
    pub fn project(mut self, project: &str) -> Self {
        project.clone_into(&mut self.project);
        self
    }

    /// How long a statement waits for SQLite's write lock.
    #[must_use]
    pub fn busy_timeout(mut self, timeout: Duration) -> Self {
        self.busy_timeout = timeout;
        self
    }

    /// From a resolved configuration whose connection is SQLite.
    pub fn from_config(config: &ResolvedConfig) -> Result<Self, DriverError> {
        match &config.connection.location {
            Location::Sqlite(path) => Ok(Self::file(path)
                .project(&config.project)
                .busy_timeout(config.connection.lock_wait)),
            Location::Url(_) => Err(Box::new(ConfigurationError(format!(
                "connection `{}` is not a SQLite connection",
                config.connection.name
            )))),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn options(&self) -> SqliteConnectOptions {
        SqliteConnectOptions::new()
            .filename(&self.path)
            .busy_timeout(self.busy_timeout)
            .foreign_keys(true)
    }
}

fn snapshot_query<'c>(
    conn: &'c mut SqliteConnection,
    project: &'c str,
) -> migrater_core::BoxFuture<'c, Outcome<Snapshot>> {
    Box::pin(store::snapshot(conn, project))
}

fn inventory_query<'c>(
    conn: &'c mut SqliteConnection,
    project: &'c str,
) -> migrater_core::BoxFuture<'c, Outcome<Vec<ManagedObject>>> {
    Box::pin(store::inventory(conn, project))
}

/// Renders for SQLite: unique keys become unique indexes, and operations
/// `ALTER TABLE` cannot express become rebuilds.
fn render(operation: &Operation) -> Outcome<Vec<String>> {
    match operation {
        Operation::AddUnique {
            table,
            name,
            columns,
        } => Ok(vec![format!(
            "CREATE UNIQUE INDEX \"{name}\" ON \"{table}\" ({})",
            Dialect_.list(columns)
        )]),
        operation if rebuild::needed(operation) => Ok(vec![rebuild::describe(operation)]),
        Operation::RawSql(raw) => Ok(crate::split_statements(
            &raw.sql,
            migrater_schema::Backend::Sqlite,
        )),
        operation => Dialect_.render(operation),
    }
}

impl Driver for Sqlite {
    type Session = SqliteSession;

    fn backend(&self) -> Backend {
        Backend::Sqlite
    }

    fn target(&self) -> String {
        RedactedTarget::sqlite(&self.path).to_string()
    }

    fn capability(&self, operation: &Operation) -> Capability {
        match operation {
            Operation::RawSql(raw)
                if !raw.backends.is_empty() && !raw.backends.contains(&Backend::Sqlite) =>
            {
                Capability::Skip
            }
            operation if crate::render::is_document(operation) => {
                Capability::Unsupported("document operations need MongoDB")
            }
            // A rebuild switches foreign keys off, which SQLite only allows
            // outside a transaction (D5); it runs as one journaled unit.
            operation if rebuild::needed(operation) => Capability::OutsideTransaction,
            _ => Capability::Transactional,
        }
    }

    fn transaction_control(&self, operation: &Operation) -> Vec<(usize, String)> {
        crate::outside::transaction_control(operation, Backend::Sqlite)
    }

    fn outside_only(&self, operation: &Operation) -> Vec<(usize, String)> {
        crate::outside::outside_only(operation, Backend::Sqlite)
    }

    fn batch_atomic(&self) -> bool {
        true
    }

    fn preview(&self, operation: &Operation) -> Outcome<Vec<String>> {
        match operation {
            Operation::RawSql(raw) => Ok(crate::split_statements(
                &raw.sql,
                migrater_schema::Backend::Sqlite,
            )),
            Operation::Custom { label } => Ok(vec![format!("-- native step `{label}`")]),
            operation => render(operation),
        }
    }

    /// Reads history without creating or changing any file (D1).
    async fn read_missing(&self, operations: &[Operation]) -> Outcome<Vec<String>> {
        let lasting = crate::leftovers::lasting(operations, Backend::Sqlite);
        if lasting.is_empty() {
            return Ok(Vec::new());
        }
        let schema = self.read_schema().await?;
        Ok(lasting
            .iter()
            .filter(|object| {
                matches!(object.kind, "table" | "view")
                    && object
                        .schema
                        .as_deref()
                        .is_none_or(|s| s.eq_ignore_ascii_case("main"))
                    && !schema
                        .objects
                        .iter()
                        .any(|found| found.name.eq_ignore_ascii_case(&object.name))
            })
            .map(ToString::to_string)
            .collect())
    }

    async fn read_snapshot(&self) -> Outcome<Snapshot> {
        read::read(
            self.options(),
            &self.path,
            &self.project,
            snapshot_query,
            Snapshot::default,
        )
        .await
    }

    async fn read_inventory(&self) -> Outcome<Vec<ManagedObject>> {
        read::read(
            self.options(),
            &self.path,
            &self.project,
            inventory_query,
            Vec::new,
        )
        .await
    }

    async fn read_schema(&self) -> Outcome<SchemaSnapshot> {
        read::read(
            self.options(),
            &self.path,
            &self.project,
            inspect::schema,
            SchemaSnapshot::default,
        )
        .await
    }

    /// The write path: creates the file, and its directory, if missing.
    async fn session(&self) -> Outcome<SqliteSession> {
        if let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        Ok(SqliteSession {
            conn: self
                .options()
                .create_if_missing(true)
                .connect()
                .await
                .classified()?,
            project: self.project.clone(),
            busy_timeout: self.busy_timeout,
            owner: None,
            lease: LockPolicy::default().lease,
        })
    }
}

/// The run's one connection, holding the project's lease while locked.
pub struct SqliteSession {
    conn: SqliteConnection,
    project: String,
    busy_timeout: Duration,
    owner: Option<String>,
    lease: Duration,
}

impl SqliteSession {
    /// Creates Migrater's tables on the first write, in one transaction.
    async fn bookkeeping(&mut self) -> Outcome<()> {
        let conn = &mut self.conn;
        sqlx::raw_sql("BEGIN IMMEDIATE")
            .execute(&mut *conn)
            .await
            .classified()?;
        let created = async {
            if store::table_exists(conn, "_migrater_meta").await? {
                let found: i64 =
                    sqlx::query_scalar("SELECT MAX(internal_version) FROM _migrater_meta")
                        .fetch_one(&mut *conn)
                        .await
                        .classified()?;
                bookkeeping::check_known(found, bookkeeping::SQLITE)
            } else {
                for internal in bookkeeping::SQLITE {
                    sqlx::raw_sql(internal.up)
                        .execute(&mut *conn)
                        .await
                        .classified()?;
                }
                Ok(())
            }
        }
        .await;
        match created {
            Ok(()) => sqlx::raw_sql("COMMIT")
                .execute(&mut *conn)
                .await
                .classified()
                .map(|_| ()),
            Err(error) => {
                sqlx::raw_sql("ROLLBACK")
                    .execute(&mut *conn)
                    .await
                    .classified()?;
                Err(error)
            }
        }
    }

    fn run_id(&self) -> &str {
        self.owner.as_deref().unwrap_or("unlocked")
    }
}

impl HistoryStore for SqliteSession {
    async fn snapshot(&mut self) -> Outcome<Snapshot> {
        store::snapshot(&mut self.conn, &self.project).await
    }

    async fn record(&mut self, change: &HistoryChange) -> Outcome<()> {
        let run_id = self.run_id().to_owned();
        let conn = &mut self.conn;
        sqlx::raw_sql("BEGIN IMMEDIATE")
            .execute(&mut *conn)
            .await
            .classified()?;
        match store::record(conn, &self.project, &run_id, change).await {
            Ok(()) => sqlx::raw_sql("COMMIT")
                .execute(&mut *conn)
                .await
                .classified()
                .map(|_| ()),
            Err(error) => {
                sqlx::raw_sql("ROLLBACK")
                    .execute(&mut *conn)
                    .await
                    .classified()?;
                Err(error)
            }
        }
    }

    async fn seeds(&mut self) -> Outcome<Vec<SeedRecord>> {
        store::seeds(&mut self.conn, &self.project).await
    }

    async fn record_seed(&mut self, name: &str, checksum: &Checksum) -> Outcome<()> {
        store::record_seed(&mut self.conn, &self.project, name, checksum).await
    }
}

impl JournalStore for SqliteSession {
    /// Autocommit, after renewing the lease; a lost lease stops the run
    /// before the next statement (fencing).
    async fn journal(&mut self, entry: &JournalEntry) -> Outcome<()> {
        if let Some(owner) = &self.owner {
            store::renew(&mut self.conn, &self.project, owner, self.lease).await?;
        }
        store::journal(&mut self.conn, &self.project, entry).await
    }
}

impl SchemaInspector for SqliteSession {
    async fn inspect(&mut self) -> Outcome<SchemaSnapshot> {
        inspect::inspect(&mut self.conn).await
    }
}

impl Session for SqliteSession {
    type Tx<'s> = SqliteTx<'s>;

    async fn lock(&mut self, owner: &RunId, policy: &LockPolicy) -> Outcome<LockOutcome> {
        let started = Instant::now();
        self.bookkeeping()
            .await
            .map_err(|e| contended(e, started))?;
        self.lease = policy.lease;
        loop {
            let taken =
                store::try_lease(&mut self.conn, &self.project, owner.as_str(), policy.lease)
                    .await
                    .map_err(|e| contended(e, started))?;
            if taken {
                self.owner = Some(owner.as_str().to_owned());
                return Ok(LockOutcome {
                    waited: started.elapsed(),
                });
            }
            if started.elapsed() >= policy.wait {
                return Err(Box::new(LockBusy(started.elapsed())));
            }
            tokio::time::sleep(policy.poll).await;
        }
    }

    async fn unlock(&mut self) -> Outcome<()> {
        match self.owner.take() {
            Some(owner) => store::release(&mut self.conn, &self.project, &owner).await,
            None => Ok(()),
        }
    }

    /// `IMMEDIATE` takes the write lock now. `DEFERRED` would let two
    /// runners read the same history and fail only when the second writes.
    async fn begin(&mut self) -> Outcome<SqliteTx<'_>> {
        let started = Instant::now();
        sqlx::raw_sql("BEGIN IMMEDIATE")
            .execute(&mut self.conn)
            .await
            .classified()
            .map_err(|e| contended(e, started))?;
        Ok(SqliteTx {
            run_id: self.owner.clone().unwrap_or_else(|| "unlocked".into()),
            conn: &mut self.conn,
            project: &self.project,
            busy_timeout: self.busy_timeout,
        })
    }

    async fn statements(&mut self, operation: &Operation) -> Outcome<Vec<String>> {
        if rebuild::needed(operation) {
            Ok(vec![rebuild::script(&mut self.conn, operation).await?])
        } else {
            render(operation)
        }
    }

    async fn run(&mut self, statement: &str) -> Outcome<()> {
        if statement.starts_with(rebuild::MARKER) {
            return rebuild::run(&mut self.conn, statement).await;
        }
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

/// A transaction on the session's connection. Begun and ended with plain
/// statements, so a busy `COMMIT` can be retried on the same transaction.
pub struct SqliteTx<'s> {
    conn: &'s mut SqliteConnection,
    project: &'s str,
    run_id: String,
    busy_timeout: Duration,
}

/// `SQLITE_BUSY` before a transaction starts means another connection held
/// the database for the whole busy timeout, and nothing was written.
fn contended(error: DriverError, started: Instant) -> DriverError {
    let cause = error
        .downcast_ref::<StatementError>()
        .and_then(|error| error.driver_error().downcast_ref::<sqlx::Error>());
    match cause {
        Some(cause) if is_busy(cause) => Box::new(LockBusy(started.elapsed())),
        _ => error,
    }
}

fn is_busy(error: &sqlx::Error) -> bool {
    match error {
        sqlx::Error::Database(db) => db
            .code()
            .and_then(|code| code.parse::<i64>().ok())
            .is_some_and(|code| code & 0xff == 5),
        _ => false,
    }
}

impl HistoryStore for SqliteTx<'_> {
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

impl JournalStore for SqliteTx<'_> {
    async fn journal(&mut self, entry: &JournalEntry) -> Outcome<()> {
        store::journal(self.conn, self.project, entry).await
    }
}

impl Tx for SqliteTx<'_> {
    async fn execute(&mut self, operation: &Operation) -> Outcome<()> {
        if rebuild::needed(operation) {
            return Err(format!(
                "{} needs a table rebuild, which runs outside a transaction",
                operation.kind()
            )
            .into());
        }
        for statement in render(operation)? {
            // Safe to assert: names are validated `Identifier`s, text is
            // escaped, and raw SQL is written by the migration author.
            sqlx::raw_sql(AssertSqlSafe(statement))
                .execute(&mut *self.conn)
                .await
                .classified()?;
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
        store::insert_rows(self.conn, table, rows).await
    }

    /// Retries only the `COMMIT` on `SQLITE_BUSY`, never the work (D4).
    async fn commit(self) -> Outcome<()> {
        let deadline = Instant::now() + self.busy_timeout;
        loop {
            match sqlx::raw_sql("COMMIT").execute(&mut *self.conn).await {
                Ok(_) => return Ok(()),
                Err(error) if is_busy(&error) && Instant::now() < deadline => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(error) => {
                    // If a new transaction can start, there was none left to
                    // commit: the migration ended it, and every row written
                    // since then is already kept.
                    if sqlx::raw_sql("BEGIN")
                        .execute(&mut *self.conn)
                        .await
                        .is_ok()
                    {
                        sqlx::raw_sql("COMMIT")
                            .execute(&mut *self.conn)
                            .await
                            .classified()?;
                        return Ok(());
                    }
                    let _ = sqlx::raw_sql("ROLLBACK").execute(&mut *self.conn).await;
                    return Err(crate::common::classify(error));
                }
            }
        }
    }

    async fn rollback(self) -> Outcome<()> {
        sqlx::raw_sql("ROLLBACK")
            .execute(&mut *self.conn)
            .await
            .classified()?;
        Ok(())
    }
}
