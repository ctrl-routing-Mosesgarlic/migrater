//! Naming for independent observers: tests read the database through their
//! own connection, never through the run's session.

/// Migrater's own tables and collections, which observers usually ignore.
pub fn is_bookkeeping(name: &str) -> bool {
    name.starts_with("_migrater_")
}

/// A database or project name unique to one test, so suites can share a
/// server: `prefix_<process id>_<counter>`.
pub fn unique(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    format!(
        "{prefix}_{}_{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}
