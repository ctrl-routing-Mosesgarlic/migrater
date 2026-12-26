//! Migrating on start-up, from inside an application.
use migrater_core::{Error, ExecutionReport, Registry, ResolvedConfig, Result};

use crate::Database;

/// Applies every pending migration in `registry` and returns the report.
/// The run takes its own dedicated connection, never one from the
/// application's pool, and closes it before returning (D2).
///
/// ```no_run
/// # async fn start() -> migrater::Result<()> {
/// let config = migrater::ResolvedConfig::sqlite("shop", "var/app.db")?;
/// let report = migrater::embedded(config, migrater::register_migrations![]).await?;
/// # let _ = report; Ok(()) }
/// ```
pub async fn embedded(config: ResolvedConfig, registry: Registry) -> Result<ExecutionReport> {
    let database = Database::connect(config).await?;
    let ignored = database.files_not_in(&registry);
    if !ignored.is_empty() {
        tracing::warn!(
            folder = %database.config().migrations.display(),
            files = ignored.len(),
            "these migration files are not in the registry and were not applied; use embedded_files to apply them"
        );
    }
    database.migrate(&registry).await
}

/// Applies every pending file in the project's migrations folder, as
/// `cargo db migrate` does. A folder without migrations is an error, so a
/// deployment that forgot the files does not start on an empty database.
///
/// ```no_run
/// # async fn start() -> migrater::Result<()> {
/// let config = migrater::ResolvedConfig::load(&migrater::Overrides::default())?;
/// let report = migrater::embedded_files(config).await?;
/// # let _ = report; Ok(()) }
/// ```
///
/// To have the files inside the program instead, build a registry of them:
///
/// ```
/// let mut registry = migrater::Registry::default();
/// for (version, name, up, down) in [(
///     20261226000100,
///     "create_users",
///     // include_str!("../database/migrations/20261226000100_create_users.up.sql")
///     "CREATE TABLE users (id BIGINT PRIMARY KEY);",
///     "DROP TABLE users;",
/// )] {
///     registry = registry.with(migrater::parse_sql_pair(version, name, up, Some(down))?);
/// }
/// assert_eq!(registry.len(), 1);
/// # Ok::<(), migrater::Error>(())
/// ```
pub async fn embedded_files(config: ResolvedConfig) -> Result<ExecutionReport> {
    let database = Database::connect(config).await?;
    let registry = database.registry()?;
    if registry.is_empty() {
        return Err(Error::Configuration(format!(
            "there are no migrations in {}",
            database.config().migrations.display()
        )));
    }
    database.migrate(&registry).await
}
