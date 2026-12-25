//! Fault injection: a test re-runs its own binary with a fault point, and
//! the child aborts the process there, as `kill -9` would.

/// Where to stop. Statements count from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultPoint {
    /// Before the first journal write.
    BeforeJournal,
    /// After a statement's intent (and the outcome before it) is written,
    /// before the statement runs.
    BeforeStatement(u32),
    /// After the statement ran, before its outcome is written.
    AfterStatement(u32),
    /// After the last outcome and the history row are written.
    AfterHistory,
}

/// The environment variable a child reads.
pub const VARIABLE: &str = "MIGRATER_TEST_CRASH";

impl std::fmt::Display for FaultPoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BeforeJournal => f.write_str("before-journal"),
            Self::BeforeStatement(n) => write!(f, "before-statement:{n}"),
            Self::AfterStatement(n) => write!(f, "after-statement:{n}"),
            Self::AfterHistory => f.write_str("after-history"),
        }
    }
}

impl FaultPoint {
    /// The fault point this process was started with, if any.
    pub fn current() -> Option<Self> {
        let value = std::env::var(VARIABLE).ok()?;
        match value.split_once(':') {
            None if value == "before-journal" => Some(Self::BeforeJournal),
            None if value == "after-history" => Some(Self::AfterHistory),
            Some(("before-statement", n)) => n.parse().ok().map(Self::BeforeStatement),
            Some(("after-statement", n)) => n.parse().ok().map(Self::AfterStatement),
            _ => None,
        }
    }
}

/// Ends the process at once: no destructors, no flush, no clean close.
pub fn now() -> ! {
    std::process::abort()
}
