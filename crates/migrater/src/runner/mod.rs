//! The project-local native runner (§10.4, `contracts/runner-protocol.v1.md`).
//! A runner's `main` is one line:
//!
//! ```no_run
//! fn main() -> std::process::ExitCode {
//!     migrater::runner::main(migrater::register_migrations![])
//! }
//! ```
mod args;
pub mod exit;
mod frames;

use std::io::{BufRead, Write};
use std::process::ExitCode;

use serde_json::{Value, json};

pub use args::{COMMANDS, Invocation, parse};
use frames::Line;
pub use frames::failure;

use crate::{
    Database, DirectorySource, Error, MigrationState, Overrides, Registry, ResolvedConfig, Result,
    SeedOptions, Source, Version,
};

const DEPTH: &str = "MIGRATER_RUNNER_DEPTH";
const PROTOCOL: &str = "MIGRATER_RUNNER_PROTOCOL";

/// What a command produced.
struct Done {
    code: u8,
    dry_run: bool,
    batch: Option<i64>,
    steps: Vec<Line>,
    notes: Vec<String>,
    error: Option<Value>,
}

fn say(text: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{text}");
}

/// Runs the runner: the protocol when started by `cargo db`, or a command
/// from its own arguments when started directly.
pub fn main(native: Registry) -> ExitCode {
    let protocol = match std::env::var(DEPTH) {
        Err(std::env::VarError::NotPresent) => false,
        Ok(depth) if depth == "1" => true,
        _ => {
            say(
                "error: MIGRATER_RUNNER_DEPTH must be unset or 1; a runner never starts another runner",
            );
            return ExitCode::from(exit::CONFIGURATION);
        }
    };
    if protocol {
        child(native)
    } else {
        direct(native)
    }
}

fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

/// Started by a person: `migrater-runner migrate --dry-run`.
fn direct(native: Registry) -> ExitCode {
    let mut argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.is_empty() {
        say(&format!(
            "usage: <runner> <command> [flags]; commands: {}",
            COMMANDS.join(", ")
        ));
        return ExitCode::from(exit::USAGE);
    }
    let command = argv.remove(0);
    let invocation = match parse(&command, &argv) {
        Ok(invocation) => invocation,
        Err(message) => {
            say(&format!("error: {message}"));
            return ExitCode::from(exit::USAGE);
        }
    };
    let json = invocation.json;
    let done = match runtime() {
        Ok(rt) => rt.block_on(run(&invocation, native)),
        Err(error) => Err(Error::Configuration(format!(
            "cannot start the async runtime: {error}"
        ))),
    };
    let done = finish(done);
    if json {
        frames::emit(&frames::report(
            &command,
            done.code,
            done.dry_run,
            done.batch,
            &done.steps,
            &done.notes,
            done.error.as_ref(),
        ));
    } else {
        for step in &done.steps {
            say(&format!("{} {}", step.state, step.name));
        }
        for note in &done.notes {
            say(note);
        }
    }
    ExitCode::from(done.code)
}

/// Started by `cargo db`: one request line in, frames out.
fn child(native: Registry) -> ExitCode {
    frames::emit(&json!({ "type": "hello", "protocol": 1 }));
    if std::env::var(PROTOCOL).as_deref() != Ok("1") {
        return fail(
            "runner",
            "this runner speaks protocol 1; the launcher asked for another; upgrade migrater in the runner crate",
        );
    }
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).is_err() {
        return fail("runner", "no request arrived on stdin");
    }
    let request: Value = match serde_json::from_str(&line) {
        Ok(request) => request,
        Err(error) => return fail("runner", &format!("the request is not JSON: {error}")),
    };
    if request["protocol"] != json!(1) {
        return fail(
            "runner",
            "the request is not protocol 1; upgrade the runner's migrater dependency",
        );
    }
    let command = request["command"].as_str().unwrap_or_default().to_owned();
    let mut arguments: Vec<String> = request["arguments"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|a| a.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    if let Some(connection) = request["connection"].as_str() {
        arguments.extend(["--connection".to_owned(), connection.to_owned()]);
    }
    let invocation = match parse(&command, &arguments) {
        Ok(invocation) => invocation,
        Err(message) => return fail(&command, &message),
    };
    let done = match runtime() {
        Ok(rt) => rt.block_on(run(&invocation, native)),
        Err(error) => Err(Error::Configuration(format!(
            "cannot start the async runtime: {error}"
        ))),
    };
    let done = finish(done);
    frames::emit(&json!({ "type": "plan", "count": done.steps.len() }));
    for index in 1..=done.steps.len() {
        frames::emit(&json!({ "type": "step", "index": index }));
    }
    let kind = if done.code == exit::OK {
        "report"
    } else {
        "error"
    };
    frames::emit(&json!({
        "type": kind,
        "report": frames::report(&command, done.code, done.dry_run, done.batch, &done.steps, &done.notes, done.error.as_ref()),
    }));
    ExitCode::from(done.code)
}

fn fail(command: &str, message: &str) -> ExitCode {
    say(&format!("error: {message}"));
    frames::emit(&json!({
        "type": "error",
        "report": frames::report(command, exit::CONFIGURATION, false, None, &[], &[message.to_owned()], Some(&failure(&Error::Configuration(message.to_owned())))),
    }));
    ExitCode::from(exit::CONFIGURATION)
}

fn finish(result: Result<Done>) -> Done {
    result.unwrap_or_else(|error| {
        let lines = error.explain();
        for (index, line) in lines.iter().enumerate() {
            say(&format!(
                "{}{line}",
                if index == 0 { "error: " } else { "  " }
            ));
        }
        Done {
            code: exit::code(error.kind()),
            dry_run: false,
            batch: None,
            steps: Vec::new(),
            notes: lines,
            error: Some(failure(&error)),
        }
    })
}

fn lines(steps: &[crate::StepReport]) -> Vec<Line> {
    steps
        .iter()
        .map(|step| Line {
            name: step.name.clone(),
            state: step.state.as_str(),
            duration_ms: step.duration_ms,
            stopped: None,
        })
        .collect()
}

/// Runs one command with the native migrations plus the project's files.
async fn run(invocation: &Invocation, native: Registry) -> Result<Done> {
    let overrides = Overrides {
        config: invocation.config.as_ref().map(Into::into),
        connection: invocation.connection.clone(),
        allow_out_of_order: invocation.allow_out_of_order,
        ..Overrides::default()
    };
    let mut config = ResolvedConfig::load(&overrides)?;
    if invocation.offline {
        config = config.offline();
    }
    let files = DirectorySource::new(&config.migrations).load()?;
    let registry = native.merge(files);
    let confirm = invocation.confirm;
    let database = Database::connect(config)
        .await?
        .with_context(|mut context| {
            context.policy = context.policy.confirmed(confirm);
            context
        });
    let done = |steps: Vec<Line>| Done {
        code: exit::OK,
        dry_run: invocation.dry_run,
        batch: None,
        steps,
        notes: Vec::new(),
        error: None,
    };
    match invocation.command.as_str() {
        "migrate:validate" => {
            let driver = database.driver()?;
            let validation =
                crate::validate(&registry, driver.as_ref(), invocation.offline).await?;
            let mut result = done(
                validation
                    .drafts
                    .iter()
                    .map(|name| Line {
                        name: name.clone(),
                        state: "draft",
                        duration_ms: None,
                        stopped: None,
                    })
                    .collect(),
            );
            for warning in database.warnings(&registry)? {
                say(&format!("warning: {warning}"));
                result.notes.push(warning);
            }
            for row in &validation.drift {
                result.steps.push(Line {
                    name: row.name.clone(),
                    state: row.state.as_str(),
                    duration_ms: None,
                    stopped: None,
                });
            }
            if !validation.drift.is_empty() {
                result.code = exit::REFUSED_PLAN;
            }
            Ok(result)
        }
        "migrate:status" | "debug-migrations" => {
            let rows = database.status_with_steps(&registry).await?;
            Ok(done(
                rows.iter()
                    .map(|(row, stopped)| Line {
                        name: row.name.clone(),
                        state: row.state.as_str(),
                        duration_ms: None,
                        stopped: stopped.map(|at| (at.statement, at.kept)),
                    })
                    .collect(),
            ))
        }
        "migrate" | "migrate:rollback" | "migrate:refresh" | "migrate:fresh" => {
            let report = if invocation.command == "migrate" && !invocation.dry_run {
                database.migrate(&registry).await?
            } else {
                if !invocation.dry_run {
                    database.prepare_to_write().await?;
                }
                let validated = database.migrator(registry.clone()).await?.validate()?;
                let planned = match invocation.command.as_str() {
                    "migrate" => validated.plan()?,
                    "migrate:rollback" => validated.plan_rollback(invocation.steps.unwrap_or(1))?,
                    "migrate:refresh" => validated.plan_refresh()?,
                    _ => validated.plan_fresh().await?,
                };
                if invocation.dry_run {
                    planned.dry_run()?
                } else {
                    planned.execute().await?
                }
            };
            let mut result = done(lines(&report.steps));
            result.batch = report.batch;
            if invocation.seed && !invocation.dry_run {
                let seeds = database.seeders()?;
                let seeded = database
                    .seed(&registry, &seeds, &SeedOptions::default())
                    .await?;
                result
                    .steps
                    .extend(seeded.seeded.into_iter().map(|name| Line {
                        name,
                        state: "applied",
                        duration_ms: None,
                        stopped: None,
                    }));
            }
            Ok(result)
        }
        "recover" => {
            let Some(action) = invocation.recover else {
                let open: Vec<Line> = database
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
                    .map(|(row, stopped)| Line {
                        name: row.name,
                        state: row.state.as_str(),
                        duration_ms: None,
                        stopped: stopped.map(|at| (at.statement, at.kept)),
                    })
                    .collect();
                let mut result = done(open);
                if database.interrupted_fresh().await? {
                    result.steps.push(Line {
                        name: "migrate:fresh".to_owned(),
                        state: MigrationState::Interrupted.as_str(),
                        duration_ms: None,
                        stopped: None,
                    });
                }
                if !result.steps.is_empty() {
                    result.code = exit::RECOVERY_REQUIRED;
                    result.notes.push(
                        "run recover with --resume, --mark-applied or --mark-rolled-back".into(),
                    );
                }
                return Ok(result);
            };
            let resolved = match &invocation.migration {
                Some(name) => database.recover_named(&registry, action, name).await?,
                None => database.recover(&registry, action).await?,
            };
            let mut result = done(Vec::new());
            result.notes = resolved;
            Ok(result)
        }
        "baseline" => {
            let version = Version::new(
                invocation
                    .version
                    .ok_or_else(|| Error::Baseline("baseline needs --version".into()))?,
            )?;
            let names = database
                .adopt_database(
                    &registry,
                    version,
                    invocation.accept_unverified,
                    invocation.database.as_deref(),
                )
                .await?
                .names;
            Ok(done(
                names
                    .into_iter()
                    .map(|name| Line {
                        name,
                        state: "applied",
                        duration_ms: None,
                        stopped: None,
                    })
                    .collect(),
            ))
        }
        "seed" => {
            let seeds = database.seeders()?;
            let options = SeedOptions {
                only: invocation.name.clone(),
                rerun: invocation.rerun,
                dry_run: invocation.dry_run,
            };
            let report = database.seed(&registry, &seeds, &options).await?;
            let mut result = done(
                report
                    .seeded
                    .into_iter()
                    .map(|name| Line {
                        name,
                        state: "applied",
                        duration_ms: None,
                        stopped: None,
                    })
                    .collect(),
            );
            result.notes = report
                .skipped
                .into_iter()
                .map(|(name, why)| format!("{name}: {why}"))
                .collect();
            Ok(result)
        }
        other => Err(Error::Configuration(format!(
            "the runner has no command `{other}`"
        ))),
    }
}
