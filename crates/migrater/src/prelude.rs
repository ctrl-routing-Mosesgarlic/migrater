//! `use migrater::prelude::*;` in a migration file.
// The attribute macro `migration` is left out on purpose (M2): with it in
// scope, a helper written above the derive is an ambiguity error. Write
// the attribute as `#[migrater::migration(...)]`.
#[cfg(feature = "macros")]
pub use crate::schema;
pub use crate::{Change, Migration, Registry, Schema, register_migrations};
/// `Result` inside a migration file: `()` or a `SchemaError`.
pub use migrater_schema::Result;
