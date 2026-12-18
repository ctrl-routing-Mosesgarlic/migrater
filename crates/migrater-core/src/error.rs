use crate::Version;

pub type Result<T, E = Error> = std::result::Result<T, E>;
/// Drivers box their native error, so core never names a driver type.
pub type DriverError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("`{0}` is not a valid version: expected 14 digits, YYYYMMDDHHMMSS")]
    InvalidVersion(u64),
    #[error("version {0} is declared by both `{1}` and `{2}`")]
    DuplicateVersion(Version, String, String),
    #[error("two migrations are named `{0}`")]
    DuplicateName(String),
    #[error("`{migration}` depends on `{dependency}`, which is not registered")]
    MissingDependency {
        migration: String,
        dependency: String,
    },
    #[error("dependency cycle: {}", .0.join(" -> "))]
    Cycle(Vec<String>),
    #[error("`{0}` was applied and then edited; restore it or add a new migration")]
    Edited(String),
    #[error("`{0}` is recorded as applied but its definition is missing")]
    MissingDefinition(String),
    #[error("history changed after planning; plan again")]
    StalePlan,
    #[error("draft migrations cannot run: {}; finish them and remove `draft = true`", .0.join(", "))]
    Draft(Vec<String>),
    #[error("`{0}` has no up operations")]
    EmptyUp(String),
    #[error("`{0}` has no down operations; add them or declare `irreversible = \"reason\"`")]
    MissingDown(String),
    #[error("`{0}` is declared irreversible but has down operations")]
    DownOnIrreversible(String),
    #[error("source file is not UTF-8 text: {0}")]
    Encoding(String),
    #[error("migration file is invalid")]
    File(#[from] toml::de::Error),
    #[error(transparent)]
    Schema(#[from] migrater_schema::SchemaError),
    #[error("`{migration}` failed at operation {operation}")]
    Operation {
        migration: String,
        operation: usize,
        #[source]
        source: DriverError,
    },
    #[error("database error")]
    Driver(#[source] DriverError),
}

/// How a failure may be handled. The CLI maps each kind to one exit code;
/// nothing else decides whether a retry is safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FailureKind {
    /// The request or the migrations are invalid. Nothing was written.
    Validation,
    /// Another runner holds the lock or changed history first. Nothing was written.
    Contention,
    /// A transactional step failed and was rolled back.
    TransactionAborted,
    /// A read-only command could not read without side effects. Nothing was read or written.
    ReadRefused,
    /// The database reported an error outside a step.
    Database,
}

impl Error {
    pub fn kind(&self) -> FailureKind {
        match self {
            Self::Driver(source) if source.is::<ReadRefused>() => FailureKind::ReadRefused,
            Self::Driver(_) => FailureKind::Database,
            Self::StalePlan => FailureKind::Contention,
            Self::Operation { .. } => FailureKind::TransactionAborted,
            _ => FailureKind::Validation,
        }
    }
}

/// Returned by a driver that would have to create or change something to read.
#[derive(Debug, thiserror::Error)]
#[error("read refused: {0}")]
pub struct ReadRefused(pub String);
