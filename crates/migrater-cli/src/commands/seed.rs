//! `seed`: registered seeders in dependency order, recorded once each.
use migrater::{Database, Registry, Result, SeedOptions};

use super::Context;
use crate::output::{Line, Outcome};

pub async fn run(
    context: &Context<'_>,
    name: Option<String>,
    rerun: bool,
    dry_run: bool,
) -> Result<Outcome> {
    let database = context.database(false, false).await?;
    let registry = database.registry()?;
    if dry_run {
        let seeds = database.seeders()?;
        let report = migrater::seed_dry_run(&seeds, name.as_deref())?;
        context.printer.say(&format!(
            "Would run: {}",
            if report.is_empty() {
                "-".into()
            } else {
                report.join(", ")
            }
        ));
        context.printer.say("Nothing was written (dry run).");
        return Ok(Outcome {
            dry_run: true,
            steps: report
                .into_iter()
                .map(|name| Line {
                    name,
                    state: "pending",
                    duration_ms: None,
                    stopped: None,
                })
                .collect(),
            ..Outcome::default()
        });
    }
    execute(context, &database, &registry, name, rerun).await
}

pub async fn execute(
    context: &Context<'_>,
    database: &Database,
    registry: &Registry,
    only: Option<String>,
    rerun: bool,
) -> Result<Outcome> {
    let seeds = database.seeders()?;
    let options = SeedOptions {
        only,
        rerun,
        dry_run: false,
    };
    let report = database.seed(registry, &seeds, &options).await?;
    for name in &report.seeded {
        context.printer.say(&format!("Seeded {name}"));
    }
    for (name, reason) in &report.skipped {
        context.printer.say(&format!("Skipped {name}: {reason}"));
    }
    Ok(Outcome {
        steps: report
            .seeded
            .iter()
            .map(|name| Line {
                name: name.clone(),
                state: "applied",
                duration_ms: None,
                stopped: None,
            })
            .collect(),
        notes: report
            .skipped
            .iter()
            .map(|(name, reason)| format!("{name}: {reason}"))
            .collect(),
        ..Outcome::default()
    })
}
