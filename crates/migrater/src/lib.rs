//! Migrater: describe schema changes once and apply them safely to SQLite,
//! PostgreSQL, MySQL or MongoDB. This is the only crate an application
//! depends on.
//!
//! ```no_run
//! use migrater::prelude::*;
//! # async fn run() -> migrater::Result<()> {
//! let config = migrater::ResolvedConfig::sqlite("shop", "var/app.db")?;
//! let database = migrater::Database::connect(config).await?;
//! let registry = migrater::Registry::default();
//! let report = database.migrator(registry).await?.validate()?.plan()?.execute().await?;
//! # let _ = report; Ok(()) }
//! ```
extern crate self as migrater;

mod backend;
mod database;
mod embed;
pub mod prelude;
mod register;
pub mod runner;

pub use backend::driver;
pub use database::{Database, Inspector};
pub use embed::{embedded, embedded_files};
pub use migrater_core::config::{
    Location, Overrides, ResolvedConnection, Tls, UrlSource, parse_duration as config_duration,
};
pub use migrater_core::seed::{
    FileSeeder, RerunPolicy, SeedAction, SeedMeta, SeedPlan, SeedRegistry, SeedRow, SeedValue,
};
pub use migrater_core::{
    Adopted, AppliedRow, BoxFuture, CONFIG_FILE, CancelToken, Capability, Change, Checksum,
    CustomContext, Direction, DirectorySource, Driver, DriverError, DynDriver, Environment, Error,
    Event, ExecutionPolicy, ExecutionReport, Failure, FailureKind, FileMigration, InspectedColumn,
    InspectedIndex, InspectedObject, LockPolicy, Migration, MigrationFormat, MigrationMeta,
    MigrationObserver, MigrationState, Migrator, Name, NoopObserver, Plan, Planned, ReadRefused,
    RecoverAction, RedactedTarget, Registry, Report, ResolvedConfig, Result, RunContext,
    SchemaSnapshot, Secret, SeedOptions, SeedReport, Seeder, Session, Snapshot, Source,
    StatementError, StatusRow, Step, StepReport, StepState, Stopped, TracingObserver,
    TransactionMode, Tx, Unvalidated, Validated, Version, decode_source, discover_seeders,
    parse_seeder, parse_sql_pair, parse_toml, seed_preview as seed_dry_run, validate,
};
pub use migrater_schema::{
    AlterTableBuilder, Backend, ColumnType, DefaultValue, Document, ForeignKeyAction, Operation,
    Schema, SchemaError, SortOrder, TableBuilder,
};

#[cfg(feature = "macros")]
pub use migrater_macros::{Migration, migration, schema};
#[cfg(feature = "mongodb")]
pub use migrater_nosql::Mongodb;
#[cfg(feature = "mysql")]
pub use migrater_sql::Mysql;
#[cfg(feature = "postgres")]
pub use migrater_sql::Postgres;
#[cfg(feature = "sqlite")]
pub use migrater_sql::Sqlite;
