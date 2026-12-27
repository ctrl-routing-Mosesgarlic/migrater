//! `debug-migrations`: discovery, ordering, capabilities and history,
//! redacted. Writes nothing.
use migrater::{Capability, Result};

use super::Context;
use crate::output::{Line, Outcome};

pub async fn run(context: &Context<'_>) -> Result<Outcome> {
    let database = context.database(false, false).await?;
    let config = database.config();
    let printer = &context.printer;
    let mut notes = vec![
        format!(
            "config: {}",
            config
                .file
                .as_ref()
                .map_or_else(|| "(in code)".into(), |p| p.display().to_string())
        ),
        format!("project: {}", config.project),
        format!(
            "connection: {} ({})",
            config.connection.name, config.connection.backend
        ),
        format!("target: {}", config.connection.redacted()),
        format!(
            "environment: {}{}",
            config.connection.environment,
            if config.connection.environment_set {
                ""
            } else {
                " (unset)"
            }
        ),
        format!("migrations: {}", config.migrations.display()),
        format!("seeders: {}", config.seeders.display()),
        format!("lock wait: {} ms", config.connection.lock_wait.as_millis()),
    ];
    let registry = database.registry()?;
    let driver = database.driver()?;
    let validation = migrater::validate(&registry, driver.as_ref(), true).await;
    match &validation {
        Ok(validation) => {
            notes.push(format!("order: {}", validation.ordered.join(" -> ")));
            if !validation.drafts.is_empty() {
                notes.push(format!("drafts: {}", validation.drafts.join(", ")));
            }
        }
        Err(error) => notes.push(format!("invalid: {error}")),
    }
    let planned = database.migrator(registry.clone()).await;
    if let Ok(Ok(validated)) = planned.map(migrater::Migrator::validate)
        && let Ok(plan) = validated.plan()
    {
        for step in &plan.preview().steps {
            let modes: Vec<String> = step
                .operations
                .iter()
                .map(|op| match driver.capability(op) {
                    Capability::Transactional => format!("{} in a transaction", op.kind()),
                    Capability::OutsideTransaction => format!("{} journaled", op.kind()),
                    Capability::Skip => format!("{} skipped here", op.kind()),
                    Capability::Unsupported(why) => format!("{} unsupported: {why}", op.kind()),
                    _ => format!("{} unknown", op.kind()),
                })
                .collect();
            notes.push(format!(
                "pending {} [{}]: {}",
                step.name,
                step.transaction.as_str(),
                modes.join("; ")
            ));
        }
    }
    let rows = database.status(&registry).await?;
    for note in &notes {
        printer.say(note);
    }
    for row in &rows {
        printer.say(&format!(
            "history {} {} {}",
            row.version,
            row.name,
            row.state.as_str()
        ));
    }
    Ok(Outcome {
        notes,
        steps: rows
            .iter()
            .map(|row| Line {
                name: row.name.clone(),
                state: row.state.as_str(),
                duration_ms: None,
                stopped: None,
            })
            .collect(),
        ..Outcome::default()
    })
}
