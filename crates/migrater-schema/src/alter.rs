use crate::ident::identifiers;
use crate::table::foreign_key;
use crate::{ForeignKeyAction, Identifier, Operation, Result, SchemaError, TableBuilder, validate};

/// Changes to an existing table, recorded as one operation each, in order.
#[derive(Debug)]
pub struct AlterTableBuilder {
    table: Identifier,
    operations: Vec<Operation>,
    error: Option<SchemaError>,
}

impl AlterTableBuilder {
    pub(crate) fn new(table: Identifier) -> Self {
        Self {
            table,
            operations: Vec::new(),
            error: None,
        }
    }

    /// Adds every column declared in `define`, one `add_column` each.
    pub fn add_columns(&mut self, define: impl FnOnce(&mut TableBuilder)) {
        let table = self.table.clone();
        let columns = columns(define);
        self.extend(columns.map(|columns| {
            columns
                .into_iter()
                .map(|column| Operation::AddColumn {
                    table: table.clone(),
                    column,
                })
                .collect()
        }));
    }

    /// Replaces type, nullability and default of every column declared.
    pub fn change_columns(&mut self, define: impl FnOnce(&mut TableBuilder)) {
        let table = self.table.clone();
        let columns = columns(define);
        self.extend(columns.map(|columns| {
            columns
                .into_iter()
                .map(|column| Operation::ChangeColumn {
                    table: table.clone(),
                    column,
                })
                .collect()
        }));
    }

    pub fn rename_column(&mut self, from: &str, to: &str) {
        let table = self.table.clone();
        let operation = Identifier::new(from).and_then(|from| {
            Ok(Operation::RenameColumn {
                table,
                from,
                to: Identifier::new(to)?,
            })
        });
        self.extend(operation.map(|op| vec![op]));
    }

    pub fn drop_column(&mut self, name: &str) {
        let table = self.table.clone();
        let operation = Identifier::new(name).map(|column| Operation::DropColumn { table, column });
        self.extend(operation.map(|op| vec![op]));
    }

    pub fn add_primary_key(&mut self, name: &str, columns: &[&str]) {
        let table = self.table.clone();
        let operation = Identifier::new(name).and_then(|name| {
            Ok(Operation::AddPrimaryKey {
                table,
                name,
                columns: identifiers(columns)?,
            })
        });
        self.extend(operation.map(|op| vec![op]));
    }

    pub fn add_unique(&mut self, name: &str, columns: &[&str]) {
        let table = self.table.clone();
        let operation = Identifier::new(name).and_then(|name| {
            Ok(Operation::AddUnique {
                table,
                name,
                columns: identifiers(columns)?,
            })
        });
        self.extend(operation.map(|op| vec![op]));
    }

    pub fn add_foreign_key(
        &mut self,
        name: &str,
        columns: &[&str],
        references_table: &str,
        references: &[&str],
        on_delete: Option<ForeignKeyAction>,
        on_update: Option<ForeignKeyAction>,
    ) {
        let table = self.table.clone();
        let operation = foreign_key(name, columns, references_table, references).map(|mut key| {
            key.on_delete = on_delete;
            key.on_update = on_update;
            vec![Operation::AddForeignKey { table, key }]
        });
        self.extend(operation);
    }

    pub fn add_check(&mut self, name: &str, expression: &str) {
        let table = self.table.clone();
        let operation = Identifier::new(name).map(|name| {
            vec![Operation::AddCheck {
                table,
                name,
                expression: expression.to_owned(),
            }]
        });
        self.extend(operation);
    }

    pub fn drop_constraint(&mut self, name: &str) {
        let table = self.table.clone();
        let operation =
            Identifier::new(name).map(|name| vec![Operation::DropConstraint { table, name }]);
        self.extend(operation);
    }

    fn extend(&mut self, operations: Result<Vec<Operation>>) {
        match operations {
            Ok(operations) => self.operations.extend(operations),
            Err(error) => {
                self.error.get_or_insert(error);
            }
        }
    }

    pub(crate) fn finish(self) -> Result<Vec<Operation>> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if self.operations.is_empty() {
            return Err(SchemaError::Empty("alter_table"));
        }
        self.operations.iter().try_for_each(validate::operation)?;
        Ok(self.operations)
    }
}

fn columns(define: impl FnOnce(&mut TableBuilder)) -> Result<Vec<crate::Column>> {
    let mut builder = TableBuilder::new();
    define(&mut builder);
    let columns = builder.finish_columns()?;
    if columns.is_empty() {
        return Err(SchemaError::NoColumns("a column change"));
    }
    Ok(columns)
}
