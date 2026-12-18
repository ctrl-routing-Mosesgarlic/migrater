//! What a run points at: the backend, the redacted connection and the
//! project whose rows it reads and writes.
use std::fmt;

use migrater_schema::Backend;

use crate::{RedactedTarget, ResolvedConfig};

/// The only form of a connection a run carries around for display (R8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub backend: Backend,
    pub connection: String,
    pub redacted: RedactedTarget,
    pub project: String,
}

impl Target {
    pub fn of(config: &ResolvedConfig) -> Self {
        Self {
            backend: config.connection.backend,
            connection: config.connection.name.clone(),
            redacted: config.connection.redacted(),
            project: config.project.clone(),
        }
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} (project `{}`, connection `{}`)",
            self.redacted, self.project, self.connection
        )
    }
}
