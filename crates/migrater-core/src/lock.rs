//! How long to wait for another run, and how often to look.
use std::time::Duration;

/// Waiters poll; they never block (D8, D13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockPolicy {
    pub wait: Duration,
    pub poll: Duration,
    /// How long a lease lives before another run may take it over.
    pub lease: Duration,
}

impl Default for LockPolicy {
    fn default() -> Self {
        Self {
            wait: Duration::from_secs(10),
            poll: Duration::from_millis(250),
            lease: Duration::from_secs(60),
        }
    }
}

/// What taking the lock cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LockOutcome {
    pub waited: Duration,
}
