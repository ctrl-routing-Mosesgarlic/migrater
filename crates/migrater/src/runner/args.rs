//! The arguments a runner accepts: the same command names and flags as
//! `cargo db` for every command that needs the project's migrations.
use crate::RecoverAction;

/// One parsed runner invocation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Invocation {
    pub command: String,
    pub dry_run: bool,
    pub seed: bool,
    pub allow_out_of_order: bool,
    pub confirm: bool,
    pub offline: bool,
    pub rerun: bool,
    pub steps: Option<u32>,
    pub version: Option<u64>,
    pub recover: Option<RecoverAction>,
    pub name: Option<String>,
    /// `baseline --accept-unverified`.
    pub accept_unverified: bool,
    /// `baseline --database NAME`.
    pub database: Option<String>,
    /// `recover --migration NAME`.
    pub migration: Option<String>,
    pub connection: Option<String>,
    pub config: Option<String>,
    pub json: bool,
}

/// Commands a runner can run; the others need no migrations and stay in
/// `cargo db`.
pub const COMMANDS: [&str; 10] = [
    "migrate:validate",
    "migrate:status",
    "migrate",
    "migrate:rollback",
    "migrate:refresh",
    "migrate:fresh",
    "recover",
    "baseline",
    "seed",
    "debug-migrations",
];

/// Parses `command [flags]`. Errors name the offending argument.
pub fn parse(command: &str, arguments: &[String]) -> Result<Invocation, String> {
    if !COMMANDS.contains(&command) {
        return Err(format!(
            "the runner has no command `{command}`; it runs {}",
            COMMANDS.join(", ")
        ));
    }
    let mut parsed = Invocation {
        command: command.to_owned(),
        ..Invocation::default()
    };
    let mut rest = arguments.iter();
    let value = |rest: &mut std::slice::Iter<'_, String>, flag: &str| {
        rest.next()
            .cloned()
            .ok_or_else(|| format!("{flag} needs a value"))
    };
    while let Some(argument) = rest.next() {
        let set_recover = |parsed: &mut Invocation, action| {
            if parsed.recover.replace(action).is_some() {
                Err("choose one of --resume, --mark-applied and --mark-rolled-back".to_owned())
            } else {
                Ok(())
            }
        };
        match argument.as_str() {
            "--dry-run" => parsed.dry_run = true,
            "--seed" => parsed.seed = true,
            "--allow-out-of-order" => parsed.allow_out_of_order = true,
            "--confirm" => parsed.confirm = true,
            "--accept-unverified" => parsed.accept_unverified = true,
            "--offline" => parsed.offline = true,
            "--rerun" => parsed.rerun = true,
            "--resume" => set_recover(&mut parsed, RecoverAction::Resume)?,
            "--mark-applied" => set_recover(&mut parsed, RecoverAction::MarkApplied)?,
            "--mark-rolled-back" => set_recover(&mut parsed, RecoverAction::MarkRolledBack)?,
            "--steps" => {
                let steps: u32 = value(&mut rest, "--steps")?
                    .parse()
                    .map_err(|_| "--steps takes a positive number".to_owned())?;
                if steps == 0 {
                    return Err("--steps takes a positive number".into());
                }
                parsed.steps = Some(steps);
            }
            "--version" => {
                parsed.version = Some(
                    value(&mut rest, "--version")?
                        .parse()
                        .map_err(|_| "--version takes a 14-digit version".to_owned())?,
                );
            }
            "--migration" => parsed.migration = Some(value(&mut rest, "--migration")?),
            "--database" => parsed.database = Some(value(&mut rest, "--database")?),
            "--connection" => parsed.connection = Some(value(&mut rest, "--connection")?),
            "--config" => parsed.config = Some(value(&mut rest, "--config")?),
            "--output" => match value(&mut rest, "--output")?.as_str() {
                "json" => parsed.json = true,
                "human" => parsed.json = false,
                other => return Err(format!("--output takes human or json, not `{other}`")),
            },
            flag if flag.starts_with("--") => return Err(format!("unknown argument `{flag}`")),
            name if command == "seed" && parsed.name.is_none() => {
                parsed.name = Some(name.to_owned())
            }
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn flags_match_cargo_db() {
        let parsed = parse("migrate:rollback", &args(&["--steps", "2", "--confirm"])).unwrap();
        assert_eq!((parsed.steps, parsed.confirm), (Some(2), true));
        assert!(parse("migrate:rollback", &args(&["--steps", "0"])).is_err());
        assert!(parse("recover", &args(&["--resume", "--mark-applied"])).is_err());
        assert!(parse("init", &[]).is_err());
        assert!(parse("migrate", &args(&["--bogus"])).is_err());
        assert_eq!(
            parse("seed", &args(&["demo"])).unwrap().name.as_deref(),
            Some("demo")
        );
    }
}
