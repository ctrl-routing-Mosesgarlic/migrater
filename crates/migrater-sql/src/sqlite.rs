use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use migrater_core::{
    AppliedRow, Checksum, Driver, DriverError, ReadRefused, Session, Snapshot, Step, Tx, Version,
};
use migrater_schema::{Column, ColumnType, DefaultValue, Identifier, Operation, Table};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{AssertSqlSafe, ConnectOptions, Connection, Row, Sqlite as Db, Transaction};

const HISTORY: &str = "CREATE TABLE IF NOT EXISTS _migrater_history (
    version INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    checksum TEXT NOT NULL,
    batch INTEGER NOT NULL,
    ordinal INTEGER NOT NULL UNIQUE,
    applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
) STRICT";

pub struct Sqlite {
    path: PathBuf,
}

impl Sqlite {
    pub fn file(path: impl AsRef<Path>) -> Self {
        Self {
            path: path.as_ref().to_owned(),
        }
    }

    fn options(&self) -> SqliteConnectOptions {
        SqliteConnectOptions::new()
            .filename(&self.path)
            .busy_timeout(Duration::from_secs(10))
            .foreign_keys(true)
    }
}

impl Driver for Sqlite {
    type Session = SqliteSession;

    /// Reads history without creating or changing any file (rule D1).
    async fn read_snapshot(&self) -> Result<Snapshot, DriverError> {
        // A read changes nothing, so one retry is safe if a writer interferes.
        let mut attempts = 2;
        loop {
            let Some(mode) = read_mode(&self.path)? else {
                return Ok(Snapshot::default());
            };
            let before = stamp(&self.path)?;
            let options = self
                .options()
                .read_only(true)
                .immutable(mode == ReadMode::Immutable);
            let mut conn = options.connect().await?;
            let snapshot = history(&mut conn).await;
            conn.close().await?;
            let snapshot = snapshot?;
            // Immutable reads skip locking, so prove no writer started meanwhile.
            let undisturbed = mode == ReadMode::Shared
                || (stamp(&self.path)? == before && !sidecar(&self.path, "-wal").try_exists()?);
            if undisturbed {
                return Ok(snapshot);
            }
            attempts -= 1;
            if attempts == 0 {
                return Err(Box::new(ReadRefused(
                    "the database kept changing while it was read; try again when it is idle"
                        .into(),
                )));
            }
        }
    }

    async fn session(&self) -> Result<Self::Session, DriverError> {
        Ok(SqliteSession {
            conn: self.options().create_if_missing(true).connect().await?,
        })
    }
}

pub struct SqliteSession {
    conn: SqliteConnection,
}

impl Session for SqliteSession {
    type Tx<'s> = SqliteTx<'s>;

    async fn begin_locked(&mut self) -> Result<SqliteTx<'_>, DriverError> {
        // IMMEDIATE takes the write lock now. DEFERRED would let two runners
        // read the same history and fail only when the second one writes.
        Ok(SqliteTx {
            tx: self.conn.begin_with("BEGIN IMMEDIATE").await?,
        })
    }

    async fn close(self) -> Result<(), DriverError> {
        Ok(self.conn.close().await?)
    }
}

pub struct SqliteTx<'s> {
    tx: Transaction<'s, Db>,
}

impl Tx for SqliteTx<'_> {
    async fn snapshot(&mut self) -> Result<Snapshot, DriverError> {
        history(&mut self.tx).await
    }

    async fn execute(&mut self, operation: &Operation) -> Result<(), DriverError> {
        let sql = render(operation)?;
        // Safe to assert: names are validated `Identifier`s, text is escaped,
        // and raw SQL is written by the migration author, never by a user.
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    async fn record(&mut self, step: &Step, batch: i64) -> Result<(), DriverError> {
        sqlx::raw_sql(HISTORY).execute(&mut *self.tx).await?;
        sqlx::query(
            "INSERT INTO _migrater_history (version, name, checksum, batch, ordinal)
             SELECT ?, ?, ?, ?, COALESCE(MAX(ordinal), 0) + 1 FROM _migrater_history",
        )
        .bind(i64::try_from(step.version.get())?)
        .bind(&step.name)
        .bind(step.checksum.as_str())
        .bind(batch)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    async fn commit(self) -> Result<(), DriverError> {
        Ok(self.tx.commit().await?)
    }

    async fn rollback(self) -> Result<(), DriverError> {
        Ok(self.tx.rollback().await?)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadMode {
    /// Through SQLite's normal read path. Creates no file in this state.
    Shared,
    /// From the main file alone, without locks or sidecar files.
    Immutable,
}

/// Chooses a read that creates nothing, or refuses. `None` means there is
/// no database yet, so history is empty.
fn read_mode(path: &Path) -> Result<Option<ReadMode>, DriverError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut header = Vec::with_capacity(100);
    file.take(100).read_to_end(&mut header)?;
    if header.is_empty() {
        return Ok(None);
    }
    if header.len() < 100 || !header.starts_with(b"SQLite format 3\0") {
        return Err(format!("{} is not a SQLite database", path.display()).into());
    }
    let refuse = |why: &str| -> Result<Option<ReadMode>, DriverError> {
        Err(Box::new(ReadRefused(why.into())))
    };
    let wal = header[18] == 2;
    let exists = |suffix| sidecar(path, suffix).try_exists();
    match (wal, exists("-wal")?, exists("-shm")?, exists("-journal")?) {
        // Rollback-journal mode: a read-only open creates nothing. A journal
        // file means a writer is active or was interrupted; reading could
        // need to roll it back, which is a write.
        (false, _, _, true) => {
            refuse("a rollback journal is present; a writer is active or was interrupted")
        }
        (false, ..) => Ok(Some(ReadMode::Shared)),
        // WAL mode with both sidecars: SQLite reuses them and creates nothing.
        // Committed changes may still be in the -wal file, so read through it.
        (true, true, true, _) => Ok(Some(ReadMode::Shared)),
        // WAL mode with no sidecars: no connection is open and every change is
        // in the main file. A normal read would create both sidecars.
        (true, false, false, _) => Ok(Some(ReadMode::Immutable)),
        (true, ..) => refuse(
            "only one of the -wal and -shm files exists; open the database once with SQLite to repair it",
        ),
    }
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn stamp(path: &Path) -> io::Result<(u64, SystemTime)> {
    let meta = std::fs::metadata(path)?;
    Ok((meta.len(), meta.modified()?))
}

async fn history(conn: &mut SqliteConnection) -> Result<Snapshot, DriverError> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = '_migrater_history')",
    )
    .fetch_one(&mut *conn)
    .await?;
    if !exists {
        return Ok(Snapshot::default());
    }
    let rows = sqlx::query(
        "SELECT version, name, checksum, batch FROM _migrater_history ORDER BY ordinal",
    )
    .fetch_all(conn)
    .await?;
    let applied = rows
        .iter()
        .map(|row| {
            Ok(AppliedRow {
                version: Version::new(u64::try_from(row.try_get::<i64, _>("version")?)?)?,
                name: row.try_get("name")?,
                checksum: Checksum::from_stored(row.try_get("checksum")?),
                batch: row.try_get("batch")?,
            })
        })
        .collect::<Result<_, DriverError>>()?;
    Ok(Snapshot { applied })
}

fn render(operation: &Operation) -> Result<String, DriverError> {
    match operation {
        Operation::CreateTable(Table { name, columns }) => {
            let columns = columns.iter().map(column).collect::<Result<Vec<_>, _>>()?;
            Ok(format!(
                "CREATE TABLE {} (\n  {}\n)",
                quote(name),
                columns.join(",\n  ")
            ))
        }
        Operation::DropTable(name) => Ok(format!("DROP TABLE {}", quote(name))),
        Operation::RawSql(sql) => Ok(sql.clone()),
        // `Operation` is non-exhaustive, so a newer schema crate fails loudly.
        other => Err(format!("SQLite cannot run {other:?}").into()),
    }
}

fn column(column: &Column) -> Result<String, DriverError> {
    let name = quote(&column.name);
    if column.auto_increment {
        // Only the exact type INTEGER aliases the rowid. BIGINT is rejected here.
        return Ok(format!("{name} INTEGER PRIMARY KEY AUTOINCREMENT"));
    }
    let mut sql = match column.ty {
        ColumnType::Integer | ColumnType::BigInteger => format!("{name} INTEGER"),
        // SQLite ignores VARCHAR(n), so the bound becomes a real check.
        ColumnType::String(len) => format!("{name} TEXT CHECK (length({name}) <= {len})"),
        ColumnType::Text | ColumnType::Timestamp => format!("{name} TEXT"),
        ColumnType::Boolean => format!("{name} INTEGER CHECK ({name} IN (0, 1))"),
        ref other => return Err(format!("SQLite has no mapping for {other:?}").into()),
    };
    if column.primary {
        sql += " PRIMARY KEY";
    }
    if !column.nullable {
        sql += " NOT NULL";
    }
    if column.unique {
        sql += " UNIQUE";
    }
    match &column.default {
        None => {}
        Some(DefaultValue::Boolean(value)) => sql += &format!(" DEFAULT {}", u8::from(*value)),
        Some(DefaultValue::Integer(value)) => sql += &format!(" DEFAULT {value}"),
        Some(DefaultValue::Text(value)) => {
            sql += &format!(" DEFAULT '{}'", value.replace('\'', "''"))
        }
        Some(DefaultValue::CurrentTimestamp) => sql += " DEFAULT CURRENT_TIMESTAMP",
        Some(other) => return Err(format!("SQLite has no default for {other:?}").into()),
    }
    if let Some(key) = &column.references {
        sql += &format!(" REFERENCES {} ({})", quote(&key.table), quote(&key.column));
    }
    Ok(sql)
}

fn quote(name: &Identifier) -> String {
    format!("\"{name}\"")
}
