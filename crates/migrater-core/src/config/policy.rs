use std::time::Duration;

use super::ResolvedConfig;
use crate::{Environment, LockPolicy, Result, guard};

/// Safeguards and waits derived from a resolved configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionPolicy {
    pub lock: LockPolicy,
    pub allow_out_of_order: bool,
    pub environment: Environment,
    pub allow_destructive: bool,
    /// `--confirm` on the command line.
    pub confirmed: bool,
    /// PostgreSQL `SET LOCAL lock_timeout` for transactional steps (D11).
    pub statement_lock_timeout: Duration,
}

impl Default for ExecutionPolicy {
    fn default() -> Self {
        Self {
            lock: LockPolicy::default(),
            allow_out_of_order: false,
            environment: Environment::Production,
            allow_destructive: false,
            confirmed: false,
            statement_lock_timeout: Duration::from_secs(5),
        }
    }
}

impl ExecutionPolicy {
    pub fn from_config(config: &ResolvedConfig) -> Self {
        let connection = &config.connection;
        Self {
            lock: LockPolicy {
                wait: connection.lock_wait,
                ..LockPolicy::default()
            },
            allow_out_of_order: config.allow_out_of_order,
            environment: connection.environment,
            allow_destructive: connection.allow_destructive,
            confirmed: false,
            statement_lock_timeout: connection
                .statement_lock_timeout
                .unwrap_or(Duration::from_secs(5)),
        }
    }

    /// Records `--confirm`.
    #[must_use]
    pub fn confirmed(mut self, confirmed: bool) -> Self {
        self.confirmed = confirmed;
        self
    }

    /// Applies the three guards of R8 to a destructive command.
    pub fn check_destructive(&self, command: &str) -> Result<()> {
        guard::destructive(
            command,
            self.confirmed,
            self.allow_destructive,
            self.environment,
        )
    }
}
