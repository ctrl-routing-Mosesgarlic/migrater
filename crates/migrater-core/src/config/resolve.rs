use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use migrater_schema::Backend;
use serde::Deserialize;

use super::{Discovered, Location, Overrides, ResolvedConfig, ResolvedConnection, Tls, UrlSource};
use crate::{Environment, Error, Result};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: u32,
    project: String,
    default_connection: String,
    #[serde(default = "default_migrations")]
    migrations: String,
    #[serde(default = "default_seeders")]
    seeders: String,
    migration_format: Option<String>,
    runner: Option<Runner>,
    connections: BTreeMap<String, Connection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Runner {
    command: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Connection {
    backend: String,
    path: Option<String>,
    url_env: Option<String>,
    url_file: Option<String>,
    environment: Option<String>,
    #[serde(default)]
    allow_destructive: bool,
    schema: Option<String>,
    tls: Option<String>,
    lock_wait: Option<String>,
    statement_lock_timeout: Option<String>,
}

fn default_migrations() -> String {
    "database/migrations".into()
}

fn default_seeders() -> String {
    "database/seeders".into()
}

/// `250ms`, `30s` or `2m`.
pub fn parse_duration(raw: &str) -> Result<Duration> {
    let invalid = || {
        Error::Configuration(format!(
            "`{raw}` is not a duration; write a positive number followed by ms, s or m"
        ))
    };
    let (digits, unit) = raw
        .find(|c: char| !c.is_ascii_digit())
        .map(|at| raw.split_at(at))
        .ok_or_else(invalid)?;
    let value: u64 = digits.parse().map_err(|_| invalid())?;
    if value == 0 {
        return Err(invalid());
    }
    match unit {
        "ms" => Ok(Duration::from_millis(value)),
        "s" => Ok(Duration::from_secs(value)),
        "m" => Ok(Duration::from_secs(value.saturating_mul(60))),
        _ => Err(invalid()),
    }
}

impl Discovered {
    /// Applies precedence (overrides > `MIGRATER_*` > file > defaults) and
    /// validates the result once.
    pub fn resolve(&self, overrides: Overrides) -> Result<ResolvedConfig> {
        let at =
            |message: String| Error::Configuration(format!("{}: {message}", self.path.display()));
        let raw: toml::Value = toml::from_str(&self.text).map_err(|e| at(e.to_string()))?;
        if let Some(connections) = raw.get("connections").and_then(toml::Value::as_table) {
            for (name, connection) in connections {
                if connection.get("url").is_some() {
                    return Err(at(format!(
                        "connection `{name}` has a literal `url`; move it to an environment variable and write `url_env = \"DATABASE_URL\"`, or to a file and write `url_file = \"...\"`"
                    )));
                }
            }
        }
        let file: File = toml::from_str(&self.text).map_err(|e| at(e.to_string()))?;
        if file.format != 1 {
            return Err(at(format!(
                "unsupported configuration format {}; this version reads format 1",
                file.format
            )));
        }
        super::named(&format!("`project = \"{0}\"`", file.project), &file.project).map_err(at)?;
        let root = self
            .path
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_owned);
        let relative = |value: &str, key: &str| -> Result<PathBuf> {
            if value.contains("://") || value.is_empty() {
                return Err(at(format!("`{key}` must be a filesystem path")));
            }
            let path = Path::new(value);
            Ok(if path.is_absolute() {
                path.to_owned()
            } else {
                root.join(path)
            })
        };

        let chosen = overrides
            .connection
            .clone()
            .or_else(|| overrides.var("MIGRATER_CONNECTION"))
            .unwrap_or_else(|| file.default_connection.clone());
        file.connections.get(&chosen).ok_or_else(|| {
            let known: Vec<&str> = file.connections.keys().map(String::as_str).collect();
            at(format!(
                "no connection named `{chosen}`; known connections: {}",
                known.join(", ")
            ))
        })?;
        for name in file.connections.keys() {
            super::named(&format!("the connection `{name}`"), name).map_err(at)?;
        }
        if !file.connections.contains_key(&file.default_connection) {
            return Err(at(format!(
                "default_connection `{}` is not defined under [connections]",
                file.default_connection
            )));
        }

        let mut resolved = None;
        for (name, candidate) in &file.connections {
            let connection = resolve_connection(name, candidate, &overrides, &at, &relative)?;
            if *name == chosen {
                resolved = Some(connection);
            }
        }
        let connection = resolved.ok_or_else(|| at(format!("no connection named `{chosen}`")))?;
        let migrations = match overrides
            .migrations
            .clone()
            .or_else(|| overrides.var("MIGRATER_MIGRATIONS").map(PathBuf::from))
        {
            Some(dir) => {
                let cwd = overrides
                    .working_dir
                    .clone()
                    .or_else(|| std::env::current_dir().ok())
                    .unwrap_or_default();
                if dir.is_absolute() {
                    dir
                } else {
                    cwd.join(dir)
                }
            }
            None => relative(&file.migrations, "migrations")?,
        };
        let migration_format = match file.migration_format.as_deref() {
            None | Some("toml") => super::MigrationFormat::Toml,
            Some("sql") => super::MigrationFormat::Sql,
            Some("rust") => super::MigrationFormat::Rust,
            Some(other) => {
                return Err(at(format!(
                    "`migration_format = \"{other}\"`; expected toml, sql or rust"
                )));
            }
        };
        let runner = match file.runner {
            Some(runner)
                if runner.command.is_empty() || runner.command.iter().any(String::is_empty) =>
            {
                return Err(at(
                    "`[runner] command` must be a non-empty array of non-empty strings".into(),
                ));
            }
            Some(runner) => Some(runner.command),
            None => None,
        };
        Ok(ResolvedConfig {
            file: Some(self.path.clone()),
            seeders: relative(&file.seeders, "seeders")?,
            migration_format,
            root,
            project: file.project,
            connection,
            migrations,
            runner,
            allow_out_of_order: overrides.allow_out_of_order,
        })
    }
}

fn resolve_connection(
    name: &str,
    connection: &Connection,
    overrides: &Overrides,
    at: &dyn Fn(String) -> Error,
    relative: &dyn Fn(&str, &str) -> Result<PathBuf>,
) -> Result<ResolvedConnection> {
    let backend: Backend = connection
        .backend
        .parse()
        .map_err(|e: migrater_schema::SchemaError| at(e.to_string()))?;
    let location = match (
        backend,
        &connection.path,
        &connection.url_env,
        &connection.url_file,
    ) {
        (Backend::Sqlite, Some(path), None, None) => {
            if connection.tls.is_some() {
                return Err(at(format!("connection `{name}`: SQLite takes no `tls`")));
            }
            Location::Sqlite(relative(path, "path")?)
        }
        (Backend::Sqlite, ..) => {
            return Err(at(format!(
                "connection `{name}`: a SQLite connection takes `path` and nothing else"
            )));
        }
        (_, None, Some(name), None) => {
            let valid = name
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !valid {
                return Err(at(format!("`url_env = \"{name}\"` is not a variable name")));
            }
            Location::Url(UrlSource::Env(name.clone()))
        }
        (_, None, None, Some(path)) => Location::Url(UrlSource::File(relative(path, "url_file")?)),
        _ => {
            return Err(at(format!(
                "connection `{name}`: a {backend} connection takes exactly one of `url_env` or `url_file`"
            )));
        }
    };
    let (environment, environment_set) = match &connection.environment {
        Some(raw) => (
            raw.parse::<Environment>().map_err(|e| at(e.to_string()))?,
            true,
        ),
        None => (Environment::Production, false),
    };
    let tls = match connection.tls.as_deref() {
        None | Some("verify-full") => Tls::VerifyFull,
        Some("disabled") => Tls::Disabled,
        Some(other) => {
            return Err(at(format!(
                "`tls = \"{other}\"`; expected verify-full or disabled"
            )));
        }
    };
    if let Some(schema) = &connection.schema {
        super::named(&format!("`schema = \"{schema}\"`"), schema).map_err(at)?;
    }
    let lock_wait = match (
        overrides.lock_wait,
        overrides.var("MIGRATER_LOCK_WAIT"),
        &connection.lock_wait,
    ) {
        (Some(wait), _, _) => wait,
        (None, Some(raw), _) => parse_duration(&raw)?,
        (None, None, Some(raw)) => parse_duration(raw).map_err(|e| at(e.to_string()))?,
        (None, None, None) => Duration::from_secs(10),
    };
    let statement_lock_timeout = connection
        .statement_lock_timeout
        .as_deref()
        .map(parse_duration)
        .transpose()
        .map_err(|e| at(e.to_string()))?;
    Ok(ResolvedConnection {
        name: name.to_owned(),
        backend,
        location,
        environment,
        environment_set,
        allow_destructive: connection.allow_destructive,
        schema: connection.schema.clone(),
        tls,
        lock_wait,
        statement_lock_timeout,
        variables: overrides.variables.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(text: &str, overrides: Overrides) -> Result<ResolvedConfig> {
        Discovered {
            path: PathBuf::from("/project/migrater.toml"),
            text: text.into(),
        }
        .resolve(overrides)
    }

    const BASE: &str = r#"
format = 1
project = "shop"
default_connection = "local"

[connections.local]
backend = "sqlite"
path = "var/dev.db"
environment = "development"
allow_destructive = true

[connections.production]
backend = "postgres"
url_env = "DATABASE_URL"
lock_wait = "30s"
"#;

    fn vars(pairs: &[(&str, &str)]) -> Overrides {
        Overrides {
            variables: Some(
                pairs
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            ),
            working_dir: Some(PathBuf::from("/work")),
            ..Overrides::default()
        }
    }

    #[test]
    fn precedence_is_flags_then_environment_then_file_then_defaults() {
        let config = resolve(BASE, vars(&[])).unwrap();
        assert_eq!(config.connection.name, "local");
        assert_eq!(
            config.connection.location,
            Location::Sqlite(PathBuf::from("/project/var/dev.db"))
        );
        assert_eq!(
            config.migrations,
            PathBuf::from("/project/database/migrations")
        );
        assert_eq!(config.connection.lock_wait, Duration::from_secs(10));

        let config = resolve(BASE, vars(&[("MIGRATER_CONNECTION", "production")])).unwrap();
        assert_eq!(config.connection.name, "production");
        assert_eq!(config.connection.lock_wait, Duration::from_secs(30));
        assert_eq!(config.connection.environment, Environment::Production);
        assert!(!config.connection.environment_set);

        let mut flags = vars(&[
            ("MIGRATER_CONNECTION", "production"),
            ("MIGRATER_LOCK_WAIT", "5s"),
        ]);
        flags.connection = Some("local".into());
        let config = resolve(BASE, flags).unwrap();
        assert_eq!(config.connection.name, "local");
        assert_eq!(config.connection.lock_wait, Duration::from_secs(5));
    }

    #[test]
    fn literal_urls_unknown_keys_and_bad_values_are_refused() {
        let literal = BASE.replace(
            "url_env = \"DATABASE_URL\"",
            "url = \"postgres://u:planted@h/db\"",
        );
        let message = resolve(&literal, vars(&[])).unwrap_err().to_string();
        assert!(message.contains("url_env"), "{message}");
        assert!(!message.contains("planted"));
        for bad in [
            BASE.replace("format = 1", "format = 2"),
            BASE.replace("allow_destructive", "allow_destuctive"),
            BASE.replace("\"30s\"", "\"30 seconds\""),
            BASE.replace(
                "default_connection = \"local\"",
                "default_connection = \"nope\"",
            ),
            BASE.replace("path = \"var/dev.db\"", "url_env = \"X\""),
        ] {
            assert_eq!(
                resolve(&bad, vars(&[])).unwrap_err().kind(),
                crate::FailureKind::Configuration
            );
        }
    }

    #[test]
    fn secrets_come_from_variables_and_never_print() {
        let config = resolve(
            BASE,
            vars(&[
                ("MIGRATER_CONNECTION", "production"),
                ("DATABASE_URL", "postgres://app:planted-secret@db:5432/shop"),
            ]),
        )
        .unwrap();
        let shown = format!("{config:?} {}", config.connection.redacted());
        assert!(!shown.contains("planted-secret"), "{shown}");
        assert_eq!(
            config.connection.url().unwrap().expose(),
            "postgres://app:planted-secret@db:5432/shop"
        );
        let unset = resolve(BASE, vars(&[("MIGRATER_CONNECTION", "production")])).unwrap();
        assert_eq!(
            unset.connection.url().unwrap_err().kind(),
            crate::FailureKind::Configuration
        );
    }

    #[test]
    fn durations_parse() {
        assert_eq!(parse_duration("250ms").unwrap(), Duration::from_millis(250));
        assert_eq!(parse_duration("2m").unwrap(), Duration::from_secs(120));
        for bad in ["0s", "s", "5", "5h", "-1s"] {
            assert!(parse_duration(bad).is_err(), "{bad}");
        }
    }
}
