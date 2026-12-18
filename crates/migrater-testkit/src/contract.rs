//! The contract every driver must pass, rule by rule. The suite in
//! `tests/services.rs` names a case for each rule and checks this table
//! covers every one.

/// Database rules (`docs/migrater-build-rules.md`, Part 3) and the case
/// that proves each on every backend.
pub const CASES: &[(&str, &str)] = &[
    ("D1", "reads_create_nothing"),
    ("D2", "the_session_is_closed_before_reporting"),
    ("D3", "competing_runners_apply_once"),
    ("D9", "an_interrupted_statement_blocks_until_recover"),
    ("D15", "the_lock_is_free_after_a_failure"),
    ("D17", "fresh_drops_only_managed_objects"),
    ("D18", "rollback_refuses_unsafe_plans"),
    ("D20", "failures_are_classified"),
];

/// The case names, for coverage checks.
pub fn names() -> impl Iterator<Item = &'static str> {
    CASES.iter().map(|(_, name)| *name)
}
