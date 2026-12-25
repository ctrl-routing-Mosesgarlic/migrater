//! Migrater's own exhaustive DDL renderer (ADR-0003). Each dialect maps
//! portable types and operations to its SQL; anything it cannot express is
//! an error naming the backend, never a panic.
mod split;

#[cfg(feature = "mysql")]
pub(crate) mod mysql;
#[cfg(feature = "postgres")]
pub(crate) mod postgres;
#[cfg(feature = "sqlite")]
pub(crate) mod sqlite;

use migrater_core::DriverError;
use migrater_schema::{
    Backend, Column, Constraint, DefaultValue, ForeignKeyAction, Identifier, Operation,
    TableForeignKey,
};

pub use split::split_statements;

pub(crate) type Rendered = Result<Vec<String>, DriverError>;

/// What differs between SQL backends.
pub(crate) trait Dialect {
    const BACKEND: Backend;

    /// Whether `REFERENCES` inside a column definition makes a foreign key.
    const INLINE_REFERENCES: bool = true;

    /// Quotes a validated identifier.
    fn quote(&self, name: &str) -> String;

    /// A table or index name, schema-qualified where configured.
    fn qualified(&self, name: &Identifier) -> String {
        self.quote(name.as_str())
    }

    /// The column type, without constraints.
    fn column_type(&self, column: &Column) -> Result<String, DriverError>;

    /// The whole definition of an auto-increment key column.
    fn auto_increment(&self, column: &Column) -> Result<String, DriverError>;

    /// A literal default for this column.
    fn default(&self, column: &Column, value: &DefaultValue) -> Result<String, DriverError> {
        Ok(match value {
            DefaultValue::Boolean(value) => {
                if Self::BACKEND == Backend::Postgres {
                    value.to_string().to_uppercase()
                } else {
                    u8::from(*value).to_string()
                }
            }
            DefaultValue::Integer(value) => value.to_string(),
            DefaultValue::Text(value) => text_literal(value),
            DefaultValue::CurrentTimestamp => "CURRENT_TIMESTAMP".to_owned(),
            other => {
                return Err(format!(
                    "{} has no default for {other:?} on {}",
                    Self::BACKEND,
                    column.name
                )
                .into());
            }
        })
    }

    /// Text appended to `CREATE TABLE (...)`.
    fn table_options(&self) -> &'static str {
        ""
    }

    /// Statements for `ChangeColumn`.
    fn change_column(&self, table: &Identifier, column: &Column) -> Rendered;

    /// Statement for `DropIndex`.
    fn drop_index(&self, table: &Identifier, name: &Identifier, concurrently: bool) -> String;

    /// Statement for `CreateIndex`'s keyword after `INDEX`, if any.
    fn concurrently(&self, concurrently: bool) -> &'static str {
        let _ = concurrently;
        ""
    }

    /// The full definition of one column.
    fn column(&self, column: &Column) -> Result<String, DriverError> {
        if column.auto_increment {
            return self.auto_increment(column);
        }
        let mut sql = format!(
            "{} {}",
            self.quote(column.name.as_str()),
            self.column_type(column)?
        );
        if column.primary {
            sql += " PRIMARY KEY";
        }
        if !column.nullable {
            sql += " NOT NULL";
        }
        if column.unique {
            sql += " UNIQUE";
        }
        if let Some(value) = &column.default {
            sql += " DEFAULT ";
            sql += &self.default(column, value)?;
        }
        if Self::INLINE_REFERENCES
            && let Some(target) = self.references(column)
        {
            sql += " ";
            sql += &target;
        }
        Ok(sql)
    }

    /// `REFERENCES table (column) ...` for a column that has a foreign key.
    fn references(&self, column: &Column) -> Option<String> {
        column.references.as_ref().map(|key| {
            format!(
                "REFERENCES {} ({}){}",
                self.qualified(&key.table),
                self.quote(key.column.as_str()),
                actions(key.on_delete, key.on_update)
            )
        })
    }

    /// The same key as a clause of its own, where the inline form does
    /// nothing.
    fn separate_key(&self, column: &Column) -> Option<String> {
        if Self::INLINE_REFERENCES {
            return None;
        }
        let target = self.references(column)?;
        Some(format!(
            "FOREIGN KEY ({}) {target}",
            self.quote(column.name.as_str())
        ))
    }

    /// A table-level constraint.
    fn constraint(&self, constraint: &Constraint) -> Result<String, DriverError> {
        Ok(match constraint {
            Constraint::PrimaryKey { columns } => format!("PRIMARY KEY ({})", self.list(columns)),
            Constraint::Unique { name, columns } => format!(
                "CONSTRAINT {} UNIQUE ({})",
                self.quote(name.as_str()),
                self.list(columns)
            ),
            Constraint::ForeignKey(key) => self.foreign_key(key),
            Constraint::Check { name, expression } => {
                format!(
                    "CONSTRAINT {} CHECK ({expression})",
                    self.quote(name.as_str())
                )
            }
            other => return Err(format!("{} cannot render {other:?}", Self::BACKEND).into()),
        })
    }

    fn foreign_key(&self, key: &TableForeignKey) -> String {
        format!(
            "CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({}){}",
            self.quote(key.name.as_str()),
            self.list(&key.columns),
            self.qualified(&key.references_table),
            self.list(&key.references_columns),
            actions(key.on_delete, key.on_update)
        )
    }

    fn list(&self, names: &[Identifier]) -> String {
        names
            .iter()
            .map(|name| self.quote(name.as_str()))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Renders any SQL operation. Document operations are refused.
    fn render(&self, operation: &Operation) -> Rendered {
        let table = |name: &Identifier| self.qualified(name);
        Ok(match operation {
            Operation::CreateTable(created) => {
                let mut parts = created
                    .columns
                    .iter()
                    .map(|column| self.column(column))
                    .collect::<Result<Vec<_>, _>>()?;
                parts.extend(created.columns.iter().filter_map(|c| self.separate_key(c)));
                for constraint in &created.constraints {
                    parts.push(self.constraint(constraint)?);
                }
                vec![format!(
                    "CREATE TABLE {} (\n  {}\n){}",
                    table(&created.name),
                    parts.join(",\n  "),
                    self.table_options()
                )]
            }
            Operation::DropTable(name) => vec![format!("DROP TABLE {}", table(name))],
            Operation::RenameTable { from, to } => vec![format!(
                "ALTER TABLE {} RENAME TO {}",
                table(from),
                self.quote(to.as_str())
            )],
            Operation::AddColumn {
                table: name,
                column,
            } => vec![format!(
                "ALTER TABLE {} ADD COLUMN {}{}",
                table(name),
                self.column(column)?,
                self.separate_key(column)
                    .map_or_else(String::new, |key| format!(", ADD {key}"))
            )],
            Operation::RenameColumn {
                table: name,
                from,
                to,
            } => vec![format!(
                "ALTER TABLE {} RENAME COLUMN {} TO {}",
                table(name),
                self.quote(from.as_str()),
                self.quote(to.as_str())
            )],
            Operation::ChangeColumn {
                table: name,
                column,
            } => self.change_column(name, column)?,
            Operation::DropColumn {
                table: name,
                column,
            } => vec![format!(
                "ALTER TABLE {} DROP COLUMN {}",
                table(name),
                self.quote(column.as_str())
            )],
            Operation::AddPrimaryKey {
                table: name,
                name: key,
                columns,
            } => vec![format!(
                "ALTER TABLE {} ADD CONSTRAINT {} PRIMARY KEY ({})",
                table(name),
                self.quote(key.as_str()),
                self.list(columns)
            )],
            Operation::AddUnique {
                table: name,
                name: key,
                columns,
            } => vec![format!(
                "ALTER TABLE {} ADD CONSTRAINT {} UNIQUE ({})",
                table(name),
                self.quote(key.as_str()),
                self.list(columns)
            )],
            Operation::AddForeignKey { table: name, key } => vec![format!(
                "ALTER TABLE {} ADD {}",
                table(name),
                self.foreign_key(key)
            )],
            Operation::AddCheck {
                table: name,
                name: key,
                expression,
            } => vec![format!(
                "ALTER TABLE {} ADD CONSTRAINT {} CHECK ({expression})",
                table(name),
                self.quote(key.as_str())
            )],
            Operation::DropConstraint {
                table: name,
                name: key,
            } => vec![format!(
                "ALTER TABLE {} DROP CONSTRAINT {}",
                table(name),
                self.quote(key.as_str())
            )],
            Operation::CreateIndex(index) => vec![format!(
                "CREATE {}INDEX {}{} ON {} ({})",
                if index.unique { "UNIQUE " } else { "" },
                self.concurrently(index.concurrently),
                self.quote(index.name.as_str()),
                table(&index.table),
                self.list(&index.columns)
            )],
            Operation::DropIndex {
                table: name,
                name: index,
                concurrently,
            } => {
                vec![self.drop_index(name, index, *concurrently)]
            }
            Operation::RawSql(raw) => vec![raw.sql.clone()],
            other => {
                return Err(format!("{} cannot run {}", Self::BACKEND, other.kind()).into());
            }
        })
    }
}

fn actions(on_delete: Option<ForeignKeyAction>, on_update: Option<ForeignKeyAction>) -> String {
    let mut sql = String::new();
    if let Some(action) = on_delete {
        sql += " ON DELETE ";
        sql += action.as_sql();
    }
    if let Some(action) = on_update {
        sql += " ON UPDATE ";
        sql += action.as_sql();
    }
    sql
}

/// A SQL string literal with quotes doubled.
pub(crate) fn text_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// Whether an operation is valid for SQL at all.
pub(crate) fn is_document(operation: &Operation) -> bool {
    !operation.runs_on(Backend::Sqlite) && !matches!(operation, Operation::RawSql(_))
}
