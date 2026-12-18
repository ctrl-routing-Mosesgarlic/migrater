use std::fmt;

/// Longest name every supported server accepts without truncating it.
/// PostgreSQL truncates at 63 bytes, MySQL rejects above 64 characters.
const MAX_BYTES: usize = 63;

/// Building a schema is pure, so this is the only way a migration can fail.
pub type Result<T = (), E = SchemaError> = std::result::Result<T, E>;

/// Why a schema definition is invalid. Each message names the offending
/// table, column or value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SchemaError {
    #[error(
        "identifier `{0}` must be 1 to 63 ASCII letters, digits or underscores and start with a letter or underscore"
    )]
    InvalidIdentifier(String),
    #[error("table `{0}` declares column `{1}` twice")]
    DuplicateColumn(String, String),
    #[error("table `{0}` has no columns")]
    EmptyTable(String),
    #[error("string length {0} is outside 1..=65535")]
    InvalidLength(u32),
    #[error(
        "decimal({0}, {1}) needs a precision of 1 to 65 and a scale no larger than the precision"
    )]
    InvalidPrecision(u8, u8),
    #[error("column `{0}`: {1}")]
    Incompatible(String, &'static str),
    #[error(
        "table `{0}` marks several columns as primary; declare a composite key with primary_key([...])"
    )]
    SeveralPrimaryColumns(String),
    #[error("table `{0}` declares a primary key twice")]
    DuplicatePrimaryKey(String),
    #[error("table `{0}` declares constraint `{1}` twice")]
    DuplicateConstraint(String, String),
    #[error("`{0}` refers to column `{1}`, which the table does not declare")]
    UnknownColumn(String, String),
    #[error("{0} needs at least one column")]
    NoColumns(&'static str),
    #[error("a foreign key lists {0} columns but references {1}")]
    KeyArity(usize, usize),
    #[error("`{0}` is not a backend; expected sqlite, postgres, mysql or mongodb")]
    UnknownBackend(String),
    #[error(
        "`{0}` is not a foreign key action; expected cascade, restrict, set_null, set_default or no_action"
    )]
    UnknownAction(String),
    #[error("`{0}` is not a valid document field path")]
    InvalidFieldPath(String),
    #[error(
        "`{0}` is not an object reference; expected kind:name with kind table, index, view, trigger, function, sequence, type or collection"
    )]
    InvalidObjectRef(String),
    #[error("{0} must not be empty")]
    Empty(&'static str),
    #[error(
        "declare constraints with add_primary_key, add_unique, add_foreign_key or add_check when altering a table"
    )]
    ConstraintInAlter,
}

/// A validated, portable database identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Identifier(String);

impl Identifier {
    /// Accepts 1 to 63 ASCII letters, digits or underscores, starting with a
    /// letter or underscore. Quoting is then never needed for safety.
    ///
    /// ```
    /// use migrater_schema::Identifier;
    /// assert!(Identifier::new("users").is_ok());
    /// assert!(Identifier::new("users; DROP TABLE x").is_err());
    /// ```
    pub fn new(raw: &str) -> Result<Self> {
        let mut bytes = raw.bytes();
        let head = bytes
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_');
        let tail = bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if head && tail && raw.len() <= MAX_BYTES {
            Ok(Self(raw.to_owned()))
        } else {
            Err(SchemaError::InvalidIdentifier(raw.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Validates a list of names.
pub(crate) fn identifiers(names: &[&str]) -> Result<Vec<Identifier>> {
    names.iter().map(|name| Identifier::new(name)).collect()
}
