use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use crate::SchemaError;

/// A database family Migrater can migrate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Backend {
    Sqlite,
    Postgres,
    Mysql,
    Mongodb,
}

impl Backend {
    /// Every backend, in a stable order.
    pub const ALL: [Self; 4] = [Self::Sqlite, Self::Postgres, Self::Mysql, Self::Mongodb];

    /// The name used in `migrater.toml`, file headers and output.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sqlite => "sqlite",
            Self::Postgres => "postgres",
            Self::Mysql => "mysql",
            Self::Mongodb => "mongodb",
        }
    }

    /// SQLite, PostgreSQL and MySQL speak SQL; MongoDB does not.
    pub const fn is_sql(self) -> bool {
        !matches!(self, Self::Mongodb)
    }
}

impl fmt::Display for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Backend {
    type Err = SchemaError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|backend| backend.as_str() == value)
            .ok_or_else(|| SchemaError::UnknownBackend(value.to_owned()))
    }
}

/// Portable column types. A backend that cannot store one rejects it at
/// validation time, naming itself, never while rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ColumnType {
    Integer,
    BigInteger,
    /// Bounded text, 1 to 65 535 characters.
    String(u32),
    Text,
    /// Exact decimal: `precision` digits in total, `scale` after the point.
    Decimal {
        precision: u8,
        scale: u8,
    },
    Boolean,
    /// A UTC instant.
    Timestamp,
    Date,
    Uuid,
    Json,
    Binary,
}

impl ColumnType {
    /// Integers can be auto-incremented; nothing else can.
    pub const fn is_integer(&self) -> bool {
        matches!(self, Self::Integer | Self::BigInteger)
    }
}

/// A literal default, or the current time.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DefaultValue {
    Boolean(bool),
    Integer(i64),
    Text(String),
    CurrentTimestamp,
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

impl From<i32> for DefaultValue {
    fn from(value: i32) -> Self {
        Self::Integer(i64::from(value))
    }
}

impl From<&str> for DefaultValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<String> for DefaultValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

/// What a foreign key does when the referenced row changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ForeignKeyAction {
    Cascade,
    Restrict,
    SetNull,
    SetDefault,
    NoAction,
}

impl ForeignKeyAction {
    /// The SQL spelling, shared by every SQL backend.
    pub const fn as_sql(self) -> &'static str {
        match self {
            Self::Cascade => "CASCADE",
            Self::Restrict => "RESTRICT",
            Self::SetNull => "SET NULL",
            Self::SetDefault => "SET DEFAULT",
            Self::NoAction => "NO ACTION",
        }
    }

    /// The file-format spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cascade => "cascade",
            Self::Restrict => "restrict",
            Self::SetNull => "set_null",
            Self::SetDefault => "set_default",
            Self::NoAction => "no_action",
        }
    }
}

impl FromStr for ForeignKeyAction {
    type Err = SchemaError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        [
            Self::Cascade,
            Self::Restrict,
            Self::SetNull,
            Self::SetDefault,
            Self::NoAction,
        ]
        .into_iter()
        .find(|action| action.as_str() == value)
        .ok_or_else(|| SchemaError::UnknownAction(value.to_owned()))
    }
}

/// A 64-bit float compared by its bits, so documents can be `Eq`.
#[derive(Debug, Clone, Copy)]
pub struct F64(pub f64);

impl PartialEq for F64 {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for F64 {}

/// A JSON-like value for MongoDB validators, filters and updates. Object
/// keys are sorted, so equal documents encode to equal bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Document {
    Null,
    Bool(bool),
    Int(i64),
    Double(F64),
    String(String),
    Array(Vec<Document>),
    Object(BTreeMap<String, Document>),
}

impl Document {
    /// An empty object, `{}`.
    pub fn object() -> Self {
        Self::Object(BTreeMap::new())
    }

    /// Adds a field to an object; anything else is returned unchanged.
    #[must_use]
    pub fn with(mut self, key: &str, value: impl Into<Document>) -> Self {
        if let Self::Object(map) = &mut self {
            map.insert(key.to_owned(), value.into());
        }
        self
    }
}

impl From<bool> for Document {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for Document {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<i32> for Document {
    fn from(value: i32) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<f64> for Document {
    fn from(value: f64) -> Self {
        Self::Double(F64(value))
    }
}

impl From<&str> for Document {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<String> for Document {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<Vec<Document>> for Document {
    fn from(value: Vec<Document>) -> Self {
        Self::Array(value)
    }
}

/// Ascending or descending, for document index keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Ascending,
    Descending,
}

/// A dotted document field path such as `profile.email`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FieldPath(String);

impl FieldPath {
    /// Rejects empty paths, empty segments, a leading `$` and NUL bytes.
    pub fn new(raw: &str) -> Result<Self, SchemaError> {
        let valid = !raw.is_empty()
            && !raw.contains('\0')
            && raw
                .split('.')
                .all(|segment| !segment.is_empty() && !segment.starts_with('$'));
        if valid {
            Ok(Self(raw.to_owned()))
        } else {
            Err(SchemaError::InvalidFieldPath(raw.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FieldPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for backend in Backend::ALL {
            assert_eq!(backend.as_str().parse::<Backend>(), Ok(backend));
        }
        assert!("oracle".parse::<Backend>().is_err());
        assert_eq!("set_null".parse(), Ok(ForeignKeyAction::SetNull));
        assert!(FieldPath::new("profile.email").is_ok());
        for bad in ["", "a..b", "$where", "a.$b"] {
            assert!(FieldPath::new(bad).is_err(), "{bad}");
        }
        assert_eq!(Document::from(f64::NAN), Document::from(f64::NAN));
    }
}
