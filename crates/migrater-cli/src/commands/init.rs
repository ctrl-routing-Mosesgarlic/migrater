//! `cargo db init`: writes migrater.toml and the project directories.
use migrater::Result;

use super::Context;
use crate::args::{BackendArg, Format};
use crate::generate::{create, templates};
use crate::output::Outcome;

/// A project name from the directory name: lowercase, underscores, starting
/// with a letter.
fn project_name(dir: &std::path::Path) -> String {
    let raw = dir.file_name().and_then(|n| n.to_str()).unwrap_or("app");
    let mut name: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    name.truncate(63);
    if !migrater::Name::is_valid(&name) {
        name = "app".into();
    }
    name
}

pub fn run(context: &Context<'_>, backend: BackendArg, format: Format) -> Result<Outcome> {
    let cwd = std::env::current_dir().map_err(|error| {
        migrater::Error::Configuration(format!("cannot read the working directory: {error}"))
    })?;
    let backend = match backend {
        BackendArg::Sqlite => "sqlite",
        BackendArg::Postgres => "postgres",
        BackendArg::Mysql => "mysql",
        BackendArg::Mongodb => "mongodb",
    };
    let mut text = templates::config(&project_name(&cwd), backend);
    if format == Format::Sql {
        text = text.replacen(
            "seeders = \"database/seeders\"\n",
            "seeders = \"database/seeders\"\nmigration_format = \"sql\"          # make:migration writes SQL pairs\n",
            1,
        );
    }
    if format == Format::Rust {
        text = text.replacen(
            "seeders = \"database/seeders\"\n",
            "seeders = \"database/seeders\"\nmigration_format = \"rust\"         # make:migration writes Rust modules\n",
            1,
        );
        text.push_str(templates::RUNNER_CONFIG);
    }
    let path = create(&cwd, migrater::CONFIG_FILE, &text)?;
    if format == Format::Rust {
        let runner = cwd.join("database/runner");
        create(&runner, "Cargo.toml", &templates::runner_manifest(backend))?;
        create(&runner.join("src"), "main.rs", templates::RUNNER_MAIN)?;
        let migrations = runner.join("src/migrations");
        create(&migrations, "mod.rs", templates::RUNNER_MODULES)?;
        create(&migrations, "registry.rs", templates::RUNNER_REGISTRY)?;
        context
            .printer
            .say("Created the native runner in database/runner");
    }
    for dir in ["database/migrations", "database/seeders"] {
        std::fs::create_dir_all(cwd.join(dir)).map_err(|error| {
            migrater::Error::Configuration(format!("cannot create {dir}: {error}"))
        })?;
    }
    context.printer.say(&format!("Created {}", path.display()));
    context
        .printer
        .say("Created database/migrations and database/seeders");
    context
        .printer
        .say("Next: cargo db make:migration create_users");
    Ok(Outcome::default())
}
