//! Fault injection: a test re-runs its own binary with a fault point, and
//! the child aborts the process there, as `kill -9` would.

/// Where to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultPoint {
    /// After the intent row, before the statement runs.
    BeforeStatement,
    /// After the statement ran, before its outcome row.
    AfterStatement,
}

/// The environment variable a child reads.
pub const VARIABLE: &str = "MIGRATER_TEST_CRASH";

impl FaultPoint {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BeforeStatement => "before-statement",
            Self::AfterStatement => "after-statement",
        }
    }

    /// The fault point this process was started with, if any.
    pub fn current() -> Option<Self> {
        match std::env::var(VARIABLE).ok()?.as_str() {
            "before-statement" => Some(Self::BeforeStatement),
            "after-statement" => Some(Self::AfterStatement),
            _ => None,
        }
    }
}

/// Ends the process at once: no destructors, no flush, no clean close.
pub fn now() -> ! {
    std::process::abort()
}
