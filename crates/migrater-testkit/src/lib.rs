//! Reference decisions for the contract suite. These helpers have no database access.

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
