//! The one configuration pipeline: arguments → `MIGRATER_*` variables →
//! `migrater.toml` → defaults → validation. The CLI and an embedded
//! application both call it; nothing else reads `migrater.toml`.
mod load;
mod policy;
mod resolve;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use migrater_schema::Backend;

pub use load::{CONFIG_FILE, Discovered};
pub use policy::ExecutionPolicy;
pub use resolve::parse_duration;

use crate::{Environment, Error, RedactedTarget, Result, Secret};

/// Values that win over the environment and the file. The CLI fills this
/// from its arguments and does nothing else with configuration.
#[derive(Debug, Clone, Default)]
pub struct Overrides {
    /// `--config PATH`.
    pub config: Option<PathBuf>,
    /// `--connection NAME`.
    pub connection: Option<String>,
    /// `--path DIR`: the migrations directory.
    pub migrations: Option<PathBuf>,
    /// `--lock-wait DURATION`.
    pub lock_wait: Option<Duration>,
    /// `--allow-out-of-order`.
    pub allow_out_of_order: bool,
    /// Where discovery starts; the process working directory when unset.
    pub working_dir: Option<PathBuf>,
    /// Variables to read instead of the process environment (tests).
    pub variables: Option<BTreeMap<String, String>>,
}

impl Overrides {
    pub(crate) fn var(&self, name: &str) -> Option<String> {
        match &self.variables {
            Some(map) => map.get(name).cloned(),
            None => std::env::var(name).ok(),
        }
    }
}

/// The format `make:migration` writes when `--format` is not given.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum MigrationFormat {
    #[default]
    Toml,
    Sql,
    /// Native Rust modules in the project's runner crate.
    Rust,
}

/// Where the connection URL comes from. It is read only when a connection
/// is opened, so offline commands work without it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrlSource {
    /// The name of an environment variable holding the URL.
    Env(String),
    /// A file holding the URL, resolved against the config directory.
    File(PathBuf),
    /// Supplied in code by an embedding application.
    Value(Secret),
}

/// Checks a name in the configuration; the message says which setting it is.
fn named(setting: &str, value: &str) -> std::result::Result<(), String> {
    if crate::Name::is_valid(value) {
        Ok(())
    } else {
        Err(format!(
            "{setting} is not a valid name: use a lowercase letter, then up to 62 lowercase letters, digits or underscores"
        ))
    }
}

/// Where the database is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    Sqlite(PathBuf),
    Url(UrlSource),
}

/// TLS for remote databases (R8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tls {
    #[default]
    VerifyFull,
    /// Explicitly disabled in `migrater.toml`; every run warns.
    Disabled,
}

/// One named connection, validated. `Debug` omits injected variables,
/// which may hold the connection URL (R8).
#[derive(Clone, PartialEq, Eq)]
pub struct ResolvedConnection {
    pub name: String,
    pub backend: Backend,
    pub location: Location,
    pub environment: Environment,
    /// Whether `environment` was written in the file; unset means production.
    pub environment_set: bool,
    pub allow_destructive: bool,
    pub schema: Option<String>,
    pub tls: Tls,
    pub lock_wait: Duration,
    pub statement_lock_timeout: Option<Duration>,
    variables: Option<BTreeMap<String, String>>,
}

impl std::fmt::Debug for ResolvedConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolvedConnection")
            .field("name", &self.name)
            .field("backend", &self.backend)
            .field("location", &self.location)
            .field("environment", &self.environment)
            .field("allow_destructive", &self.allow_destructive)
            .field("schema", &self.schema)
            .field("tls", &self.tls)
            .field("lock_wait", &self.lock_wait)
            .finish_non_exhaustive()
    }
}

impl ResolvedConnection {
    /// Reads the URL from its source. The result never reaches output.
    pub fn url(&self) -> Result<Secret> {
        let missing = |what: String| Error::Configuration(what);
        match &self.location {
            Location::Sqlite(path) => Ok(Secret::new(format!("sqlite://{}", path.display()))),
            Location::Url(UrlSource::Value(secret)) => Ok(secret.clone()),
            Location::Url(UrlSource::Env(name)) => {
                let value = match &self.variables {
                    Some(map) => map.get(name).cloned(),
                    None => std::env::var(name).ok(),
                };
                value
                    .filter(|value| !value.trim().is_empty())
                    .map(Secret::new)
                    .ok_or_else(|| {
                        missing(format!(
                            "connection `{}` reads its URL from ${name}, which is not set",
                            self.name
                        ))
                    })
            }
            Location::Url(UrlSource::File(path)) => std::fs::read_to_string(path)
                .map(|text| Secret::new(text.trim().to_owned()))
                .map_err(|error| {
                    missing(format!(
                        "connection `{}` reads its URL from {}: {error}",
                        self.name,
                        path.display()
                    ))
                }),
        }
    }

    /// The displayable target, without secrets.
    pub fn redacted(&self) -> RedactedTarget {
        match &self.location {
            Location::Sqlite(path) => RedactedTarget::sqlite(path),
            Location::Url(_) => match self.url() {
                Ok(url) => RedactedTarget::from_url(&url),
                Err(_) => {
                    RedactedTarget::from_url(&Secret::new(format!("{}://unresolved", self.backend)))
                }
            },
        }
    }
}

/// The immutable result of the pipeline, shared as `Arc<ResolvedConfig>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedConfig {
    /// The file it came from; `None` when built in code.
    pub file: Option<PathBuf>,
    /// The directory every relative path resolves against.
    pub root: PathBuf,
    pub project: String,
    pub connection: ResolvedConnection,
    pub migrations: PathBuf,
    pub seeders: PathBuf,
    /// What `make:migration` writes by default.
    pub migration_format: MigrationFormat,
    /// The native runner command, as an argument array (R8).
    pub runner: Option<Vec<String>>,
    pub allow_out_of_order: bool,
}

impl ResolvedConfig {
    /// Finds `migrater.toml` from `MIGRATER_CONFIG` or by walking up from
    /// the working directory.
    pub fn discover() -> Result<Discovered> {
        Discovered::find(&Overrides::default())
    }

    /// Discovers (honouring `--config`) and resolves in one call.
    pub fn load(overrides: &Overrides) -> Result<Self> {
        Discovered::find(overrides)?.resolve(overrides.clone())
    }

    /// A SQLite project defined in code, for embedding and tests.
    /// The environment is development and destructive commands are allowed,
    /// because the caller chose the file.
    pub fn sqlite(project: &str, path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_owned();
        let root = path
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_owned);
        named(&format!("`project = \"{project}\"`"), project).map_err(Error::Configuration)?;
        Ok(Self {
            file: None,
            migrations: root.join("database/migrations"),
            seeders: root.join("database/seeders"),
            migration_format: MigrationFormat::Toml,
            root,
            project: project.to_owned(),
            connection: ResolvedConnection {
                name: "default".into(),
                backend: Backend::Sqlite,
                location: Location::Sqlite(path),
                environment: Environment::Development,
                environment_set: true,
                allow_destructive: true,
                schema: None,
                tls: Tls::VerifyFull,
                lock_wait: Duration::from_secs(10),
                statement_lock_timeout: None,
                variables: None,
            },
            runner: None,
            allow_out_of_order: false,
        })
    }

    /// The same project for work that opens no connection, such as
    /// `migrate:validate --offline`. The real URL is neither needed nor
    /// read; the address that replaces it can never resolve.
    #[must_use]
    pub fn offline(mut self) -> Self {
        if let Location::Url(_) = self.connection.location {
            self.connection.location = Location::Url(UrlSource::Value(Secret::new(format!(
                "{}://offline.invalid/offline",
                self.connection.backend
            ))));
        }
        self
    }

    /// A remote project defined in code; the URL stays a secret.
    pub fn url(project: &str, backend: Backend, url: Secret) -> Result<Self> {
        named(&format!("`project = \"{project}\"`"), project).map_err(Error::Configuration)?;
        let root = PathBuf::from(".");
        Ok(Self {
            file: None,
            migrations: root.join("database/migrations"),
            seeders: root.join("database/seeders"),
            migration_format: MigrationFormat::Toml,
            root,
            project: project.to_owned(),
            connection: ResolvedConnection {
                name: "default".into(),
                backend,
                location: Location::Url(UrlSource::Value(url)),
                environment: Environment::Production,
                environment_set: false,
                allow_destructive: false,
                schema: None,
                tls: Tls::VerifyFull,
                lock_wait: Duration::from_secs(10),
                statement_lock_timeout: None,
                variables: None,
            },
            runner: None,
            allow_out_of_order: false,
        })
    }

    /// Replaces the migrations directory.
    #[must_use]
    pub fn with_migrations(mut self, dir: impl Into<PathBuf>) -> Self {
        self.migrations = dir.into();
        self
    }

    /// Replaces the environment and the destructive opt-in.
    #[must_use]
    pub fn with_environment(mut self, environment: Environment, allow_destructive: bool) -> Self {
        self.connection.environment = environment;
        self.connection.environment_set = true;
        self.connection.allow_destructive = allow_destructive;
        self
    }
}
