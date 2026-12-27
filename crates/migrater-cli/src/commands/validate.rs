//! `migrate:validate`: registry, graph and capabilities; with a connection,
//! history drift too. Drafts are warnings. Writes nothing (D1).
use migrater::{Database, Result};

use super::Context;
use crate::exit;
use crate::output::{Line, Outcome};

pub async fn run(context: &Context<'_>, offline: bool) -> Result<Outcome> {
    let database = if offline {
        // Reads no address, so none has to be set.
        Database::connect(context.config(false)?.offline()).await?
    } else {
        context.database(false, false).await?
    };
    let registry = database.registry()?;
    let driver = database.driver()?;
    let validation = migrater::validate(&registry, driver.as_ref(), offline).await?;
    let printer = &context.printer;
    let mut outcome = Outcome::default();
    for draft in &validation.drafts {
        printer.warn(&format!(
            "warning: `{draft}` is a draft and will not run until `draft = true` is removed"
        ));
        outcome.notes.push(format!("draft: {draft}"));
        outcome.steps.push(Line {
            name: draft.clone(),
            state: "draft",
            duration_ms: None,
            stopped: None,
        });
    }
    for warning in database.warnings(&registry)? {
        printer.warn(&format!("warning: {warning}"));
        outcome.notes.push(warning);
    }
    for row in &validation.drift {
        printer.warn(&format!(
            "{} {}: {}",
            row.version,
            row.name,
            row.state.as_str()
        ));
        outcome.steps.push(Line {
            name: row.name.clone(),
            state: row.state.as_str(),
            duration_ms: None,
            stopped: None,
        });
    }
    if validation.drift.is_empty() {
        printer.say(&format!(
            "{} migration(s) valid{}; order: {}",
            validation.ordered.len(),
            if offline {
                " (offline)"
            } else {
                " and in step with history"
            },
            if validation.ordered.is_empty() {
                "-".to_owned()
            } else {
                validation.ordered.join(" -> ")
            }
        ));
    } else {
        printer.warn("history drift found; run `cargo db migrate:status` for details");
        outcome.code = exit::REFUSED_PLAN;
    }
    Ok(outcome)
}
