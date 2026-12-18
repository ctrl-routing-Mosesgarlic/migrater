//! Safeguards for destructive commands (R8).
use std::fmt;
use std::str::FromStr;

use crate::{Error, Result};

/// The environment a connection belongs to. Unset counts as production.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Environment {
    Development,
    Test,
    Staging,
    #[default]
    Production,
}

impl Environment {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Development => "development",
            Self::Test => "test",
            Self::Staging => "staging",
            Self::Production => "production",
        }
    }
}

impl fmt::Display for Environment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Environment {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self> {
        [
            Self::Development,
            Self::Test,
            Self::Staging,
            Self::Production,
        ]
        .into_iter()
        .find(|env| env.as_str() == value)
        .ok_or_else(|| {
            Error::Configuration(format!(
                "`{value}` is not an environment; expected development, test, staging or production"
            ))
        })
    }
}

/// Checks the three guards of a destructive command, in the order a person
/// fixes them.
pub fn destructive(
    command: &str,
    confirmed: bool,
    allow_destructive: bool,
    environment: Environment,
) -> Result<()> {
    if environment == Environment::Production {
        return Err(Error::Refused(format!(
            "{command} refused: the connection's environment is production (an unset environment counts as production); set `environment` to development, test or staging in migrater.toml"
        )));
    }
    if !allow_destructive {
        return Err(Error::Refused(format!(
            "{command} refused: the connection does not set `allow_destructive = true`"
        )));
    }
    if !confirmed {
        return Err(Error::Refused(format!(
            "{command} refused: pass --confirm to run it"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_guard_must_pass() {
        assert!(destructive("migrate:fresh", true, true, Environment::Development).is_ok());
        for (confirm, allow, env) in [
            (false, true, Environment::Development),
            (true, false, Environment::Test),
            (true, true, Environment::Production),
            (true, true, Environment::default()),
        ] {
            let error = destructive("migrate:fresh", confirm, allow, env).unwrap_err();
            assert_eq!(error.kind(), crate::FailureKind::Refused);
        }
    }
}
