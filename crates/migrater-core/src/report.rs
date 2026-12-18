//! Structured evidence of a run, serialised as report v1.
use serde::Serialize;

use crate::Version;

/// What happened to one migration in this run, or where it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Pending,
    Applied,
    Reverted,
    Changed,
    Missing,
    Interrupted,
    OutOfOrder,
    Failed,
    Ambiguous,
    Draft,
}

impl StepState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Applied => "applied",
            Self::Reverted => "reverted",
            Self::Changed => "changed",
            Self::Missing => "missing",
            Self::Interrupted => "interrupted",
            Self::OutOfOrder => "out_of_order",
            Self::Failed => "failed",
            Self::Ambiguous => "ambiguous",
            Self::Draft => "draft",
        }
    }
}

impl From<crate::MigrationState> for StepState {
    fn from(state: crate::MigrationState) -> Self {
        use crate::MigrationState as M;
        match state {
            M::Pending => Self::Pending,
            M::Applied => Self::Applied,
            M::Changed => Self::Changed,
            M::Missing => Self::Missing,
            M::Interrupted => Self::Interrupted,
            M::OutOfOrder => Self::OutOfOrder,
            M::Failed => Self::Failed,
            M::Ambiguous => Self::Ambiguous,
            M::Draft => Self::Draft,
        }
    }
}

/// One migration in a report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepReport {
    pub name: String,
    #[serde(skip)]
    pub version: Version,
    pub state: StepState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// The statements a dry run would execute. Not part of report v1.
    #[serde(skip)]
    pub statements: Vec<String>,
}

/// What a command did or would do.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExecutionReport {
    pub dry_run: bool,
    /// The batch recorded, when something was applied.
    pub batch: Option<i64>,
    /// Versions applied (or reverted) in order.
    pub applied: Vec<Version>,
    pub steps: Vec<StepReport>,
    pub duration_ms: u64,
    pub lock_wait_ms: u64,
}

/// The name the slice used; kept because it reads well in tests.
pub type Report = ExecutionReport;
