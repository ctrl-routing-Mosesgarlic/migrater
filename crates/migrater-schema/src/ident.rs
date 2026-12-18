use std::fmt;

/// Longest name every supported server accepts without truncating it.
/// PostgreSQL truncates at 63 bytes, MySQL rejects above 64 characters.
const MAX_BYTES: usize = 63;

/// Building a schema is pure, so this is the only way a migration can fail.
pub type Result<T = (), E = SchemaError> = std::result::Result<T, E>;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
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
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Identifier(String);

impl Identifier {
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
