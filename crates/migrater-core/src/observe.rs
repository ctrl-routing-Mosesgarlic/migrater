//! Progress events. An observer watches a run; it can never change
//! one: a panic in it is caught and logged.
use std::time::Duration;

use crate::Direction;

/// Something that happened during a run.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event<'a> {
    Planned {
        steps: usize,
    },
    LockAcquired {
        waited: Duration,
    },
    StepStarted {
        name: &'a str,
        direction: Direction,
    },
    StatementStarted {
        name: &'a str,
        statement: u32,
    },
    /// A journaled statement ran; its outcome row is not written yet.
    StatementFinished {
        name: &'a str,
        statement: u32,
    },
    StepFinished {
        name: &'a str,
        duration: Duration,
    },
    Committed {
        batch: Option<i64>,
    },
}

/// Receives events. Methods take `&self` and return nothing.
pub trait MigrationObserver: Send + Sync {
    fn event(&self, event: &Event<'_>);
}

/// Ignores every event.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopObserver;

impl MigrationObserver for NoopObserver {
    fn event(&self, _event: &Event<'_>) {}
}

/// Forwards events to `tracing` at debug level.
#[derive(Debug, Clone, Copy, Default)]
pub struct TracingObserver;

impl MigrationObserver for TracingObserver {
    fn event(&self, event: &Event<'_>) {
        tracing::debug!(?event, "migrater");
    }
}
