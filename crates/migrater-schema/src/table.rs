use crate::ident::identifiers;
use crate::{
    AlterTableBuilder, Column, ColumnType, Constraint, DefaultValue, ForeignKey, ForeignKeyAction,
    Identifier, Operation, RawSql, Result, SchemaError, Table, TableForeignKey, validate,
};

/// Collects the operations one migration direction asks for.
///
/// ```
/// use migrater_schema::Schema;
/// let mut schema = Schema::default();
/// schema.create_table("users", |t| {
///     t.id();
///     t.string("email").unique().not_null();
/// })?;
/// schema.alter_table("users", |t| {
///     t.add_columns(|c| {
///         c.string("phone");
///     });
/// })?;
/// assert_eq!(schema.into_operations().len(), 2);
/// # Ok::<(), migrater_schema::SchemaError>(())
/// ```
#[derive(Debug, Default)]
pub struct Schema {
    operations: Vec<Operation>,
}

impl Schema {
    pub fn create_table(&mut self, name: &str, define: impl FnOnce(&mut TableBuilder)) -> Result {
        let operation = Self::table(name, define)?;
        self.push(operation);
        Ok(())
    }

    /// Builds the operation without recording it. `schema!` expands to this.
    pub fn table(name: &str, define: impl FnOnce(&mut TableBuilder)) -> Result<Operation> {
        let mut builder = TableBuilder::new();
        define(&mut builder);
        builder
            .finish(Identifier::new(name)?)
            .map(Operation::CreateTable)
    }

    pub fn drop_table(&mut self, name: &str) -> Result {
        self.push(Operation::DropTable(Identifier::new(name)?));
        Ok(())
    }

    pub fn rename_table(&mut self, from: &str, to: &str) -> Result {
        self.push(Operation::RenameTable {
            from: Identifier::new(from)?,
            to: Identifier::new(to)?,
        });
        Ok(())
    }

    /// Adds, renames, changes or drops columns and constraints, in the order
    /// written.
    pub fn alter_table(
        &mut self,
        name: &str,
        define: impl FnOnce(&mut AlterTableBuilder),
    ) -> Result {
        let mut builder = AlterTableBuilder::new(Identifier::new(name)?);
        define(&mut builder);
        for operation in builder.finish()? {
            self.push(operation);
        }
        Ok(())
    }

    /// Creates an index; `define` may make it unique or concurrent.
    pub fn create_index(
        &mut self,
        name: &str,
        table: &str,
        columns: &[&str],
        define: impl FnOnce(&mut crate::IndexBuilder),
    ) -> Result {
        let mut builder = crate::IndexBuilder::new(name, table, columns);
        define(&mut builder);
        self.push(builder.finish()?);
        Ok(())
    }

    pub fn drop_index(&mut self, table: &str, name: &str) -> Result {
        self.push(Operation::DropIndex {
            table: Identifier::new(table)?,
            name: Identifier::new(name)?,
            concurrently: false,
        });
        Ok(())
    }

    /// PostgreSQL drops it without blocking writes; elsewhere a plain drop.
    pub fn drop_index_concurrently(&mut self, table: &str, name: &str) -> Result {
        self.push(Operation::DropIndex {
            table: Identifier::new(table)?,
            name: Identifier::new(name)?,
            concurrently: true,
        });
        Ok(())
    }

    /// SQL run as written on every SQL backend.
    pub fn raw_sql(&mut self, sql: impl Into<String>) {
        self.push(Operation::raw_sql(sql));
    }

    /// SQL with backend restrictions and declared objects.
    pub fn raw(&mut self, raw: RawSql) -> Result {
        let operation = Operation::RawSql(raw);
        validate::operation(&operation)?;
        self.push(operation);
        Ok(())
    }

    /// A step of native code, run by `Change::custom` with this label.
    pub fn custom(&mut self, label: &str) -> Result {
        let operation = Operation::Custom {
            label: label.to_owned(),
        };
        validate::operation(&operation)?;
        self.push(operation);
        Ok(())
    }

    pub fn push(&mut self, operation: Operation) {
        self.operations.push(operation);
    }

    pub fn operations(&self) -> &[Operation] {
        &self.operations
    }

    pub fn into_operations(self) -> Vec<Operation> {
        self.operations
    }
}

/// Column methods return a builder, so the first error is kept here and
/// reported by `create_table`. Nothing is swallowed and nothing panics.
#[derive(Debug)]
pub struct TableBuilder {
    columns: Vec<Column>,
    constraints: Vec<Constraint>,
    error: Option<SchemaError>,
}

impl TableBuilder {
    pub(crate) fn new() -> Self {
        Self {
            columns: Vec::new(),
            constraints: Vec::new(),
            error: None,
        }
    }

    /// `id`, a 64-bit auto-incrementing primary key.
    pub fn id(&mut self) {
        self.big_integer("id").primary().auto_increment();
    }

    pub fn integer(&mut self, name: &str) -> ColumnBuilder<'_> {
        self.column(name, ColumnType::Integer)
    }

    pub fn big_integer(&mut self, name: &str) -> ColumnBuilder<'_> {
        self.column(name, ColumnType::BigInteger)
    }

    /// Bounded string with the portable default bound of 255.
    pub fn string(&mut self, name: &str) -> ColumnBuilder<'_> {
        self.column(name, ColumnType::String(255))
    }

    /// Bound checked by the compiler: `varchar::<0>` does not build.
    pub fn varchar<const N: u32>(&mut self, name: &str) -> ColumnBuilder<'_> {
        const { assert!(N >= 1 && N <= 65_535, "varchar length must be 1 to 65535") };
        self.column(name, ColumnType::String(N))
    }

    /// Bound known only at run time, checked when the table is built.
    pub fn string_len(&mut self, name: &str, len: u32) -> ColumnBuilder<'_> {
        if !(1..=65_535).contains(&len) {
            self.error.get_or_insert(SchemaError::InvalidLength(len));
        }
        self.column(name, ColumnType::String(len))
    }

    pub fn text(&mut self, name: &str) -> ColumnBuilder<'_> {
        self.column(name, ColumnType::Text)
    }

    pub fn decimal(&mut self, name: &str, precision: u8, scale: u8) -> ColumnBuilder<'_> {
        self.column(name, ColumnType::Decimal { precision, scale })
    }

    pub fn boolean(&mut self, name: &str) -> ColumnBuilder<'_> {
        self.column(name, ColumnType::Boolean)
    }

    pub fn timestamp(&mut self, name: &str) -> ColumnBuilder<'_> {
        self.column(name, ColumnType::Timestamp)
    }

    pub fn date(&mut self, name: &str) -> ColumnBuilder<'_> {
        self.column(name, ColumnType::Date)
    }

    pub fn uuid(&mut self, name: &str) -> ColumnBuilder<'_> {
        self.column(name, ColumnType::Uuid)
    }

    pub fn json(&mut self, name: &str) -> ColumnBuilder<'_> {
        self.column(name, ColumnType::Json)
    }

    pub fn binary(&mut self, name: &str) -> ColumnBuilder<'_> {
        self.column(name, ColumnType::Binary)
    }

    /// Any portable type, for loaders that choose it at run time.
    pub fn typed(&mut self, name: &str, ty: ColumnType) -> ColumnBuilder<'_> {
        self.column(name, ty)
    }

    /// `created_at` and `updated_at`, required, defaulting to now.
    pub fn timestamps(&mut self) {
        for name in ["created_at", "updated_at"] {
            self.timestamp(name)
                .not_null()
                .default(DefaultValue::CurrentTimestamp);
        }
    }

    /// A composite primary key over existing columns.
    pub fn primary_key(&mut self, columns: &[&str]) {
        self.record(identifiers(columns).map(|columns| Constraint::PrimaryKey { columns }));
    }

    /// A named, possibly composite, unique constraint.
    pub fn unique(&mut self, name: &str, columns: &[&str]) {
        let constraint = Identifier::new(name).and_then(|name| {
            Ok(Constraint::Unique {
                name,
                columns: identifiers(columns)?,
            })
        });
        self.record(constraint);
    }

    /// A named check constraint. The expression is SQL, written by the
    /// migration author.
    pub fn check(&mut self, name: &str, expression: &str) {
        let constraint = Identifier::new(name).map(|name| Constraint::Check {
            name,
            expression: expression.to_owned(),
        });
        self.record(constraint);
    }

    /// A named, possibly composite, foreign key.
    pub fn foreign_key(
        &mut self,
        name: &str,
        columns: &[&str],
        table: &str,
        references: &[&str],
    ) -> ForeignKeyBuilder<'_> {
        match foreign_key(name, columns, table, references) {
            Ok(key) => {
                self.constraints.push(Constraint::ForeignKey(key));
                let key = match self.constraints.last_mut() {
                    Some(Constraint::ForeignKey(key)) => Some(key),
                    _ => None,
                };
                ForeignKeyBuilder { key }
            }
            Err(error) => {
                self.error.get_or_insert(error);
                ForeignKeyBuilder { key: None }
            }
        }
    }

    fn record(&mut self, constraint: Result<Constraint>) {
        match constraint {
            Ok(constraint) => self.constraints.push(constraint),
            Err(error) => {
                self.error.get_or_insert(error);
            }
        }
    }

    fn column(&mut self, name: &str, ty: ColumnType) -> ColumnBuilder<'_> {
        let name = Identifier::new(name)
            .map_err(|e| self.error.get_or_insert(e))
            .ok();
        let start = self.columns.len();
        self.columns.extend(name.map(|name| Column::new(name, ty)));
        ColumnBuilder {
            column: self.columns.get_mut(start),
            error: &mut self.error,
        }
    }

    fn finish(self, name: Identifier) -> Result<Table> {
        if let Some(error) = self.error {
            return Err(error);
        }
        let table = Table {
            name,
            columns: self.columns,
            constraints: self.constraints,
        };
        validate::table(&table)?;
        Ok(table)
    }

    /// Columns only, for `alter_table`. Constraints there have their own
    /// operations, so declaring one here is an error.
    pub(crate) fn finish_columns(self) -> Result<Vec<Column>> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if !self.constraints.is_empty() {
            return Err(SchemaError::ConstraintInAlter);
        }
        Ok(self.columns)
    }
}

pub(crate) fn foreign_key(
    name: &str,
    columns: &[&str],
    table: &str,
    references: &[&str],
) -> Result<TableForeignKey> {
    let key = TableForeignKey {
        name: Identifier::new(name)?,
        columns: identifiers(columns)?,
        references_table: Identifier::new(table)?,
        references_columns: identifiers(references)?,
        on_delete: None,
        on_update: None,
    };
    if key.columns.is_empty() {
        return Err(SchemaError::NoColumns("a foreign key"));
    }
    if key.columns.len() != key.references_columns.len() {
        return Err(SchemaError::KeyArity(
            key.columns.len(),
            key.references_columns.len(),
        ));
    }
    Ok(key)
}

/// Sets the actions of a table-level foreign key.
#[derive(Debug)]
pub struct ForeignKeyBuilder<'t> {
    key: Option<&'t mut TableForeignKey>,
}

impl ForeignKeyBuilder<'_> {
    pub fn on_delete(mut self, action: ForeignKeyAction) -> Self {
        if let Some(key) = self.key.as_deref_mut() {
            key.on_delete = Some(action);
        }
        self
    }

    pub fn on_update(mut self, action: ForeignKeyAction) -> Self {
        if let Some(key) = self.key.as_deref_mut() {
            key.on_update = Some(action);
        }
        self
    }
}

#[derive(Debug)]
pub struct ColumnBuilder<'t> {
    column: Option<&'t mut Column>,
    error: &'t mut Option<SchemaError>,
}

impl ColumnBuilder<'_> {
    pub fn not_null(self) -> Self {
        self.edit(|c| c.nullable = false)
    }

    /// The default; stated for symmetry with `not_null`.
    pub fn nullable(self) -> Self {
        self.edit(|c| c.nullable = true)
    }

    pub fn unique(self) -> Self {
        self.edit(|c| c.unique = true)
    }

    pub fn primary(self) -> Self {
        self.edit(|c| {
            c.primary = true;
            c.nullable = false;
        })
    }

    pub fn auto_increment(self) -> Self {
        self.edit(|c| c.auto_increment = true)
    }

    pub fn default(self, value: impl Into<DefaultValue>) -> Self {
        let value = value.into();
        self.edit(|c| c.default = Some(value))
    }

    pub fn references(self, table: &str, column: &str) -> Self {
        match (Identifier::new(table), Identifier::new(column)) {
            (Ok(table), Ok(column)) => self.edit(|c| {
                c.references = Some(ForeignKey {
                    table,
                    column,
                    on_delete: None,
                    on_update: None,
                });
            }),
            (Err(error), _) | (_, Err(error)) => {
                self.error.get_or_insert(error);
                self
            }
        }
    }

    /// Applies to the reference declared with `references`.
    pub fn on_delete(self, action: ForeignKeyAction) -> Self {
        self.edit(|c| {
            if let Some(key) = &mut c.references {
                key.on_delete = Some(action);
            }
        })
    }

    pub fn on_update(self, action: ForeignKeyAction) -> Self {
        self.edit(|c| {
            if let Some(key) = &mut c.references {
                key.on_update = Some(action);
            }
        })
    }

    fn edit(mut self, change: impl FnOnce(&mut Column)) -> Self {
        if let Some(column) = self.column.as_deref_mut() {
            change(column);
        }
        self
    }
}
