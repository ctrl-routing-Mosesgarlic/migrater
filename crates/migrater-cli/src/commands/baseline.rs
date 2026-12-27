//! `baseline`: adopt an existing database after a verified comparison.
use migrater::{Result, Version};

use super::Context;
use crate::output::{Line, Outcome};

pub async fn run(
    context: &Context<'_>,
    version: u64,
    accept_unverified: bool,
    named: Option<&str>,
    confirm: bool,
) -> Result<Outcome> {
    let version = Version::new(version)?;
    let database = context.database(confirm, false).await?;
    let registry = database.registry()?;
    crate::guard::announce(
        &context.printer,
        &database,
        "baseline",
        None,
        &[format!("history up to {version}")],
    );
    let adopted = database
        .adopt_database(&registry, version, accept_unverified, named)
        .await?;
    if !adopted.unverified.is_empty() {
        context.printer.warn(&format!(
            "warning: recorded on your word, not checked: {}",
            adopted.unverified.join(", ")
        ));
    }
    let names = adopted.names;
    context.printer.say(&format!(
        "Recorded {} migration(s) as applied in batch 1: {}",
        names.len(),
        names.join(", ")
    ));
    Ok(Outcome {
        batch: Some(1),
        steps: names
            .into_iter()
            .map(|name| Line {
                name,
                state: "applied",
                duration_ms: None,
                stopped: None,
            })
            .collect(),
        ..Outcome::default()
    })
}
