//! `baseline`: adopt an existing database after a verified comparison.
use migrater_schema::{ObjectKind, Operation};

use crate::driver::{DynDriver, DynSession, SchemaSnapshot};
use crate::plan;
use crate::registry::Compiled;
use crate::{
    Direction, Error, HistoryChange, JournalEntry, NewRow, Registry, Result, RunContext,
    StepResult, Version, inventory,
};

/// Records every migration up to and including `up_to` as applied, in one
/// batch, after checking each one's objects exist. Refuses when history is
/// not empty, or when any object is missing or cannot be verified.
pub async fn baseline(
    registry: &Registry,
    driver: &dyn DynDriver,
    context: &RunContext,
    up_to: Version,
) -> Result<Vec<String>> {
    context.policy.check_destructive("baseline")?;
    let compiled = plan::select(registry.compile()?, Some(driver.backend()));
    let ordered = plan::order(compiled)?;
    let chosen: Vec<&Compiled> = ordered.iter().filter(|m| m.meta.version <= up_to).collect();
    if !chosen.iter().any(|m| m.meta.version == up_to) {
        return Err(Error::Baseline(format!("no migration has version {up_to}")));
    }
    let mut session = driver.session().await.map_err(Error::Driver)?;
    let outcome = locked(session.as_mut(), context, &chosen).await;
    let closed = session.close().await.map_err(Error::Driver);
    let names = outcome?;
    closed?;
    Ok(names)
}

async fn locked(
    session: &mut dyn DynSession,
    context: &RunContext,
    chosen: &[&Compiled],
) -> Result<Vec<String>> {
    session
        .lock(&context.metadata.run_id, &context.policy.lock)
        .await
        .map_err(Error::Driver)?;
    let result = record(session, context, chosen).await;
    let unlocked = session.unlock().await.map_err(Error::Driver);
    let names = result?;
    unlocked?;
    Ok(names)
}

async fn record(
    session: &mut dyn DynSession,
    context: &RunContext,
    chosen: &[&Compiled],
) -> Result<Vec<String>> {
    let snapshot = session.snapshot().await.map_err(Error::Driver)?;
    if !snapshot.applied.is_empty() || !snapshot.open.is_empty() {
        return Err(Error::Baseline(
            "history is not empty; baseline only adopts a database Migrater has never migrated"
                .into(),
        ));
    }
    let schema = session.inspect().await.map_err(Error::Driver)?;
    let mut problems = Vec::new();
    for migration in chosen {
        for operation in &migration.up {
            if let Err(problem) = verify(&schema, operation) {
                problems.push(format!("{}: {problem}", migration.meta.name));
            }
        }
    }
    if !problems.is_empty() {
        return Err(Error::Baseline(format!(
            "the database does not match the migrations: {}",
            problems.join("; ")
        )));
    }
    let mut tx = session.begin().await.map_err(Error::Driver)?;
    let written = async {
        for migration in chosen {
            let intent = JournalEntry::intent(
                &context.metadata.run_id,
                migration.meta.version.get(),
                Direction::Baseline,
                1,
                "verified and recorded",
            );
            tx.journal(&intent).await?;
            tx.record(&HistoryChange::Applied {
                row: NewRow {
                    version: migration.meta.version,
                    name: migration.meta.name.clone(),
                    checksum: migration.checksum(),
                    down_checksum: migration.down_checksum(),
                    batch: 1,
                    duration_ms: 0,
                },
                objects: inventory::changes(migration.meta.version, &migration.up),
            })
            .await?;
            tx.journal(&intent.outcome(StepResult::Ok)).await?;
        }
        Ok(())
    }
    .await;
    match written {
        Ok(()) => tx.commit().await.map_err(Error::Driver)?,
        Err(error) => {
            tx.rollback().await.map_err(Error::Driver)?;
            return Err(Error::Driver(error));
        }
    }
    Ok(chosen.iter().map(|m| m.meta.name.clone()).collect())
}

/// Checks that the schema shows an operation's effect.
fn verify(schema: &SchemaSnapshot, operation: &Operation) -> std::result::Result<(), String> {
    let table = |name: &str| schema.find(ObjectKind::Table, name);
    match operation {
        Operation::CreateTable(t) => {
            let found =
                table(t.name.as_str()).ok_or_else(|| format!("table {} is missing", t.name))?;
            for column in &t.columns {
                if !found.columns.iter().any(|c| c.name == column.name.as_str()) {
                    return Err(format!("column {}.{} is missing", t.name, column.name));
                }
            }
            Ok(())
        }
        Operation::AddColumn { table: t, column } => match table(t.as_str()) {
            Some(found) if found.columns.iter().any(|c| c.name == column.name.as_str()) => Ok(()),
            _ => Err(format!("column {t}.{} is missing", column.name)),
        },
        Operation::CreateIndex(index) => match schema.index(index.name.as_str()) {
            Some(found) if found.valid => Ok(()),
            _ => Err(format!("index {} is missing or invalid", index.name)),
        },
        Operation::CreateCollection(c) => schema
            .find(ObjectKind::Collection, c.name.as_str())
            .map(|_| ())
            .ok_or_else(|| format!("collection {} is missing", c.name)),
        Operation::CreateDocumentIndex(index) => schema
            .index(index.name.as_str())
            .map(|_| ())
            .ok_or_else(|| format!("index {} is missing", index.name)),
        Operation::RawSql(raw) if !raw.owns.is_empty() => {
            for owned in &raw.owns {
                let present = match owned.kind {
                    ObjectKind::Index => schema.index(owned.name.as_str()).is_some(),
                    kind => schema.find(kind, owned.name.as_str()).is_some(),
                };
                if !present {
                    return Err(format!("{owned} is missing"));
                }
            }
            Ok(())
        }
        other => Err(format!(
            "{} cannot be verified against the schema; baseline only adopts migrations whose effects can be checked",
            other.kind()
        )),
    }
}
