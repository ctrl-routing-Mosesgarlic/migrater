//! `make:migration` and `make:seeder`: drafts, created exclusively.
use migrater::{MigrationFormat, Result};

use super::Context;
use crate::args::Format;
use crate::generate::{clock, create, name, templates};
use crate::output::{Line, Outcome};

fn chosen(format: Option<Format>, project: MigrationFormat) -> Format {
    format.unwrap_or(match project {
        MigrationFormat::Sql => Format::Sql,
        _ => Format::Toml,
    })
}

pub fn migration(context: &Context<'_>, raw: &str, format: Option<Format>) -> Result<Outcome> {
    let name = name(raw)?;
    let config = context.config(false)?;
    let dir = &config.migrations;
    let version = clock::next(dir)?;
    let stem = format!("{version}_{name}");
    let written = match chosen(format, config.migration_format) {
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
        Format::Toml => create(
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
