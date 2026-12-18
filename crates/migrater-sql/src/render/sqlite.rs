//! SQLite: types become checks, auto-increment keys alias the rowid (D6).
use migrater_core::DriverError;
use migrater_schema::{Backend, Column, ColumnType, Identifier};

use super::{Dialect, Rendered};

pub(crate) struct Sqlite;

impl Dialect for Sqlite {
    const BACKEND: Backend = Backend::Sqlite;

    fn quote(&self, name: &str) -> String {
        format!("\"{name}\"")
    }

    fn column_type(&self, column: &Column) -> Result<String, DriverError> {
        let name = self.quote(column.name.as_str());
        Ok(match column.ty {
            ColumnType::Integer | ColumnType::BigInteger => "INTEGER".into(),
            // SQLite ignores VARCHAR(n), so the bound becomes a real check.
            ColumnType::String(len) => format!("TEXT CHECK (length({name}) <= {len})"),
            ColumnType::Text | ColumnType::Timestamp | ColumnType::Date | ColumnType::Uuid => {
                "TEXT".into()
            }
            ColumnType::Decimal { .. } => "NUMERIC".into(),
            ColumnType::Boolean => format!("INTEGER CHECK ({name} IN (0, 1))"),
            ColumnType::Json => format!("TEXT CHECK (json_valid({name}))"),
            ColumnType::Binary => "BLOB".into(),
            ref other => return Err(format!("SQLite has no mapping for {other:?}").into()),
        })
    }

    fn auto_increment(&self, column: &Column) -> Result<String, DriverError> {
        // Only the exact type INTEGER aliases the rowid; BIGINT would store
        // NULL for a missing id, and BIGINT AUTOINCREMENT is a syntax error.
        Ok(format!(
            "{} INTEGER PRIMARY KEY AUTOINCREMENT",
            self.quote(column.name.as_str())
        ))
    }

    fn change_column(&self, table: &Identifier, column: &Column) -> Rendered {
        Ok(vec![format!(
            "-- rebuild table {table}: change column {} to {}",
            column.name,
            self.column(column)?
        )])
    }

    fn drop_index(&self, _table: &Identifier, name: &Identifier, _concurrently: bool) -> String {
        format!("DROP INDEX {}", self.quote(name.as_str()))
    }
}
