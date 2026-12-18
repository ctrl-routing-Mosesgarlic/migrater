use crate::{
    Column, ColumnType, DefaultValue, ForeignKey, Identifier, Operation, Result, SchemaError, Table,
};

/// Collects the operations one migration direction asks for.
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
        let mut builder = TableBuilder {
            columns: Vec::new(),
            error: None,
        };
        define(&mut builder);
        builder
            .finish(Identifier::new(name)?)
            .map(Operation::CreateTable)
    }

    pub fn drop_table(&mut self, name: &str) -> Result {
        self.push(Operation::DropTable(Identifier::new(name)?));
        Ok(())
    }

    pub fn raw_sql(&mut self, sql: impl Into<String>) {
        self.push(Operation::RawSql(sql.into()));
    }

    pub fn push(&mut self, operation: Operation) {
        self.operations.push(operation);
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
    error: Option<SchemaError>,
}

impl TableBuilder {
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

    pub fn boolean(&mut self, name: &str) -> ColumnBuilder<'_> {
        self.column(name, ColumnType::Boolean)
    }

    pub fn timestamp(&mut self, name: &str) -> ColumnBuilder<'_> {
        self.column(name, ColumnType::Timestamp)
    }

    pub fn timestamps(&mut self) {
        for name in ["created_at", "updated_at"] {
            self.timestamp(name)
                .not_null()
                .default(DefaultValue::CurrentTimestamp);
        }
    }

    fn column(&mut self, name: &str, ty: ColumnType) -> ColumnBuilder<'_> {
        let name = Identifier::new(name)
            .map_err(|e| self.error.get_or_insert(e))
            .ok();
        let column = name.map(|name| Column {
            name,
            ty,
            nullable: true,
            unique: false,
            primary: false,
            auto_increment: false,
            default: None,
            references: None,
        });
        let start = self.columns.len();
        self.columns.extend(column);
        ColumnBuilder {
            column: self.columns.get_mut(start),
            error: &mut self.error,
        }
    }

    fn finish(self, name: Identifier) -> Result<Table> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if self.columns.is_empty() {
            return Err(SchemaError::EmptyTable(name.to_string()));
        }
        for (index, column) in self.columns.iter().enumerate() {
            if self.columns[..index]
                .iter()
                .any(|earlier| earlier.name == column.name)
            {
                return Err(SchemaError::DuplicateColumn(
                    name.to_string(),
                    column.name.to_string(),
                ));
            }
        }
        Ok(Table {
            name,
            columns: self.columns,
        })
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
            (Ok(table), Ok(column)) => {
                self.edit(|c| c.references = Some(ForeignKey { table, column }))
            }
            (Err(error), _) | (_, Err(error)) => {
                self.error.get_or_insert(error);
                self
            }
        }
    }

    fn edit(mut self, change: impl FnOnce(&mut Column)) -> Self {
        if let Some(column) = self.column.as_deref_mut() {
            change(column);
        }
        self
    }
}
