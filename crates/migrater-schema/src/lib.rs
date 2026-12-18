//! Database-independent schema model for Migrater: validated identifiers,
//! column and document types, the [`Operation`] enum, builders and the
//! canonical encoding behind checksums. No I/O lives here.
mod alter;
mod canonical;
mod document;
mod ident;
mod index;
mod operation;
mod table;
mod types;
pub mod validate;

pub use alter::AlterTableBuilder;
pub use canonical::Encoder;
pub use ident::{Identifier, Result, SchemaError};
pub use index::IndexBuilder;
pub use operation::{
    Collection, Column, Constraint, DocumentIndex, ForeignKey, Index, ObjectKind, ObjectRef,
    Operation, RawSql, Table, TableForeignKey,
};
pub use table::{ColumnBuilder, ForeignKeyBuilder, Schema, TableBuilder};
pub use types::{
    Backend, ColumnType, DefaultValue, Document, F64, FieldPath, ForeignKeyAction, SortOrder,
};
