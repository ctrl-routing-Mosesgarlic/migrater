use std::path::PathBuf;
use std::time::Duration;

use migrater_schema::Backend;

use crate::Version;

pub type Result<T, E = Error> = std::result::Result<T, E>;
/// Drivers box their native error, so core never names a driver type.
pub type DriverError = Box<dyn std::error::Error + Send + Sync>;

/// Everything that can go wrong, each with a [`FailureKind`].
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("`{0}` is not a valid version: expected 14 digits, YYYYMMDDHHMMSS")]
    InvalidVersion(u64),
    #[error(
        "`{0}` is not a valid name: expected a lowercase letter, then up to 62 lowercase letters, digits or underscores"
    )]
    InvalidName(String),
    #[error("version {0} is declared by both `{1}` and `{2}`")]
    DuplicateVersion(Version, String, String),
    #[error("two migrations are named `{0}`")]
    DuplicateName(String),
    #[error("`{migration}` depends on `{dependency}`, which is not registered")]
    MissingDependency {
        migration: String,
        dependency: String,
    },
    #[error("`{migration}` depends on `{dependency}`, which is a draft")]
    DraftDependency {
        migration: String,
        dependency: String,
    },
    #[error("`{0}` depends on itself")]
    SelfDependency(String),
    #[error("dependency cycle: {}", .0.join(" -> "))]
    Cycle(Vec<String>),
    #[error("`{0}` was applied and then edited; restore it or add a new migration")]
    Edited(String),
    #[error("`{0}` is recorded as applied but its definition is missing")]
    MissingDefinition(String),
    #[error(
        "pending migrations are older than the newest applied one: {}; pass --allow-out-of-order to apply them",
        .0.join(", ")
    )]
    OutOfOrder(Vec<String>),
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
    #[error(
        "`{0}` runs native code; add `revision = \"...\"` and bump it whenever that code changes"
    )]
    MissingRevision(String),
    #[error("`{migration}` uses {operation}, which {backend} cannot run")]
    Unsupported {
        migration: String,
        operation: &'static str,
        backend: Backend,
    },
    #[error(
        "`{migration}` requires a transaction, but {operation} cannot run inside one on {backend}; to journal it instead, set `transaction = \"preferred\"`, or in Rust leave out `transactional`"
    )]
    TransactionRequired {
        migration: String,
        operation: &'static str,
        backend: Backend,
    },
    #[error("rollback refused: `{0}` is irreversible ({1})")]
    Irreversible(String, String),
    #[error("rollback refused: the down side of `{0}` was edited after it was applied")]
    DownEdited(String),
    #[error("rollback refused: `{dependent}` stays applied but depends on `{migration}`")]
    Dependents {
        migration: String,
        dependent: String,
    },
    #[error("asked to roll back {requested} batches, but only {available} are applied")]
    TooManySteps { requested: u32, available: usize },
    #[error("source file is not UTF-8 text: {0}")]
    Encoding(String),
    #[error("migration file is invalid")]
    File(#[from] toml::de::Error),
    #[error("{}", path.display())]
    Source {
        path: PathBuf,
        #[source]
        source: Box<Error>,
    },
    #[error("{0}")]
    Discovery(String),
    #[error(transparent)]
    Schema(#[from] migrater_schema::SchemaError),
    #[error("`{migration}` failed: {}", reason(.source.as_ref()))]
    Operation {
        migration: String,
        operation: usize,
        #[source]
        source: DriverError,
    },
    #[error("`{migration}` failed: {}{}", reason(.source.as_ref()), earlier(*.step))]
    StepFailed {
        migration: String,
        step: u32,
        #[source]
        source: DriverError,
    },
    #[error(
        "`{migration}` stopped inside statement {step}; its outcome is unknown. Run `cargo db recover`"
    )]
    Ambiguous {
        migration: String,
        step: u32,
        #[source]
        source: DriverError,
    },
    #[error("an earlier run stopped part-way through {}; run `cargo db recover` before anything else", .0.join(", "))]
    RecoveryRequired(Vec<String>),
    #[error("{source}. Kept from this run: {}", .completed.join(", "))]
    Partial {
        completed: Vec<String>,
        #[source]
        source: Box<Error>,
    },
    #[error("another run holds the migration lock; gave up after {}", humanize(*waited))]
    LockTimeout { waited: Duration },
    #[error("the run was cancelled; `cargo db migrate:status` shows what is done")]
    Cancelled,
    /// A statement outside a transaction failed and left something behind,
    /// or may have.
    #[error("`{migration}` failed: {}. It {left}{}", reason(.source.as_ref()), earlier(*.step))]
    StepLeft {
        migration: String,
        step: u32,
        left: String,
        #[source]
        source: DriverError,
    },
    /// A migration ended the transaction it ran in and then failed.
    #[error("`{migration}` failed: {}. It had ended its own transaction, so part of it is kept", reason(.source.as_ref()))]
    TransactionEnded {
        migration: String,
        #[source]
        source: DriverError,
    },
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Configuration(String),
    #[error("{0}")]
    Recover(String),
    #[error("{0}")]
    Baseline(String),
    #[error("migrate:fresh refused: these objects are not managed by migrater: {}", .0.join(", "))]
    Unmanaged(Vec<String>),
    #[error(
        "migrate:fresh refused: these objects would stay, and creating them again would fail: {}. Nothing was changed. Use an empty database, name them with `owns`, or write the SQL so that it can run twice",
        first(.0, 10)
    )]
    Leftovers(Vec<String>),
    #[error("{0}")]
    Seed(String),
    #[error("seeder `{seeder}` failed: {}. It was rolled back; seeders before it are kept", reason(.source.as_ref()))]
    SeedFailed {
        seeder: String,
        #[source]
        source: DriverError,
    },
    #[error("database error: {}", reason(.0.as_ref()))]
    Driver(#[source] DriverError),
}

/// The statements of a journaled migration that stay when a later one fails.
fn earlier(step: u32) -> String {
    match step.saturating_sub(1) {
        0 => String::new(),
        kept => format!("; {kept} earlier statement(s) of it are kept"),
    }
}

/// The first names of a list that may be long.
pub(crate) fn first(names: &[String], count: usize) -> String {
    let shown = names[..names.len().min(count)].join(", ");
    match names.len().saturating_sub(count) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

fn humanize(duration: Duration) -> String {
    if duration.as_secs() > 0 {
        format!("{}s", duration.as_secs())
    } else {
        format!("{}ms", duration.as_millis())
    }
}

/// How a failure may be handled. The CLI maps each kind to one exit code;
/// nothing else decides whether a retry is safe (D20).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FailureKind {
    /// The request, the migrations or history drift is invalid. Nothing was written.
    Validation,
    /// Another runner holds the lock or changed history first. Nothing was written.
    Contention,
    /// A transactional step failed and was rolled back.
    TransactionAborted,
    /// A journaled step failed cleanly; `outcome = failed` was recorded.
    StepFailed,
    /// The database reported an error outside a step.
    Database,
    /// The connection or process stopped inside a journaled step.
    AmbiguousOutcome,
    /// An interrupted step from an earlier run must be resolved first.
    RecoveryRequired,
    /// A destructive-command guard said no.
    Refused,
    /// Missing, ambiguous or invalid configuration.
    Configuration,
    /// A read-only command could not read without side effects. Nothing was read or written.
    ReadRefused,
}

impl FailureKind {
    /// Every kind, for exhaustive tests.
    pub const ALL: [Self; 10] = [
        Self::Validation,
        Self::Contention,
        Self::TransactionAborted,
        Self::StepFailed,
        Self::Database,
        Self::AmbiguousOutcome,
        Self::RecoveryRequired,
        Self::Refused,
        Self::Configuration,
        Self::ReadRefused,
    ];

    /// Whether the same command may simply be run again: only when nothing
    /// was written.
    pub const fn retry_is_safe(self) -> bool {
        matches!(self, Self::Contention | Self::ReadRefused)
    }
}

impl Error {
    pub fn kind(&self) -> FailureKind {
        match self {
            Self::Driver(source) if source.is::<ReadRefused>() => FailureKind::ReadRefused,
            Self::Driver(source) if source.is::<ConfigurationError>() => FailureKind::Configuration,
            Self::Driver(source) if source.is::<LockBusy>() => FailureKind::Contention,
            Self::Driver(_) => FailureKind::Database,
            Self::StalePlan | Self::LockTimeout { .. } => FailureKind::Contention,
            Self::Operation { .. } | Self::SeedFailed { .. } | Self::Cancelled => {
                FailureKind::TransactionAborted
            }
            Self::StepFailed { .. } | Self::StepLeft { .. } | Self::TransactionEnded { .. } => {
                FailureKind::StepFailed
            }
            Self::Ambiguous { .. } => FailureKind::AmbiguousOutcome,
            Self::RecoveryRequired(_) => FailureKind::RecoveryRequired,
            Self::Refused(_) => FailureKind::Refused,
            Self::Configuration(_) => FailureKind::Configuration,
            Self::Partial { source, .. } | Self::Source { source, .. } => source.kind(),
            _ => FailureKind::Validation,
        }
    }
}

impl FailureKind {
    /// The name in `contracts/exit-codes.toml` and in report v1.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Validation => "validation",
            Self::Contention => "contention",
            Self::TransactionAborted => "transaction_aborted",
            Self::StepFailed => "step_failed",
            Self::Database => "database",
            Self::AmbiguousOutcome => "ambiguous_outcome",
            Self::RecoveryRequired => "recovery_required",
            Self::Refused => "refused",
            Self::Configuration => "configuration",
            Self::ReadRefused => "read_refused",
        }
    }
}

/// A failure as fields, for a program that shows or stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Failure {
    pub kind: FailureKind,
    /// The migration that failed, if one did.
    pub migration: Option<String>,
    /// The line of the migration's text, where the database names one.
    pub line: Option<usize>,
    pub reason: String,
    /// What is kept and what to do next, one sentence or two each.
    pub details: Vec<String>,
}

impl Error {
    /// The failure as fields.
    pub fn failure(&self) -> Failure {
        let mut lines = self.explain().into_iter();
        let first = lines.next().unwrap_or_default();
        let failed = match self {
            Self::Partial { source, .. } => source.as_ref(),
            other => other,
        };
        let (migration, line, said) = match failed {
            Self::Operation {
                migration, source, ..
            }
            | Self::StepFailed {
                migration, source, ..
            }
            | Self::StepLeft {
                migration, source, ..
            }
            | Self::TransactionEnded { migration, source }
            | Self::Ambiguous {
                migration, source, ..
            } => {
                let statement = source.downcast_ref::<StatementError>();
                let said = match statement {
                    Some(error) => error.message().to_owned(),
                    None => reason(source.as_ref()),
                };
                let line = statement
                    .filter(|error| error.in_file)
                    .and_then(StatementError::line);
                (Some(migration.clone()), line, said)
            }
            _ => (None, None, first),
        };
        Failure {
            kind: self.kind(),
            migration,
            line,
            reason: said,
            details: lines.collect(),
        }
    }

    /// The failure for a person, one line each: what failed and why, then
    /// what is kept. Nothing is said twice.
    pub fn explain(&self) -> Vec<String> {
        match self {
            Self::Operation {
                migration, source, ..
            } => vec![
                format!("`{migration}` failed: {}", reason(source.as_ref())),
                format!("Nothing of `{migration}` was kept."),
            ],
            Self::StepFailed {
                migration,
                step,
                source,
            } => vec![
                format!("`{migration}` failed: {}", reason(source.as_ref())),
                if *step == 1 {
                    format!("Nothing of `{migration}` was kept.")
                } else {
                    format!(
                        "{} earlier statement(s) of `{migration}` are kept; run `cargo db recover` before the next run.",
                        step - 1
                    )
                },
            ],
            Self::StepLeft {
                migration,
                step,
                left,
                source,
            } => {
                let mut lines = vec![
                    format!("`{migration}` failed: {}", reason(source.as_ref())),
                    format!("It {left}."),
                ];
                let changed = source
                    .downcast_ref::<StatementError>()
                    .and_then(StatementError::changed);
                if *step > 1 {
                    lines.push(format!(
                        "{} earlier statement(s) of `{migration}` are kept; run `cargo db recover` before the next run.",
                        step - 1
                    ));
                } else if changed != Some(false) {
                    lines.push("Run `cargo db recover` before the next run.".to_owned());
                }
                lines
            }
            Self::TransactionEnded { migration, source } => vec![
                format!("`{migration}` failed: {}", reason(source.as_ref())),
                format!(
                    "`{migration}` ends its transaction itself (COMMIT or ROLLBACK), so part of it is kept. Look at the database, then run `cargo db recover`."
                ),
            ],
            Self::Partial { completed, source } => {
                let mut lines = source.explain();
                let kept = completed.join(", ");
                lines.push(match source.as_ref() {
                    Self::Operation { .. } | Self::StepFailed { step: 1, .. } => format!(
                        "Kept from this run: {kept}. Correct the problem and run the command again; it goes on from there."
                    ),
                    _ => format!("Kept from this run: {kept}."),
                });
                lines
            }
            other => {
                let mut lines = vec![other.to_string()];
                let mut source = std::error::Error::source(other);
                while let Some(cause) = source {
                    let text = cause.to_string();
                    if !lines.iter().any(|line| line.contains(&text)) {
                        lines.push(format!("caused by: {text}"));
                    }
                    source = cause.source();
                }
                lines
            }
        }
    }
}

/// An error and its causes in one line, without repetition.
fn reason(error: &(dyn std::error::Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let next = cause.to_string();
        if !text.contains(&next) {
            text += ": ";
            text += &next;
        }
        source = cause.source();
    }
    text
}

/// Returned by a driver that would have to create or change something to read.
#[derive(Debug, thiserror::Error)]
#[error("read refused: {0}")]
pub struct ReadRefused(pub String);

/// Returned by a driver whose connection settings are unusable, such as an
/// unset `url_env` variable or a backend compiled out.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ConfigurationError(pub String);

/// Returned by a driver whose lock or lease stayed taken for the whole wait.
#[derive(Debug, thiserror::Error)]
#[error("lock not acquired within {0:?}")]
pub struct LockBusy(pub Duration);

/// Returned by a driver when the connection dropped mid-statement, so the
/// statement's outcome is unknown.
#[derive(Debug, thiserror::Error)]
#[error("connection lost: {0}")]
pub struct ConnectionLost(pub String);

/// What a database said about a statement it refused, without the driver's
/// own wording. The line is the one in the text the person wrote.
#[derive(Debug)]
pub struct StatementError {
    message: String,
    line: Option<usize>,
    in_file: bool,
    left: Option<String>,
    changed: Option<bool>,
    source: DriverError,
}

impl StatementError {
    /// `line` counts from 1 inside the statement the driver sent.
    pub fn new(message: impl Into<String>, line: Option<usize>, source: DriverError) -> Self {
        Self {
            message: message.into(),
            line,
            in_file: false,
            left: None,
            changed: None,
            source,
        }
    }

    /// Says what the failed statement left behind, to follow "it": such as
    /// "left the invalid index `i`".
    #[must_use]
    pub fn leaving(mut self, left: impl Into<String>) -> Self {
        self.left = Some(left.into());
        self.changed = Some(true);
        self
    }

    /// Says that the statement itself changed nothing for certain, whatever
    /// kind of statement it is.
    #[must_use]
    pub fn untouched(mut self) -> Self {
        self.changed = Some(false);
        self
    }

    /// Whether it may have changed something, where the driver knows.
    pub(crate) fn changed(&self) -> Option<bool> {
        self.changed
    }

    pub fn left(&self) -> Option<&str> {
        self.left.as_deref()
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn line(&self) -> Option<usize> {
        self.line
    }

    /// The driver's own error. It is not part of the `source` chain, because
    /// it says the same again, on PostgreSQL with a line number that belongs
    /// to the server's code.
    pub fn driver_error(&self) -> &DriverError {
        &self.source
    }

    /// Counts the line from the start of the migration's text, given the
    /// number of lines before the statement.
    pub(crate) fn below(mut self, lines: usize) -> Self {
        self.line = self.line.map(|line| line + lines);
        self.in_file = true;
        self
    }
}

impl std::fmt::Display for StatementError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)?;
        match self.line {
            Some(line) if self.in_file => write!(f, ", at line {line}"),
            Some(line) => write!(f, ", at line {line} of the statement"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for StatementError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_is_cut_short() {
        let names: Vec<String> = (1..=12).map(|n| format!("table t{n}")).collect();
        let text = Error::Leftovers(names.clone()).to_string();
        assert!(text.contains("table t10 and 2 more"), "{text}");
        assert!(!text.contains("t11"), "{text}");
        assert!(
            !Error::Leftovers(names[..10].to_vec())
                .to_string()
                .contains("more")
        );
    }
}
