//! Migration lifecycle: contracts, planning, history and execution.
mod checksum;
mod driver;
mod engine;
mod error;
mod files;
mod migration;
mod plan;
mod version;

pub use checksum::Checksum;
pub use driver::{AppliedRow, Driver, DynDriver, DynSession, Session, Snapshot, Tx};
pub use engine::{Migrator, Planned, Report, Unvalidated, Validated};
pub use error::{DriverError, Error, FailureKind, ReadRefused, Result};
pub use files::{decode_source, parse_toml};
pub use migration::{Change, FileMigration, Migration, MigrationMeta, Registry, TransactionMode};
pub use plan::{Plan, Step};
pub use version::Version;
