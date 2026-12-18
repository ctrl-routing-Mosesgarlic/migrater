//! The only crate an application depends on.
extern crate self as migrater;

pub use migrater_core::{
    Change, Driver, DynDriver, Error, FailureKind, FileMigration, Migration, MigrationMeta,
    Migrator, Plan, ReadRefused, Registry, Report, Result, Snapshot, TransactionMode, Version,
    decode_source, parse_toml,
};
pub use migrater_schema::{Operation, Schema, SchemaError, TableBuilder};

#[cfg(feature = "macros")]
pub use migrater_macros::{Migration, migration, schema};
#[cfg(feature = "sqlite")]
pub use migrater_sql::Sqlite;

pub mod prelude {
    // `migration` is left out on purpose: see rule MC-2.
    #[cfg(feature = "macros")]
    pub use crate::schema;
    pub use crate::{Change, Migration, Registry, Schema, register_migrations};
    /// `Result` inside a migration file: `()` or a `SchemaError`.
    pub use migrater_schema::Result;
}

/// Lists migrations at compile time. Declaration order does not matter,
/// because the planner sorts.
#[macro_export]
macro_rules! register_migrations {
    ($($migration:expr),* $(,)?) => {
        $crate::Registry::default()$(.with($migration))*
    };
}
