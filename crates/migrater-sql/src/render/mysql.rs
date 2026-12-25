//! MySQL: utf8mb4 tables, `TINYINT(1)` booleans, microsecond UTC times.
use migrater_core::DriverError;
use migrater_schema::{Backend, Column, ColumnType, DefaultValue, Identifier};

use super::{Dialect, Rendered};

pub(crate) struct Mysql;

impl Dialect for Mysql {
    const BACKEND: Backend = Backend::Mysql;

    /// MySQL before 9.0 parses an inline `REFERENCES` and ignores it.
    const INLINE_REFERENCES: bool = false;

    fn quote(&self, name: &str) -> String {
        format!("`{name}`")
    }

    fn column_type(&self, column: &Column) -> Result<String, DriverError> {
        Ok(match column.ty {
            ColumnType::Integer => "INT".into(),
            ColumnType::BigInteger => "BIGINT".into(),
            ColumnType::String(len) => format!("VARCHAR({len})"),
            ColumnType::Text => "LONGTEXT".into(),
            ColumnType::Decimal { precision, scale } => format!("DECIMAL({precision}, {scale})"),
            ColumnType::Boolean => "TINYINT(1)".into(),
            ColumnType::Timestamp => "DATETIME(6)".into(),
            ColumnType::Date => "DATE".into(),
            ColumnType::Uuid => "CHAR(36)".into(),
            ColumnType::Json => "JSON".into(),
            ColumnType::Binary => "LONGBLOB".into(),
            ref other => return Err(format!("MySQL has no mapping for {other:?}").into()),
        })
    }

    fn auto_increment(&self, column: &Column) -> Result<String, DriverError> {
        Ok(format!(
            "{} {} AUTO_INCREMENT PRIMARY KEY",
            self.quote(column.name.as_str()),
            self.column_type(column)?
        ))
    }

    fn default(&self, column: &Column, value: &DefaultValue) -> Result<String, DriverError> {
        Ok(match value {
            DefaultValue::Boolean(value) => u8::from(*value).to_string(),
            DefaultValue::Integer(value) => value.to_string(),
            // TEXT, BLOB and JSON take only expression defaults (8.0.13+).
            DefaultValue::Text(value)
                if matches!(
                    column.ty,
                    ColumnType::Text | ColumnType::Json | ColumnType::Binary
                ) =>
            {
                format!("({})", super::text_literal(value))
            }
            DefaultValue::Text(value) => super::text_literal(value),
            DefaultValue::CurrentTimestamp => "CURRENT_TIMESTAMP(6)".into(),
            ref other => return Err(format!("MySQL has no default for {other:?}").into()),
        })
    }

    fn table_options(&self) -> &'static str {
        " ENGINE=InnoDB DEFAULT CHARSET=utf8mb4"
    }

    fn change_column(&self, table: &Identifier, column: &Column) -> Rendered {
        Ok(vec![format!(
            "ALTER TABLE {} MODIFY COLUMN {}",
            self.qualified(table),
            self.column(column)?
        )])
    }

    fn drop_index(&self, table: &Identifier, name: &Identifier, _concurrently: bool) -> String {
        format!(
            "DROP INDEX {} ON {}",
            self.quote(name.as_str()),
            self.qualified(table)
        )
    }
}

#[cfg(test)]
mod tests {
    use migrater_schema::Schema;

    use super::*;

    #[test]
    fn renders_guide_types() {
        let operation = Schema::table("users", |t| {
            t.id();
            t.string("email").unique().not_null();
            t.boolean("active").default(true);
            t.timestamps();
        })
        .unwrap();
        let sql = Mysql.render(&operation).unwrap().remove(0);
        assert!(
            sql.contains("`id` BIGINT AUTO_INCREMENT PRIMARY KEY"),
            "{sql}"
        );
        assert!(
            sql.contains("`email` VARCHAR(255) NOT NULL UNIQUE"),
            "{sql}"
        );
        assert!(sql.contains("`active` TINYINT(1) DEFAULT 1"), "{sql}");
        assert!(
            sql.contains("DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6)"),
            "{sql}"
        );
        assert!(
            sql.ends_with("ENGINE=InnoDB DEFAULT CHARSET=utf8mb4"),
            "{sql}"
        );
    }
}
