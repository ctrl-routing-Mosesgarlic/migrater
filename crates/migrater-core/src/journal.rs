//! The append-only journal: intent before, outcome after.
use crate::{RunId, StepResult};

/// Which way a journaled step went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Up,
    Down,
    Recover,
    Baseline,
    Fresh,
    Seed,
}

impl Direction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Recover => "recover",
            Self::Baseline => "baseline",
            Self::Fresh => "fresh",
            Self::Seed => "seed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [
            Self::Up,
            Self::Down,
            Self::Recover,
            Self::Baseline,
            Self::Fresh,
            Self::Seed,
        ]
        .into_iter()
        .find(|direction| direction.as_str() == value)
    }
}

/// `intent` before a change, `outcome` after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Intent,
    Outcome(StepResult),
}

/// One journal row. `detail` names the operation; it never holds a
/// connection string or bound value (R8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    pub run_id: RunId,
    /// The migration's version, or 0 for project-wide work such as fresh.
    pub version: u64,
    pub direction: Direction,
    pub step: u32,
    pub phase: Phase,
    pub detail: Option<String>,
}

impl JournalEntry {
    pub fn intent(
        run_id: &RunId,
        version: u64,
        direction: Direction,
        step: u32,
        detail: &str,
    ) -> Self {
        Self {
            run_id: run_id.clone(),
            version,
            direction,
            step,
            phase: Phase::Intent,
            detail: Some(detail.to_owned()),
        }
    }

    #[must_use]
    pub fn outcome(&self, result: StepResult) -> Self {
        Self {
            phase: Phase::Outcome(result),
            ..self.clone()
        }
    }
}
