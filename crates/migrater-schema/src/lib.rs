//! Database-independent schema model. No I/O lives here.
mod canonical;
mod ident;
mod operation;
mod table;

pub use canonical::Encoder;
pub use ident::{Identifier, Result, SchemaError};
pub use operation::{Column, ColumnType, DefaultValue, ForeignKey, Operation, Table};
pub use table::{ColumnBuilder, Schema, TableBuilder};
