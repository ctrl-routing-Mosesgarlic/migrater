//! `make:migration` and `make:seeder`: drafts, created exclusively.
use migrater::{MigrationFormat, Result};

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
                return Err(migrater::Error::Configuration(
                    "no runner crate at database/runner; run `cargo db init --format rust` first"
                        .into(),
                ));
            }
            let module = format!("m{stem}");
            let path = create(
                &runner,
                &format!("{module}.rs"),
                &templates::rust_migration(version, name.as_str()),
            )?;
            let edit = |file: &str, start, end, line: String| -> migrater::Result<()> {
                let target = runner.join(file);
                let text = std::fs::read_to_string(&target).map_err(|e| {
                    migrater::Error::Configuration(format!("cannot read {}: {e}", target.display()))
                })?;
                let updated = registry_file::insert(&text, start, end, &line)?;
                std::fs::write(&target, updated).map_err(|e| {
                    migrater::Error::Configuration(format!(
                        "cannot write {}: {e}",
                        target.display()
                    ))
                })
            };
            edit(
                "mod.rs",
                registry_file::MODULES_START,
                registry_file::MODULES_END,
                format!("pub mod {module};"),
            )?;
            edit(
                "registry.rs",
                registry_file::REGISTRY_START,
                registry_file::REGISTRY_END,
                format!("super::{module}::{},", templates::type_name(name.as_str())),
            )?;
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
        }],
        ..Outcome::default()
    })
}
