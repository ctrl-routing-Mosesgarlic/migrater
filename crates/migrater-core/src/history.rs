//! What history says is applied, and what is unfinished.
use crate::{Checksum, Direction, Version};

/// One `_migrater_history` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedRow {
    pub version: Version,
    pub name: String,
    pub checksum: Checksum,
    pub down_checksum: Checksum,
    pub batch: i64,
    pub ordinal: i64,
    pub applied_at: String,
}

/// A journaled statement that has no `ok` outcome and no recover row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenStep {
    pub run_id: String,
    /// The migration's version, or 0 for project-wide work such as fresh.
    pub version: u64,
    pub direction: Direction,
    pub step: u32,
    /// `None` when only the intent exists; otherwise `failed` or `ambiguous`.
    pub result: Option<StepResult>,
}

impl OpenStep {
    /// A clean failure of a migration's first statement changed nothing, so
    /// it does not block. Everything else might have left partial work.
    pub fn blocks(&self) -> bool {
        !(self.step == 1 && self.result == Some(StepResult::Failed))
    }
}

/// Everything planning reads from the target: applied rows in recorded
/// order and unfinished journaled steps.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    pub applied: Vec<AppliedRow>,
    pub open: Vec<OpenStep>,
}

impl Snapshot {
    pub fn highest_batch(&self) -> Option<i64> {
        self.applied.iter().map(|row| row.batch).max()
    }

    /// Open steps that must be resolved with `recover` first.
    pub fn blocking(&self) -> impl Iterator<Item = &OpenStep> {
        self.open.iter().filter(|step| step.blocks())
    }
}

/// The outcome recorded for a journaled statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepResult {
    Ok,
    Failed,
    Ambiguous,
}

impl StepResult {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Failed => "failed",
            Self::Ambiguous => "ambiguous",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Ok, Self::Failed, Self::Ambiguous]
            .into_iter()
            .find(|result| result.as_str() == value)
    }
}

/// A new history row. The driver assigns the next `ordinal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRow {
    pub version: Version,
    pub name: String,
    pub checksum: Checksum,
    pub down_checksum: Checksum,
    pub batch: i64,
    pub duration_ms: i64,
}

/// One change to history and the object inventory, written atomically.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryChange {
    /// A migration finished going up.
    Applied {
        row: NewRow,
        objects: Vec<crate::InventoryChange>,
    },
    /// A migration finished going down.
    Reverted {
        version: Version,
        objects: Vec<crate::InventoryChange>,
    },
    /// `migrate:fresh` removed every history row, managed object and seed
    /// record of the project; its data is gone, so seeders run again.
    Reset,
}
