//! `cargo db`: the one command (C1). It parses arguments, resolves the
//! project through core's pipeline and calls the facade; it holds no
//! database logic (C5). Exit codes come from `contracts/exit-codes.toml`.
mod args;
mod commands;
pub mod exit;
mod generate;
mod guard;
mod launcher;
mod output;
mod overrides;

use std::ffi::OsString;
use std::process::ExitCode;
use std::sync::Arc;

pub use args::{Cli, Command, parse};
use commands::Context;
use output::{Outcome, Printer};

/// Runs `cargo db` with these arguments and returns the process exit code.
pub fn run(args: impl IntoIterator<Item = OsString>) -> ExitCode {
    let cli = match parse(args) {
        Ok(cli) => cli,
        Err(error) => {
            let _ = error.print();
            return ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(exit::USAGE));
        }
    };
    let printer = Printer::new(cli.global.output == args::Output::Json, cli.global.no_color);
    if cli.global.verbose {
        let _ = tracing_subscriber::fmt()
            .with_writer(std::io::stderr)
            .with_max_level(tracing::Level::DEBUG)
            .with_target(false)
            .try_init();
    }
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            printer.warn(&format!("error: cannot start the async runtime: {error}"));
            return ExitCode::from(exit::EXECUTION_FAILED);
        }
    };
    let context = Context {
        global: &cli.global,
        printer,
        cancel: migrater::CancelToken::default(),
        observer: cli
            .global
            .verbose
            .then(|| Arc::new(migrater::TracingObserver) as Arc<dyn migrater::MigrationObserver>),
    };
    let cancel = context.cancel.clone();
    let result = runtime.block_on(async {
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                cancel.cancel();
            }
        });
        dispatch(&context, &cli.command).await
    });
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(error) => {
            report_error(&printer, &error);
            Outcome {
                code: exit::code(error.kind()),
                dry_run: cli.command.dry_run(),
                error: Some(migrater::runner::failure(&error)),
                ..Outcome::default()
            }
        }
    };
    if printer.json {
        printer.document(&output::json::document(cli.command.name(), &outcome));
    }
    ExitCode::from(outcome.code)
}

async fn dispatch(context: &Context<'_>, command: &Command) -> migrater::Result<Outcome> {
    if command.delegated()
        && let Ok(config) = context.config(false)
        && config.runner.is_some()
    {
        let outcome = launcher::launch(&config, command.name(), &command.arguments())?;
        // The runner has already explained a failure on stderr.
        let succeeded = outcome.code == 0;
        if succeeded && outcome.steps.is_empty() {
            context.printer.say("Nothing to do.");
        }
        for step in &outcome.steps {
            let duration = step
                .duration_ms
                .map_or_else(String::new, |ms| format!(" ({ms} ms)"));
            context.printer.say(&format!(
                "  {} {}{duration}{}",
                context.printer.state(step.state),
                step.name,
                step.stopped
                    .map_or_else(String::new, |(statement, kept)| format!(
                        "  (at statement {statement}; {kept} before it kept)"
                    ))
            ));
        }
        for note in outcome.notes.iter().filter(|_| succeeded) {
            context.printer.say(note);
        }
        return Ok(outcome);
    }
    match command {
        Command::Init { backend, format } => commands::init::run(context, *backend, *format),
        Command::MakeMigration { name, format } => {
            commands::make::migration(context, name, *format)
        }
        Command::MakeSeeder { name, format } => commands::make::seeder(context, name, *format),
        Command::Validate { offline } => commands::validate::run(context, *offline).await,
        Command::Status => commands::status::run(context).await,
        Command::Migrate {
            preview,
            seed,
            allow_out_of_order,
        } => commands::migrate::run(context, preview.dry_run, *seed, *allow_out_of_order).await,
        Command::Rollback {
            steps,
            preview,
            confirm,
        } => commands::rollback::rollback(context, *steps, preview.dry_run, confirm.confirm).await,
        Command::Refresh {
            seed,
            preview,
            confirm,
        } => commands::rollback::refresh(context, *seed, preview.dry_run, confirm.confirm).await,
        Command::Fresh {
            seed,
            preview,
            confirm,
        } => commands::fresh::run(context, *seed, preview.dry_run, confirm.confirm).await,
        Command::Recover {
            action,
            migration,
            confirm,
        } => commands::recover::run(context, action, migration.as_deref(), confirm.confirm).await,
        Command::Baseline {
            version,
            accept_unverified,
            database,
            confirm,
        } => {
            commands::baseline::run(
                context,
                *version,
                *accept_unverified,
                database.as_deref(),
                confirm.confirm,
            )
            .await
        }
        Command::Inspect => commands::inspect::run(context).await,
        Command::Debug => commands::debug::run(context).await,
        Command::Seed {
            name,
            rerun,
            preview,
        } => commands::seed::run(context, name.clone(), *rerun, preview.dry_run).await,
    }
}

/// `error: ...` on stderr, with the cause chain and what to do next.
fn report_error(printer: &Printer, error: &migrater::Error) {
    for (index, line) in error.explain().iter().enumerate() {
        printer.warn(&format!(
            "{}{line}",
            if index == 0 { "error: " } else { "  " }
        ));
    }
    let hint = match error.kind() {
        _ if matches!(error, migrater::Error::StalePlan) => Some(
            "another run changed the history first; look at `cargo db migrate:status` before you run the command again",
        ),
        migrater::FailureKind::Contention => {
            Some("another run is migrating this database; wait for it, then run the command again")
        }
        migrater::FailureKind::RecoveryRequired | migrater::FailureKind::AmbiguousOutcome => {
            Some("run `cargo db recover` to see the interrupted step and how to resolve it")
        }
        migrater::FailureKind::ReadRefused => {
            Some("nothing was read or written; try again when the database is idle")
        }
        migrater::FailureKind::Configuration => {
            Some("check migrater.toml, --config and --connection")
        }
        _ => None,
    };
    if let Some(hint) = hint {
        printer.warn(&format!("hint: {hint}"));
    }
}
