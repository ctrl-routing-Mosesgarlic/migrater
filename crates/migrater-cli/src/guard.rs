//! Says what a destructive command is about to change before the guards in
//! R8 are checked (C6).
use migrater::{Database, Plan};

use crate::output::Printer;

pub fn announce(
    printer: &Printer,
    database: &Database,
    command: &str,
    plan: Option<&Plan>,
    extra: &[String],
) {
    let config = database.config();
    printer.warn(&format!(
        "{command} on {} (connection `{}`, environment {}{})",
        config.connection.redacted(),
        config.connection.name,
        config.connection.environment,
        if config.connection.environment_set {
            ""
        } else {
            ", unset so treated as production"
        }
    ));
    for object in extra {
        printer.warn(&format!("  affects {object}"));
    }
    if let Some(plan) = plan {
        for step in &plan.steps {
            printer.warn(&format!(
                "  affects migration {} ({})",
                step.name, step.version
            ));
        }
    }
}
