//! Planning: order, compare with history, decide what runs.
mod drift;
mod forward;
mod graph;
mod rollback;

use migrater_schema::Operation;

pub use drift::{MigrationState, StatusRow, Stopped, status};
pub(crate) use forward::{check_open, pending};
pub(crate) use graph::{identities as graph_identities, order, select};
pub(crate) use rollback::rollback;

use crate::registry::Source;
use crate::{Checksum, Direction, TransactionMode, Version};

/// One migration in one direction.
#[derive(Debug, Clone)]
pub struct Step {
    pub version: Version,
    pub name: String,
    pub checksum: Checksum,
    pub down_checksum: Checksum,
    pub transaction: TransactionMode,
    pub operations: Vec<Operation>,
    pub(crate) source: Source,
}

/// What a run will do, in order.
#[derive(Debug, Clone)]
pub struct Plan {
    /// The batch a forward plan records; for rollbacks, the newest batch
    /// being undone.
    pub batch: i64,
    pub direction: Direction,
    pub steps: Vec<Step>,
}
