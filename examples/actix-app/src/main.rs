//! Migrates on start-up with the embedded API, then serves `/health`.
use std::io::Write;

use actix_web::{App, HttpServer, web};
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

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    let config = migrater::ResolvedConfig::sqlite("actix_app", "var/app.db")
        .map_err(std::io::Error::other)?;
    let report = migrater::embedded(config, register_migrations![CreateVisits])
        .await
        .map_err(std::io::Error::other)?;
    writeln!(
        std::io::stderr(),
        "migrated: {} applied",
        report.applied.len()
    )?;
    HttpServer::new(|| App::new().route("/health", web::get().to(|| async { "ok" })))
        .bind(("127.0.0.1", 3001))?
        .run()
        .await
}
