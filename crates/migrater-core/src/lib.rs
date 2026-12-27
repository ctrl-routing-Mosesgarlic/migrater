//! Migration lifecycle for Migrater: identity, sources, configuration,
//! planning, history, the journal and the typestate engine. Core never names
//! a concrete driver, `sqlx`, `mongodb` or `clap` (R3).
pub mod config;
mod context;
pub mod driver;
mod engine;
mod error;
mod guard;
mod history;
mod id;
mod inventory;
mod journal;
mod lock;
mod migration;
mod observe;
pub mod plan;
mod registry;
mod report;
mod secret;
pub mod seed;
mod source;
mod target;

pub use config::{CONFIG_FILE, ExecutionPolicy, MigrationFormat, Overrides, ResolvedConfig};
pub use context::{CancelToken, RunContext, RunMetadata};
pub use driver::{
    Capability, Driver, DynDriver, DynSession, DynTx, HistoryStore, InspectedColumn,
    InspectedIndex, InspectedObject, JournalStore, SchemaInspector, SchemaSnapshot, Session, Tx,
};
pub use engine::{
    Adopted, Migrator, Planned, RecoverAction, Resolved, SeedOptions, SeedReport, Unvalidated,
    Validated, Validation, adopt, adopt_database, baseline, recover, recover_named,
    seed as run_seeders, seed_preview, status, status_with_steps, validate, warnings,
};
pub use error::{
    ConfigurationError, ConnectionLost, DriverError, Error, Failure, FailureKind, LockBusy,
    ReadRefused, Result, StatementError,
};
pub use guard::Environment;
pub use history::{AppliedRow, HistoryChange, NewRow, OpenStep, Snapshot, StepResult};
pub use id::{Batch, Checksum, Name, RunId, Version, civil_from_unix};
pub use inventory::{InventoryChange, ManagedObject};
pub use journal::{Direction, JournalEntry, Phase};
pub use lock::{LockOutcome, LockPolicy};
pub use migration::{
    BoxFuture, Change, CustomContext, FileMigration, Migration, MigrationMeta, Reversibility,
    TransactionMode,
};
pub use observe::{Event, MigrationObserver, NoopObserver, TracingObserver};
pub use plan::{MigrationState, Plan, StatusRow, Step, Stopped};
pub use registry::Registry;
pub use report::{ExecutionReport, Report, StepReport, StepState};
pub use secret::{RedactedTarget, Secret};
pub use seed::{SeedRecord, SeedRow, SeedValue, Seeder};
pub use source::{
    DirectorySource, Source, decode_source, discover_seeders, file_stem, parse_seeder,
    parse_sql_pair, parse_toml, parse_toml_named,
};
pub use target::Target;
