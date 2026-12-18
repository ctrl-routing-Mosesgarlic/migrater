//! Argument parsing for the one command, `cargo db`.
use std::ffi::OsString;

use clap::{Args, Parser, Subcommand};

#[derive(Debug, Parser, PartialEq, Eq)]
#[command(
    name = "cargo-db",
    bin_name = "cargo db",
    version,
    about = "Database migrations for any project"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum Command {
    /// Apply pending migrations as one batch.
    Migrate(Preview),
    /// Undo the latest batches.
    #[command(name = "migrate:rollback")]
    Rollback {
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
        steps: u32,
        #[arg(long)]
        confirm: bool,
        #[command(flatten)]
        preview: Preview,
    },
}

#[derive(Debug, Args, PartialEq, Eq)]
pub struct Preview {
    /// Show the plan without writing anything.
    #[arg(long)]
    pub dry_run: bool,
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
    Cli::try_parse_from(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(args: &[&str]) -> Command {
        parse(args.iter().map(OsString::from)).unwrap().command
    }

    #[test]
    fn the_injected_word_is_removed_once() {
        let migrate = Command::Migrate(Preview { dry_run: false });
        assert_eq!(command(&["cargo-db", "db", "migrate"]), migrate);
        assert_eq!(command(&["cargo-db", "migrate"]), migrate);
        assert!(parse(["cargo-db", "db", "db", "migrate"].map(OsString::from)).is_err());
        assert!(
            parse(["cargo-db", "migrate:rollback", "--steps", "0"].map(OsString::from)).is_err()
        );
    }
}
