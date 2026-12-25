//! Rules shared by the builder, the file loaders and the macros, so every
//! way of writing a migration rejects the same definitions.
use std::collections::BTreeSet;

use crate::{
    Column, ColumnType, Constraint, DefaultValue, Identifier, Operation, Result, SchemaError, Table,
};

/// Checks one column on its own.
pub fn column(column: &Column) -> Result {
    let name = || column.name.to_string();
    match column.ty {
        ColumnType::String(len) if !(1..=65_535).contains(&len) => {
            return Err(SchemaError::InvalidLength(len));
        }
        ColumnType::Decimal { precision, scale }
            if precision == 0 || precision > 65 || scale > precision =>
        {
            return Err(SchemaError::InvalidPrecision(precision, scale));
        }
        _ => {}
    }
    if column.auto_increment {
        if !column.ty.is_integer() {
            return Err(SchemaError::Incompatible(
                name(),
                "auto_increment needs an integer column",
            ));
        }
        if !column.primary {
            return Err(SchemaError::Incompatible(
                name(),
                "auto_increment needs a primary key column",
            ));
        }
        if column.default.is_some() {
            return Err(SchemaError::Incompatible(
                name(),
                "an auto-increment column cannot have a default",
            ));
        }
        if column.references.is_some() {
            return Err(SchemaError::Incompatible(
                name(),
                "an auto-increment column cannot reference another table",
            ));
        }
    }
    if column.primary && column.nullable {
        return Err(SchemaError::Incompatible(
            name(),
            "a primary key column cannot be nullable",
        ));
    }
    if column.primary && column.unique {
        return Err(SchemaError::Incompatible(
            name(),
            "a primary key is already unique; remove unique",
        ));
    }
    if let Some(default) = &column.default {
        let fits = match (default, &column.ty) {
            (DefaultValue::Boolean(_), ColumnType::Boolean) => true,
            (
                DefaultValue::Integer(_),
                ColumnType::Integer | ColumnType::BigInteger | ColumnType::Decimal { .. },
            ) => true,
            (DefaultValue::Text(text), ColumnType::String(len)) => {
                u32::try_from(text.chars().count()).is_ok_and(|count| count <= *len)
            }
            (
                DefaultValue::Text(_),
                ColumnType::Text | ColumnType::Uuid | ColumnType::Date | ColumnType::Json,
            ) => true,
            (DefaultValue::CurrentTimestamp, ColumnType::Timestamp) => true,
            _ => false,
        };
        if !fits {
            return Err(SchemaError::Incompatible(
                name(),
                "the default does not fit the column type",
            ));
        }
        if matches!(
            column.ty,
            ColumnType::Text | ColumnType::Json | ColumnType::Binary
        ) && !matches!(default, DefaultValue::Text(_))
        {
            return Err(SchemaError::Incompatible(
                name(),
                "the default does not fit the column type",
            ));
        }
    }
    if let Some(key) = &column.references
        && matches!(
            (key.on_delete, column.nullable),
            (Some(crate::ForeignKeyAction::SetNull), false)
        )
    {
        return Err(SchemaError::Incompatible(
            name(),
            "on_delete set_null needs a nullable column",
        ));
    }
    Ok(())
}

/// Checks a whole table: columns, duplicates, keys and constraint names.
pub fn table(table: &Table) -> Result {
    let table_name = table.name.to_string();
    if table.columns.is_empty() {
        return Err(SchemaError::EmptyTable(table_name));
    }
    let mut names = BTreeSet::new();
    for column in &table.columns {
        self::column(column)?;
        if !names.insert(&column.name) {
            return Err(SchemaError::DuplicateColumn(
                table_name,
                column.name.to_string(),
            ));
        }
    }
    let primary_columns = table.columns.iter().filter(|c| c.primary).count();
    if primary_columns > 1 {
        return Err(SchemaError::SeveralPrimaryColumns(table_name));
    }
    let known = |columns: &[Identifier]| -> Result {
        if columns.is_empty() {
            return Err(SchemaError::NoColumns("a constraint"));
        }
        match columns.iter().find(|c| !names.contains(c)) {
            Some(missing) => Err(SchemaError::UnknownColumn(
                table_name.clone(),
                missing.to_string(),
            )),
            None => Ok(()),
        }
    };
    let mut constraint_names = BTreeSet::new();
    let mut primary_keys = usize::from(primary_columns == 1);
    for constraint in &table.constraints {
        let name = match constraint {
            Constraint::PrimaryKey { columns } => {
                known(columns)?;
                primary_keys += 1;
                if table
                    .columns
                    .iter()
                    .any(|c| columns.contains(&c.name) && c.nullable)
                {
                    return Err(SchemaError::Incompatible(
                        table_name.clone(),
                        "primary key columns must be required",
                    ));
                }
                None
            }
            Constraint::Unique { name, columns } => {
                known(columns)?;
                Some(name)
            }
            Constraint::ForeignKey(key) => {
                known(&key.columns)?;
                if key.columns.len() != key.references_columns.len() {
                    return Err(SchemaError::KeyArity(
                        key.columns.len(),
                        key.references_columns.len(),
                    ));
                }
                Some(&key.name)
            }
            Constraint::Check { name, expression } => {
                if expression.trim().is_empty() {
                    return Err(SchemaError::Empty("a check expression"));
                }
                Some(name)
            }
        };
        if let Some(name) = name
            && !constraint_names.insert(name)
        {
            return Err(SchemaError::DuplicateConstraint(
                table_name,
                name.to_string(),
            ));
        }
    }
    if primary_keys > 1 {
        return Err(SchemaError::DuplicatePrimaryKey(table_name));
    }
    Ok(())
}

/// Checks any operation, whichever way it was written.
pub fn operation(operation: &Operation) -> Result {
    match operation {
        Operation::CreateTable(table) => self::table(table),
        Operation::AddColumn { column, .. } | Operation::ChangeColumn { column, .. } => {
            self::column(column)?;
            if column.primary || column.auto_increment {
                return Err(SchemaError::Incompatible(
                    column.name.to_string(),
                    "add a primary key with add_primary_key, not on an added or changed column",
                ));
            }
            if matches!(operation, Operation::ChangeColumn { .. }) && column.references.is_some() {
                return Err(SchemaError::Incompatible(
                    column.name.to_string(),
                    "add a foreign key with add_foreign_key, not on a changed column",
                ));
            }
            Ok(())
        }
        Operation::AddPrimaryKey { columns, .. } | Operation::AddUnique { columns, .. } => {
            non_empty(columns, "a key")
        }
        Operation::AddForeignKey { key, .. } => {
            non_empty(&key.columns, "a foreign key")?;
            if key.columns.len() == key.references_columns.len() {
                Ok(())
            } else {
                Err(SchemaError::KeyArity(
                    key.columns.len(),
                    key.references_columns.len(),
                ))
            }
        }
        Operation::AddCheck { expression, .. } if expression.trim().is_empty() => {
            Err(SchemaError::Empty("a check expression"))
        }
        Operation::CreateIndex(index) => non_empty(&index.columns, "an index"),
        Operation::RawSql(raw) if raw.sql.trim().is_empty() => Err(SchemaError::Empty("raw SQL")),
        Operation::Custom { label } if label.trim().is_empty() => {
            Err(SchemaError::Empty("a custom step label"))
        }
        Operation::CreateDocumentIndex(index) if index.keys.is_empty() => {
            Err(SchemaError::NoColumns("a document index"))
        }
        Operation::DropTable(_)
        | Operation::RenameTable { .. }
        | Operation::RenameColumn { .. }
        | Operation::DropColumn { .. }
        | Operation::AddCheck { .. }
        | Operation::DropConstraint { .. }
        | Operation::DropIndex { .. }
        | Operation::RawSql(_)
        | Operation::Custom { .. }
        | Operation::CreateCollection(_)
        | Operation::DropCollection(_)
        | Operation::RenameCollection { .. }
        | Operation::CreateDocumentIndex(_)
        | Operation::DropDocumentIndex { .. }
        | Operation::SetValidator { .. }
        | Operation::UpdateDocuments { .. } => Ok(()),
    }
}

fn non_empty(columns: &[Identifier], what: &'static str) -> Result {
    if columns.is_empty() {
        Err(SchemaError::NoColumns(what))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{DefaultValue, ForeignKeyAction, Schema, SchemaError};

    fn rejected(define: impl FnOnce(&mut crate::TableBuilder)) -> bool {
        Schema::table("t", |t| {
            t.integer("x");
            define(t);
        })
        .is_err()
    }

    #[test]
    fn every_incompatible_pair_is_rejected() {
        assert!(
            rejected(|t| {
                t.string("a").auto_increment();
            }),
            "auto_increment on a string"
        );
        assert!(
            rejected(|t| {
                t.big_integer("a").auto_increment();
            }),
            "auto_increment without primary"
        );
        assert!(
            rejected(|t| {
                t.big_integer("a").primary().auto_increment().default(1);
            }),
            "auto_increment with a default"
        );
        assert!(
            rejected(|t| {
                t.big_integer("a")
                    .primary()
                    .auto_increment()
                    .references("u", "id");
            }),
            "auto_increment with a reference"
        );
        assert!(
            rejected(|t| {
                t.big_integer("a").primary().unique();
            }),
            "primary and unique"
        );
        assert!(
            rejected(|t| {
                t.boolean("a").default(3);
            }),
            "an integer default on a boolean"
        );
        assert!(
            rejected(|t| {
                t.string_len("a", 2).default("abc");
            }),
            "a default longer than the bound"
        );
        assert!(
            rejected(|t| {
                t.timestamp("a").default(true);
            }),
            "a boolean default on a timestamp"
        );
        assert!(
            rejected(|t| {
                t.big_integer("a")
                    .not_null()
                    .references("u", "id")
                    .on_delete(ForeignKeyAction::SetNull);
            }),
            "set_null on a required column"
        );
        assert!(
            rejected(|t| {
                t.decimal("a", 2, 3);
            }),
            "scale above precision"
        );
        assert!(
            rejected(|t| {
                t.integer("a").primary();
                t.integer("b").primary();
            }),
            "two primary columns"
        );
        assert!(!rejected(|t| {
            t.timestamp("a").default(DefaultValue::CurrentTimestamp);
        }));
    }

    #[test]
    fn a_changed_column_cannot_take_a_reference() {
        let mut schema = Schema::default();
        let changed = schema.alter_table("t", |t| {
            t.change_columns(|t| {
                t.big_integer("user_id").references("users", "id");
            });
        });
        assert!(
            matches!(changed, Err(SchemaError::Incompatible(..))),
            "{changed:?}"
        );
    }

    #[test]
    fn const_and_runtime_bounds_build_the_same_operation() {
        let fixed = Schema::table("t", |t| {
            t.varchar::<80>("a").not_null();
        });
        let dynamic = Schema::table("t", |t| {
            t.string_len("a", 80).not_null();
        });
        assert_eq!(fixed, dynamic);
        assert!(matches!(
            Schema::table("t", |t| {
                t.string_len("a", 0);
            }),
            Err(SchemaError::InvalidLength(0))
        ));
    }
}
