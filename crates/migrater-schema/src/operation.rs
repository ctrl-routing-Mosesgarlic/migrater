use crate::Identifier;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Operation {
    CreateTable(Table),
    DropTable(Identifier),
    RawSql(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub name: Identifier,
    pub columns: Vec<Column>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: Identifier,
    pub ty: ColumnType,
    pub nullable: bool,
    pub unique: bool,
    pub primary: bool,
    pub auto_increment: bool,
    pub default: Option<DefaultValue>,
    pub references: Option<ForeignKey>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ColumnType {
    Integer,
    BigInteger,
    String(u32),
    Text,
    Boolean,
    Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DefaultValue {
    Boolean(bool),
    Integer(i64),
    Text(String),
    CurrentTimestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignKey {
    pub table: Identifier,
    pub column: Identifier,
}

impl From<bool> for DefaultValue {
    fn from(value: bool) -> Self {
        Self::Boolean(value)
    }
}

impl From<i64> for DefaultValue {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}

impl From<&str> for DefaultValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}
