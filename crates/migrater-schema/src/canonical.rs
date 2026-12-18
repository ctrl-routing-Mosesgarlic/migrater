use crate::{Column, ColumnType, DefaultValue, Operation};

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

    pub fn operation(&mut self, operation: &Operation) {
        match operation {
            Operation::CreateTable(table) => {
                self.text("create_table");
                self.text(table.name.as_str());
                self.list(&table.columns, Self::column);
            }
            Operation::DropTable(name) => {
                self.text("drop_table");
                self.text(name.as_str());
            }
            Operation::RawSql(sql) => {
                self.text("raw_sql");
                // Git may rewrite line endings on Windows; the SQL is the same.
                self.text(&sql.replace("\r\n", "\n"));
            }
        }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    fn column(&mut self, column: &Column) {
        self.text(column.name.as_str());
        match column.ty {
            ColumnType::Integer => self.text("integer"),
            ColumnType::BigInteger => self.text("big_integer"),
            ColumnType::String(len) => self.text(&format!("string:{len}")),
            ColumnType::Text => self.text("text"),
            ColumnType::Boolean => self.text("boolean"),
            ColumnType::Timestamp => self.text("timestamp"),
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
        let key: Vec<&str> = column
            .references
            .iter()
            .flat_map(|key| [key.table.as_str(), key.column.as_str()])
            .collect();
        self.list(&key, |out, part| out.text(part));
    }
}
