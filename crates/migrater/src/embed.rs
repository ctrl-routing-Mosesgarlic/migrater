//! Migrating on start-up, from inside an application.
use migrater_core::{ExecutionReport, Registry, ResolvedConfig, Result};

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
    database.prepare_to_write().await?;
    database
        .migrator(registry)
        .await?
        .validate()?
        .plan()?
        .execute()
        .await
}
