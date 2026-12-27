//! `recover`: resolve interrupted journaled steps (§8).
use migrater::{Environment, MigrationState, RecoverAction, Result};

use super::Context;
use crate::args::RecoverArgs;
use crate::exit;
use crate::output::{Line, Outcome};

pub async fn run(
    context: &Context<'_>,
    args: &RecoverArgs,
    migration: Option<&str>,
    confirm: bool,
) -> Result<Outcome> {
    let database = context.database(confirm, false).await?;
    let registry = database.registry()?;
    let action = match (args.resume, args.mark_applied, args.mark_rolled_back) {
        (true, _, _) => Some(RecoverAction::Resume),
        (_, true, _) => Some(RecoverAction::MarkApplied),
        (_, _, true) => Some(RecoverAction::MarkRolledBack),
        _ => None,
    };
    let printer = &context.printer;
    let Some(action) = action else {
        let open: Vec<_> = database
            .status_with_steps(&registry)
            .await?
            .into_iter()
            .filter(|(row, _)| {
                matches!(
                    row.state,
                    MigrationState::Interrupted
                        | MigrationState::Failed
                        | MigrationState::Ambiguous
                )
            })
            .collect();
        // A fresh belongs to no migration, so the status does not show it.
        let reset = database.interrupted_fresh().await?;
        if open.is_empty() && !reset {
            printer.say("Nothing to recover.");
            return Ok(Outcome::default());
        }
        for (row, stopped) in &open {
            printer.say(&format!(
                "{} {} is {}{}",
                row.version,
                row.name,
                row.state.as_str(),
                stopped.map_or_else(String::new, |at| format!(": {at}"))
            ));
        }
        if reset {
            printer.say("migrate:fresh is interrupted: its tables are partly dropped");
            printer.say("Finish it: cargo db recover --resume --confirm");
            return Ok(Outcome {
                code: exit::RECOVERY_REQUIRED,
                steps: vec![Line {
                    name: "migrate:fresh".to_owned(),
                    state: MigrationState::Interrupted.as_str(),
                    duration_ms: None,
                    stopped: None,
                }],
                ..Outcome::default()
            });
        }
        printer.say("Inspect the database with `cargo db schema:inspect`, then run one of:");
        printer.say("  cargo db recover --resume                    run the remaining statements");
        printer
            .say("  cargo db recover --mark-applied --confirm    record the migration as finished");
        printer.say("  cargo db recover --mark-rolled-back --confirm  record it as not started");
        if database.config().connection.environment == Environment::Production {
            printer.say(&format!(
                "In production, name the migration you checked: --migration {}",
                open[0].0.name
            ));
        }
        return Ok(Outcome {
            code: exit::RECOVERY_REQUIRED,
            steps: open
                .iter()
                .map(|(row, stopped)| Line {
                    name: row.name.clone(),
                    state: row.state.as_str(),
                    duration_ms: None,
                    stopped: stopped.map(|at| (at.statement, at.kept)),
                })
                .collect(),
            ..Outcome::default()
        });
    };
    if action != RecoverAction::Resume {
        crate::guard::announce(printer, &database, "recover", None, &[]);
    }
    let resolved = match migration {
        Some(name) => database.recover_named(&registry, action, name).await?,
        None => database.recover(&registry, action).await?,
    };
    if resolved.is_empty() {
        printer.say("Nothing to recover.");
    }
    for line in &resolved {
        printer.say(&format!("Resolved {line}"));
    }
    Ok(Outcome {
        notes: resolved,
        ..Outcome::default()
    })
}
