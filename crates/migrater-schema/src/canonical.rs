use crate::{
    Column, ColumnType, Constraint, DefaultValue, Document, ForeignKeyAction, Identifier,
    Operation, SortOrder, TableForeignKey,
};

/// Byte encoding behind checksums. The matches are exhaustive, so a new
/// variant does not compile until someone decides how it is encoded.
#[derive(Debug, Default)]
pub struct Encoder(Vec<u8>);

impl Encoder {
    /// Length-prefixed, so `("ab", "c")` never equals `("a", "bc")`.
    pub fn text(&mut self, value: &str) {
        self.0.extend((value.len() as u64).to_le_bytes());
        self.0.extend(value.as_bytes());
    }

    pub fn list<T>(&mut self, items: &[T], each: impl Fn(&mut Self, &T)) {
        self.0.extend((items.len() as u64).to_le_bytes());
        items.iter().for_each(|item| each(self, item));
    }

    pub fn flag(&mut self, value: bool) {
        self.0.push(u8::from(value));
    }

    pub fn option<T>(&mut self, value: Option<&T>, each: impl Fn(&mut Self, &T)) {
        match value {
            None => self.0.push(0),
            Some(value) => {
                self.0.push(1);
                each(self, value);
            }
        }
    }

    pub fn operation(&mut self, operation: &Operation) {
        self.text(operation.kind());
        match operation {
            Operation::CreateTable(table) => {
                self.ident(&table.name);
                self.list(&table.columns, Self::column);
                self.list(&table.constraints, Self::constraint);
            }
            Operation::DropTable(name) | Operation::DropCollection(name) => self.ident(name),
            Operation::RenameTable { from, to } | Operation::RenameCollection { from, to } => {
                self.ident(from);
                self.ident(to);
            }
            Operation::AddColumn { table, column } | Operation::ChangeColumn { table, column } => {
                self.ident(table);
                self.column(column);
            }
            Operation::RenameColumn { table, from, to } => {
                self.ident(table);
                self.ident(from);
                self.ident(to);
            }
            Operation::DropColumn { table, column } => {
                self.ident(table);
                self.ident(column);
            }
            Operation::AddPrimaryKey {
                table,
                name,
                columns,
            }
            | Operation::AddUnique {
                table,
                name,
                columns,
            } => {
                self.ident(table);
                self.ident(name);
                self.list(columns, Self::ident);
            }
            Operation::AddForeignKey { table, key } => {
                self.ident(table);
                self.foreign_key(key);
            }
            Operation::AddCheck {
                table,
                name,
                expression,
            } => {
                self.ident(table);
                self.ident(name);
                self.sql(expression);
            }
            Operation::DropConstraint { table, name } => {
                self.ident(table);
                self.ident(name);
            }
            Operation::CreateIndex(index) => {
                self.ident(&index.name);
                self.ident(&index.table);
                self.list(&index.columns, Self::ident);
                self.flag(index.unique);
                self.flag(index.concurrently);
            }
            Operation::DropIndex {
                table,
                name,
                concurrently,
            } => {
                self.ident(table);
                self.ident(name);
                self.flag(*concurrently);
            }
            Operation::RawSql(raw) => {
                // Git may rewrite line endings on Windows; the SQL is the same.
                self.sql(&raw.sql);
                self.list(&raw.backends, |out, backend| out.text(backend.as_str()));
                self.list(&raw.owns, |out, object| out.text(&object.to_string()));
            }
            Operation::Custom { label } => self.text(label),
            Operation::CreateCollection(collection) => {
                self.ident(&collection.name);
                self.option(collection.validator.as_ref(), Self::document);
            }
            Operation::CreateDocumentIndex(index) => {
                self.ident(&index.collection);
                self.ident(&index.name);
                self.list(&index.keys, |out, (field, order)| {
                    out.text(field.as_str());
                    out.text(match order {
                        SortOrder::Ascending => "asc",
                        SortOrder::Descending => "desc",
                    });
                });
                self.flag(index.unique);
            }
            Operation::DropDocumentIndex { collection, name } => {
                self.ident(collection);
                self.ident(name);
            }
            Operation::SetValidator {
                collection,
                validator,
            } => {
                self.ident(collection);
                self.option(validator.as_ref(), Self::document);
            }
            Operation::UpdateDocuments {
                collection,
                filter,
                update,
            } => {
                self.ident(collection);
                self.document(filter);
                self.document(update);
            }
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    /// SQL text with CRLF normalised to LF; nothing else changes (M10).
    fn sql(&mut self, sql: &str) {
        self.text(&sql.replace("\r\n", "\n"));
    }

    fn ident(&mut self, name: &Identifier) {
        self.text(name.as_str());
    }

    fn column(&mut self, column: &Column) {
        self.ident(&column.name);
        match column.ty {
            ColumnType::Integer => self.text("integer"),
            ColumnType::BigInteger => self.text("big_integer"),
            ColumnType::String(len) => self.text(&format!("string:{len}")),
            ColumnType::Text => self.text("text"),
            ColumnType::Decimal { precision, scale } => {
                self.text(&format!("decimal:{precision}:{scale}"));
            }
            ColumnType::Boolean => self.text("boolean"),
            ColumnType::Timestamp => self.text("timestamp"),
            ColumnType::Date => self.text("date"),
            ColumnType::Uuid => self.text("uuid"),
            ColumnType::Json => self.text("json"),
            ColumnType::Binary => self.text("binary"),
        }
        let flags = [
            column.nullable,
            column.unique,
            column.primary,
            column.auto_increment,
        ];
        self.0.extend(flags.map(u8::from));
        match &column.default {
            None => self.text("none"),
            Some(DefaultValue::CurrentTimestamp) => self.text("now"),
            Some(DefaultValue::Boolean(value)) => self.text(&format!("boolean:{value}")),
            Some(DefaultValue::Integer(value)) => self.text(&format!("integer:{value}")),
            Some(DefaultValue::Text(value)) => self.text(&format!("text:{value}")),
        }
        self.option(column.references.as_ref(), |out, key| {
            out.ident(&key.table);
            out.ident(&key.column);
            out.action(key.on_delete);
            out.action(key.on_update);
        });
    }

    fn constraint(&mut self, constraint: &Constraint) {
        match constraint {
            Constraint::PrimaryKey { columns } => {
                self.text("primary_key");
                self.list(columns, Self::ident);
            }
            Constraint::Unique { name, columns } => {
                self.text("unique");
                self.ident(name);
                self.list(columns, Self::ident);
            }
            Constraint::ForeignKey(key) => {
                self.text("foreign_key");
                self.foreign_key(key);
            }
            Constraint::Check { name, expression } => {
                self.text("check");
                self.ident(name);
                self.sql(expression);
            }
        }
    }

    fn foreign_key(&mut self, key: &TableForeignKey) {
        self.ident(&key.name);
        self.list(&key.columns, Self::ident);
        self.ident(&key.references_table);
        self.list(&key.references_columns, Self::ident);
        self.action(key.on_delete);
        self.action(key.on_update);
    }

    fn action(&mut self, action: Option<ForeignKeyAction>) {
        self.text(action.map_or("default", ForeignKeyAction::as_str));
    }

    fn document(&mut self, document: &Document) {
        match document {
            Document::Null => self.text("null"),
            Document::Bool(value) => self.text(&format!("bool:{value}")),
            Document::Int(value) => self.text(&format!("int:{value}")),
            Document::Double(value) => self.text(&format!("double:{:016x}", value.0.to_bits())),
            Document::String(value) => {
                self.text("string");
                self.text(value);
            }
            Document::Array(items) => {
                self.text("array");
                self.list(items, Self::document);
            }
            Document::Object(map) => {
                self.text("object");
                let entries: Vec<_> = map.iter().collect();
                self.list(&entries, |out, (key, value)| {
                    out.text(key);
                    out.document(value);
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Schema, SchemaError};

    fn bytes(operation: &Operation) -> Vec<u8> {
        let mut out = Encoder::default();
        out.operation(operation);
        out.into_bytes()
    }

    #[test]
    fn every_modifier_changes_the_encoding() -> Result<(), SchemaError> {
        let base = Schema::table("t", |t| {
            t.id();
            t.string("a");
        })?;
        let variants = [
            Schema::table("t", |t| {
                t.id();
                t.string("a").not_null();
            })?,
            Schema::table("t", |t| {
                t.id();
                t.string("a").unique();
            })?,
            Schema::table("t", |t| {
                t.id();
                t.string_len("a", 254);
            })?,
            Schema::table("t", |t| {
                t.id();
                t.string("a").default("x");
            })?,
            Schema::table("t", |t| {
                t.id();
                t.string("a");
                t.unique("t_a", &["a"]);
            })?,
            Schema::table("u", |t| {
                t.id();
                t.string("a");
            })?,
        ];
        for variant in &variants {
            assert_ne!(bytes(&base), bytes(variant), "{variant:?}");
        }
        assert_eq!(
            bytes(&Operation::raw_sql("a;\r\nb;")),
            bytes(&Operation::raw_sql("a;\nb;"))
        );
        assert_ne!(
            bytes(&Operation::raw_sql("a;\rb;")),
            bytes(&Operation::raw_sql("a;\nb;")),
            "only CRLF is normalised"
        );
        Ok(())
    }
}
