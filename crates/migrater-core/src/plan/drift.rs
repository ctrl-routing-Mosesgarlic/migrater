use std::collections::BTreeSet;

use crate::registry::Compiled;
use crate::{Checksum, Direction, Snapshot, StepResult, Version};

/// Where one migration stands, as `migrate:status` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationState {
    Pending,
    Applied,
    /// Applied, then its definition changed.
    Changed,
    /// Recorded as applied, but no definition exists.
    Missing,
    /// A journaled statement has an intent and no outcome.
    Interrupted,
    /// Pending, but older than the newest applied migration.
    OutOfOrder,
    /// A journaled statement failed after earlier ones succeeded.
    Failed,
    /// The connection or process stopped inside a statement.
    Ambiguous,
    Draft,
}

impl MigrationState {
    /// The spelling in `contracts/report.v1.schema.json`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Applied => "applied",
            Self::Changed => "changed",
            Self::Missing => "missing",
            Self::Interrupted => "interrupted",
            Self::OutOfOrder => "out_of_order",
            Self::Failed => "failed",
            Self::Ambiguous => "ambiguous",
            Self::Draft => "draft",
        }
    }

    /// Whether this state stops `migrate`.
    pub const fn is_problem(self) -> bool {
        !matches!(self, Self::Pending | Self::Applied)
    }
}

/// One line of `migrate:status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusRow {
    pub version: Version,
    pub name: String,
    pub state: MigrationState,
    pub batch: Option<i64>,
    pub applied_at: Option<String>,
}

/// Where a migration that runs statement by statement stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Stopped {
    /// `Up`, or `Down` when it stopped on its way back.
    pub direction: Direction,
    /// The statement it stopped at, counted from 1.
    pub statement: u32,
    /// How many statements before it ran and are kept.
    pub kept: u32,
    /// Whether that statement failed. If not, its own outcome is unknown.
    pub failed: bool,
}

impl Stopped {
    /// The earliest unresolved step decides, as it does for `recover`.
    pub(crate) fn find(snapshot: &Snapshot, version: Version) -> Option<Self> {
        let open = snapshot
            .blocking()
            .find(|open| open.version == version.get())?;
        Some(Self {
            direction: open.direction,
            statement: open.step,
            kept: open.step.saturating_sub(1),
            failed: open.result == Some(StepResult::Failed),
        })
    }
}

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.direction == Direction::Down {
            f.write_str("going down, ")?;
        }
        if self.failed {
            write!(f, "statement {} failed; ", self.statement)?;
        } else {
            write!(f, "stopped inside statement {}; ", self.statement)?;
        }
        match self.kept {
            0 => f.write_str("none before it"),
            1 => f.write_str("1 statement before it is kept"),
            kept => write!(f, "{kept} statements before it are kept"),
        }
    }
}

/// Every migration and history row, with all drift reported at once.
/// Drafts are listed, never planned.
pub fn status(all: &[Compiled], snapshot: &Snapshot) -> Vec<StatusRow> {
    let applied: BTreeSet<Version> = snapshot.applied.iter().map(|row| row.version).collect();
    let newest = applied.iter().max().copied();
    let mut rows = Vec::new();
    for row in &snapshot.applied {
        let state = match all.iter().find(|m| m.meta.version == row.version) {
            None => MigrationState::Missing,
            Some(m) if Checksum::of(m) != row.checksum => MigrationState::Changed,
            Some(_) => MigrationState::Applied,
        };
        rows.push(StatusRow {
            version: row.version,
            name: row.name.clone(),
            state,
            batch: Some(row.batch),
            applied_at: Some(row.applied_at.clone()),
        });
    }
    let mut pending: Vec<&Compiled> = all
        .iter()
        .filter(|m| !applied.contains(&m.meta.version))
        .collect();
    pending.sort_by_key(|m| m.meta.version);
    for migration in pending {
        let open = snapshot
            .blocking()
            .find(|open| open.version == migration.meta.version.get());
        let state = match open.map(|open| open.result) {
            Some(None) => MigrationState::Interrupted,
            Some(Some(StepResult::Ambiguous)) => MigrationState::Ambiguous,
            Some(Some(_)) => MigrationState::Failed,
            None if migration.meta.draft => MigrationState::Draft,
            None if newest.is_some_and(|newest| migration.meta.version < newest) => {
                MigrationState::OutOfOrder
            }
            None => MigrationState::Pending,
        };
        rows.push(StatusRow {
            version: migration.meta.version,
            name: migration.meta.name.clone(),
            state,
            batch: None,
            applied_at: None,
        });
    }
    // An applied migration can be interrupted on its way down.
    for row in &mut rows {
        if row.state == MigrationState::Applied
            && snapshot
                .blocking()
                .any(|open| open.version == row.version.get())
        {
            row.state = MigrationState::Interrupted;
        }
    }
    rows
}
