//! Migrates on start-up with the embedded API, then serves `/health`.
//! The migration takes its own dedicated connection and closes it before
//! the server starts (D2).
use std::io::Write;

use axum::Router;
use axum::routing::get;
use migrater::prelude::*;

#[derive(Migration)]
#[migration(version = 20261217000100)]
pub struct CreateVisits;

impl Change for CreateVisits {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table("visits", |table| {
            table.id();
            table.timestamps();
        })
    }

    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("visits")
    }
}

#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let config = migrater::ResolvedConfig::sqlite("axum_app", "var/app.db")?;
    let report = migrater::embedded(config, register_migrations![CreateVisits]).await?;
    writeln!(
        std::io::stderr(),
        "migrated: {} applied",
        report.applied.len()
    )?;
    let app = Router::new().route("/health", get(|| async { "ok" }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    axum::serve(listener, app).await?;
    Ok(())
}
