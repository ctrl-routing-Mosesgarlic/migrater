//! Test support for Migrater, with no dependency on Migrater itself (R3):
//! the suites in `tests/` combine these helpers with the facade.
pub mod contract;
pub mod crash;
pub mod fixtures;
pub mod fsdiff;
pub mod observe;
pub mod proxy;
pub mod services;

/// A destructive write needs the selected target's policy and this invocation's consent.
///
/// ```
/// use migrater_testkit::permits_destructive_write;
/// assert!(permits_destructive_write(Some("test"), true, true));
/// assert!(!permits_destructive_write(None, true, true));
/// assert!(!permits_destructive_write(Some("production"), true, true));
/// ```
pub fn permits_destructive_write(
    environment: Option<&str>,
    allowed: bool,
    confirmed: bool,
) -> bool {
    matches!(environment, Some("development" | "test" | "staging")) && allowed && confirmed
}
