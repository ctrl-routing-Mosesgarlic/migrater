//! Runs seeders in dependency order, each in its own transaction, recorded
//! in `_migrater_seeds`.
use crate::driver::{DynDriver, DynSession};
use crate::seed::{CompiledSeed, RerunPolicy, SeedAction, SeedRegistry};
use crate::{Direction, Error, JournalEntry, Result, RunContext, StepResult};

/// How `seed` was asked to run.
#[derive(Debug, Clone, Default)]
pub struct SeedOptions {
    /// Run only this seeder (and require its dependencies to be recorded).
    pub only: Option<String>,
    /// Run seeders again even when already recorded.
    pub rerun: bool,
    pub dry_run: bool,
}

/// What happened to each seeder.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SeedReport {
    pub seeded: Vec<String>,
    /// Already recorded and not rerun: name and reason.
    pub skipped: Vec<(String, String)>,
}

/// The seeders a run would consider, in order. Reads nothing.
pub fn preview(seeds: &SeedRegistry, only: Option<&str>) -> Result<Vec<String>> {
    let compiled = seeds.compile()?;
    if let Some(only) = only
        && !compiled.iter().any(|seed| seed.meta.name == only)
    {
        return Err(Error::Seed(format!("no seeder is named `{only}`")));
    }
    Ok(compiled
        .into_iter()
        .filter(|seed| only.is_none_or(|only| seed.meta.name == only))
        .map(|seed| seed.meta.name)
        .collect())
}

pub async fn seed(
    seeds: &SeedRegistry,
    driver: &dyn DynDriver,
    context: &RunContext,
    options: &SeedOptions,
) -> Result<SeedReport> {
    let compiled = seeds.compile()?;
    if let Some(only) = &options.only
        && !compiled.iter().any(|seed| &seed.meta.name == only)
    {
        return Err(Error::Seed(format!("no seeder is named `{only}`")));
    }
    if options.dry_run {
        let mut report = SeedReport::default();
        for seed in selected(&compiled, options) {
            report.seeded.push(seed.meta.name.clone());
        }
        return Ok(report);
    }
    let mut session = driver.session().await.map_err(Error::Driver)?;
    let outcome = locked(session.as_mut(), driver, context, &compiled, options).await;
    let closed = session.close().await.map_err(Error::Driver);
    let report = outcome?;
    closed?;
    Ok(report)
}

fn selected<'a>(
    compiled: &'a [CompiledSeed],
    options: &'a SeedOptions,
) -> impl Iterator<Item = &'a CompiledSeed> {
    compiled.iter().filter(move |seed| {
        options
            .only
            .as_ref()
            .is_none_or(|only| &seed.meta.name == only)
    })
}

async fn locked(
    session: &mut dyn DynSession,
    driver: &dyn DynDriver,
    context: &RunContext,
    compiled: &[CompiledSeed],
    options: &SeedOptions,
) -> Result<SeedReport> {
    session
        .lock(&context.metadata.run_id, &context.policy.lock)
        .await
        .map_err(Error::Driver)?;
    let result = run(session, driver, context, compiled, options).await;
    let unlocked = session.unlock().await.map_err(Error::Driver);
    let report = result?;
    unlocked?;
    Ok(report)
}

async fn run(
    session: &mut dyn DynSession,
    driver: &dyn DynDriver,
    context: &RunContext,
    compiled: &[CompiledSeed],
    options: &SeedOptions,
) -> Result<SeedReport> {
    let backend = driver.backend();
    let recorded = session.seeds().await.map_err(Error::Driver)?;
    let mut report = SeedReport::default();
    for (position, seed) in selected(compiled, options).enumerate() {
        let step = u32::try_from(position + 1).unwrap_or(u32::MAX);
        for dependency in &seed.meta.depends_on {
            let done = recorded.iter().any(|r| &r.name == dependency)
                || report.seeded.contains(dependency);
            if !done {
                return Err(Error::Seed(format!(
                    "`{}` needs `{dependency}` to have run first",
                    seed.meta.name
                )));
            }
        }
        let previous = recorded.iter().find(|r| r.name == seed.meta.name);
        match previous {
            Some(previous) if !options.rerun && seed.meta.rerun == RerunPolicy::Once => {
                let reason = if previous.checksum == seed.checksum {
                    "already seeded; pass --rerun to seed again".to_owned()
                } else {
                    "changed since it was seeded; pass --rerun to seed again".to_owned()
                };
                report.skipped.push((seed.meta.name.clone(), reason));
                continue;
            }
            _ => {}
        }
        let intent = JournalEntry::intent(
            &context.metadata.run_id,
            0,
            Direction::Seed,
            step,
            &seed.meta.name,
        );
        let mut tx = session.begin().await.map_err(Error::Driver)?;
        let written = async {
            tx.journal(&intent).await?;
            for action in &seed.actions {
                match action {
                    SeedAction::Rows { table, rows } => tx.insert_rows(table, rows).await?,
                    SeedAction::Sql(sql) if backend.is_sql() => tx.run(sql).await?,
                    SeedAction::Sql(_) => {
                        return Err(format!("{backend} cannot run a SQL seeder").into());
                    }
                }
            }
            tx.record_seed(&seed.meta.name, &seed.checksum).await?;
            tx.journal(&intent.outcome(StepResult::Ok)).await
        }
        .await;
        match written {
            Ok(()) => tx.commit().await.map_err(Error::Driver)?,
            Err(source) => {
                tx.rollback().await.map_err(Error::Driver)?;
                return Err(Error::Seed(format!(
                    "seeder `{}` failed and was rolled back: {source}; seeders before it are kept",
                    seed.meta.name
                )));
            }
        }
        report.seeded.push(seed.meta.name.clone());
    }
    Ok(report)
}
