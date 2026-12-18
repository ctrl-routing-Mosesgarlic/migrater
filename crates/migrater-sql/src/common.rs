//! Error classification shared by the SQL drivers.
use migrater_core::{ConnectionLost, DriverError};

/// Turns a SQLx error into a driver error. A dropped connection becomes
/// [`ConnectionLost`], so a journaled step is recorded as ambiguous.
pub(crate) fn classify(error: sqlx::Error) -> DriverError {
    match error {
        sqlx::Error::Io(_)
        | sqlx::Error::WorkerCrashed
        | sqlx::Error::PoolClosed
        | sqlx::Error::Protocol(_) => Box::new(ConnectionLost(error.to_string())),
        other => Box::new(other),
    }
}

/// `?`-friendly: `.map_err(classify)`.
pub(crate) trait Classify<T> {
    fn classified(self) -> Result<T, DriverError>;
}

impl<T> Classify<T> for Result<T, sqlx::Error> {
    fn classified(self) -> Result<T, DriverError> {
        self.map_err(classify)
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
