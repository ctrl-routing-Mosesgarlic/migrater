//! Error classification shared by the SQL drivers.
use migrater_core::{ConnectionLost, DriverError, StatementError};

/// Turns a SQLx error into a driver error. A dropped connection becomes
/// [`ConnectionLost`], so a journaled step is recorded as ambiguous, and
/// what the database said becomes a [`StatementError`].
pub(crate) fn classify(error: sqlx::Error) -> DriverError {
    classify_in(error, None)
}

fn classify_in(error: sqlx::Error, statement: Option<&str>) -> DriverError {
    match error {
        sqlx::Error::Io(_)
        | sqlx::Error::WorkerCrashed
        | sqlx::Error::PoolClosed
        | sqlx::Error::Protocol(_) => Box::new(ConnectionLost(error.to_string())),
        sqlx::Error::Database(ref db) => {
            let (message, line) = said(db.as_ref(), statement);
            if session_ended(db.as_ref()) {
                Box::new(ConnectionLost(message))
            } else {
                Box::new(StatementError::new(message, line, Box::new(error)))
            }
        }
        other => Box::new(other),
    }
}

/// The database's own words, and the line in the statement it means. SQLx
/// adds a line to PostgreSQL's words that is one of the server's source code.
fn said(
    error: &dyn sqlx::error::DatabaseError,
    statement: Option<&str>,
) -> (String, Option<usize>) {
    #[cfg(feature = "postgres")]
    if let Some(error) = error.try_downcast_ref::<sqlx::postgres::PgDatabaseError>() {
        let line = match (error.position(), statement) {
            (Some(sqlx::postgres::PgErrorPosition::Original(position)), Some(statement)) => {
                let before = statement.chars().take(position.saturating_sub(1));
                Some(1 + before.filter(|c| *c == '\n').count())
            }
            _ => None,
        };
        return (error.message().to_owned(), line);
    }
    #[cfg(feature = "mysql")]
    if let Some(error) = error.try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>() {
        let text = error.to_string();
        // Only a syntax error (1064) ends with a line, counted from the
        // start of the statement.
        if error.number() == 1064
            && let Some((message, line)) = text.rsplit_once(" at line ")
            && let Ok(line) = line.parse()
        {
            return (message.to_owned(), Some(line));
        }
        return (text, None);
    }
    let _ = statement;
    (error.to_string(), None)
}

/// Whether the server reported ending this session rather than refusing a
/// statement: PostgreSQL class 08 and 57P01 to 57P05, and MySQL's shutdown,
/// killed-connection and idle-timeout errors.
fn session_ended(error: &dyn sqlx::error::DatabaseError) -> bool {
    #[cfg(feature = "mysql")]
    if let Some(error) = error.try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>() {
        return matches!(error.number(), 1053 | 1927 | 3169 | 4031);
    }
    #[cfg(feature = "postgres")]
    if let Some(error) = error.try_downcast_ref::<sqlx::postgres::PgDatabaseError>() {
        let code = error.code();
        return code.starts_with("08")
            || matches!(code, "57P01" | "57P02" | "57P03" | "57P04" | "57P05");
    }
    let _ = error;
    false
}

/// `?`-friendly: `.map_err(classify)`.
pub(crate) trait Classify<T> {
    fn classified(self) -> Result<T, DriverError>;

    /// With the text that was sent, to turn a position into a line.
    fn classified_in(self, statement: &str) -> Result<T, DriverError>;
}

impl<T> Classify<T> for Result<T, sqlx::Error> {
    fn classified(self) -> Result<T, DriverError> {
        self.map_err(classify)
    }

    fn classified_in(self, statement: &str) -> Result<T, DriverError> {
        self.map_err(|error| classify_in(error, Some(statement)))
    }
}

/// Whether a host is this machine, where TLS is not required (R8).
#[cfg(any(feature = "postgres", feature = "mysql"))]
pub(crate) fn is_local(host: &str) -> bool {
    host.is_empty()
        || host.starts_with('/')
        || matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]")
}

/// The fence key for a project and target: the first 8 bytes of
/// `sha256("migrater:" + project + target)` (§9.2).
#[cfg(any(feature = "postgres", feature = "mysql"))]
pub(crate) fn lock_key(project: &str, target: &str) -> i64 {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("migrater:{project}{target}"));
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    i64::from_be_bytes(bytes)
}
