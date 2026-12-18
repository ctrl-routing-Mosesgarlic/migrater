//! Repository checks and chores. Run from anywhere in the workspace:
//! `cargo xtask <check>...` with forbid, boundaries, ledger, contracts,
//! `contracts --write`, `services up|down|env`, or `release preflight`.
mod boundaries;
mod contracts;
mod forbid;
mod ledger;
mod release;
mod services;

use std::io::{self, Write};
use std::path::Path;
use std::process::Command;
use std::{env, fs};

use serde_json::Value;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(crate) const RULES: &str = include_str!("../../../docs/migrater-build-rules.md");

pub(crate) fn cargo() -> Command {
    Command::new(env!("CARGO"))
}

pub(crate) fn say(line: &str) {
    let _ = writeln!(io::stdout().lock(), "{line}");
}

fn main() -> Result {
    env::set_current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))?;
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        return Err("choose forbid, boundaries, ledger, contracts, services or release".into());
    }
    let mut rest = args.iter().map(String::as_str).peekable();
    while let Some(arg) = rest.next() {
        match arg {
            "forbid" => forbid::check()?,
            "boundaries" => boundaries::check(&metadata()?)?,
            "ledger" => ledger::check(
                &metadata()?,
                &fs::read_to_string("docs/implementation/ledger.md")?,
            )?,
            "contracts" => {
                let write = rest.next_if_eq(&"--write").is_some();
                contracts::run(write)?;
            }
            "services" => {
                let action = rest.next().ok_or("services needs up, down or env")?;
                services::run(action)?;
            }
            "release" => {
                let action = rest.next().ok_or("release needs preflight")?;
                release::run(action)?;
            }
            _ => return Err(format!("unknown workspace check {arg}").into()),
        }
        say(&format!("{arg} passed"));
    }
    Ok(())
}

pub(crate) fn metadata() -> Result<Vec<Value>> {
    let output = cargo()
        .args(["metadata", "--format-version", "1", "--no-deps", "--locked"])
        .output()?;
    if !output.status.success() {
        return Err("cannot inspect workspace metadata".into());
    }
    let mut data: Value = serde_json::from_slice(&output.stdout)?;
    Ok(serde_json::from_value(data["packages"].take())?)
}

pub(crate) fn crate_name(pkg: &Value) -> Result<&str> {
    pkg["name"].as_str().ok_or_else(|| "unnamed package".into())
}
