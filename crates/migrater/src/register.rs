/// Lists migrations at compile time. Declaration order does not matter,
/// because the planner sorts.
///
/// ```
/// let registry: migrater::Registry = migrater::register_migrations![];
/// assert!(registry.is_empty());
/// ```
#[macro_export]
macro_rules! register_migrations {
    ($($migration:expr),* $(,)?) => {
        $crate::Registry::default()$(.with($migration))*
    };
}
