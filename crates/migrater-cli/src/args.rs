//! Argument parsing for the one command, `cargo db` (C1, C3).
use std::ffi::OsString;
use std::path::PathBuf;

use clap::error::{ContextKind, ContextValue};
use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};

#[derive(Debug, Parser, PartialEq, Eq)]
#[command(
    name = "cargo-db",
    bin_name = "cargo db",
    version,
    about = "Database migrations for any project",
    propagate_version = true
)]
pub struct Cli {
    #[command(flatten)]
    pub global: Global,
    #[command(subcommand)]
    pub command: Command,
}

/// Flags every command accepts.
#[derive(Debug, Args, PartialEq, Eq)]
pub struct Global {
    /// Use this configuration file instead of discovering migrater.toml.
    #[arg(long, global = true, value_name = "PATH")]
    pub config: Option<PathBuf>,
    /// Use this named connection instead of default_connection.
    #[arg(long, global = true, value_name = "NAME")]
    pub connection: Option<String>,
    /// Read migrations from this directory.
    #[arg(long, global = true, value_name = "DIR")]
    pub path: Option<PathBuf>,
    /// The shape of what the command prints.
    #[arg(long, global = true, value_enum, default_value_t = Output::Human)]
    pub output: Output,
    /// Print error causes and progress events.
    #[arg(long, global = true)]
    pub verbose: bool,
    /// How long to wait for another run's lock, such as 30s or 500ms.
    #[arg(long, global = true, value_name = "DURATION", value_parser = duration)]
    pub lock_wait: Option<std::time::Duration>,
    /// Never print colour codes (also honoured: NO_COLOR).
    #[arg(long, global = true)]
    pub no_color: bool,
}

fn duration(raw: &str) -> Result<std::time::Duration, String> {
    migrater::config_duration(raw).map_err(|error| error.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Output {
    Human,
    Json,
}

/// The format of files written by `init` and `make:*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    Toml,
    Sql,
    Rust,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum BackendArg {
    Sqlite,
    Postgres,
    Mysql,
    Mongodb,
}

#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum Command {
    /// Write migrater.toml and the migrations and seeders directories.
    Init {
        #[arg(long, value_enum, default_value_t = BackendArg::Sqlite)]
        backend: BackendArg,
        #[arg(long, value_enum, default_value_t = Format::Toml)]
        format: Format,
    },
    /// Write a draft migration with a unique UTC version.
    #[command(name = "make:migration")]
    MakeMigration {
        name: String,
        #[arg(long, value_enum)]
        format: Option<Format>,
    },
    /// Write a draft seeder.
    #[command(name = "make:seeder")]
    MakeSeeder {
        name: String,
        #[arg(long, value_enum)]
        format: Option<Format>,
    },
    /// Check migrations, their graph and capabilities, and history drift.
    #[command(name = "migrate:validate")]
    Validate {
        /// Do not read the database.
        #[arg(long)]
        offline: bool,
    },
    /// Show every migration's state. Writes nothing.
    #[command(name = "migrate:status")]
    Status,
    /// Apply pending migrations as one batch.
    Migrate {
        #[command(flatten)]
        preview: Preview,
        /// Run the seeders after migrating.
        #[arg(long)]
        seed: bool,
        /// Apply pending migrations older than the newest applied one.
        #[arg(long)]
        allow_out_of_order: bool,
    },
    /// Undo the latest batches.
    #[command(name = "migrate:rollback")]
    Rollback {
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
        steps: u32,
        #[command(flatten)]
        preview: Preview,
        #[command(flatten)]
        confirm: Confirm,
    },
    /// Undo every batch, then apply everything again.
    #[command(name = "migrate:refresh")]
    Refresh {
        #[arg(long)]
        seed: bool,
        #[command(flatten)]
        preview: Preview,
        #[command(flatten)]
        confirm: Confirm,
    },
    /// Drop the objects migrations created, reset history and apply everything.
    #[command(name = "migrate:fresh")]
    Fresh {
        #[arg(long)]
        seed: bool,
        #[command(flatten)]
        preview: Preview,
        #[command(flatten)]
        confirm: Confirm,
    },
    /// Resolve steps an earlier run left unfinished.
    Recover {
        #[command(flatten)]
        action: RecoverArgs,
        /// Resolve only this migration. With --confirm, this also allows a
        /// mark in production.
        #[arg(long, value_name = "NAME")]
        migration: Option<String>,
        #[command(flatten)]
        confirm: Confirm,
    },
    /// Record an existing database as migrated up to a version, after checking it.
    // `--version` here is the migration version (§11.1), not the tool's.
    #[command(disable_version_flag = true)]
    Baseline {
        #[arg(long)]
        version: u64,
        /// Also record migrations whose effect the schema cannot show, such
        /// as raw SQL without `owns`: you say that the database matches.
        #[arg(long)]
        accept_unverified: bool,
        /// The name of the database you mean. With --confirm, this also
        /// allows a baseline in production.
        #[arg(long, value_name = "NAME")]
        database: Option<String>,
        #[command(flatten)]
        confirm: Confirm,
    },
    /// Show the actual tables, columns, indexes and constraints.
    #[command(name = "schema:inspect")]
    Inspect,
    /// Show discovery, ordering, capabilities and history, redacted.
    #[command(name = "debug-migrations")]
    Debug,
    /// Run the seeders in dependency order.
    Seed {
        /// Run only this seeder.
        name: Option<String>,
        /// Run seeders again even when already recorded.
        #[arg(long)]
        rerun: bool,
        #[command(flatten)]
        preview: Preview,
    },
}

#[derive(Debug, Args, PartialEq, Eq, Default)]
pub struct Preview {
    /// Show the plan without writing anything.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Args, PartialEq, Eq, Default)]
pub struct Confirm {
    /// Required to run a destructive command.
    #[arg(long)]
    pub confirm: bool,
}

#[derive(Debug, Args, PartialEq, Eq)]
#[group(multiple = false)]
pub struct RecoverArgs {
    /// Run the remaining statements of each interrupted step.
    #[arg(long)]
    pub resume: bool,
    /// Record each interrupted migration as finished.
    #[arg(long)]
    pub mark_applied: bool,
    /// Record each interrupted migration as not started.
    #[arg(long)]
    pub mark_rolled_back: bool,
}

/// The word Cargo inserts: it runs `cargo db migrate` as `cargo-db db migrate`.
const SUBCOMMAND: &str = "db";

/// Only the one injected word is removed, so a direct `cargo-db migrate`
/// works too.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Cli, clap::Error> {
    let mut args: Vec<OsString> = args.into_iter().collect();
    if args.get(1).is_some_and(|arg| arg == SUBCOMMAND) {
        args.remove(1);
    }
    Cli::try_parse_from(&args).map_err(|error| suggest(error, &args))
}

/// `migrate status` instead of `migrate:status`: names the real command.
fn suggest(mut error: clap::Error, args: &[OsString]) -> clap::Error {
    let Some(ContextValue::String(word)) = error.get(ContextKind::InvalidArg) else {
        return error;
    };
    let name = format!("migrate:{word}");
    let after_migrate = args
        .iter()
        .take_while(|arg| *arg != word.as_str())
        .any(|arg| arg == "migrate");
    if after_migrate && Cli::command().find_subcommand(&name).is_some() {
        let tip = format!("did you mean `{name}`?").into();
        error.insert(ContextKind::Suggested, ContextValue::StyledStrs(vec![tip]));
    }
    error
}

impl Command {
    /// The name printed in reports.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Init { .. } => "init",
            Self::MakeMigration { .. } => "make:migration",
            Self::MakeSeeder { .. } => "make:seeder",
            Self::Validate { .. } => "migrate:validate",
            Self::Status => "migrate:status",
            Self::Migrate { .. } => "migrate",
            Self::Rollback { .. } => "migrate:rollback",
            Self::Refresh { .. } => "migrate:refresh",
            Self::Fresh { .. } => "migrate:fresh",
            Self::Recover { .. } => "recover",
            Self::Baseline { .. } => "baseline",
            Self::Inspect => "schema:inspect",
            Self::Debug => "debug-migrations",
            Self::Seed { .. } => "seed",
        }
    }

    /// Whether a project with a native runner runs this command there.
    pub fn delegated(&self) -> bool {
        !matches!(
            self,
            Self::Init { .. }
                | Self::MakeMigration { .. }
                | Self::MakeSeeder { .. }
                | Self::Inspect
        )
    }

    /// The command's flags, as the runner protocol passes them.
    pub fn arguments(&self) -> Vec<String> {
        let mut args = Vec::new();
        let mut flag = |on: bool, name: &str| {
            if on {
                args.push(name.to_owned());
            }
        };
        match self {
            Self::Validate { offline } => flag(*offline, "--offline"),
            Self::Migrate {
                preview,
                seed,
                allow_out_of_order,
            } => {
                flag(preview.dry_run, "--dry-run");
                flag(*seed, "--seed");
                flag(*allow_out_of_order, "--allow-out-of-order");
            }
            Self::Rollback {
                steps,
                preview,
                confirm,
            } => {
                flag(preview.dry_run, "--dry-run");
                flag(confirm.confirm, "--confirm");
                args.extend(["--steps".to_owned(), steps.to_string()]);
            }
            Self::Refresh {
                seed,
                preview,
                confirm,
            }
            | Self::Fresh {
                seed,
                preview,
                confirm,
            } => {
                flag(*seed, "--seed");
                flag(preview.dry_run, "--dry-run");
                flag(confirm.confirm, "--confirm");
            }
            Self::Recover {
                action,
                migration,
                confirm,
            } => {
                flag(action.resume, "--resume");
                flag(action.mark_applied, "--mark-applied");
                flag(action.mark_rolled_back, "--mark-rolled-back");
                flag(confirm.confirm, "--confirm");
                if let Some(name) = migration {
                    args.extend(["--migration".to_owned(), name.clone()]);
                }
            }
            Self::Baseline {
                version,
                accept_unverified,
                database,
                confirm,
            } => {
                flag(*accept_unverified, "--accept-unverified");
                flag(confirm.confirm, "--confirm");
                args.extend(["--version".to_owned(), version.to_string()]);
                if let Some(name) = database {
                    args.extend(["--database".to_owned(), name.clone()]);
                }
            }
            Self::Seed {
                name,
                rerun,
                preview,
            } => {
                flag(*rerun, "--rerun");
                flag(preview.dry_run, "--dry-run");
                args.extend(name.clone());
            }
            _ => {}
        }
        args
    }

    /// Whether the command can only preview.
    pub fn dry_run(&self) -> bool {
        match self {
            Self::Migrate { preview, .. }
            | Self::Rollback { preview, .. }
            | Self::Refresh { preview, .. }
            | Self::Fresh { preview, .. }
            | Self::Seed { preview, .. } => preview.dry_run,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(args: &[&str]) -> Command {
        parse(args.iter().map(OsString::from)).unwrap().command
    }

    #[test]
    fn the_injected_word_is_removed_once() {
        let migrate = Command::Migrate {
            preview: Preview { dry_run: false },
            seed: false,
            allow_out_of_order: false,
        };
        assert_eq!(command(&["cargo-db", "db", "migrate"]), migrate);
        assert_eq!(command(&["cargo-db", "migrate"]), migrate);
        assert!(parse(["cargo-db", "db", "db", "migrate"].map(OsString::from)).is_err());
        assert!(
            parse(["cargo-db", "migrate:rollback", "--steps", "0"].map(OsString::from)).is_err()
        );
    }

    #[test]
    fn output_and_format_are_separate() {
        let cli = parse(
            [
                "cargo-db", "db", "init", "--format", "sql", "--output", "json",
            ]
            .map(OsString::from),
        )
        .unwrap();
        assert_eq!(cli.global.output, Output::Json);
        assert!(matches!(
            cli.command,
            Command::Init {
                format: Format::Sql,
                ..
            }
        ));
        assert!(parse(["cargo-db", "migrate", "--format", "toml"].map(OsString::from)).is_err());
        assert!(
            parse(["cargo-db", "recover", "--resume", "--mark-applied"].map(OsString::from))
                .is_err()
        );
    }

    #[test]
    fn baseline_version_is_the_migration_version() {
        let baseline =
            parse(["cargo-db", "baseline", "--version", "20261217000100"].map(OsString::from))
                .unwrap();
        assert!(matches!(
            baseline.command,
            Command::Baseline {
                version: 20_261_217_000_100,
                ..
            }
        ));
        assert!(
            parse(["cargo-db", "--version"].map(OsString::from)).is_err(),
            "clap exits for the tool version"
        );
    }
}
