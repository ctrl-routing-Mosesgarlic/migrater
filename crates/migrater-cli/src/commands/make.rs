//! `make:migration` and `make:seeder`: drafts, created exclusively.
use std::path::PathBuf;

use migrater::{Error, MigrationFormat, Result};

use super::Context;
use crate::args::Format;
use crate::generate::{clock, create, name, registry_file, templates};
use crate::output::{Line, Outcome};

fn chosen(format: Option<Format>, project: MigrationFormat) -> Format {
    format.unwrap_or(match project {
        MigrationFormat::Sql => Format::Sql,
        MigrationFormat::Rust => Format::Rust,
        _ => Format::Toml,
    })
}

/// One runner file that lists the migrations, and its text with one more.
struct Listing {
    path: PathBuf,
    before: String,
    after: String,
}

impl Listing {
    fn new(path: PathBuf, start: &str, end: &str, line: &str) -> Result<Self> {
        let before = std::fs::read_to_string(&path)
            .map_err(|e| Error::Discovery(format!("cannot read {}: {e}", path.display())))?;
        let after = registry_file::insert(&before, start, end, line).map_err(|e| match e {
            Error::Discovery(problem) => Error::Discovery(format!(
                "{}: {problem}; put the comment back and run the command again. Nothing was created",
                path.display()
            )),
            other => other,
        })?;
        Ok(Self {
            path,
            before,
            after,
        })
    }

    fn write(&self) -> Result<()> {
        std::fs::write(&self.path, &self.after)
            .map_err(|e| Error::Discovery(format!("cannot write {}: {e}", self.path.display())))
    }
}

pub fn migration(context: &Context<'_>, raw: &str, format: Option<Format>) -> Result<Outcome> {
    let name = name(raw)?;
    let config = context.config(false)?;
    let dir = &config.migrations;
    let runner = config.root.join("database/runner/src/migrations");
    let version = clock::next_in(&[dir.as_path(), runner.as_path()])?;
    let stem = format!("{version}_{name}");
    let written = match chosen(format, config.migration_format) {
        Format::Rust => {
            if !runner.join("registry.rs").is_file() {
                return Err(Error::Configuration(
                    "no runner crate at database/runner; run `cargo db init --format rust` first"
                        .into(),
                ));
            }
            let module = format!("m{stem}");
            // Work out both edits first: a file without its markers must
            // leave nothing behind.
            let modules = Listing::new(
                runner.join("mod.rs"),
                registry_file::MODULES_START,
                registry_file::MODULES_END,
                &format!("pub mod {module};"),
            )?;
            let registry = Listing::new(
                runner.join("registry.rs"),
                registry_file::REGISTRY_START,
                registry_file::REGISTRY_END,
                &format!("super::{module}::{},", templates::type_name(name.as_str())),
            )?;
            let path = create(
                &runner,
                &format!("{module}.rs"),
                &templates::rust_migration(version, name.as_str()),
            )?;
            if let Err(error) = modules.write().and_then(|()| registry.write()) {
                // Undo what was written; the write error is what to report.
                let _ = std::fs::write(&modules.path, &modules.before);
                let _ = std::fs::write(&registry.path, &registry.before);
                let _ = std::fs::remove_file(&path);
                return Err(error);
            }
            vec![path]
        }
        Format::Toml => vec![create(
            dir,
            &format!("{stem}.toml"),
            &templates::toml_migration(version, name.as_str()),
        )?],
        Format::Sql => vec![
            create(
                dir,
                &format!("{stem}.up.sql"),
                &templates::sql_up(name.as_str()),
            )?,
            create(
                dir,
                &format!("{stem}.down.sql"),
                &templates::sql_down(&stem),
            )?,
        ],
    };
    for path in &written {
        context
            .printer
            .say(&format!("Created {} (draft)", path.display()));
    }
    context
        .printer
        .say("Fill in up and down, then delete the draft line; `migrate` refuses drafts.");
    Ok(Outcome {
        steps: vec![Line {
            name: name.to_string(),
            state: "draft",
            duration_ms: None,
            stopped: None,
        }],
        ..Outcome::default()
    })
}

pub fn seeder(context: &Context<'_>, raw: &str, format: Option<Format>) -> Result<Outcome> {
    let name = name(raw)?;
    let config = context.config(false)?;
    let path = match chosen(format, config.migration_format) {
        Format::Toml | Format::Rust => create(
            &config.seeders,
            &format!("{name}.toml"),
            &templates::toml_seeder(name.as_str()),
        )?,
        Format::Sql => create(
            &config.seeders,
            &format!("{name}.sql"),
            &templates::sql_seeder(name.as_str()),
        )?,
    };
    context
        .printer
        .say(&format!("Created {} (draft)", path.display()));
    Ok(Outcome {
        steps: vec![Line {
            name: name.to_string(),
            state: "draft",
            duration_ms: None,
            stopped: None,
        }],
        ..Outcome::default()
    })
}
