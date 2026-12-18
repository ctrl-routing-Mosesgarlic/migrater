use std::fmt;

use crate::{Error, Result};

/// A migration or seeder name: `[a-z][a-z0-9_]{0,62}`, unique per project.
/// It starts with a letter, so a reference is either a name or a version.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(String);

impl Name {
    /// ```
    /// use migrater_core::Name;
    /// assert!(Name::new("create_users").is_ok());
    /// assert!(Name::new("CreateUsers").is_err());
    /// assert!(Name::new("1st").is_err());
    /// ```
    pub fn new(raw: &str) -> Result<Self> {
        if Self::is_valid(raw) {
            Ok(Self(raw.to_owned()))
        } else {
            Err(Error::InvalidName(raw.to_owned()))
        }
    }

    pub fn is_valid(raw: &str) -> bool {
        let mut bytes = raw.bytes();
        bytes.next().is_some_and(|b| b.is_ascii_lowercase())
            && raw.len() <= 63
            && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
