//! `baseline`: adopt an existing database after a verified comparison.
use migrater_schema::{ObjectKind, Operation};

use crate::driver::{DynDriver, DynSession, SchemaSnapshot};
use crate::plan;
use crate::registry::Compiled;
use crate::{
    Capability, Direction, Error, HistoryChange, JournalEntry, NewRow, Registry, Result,
    RunContext, StepResult, Version, inventory,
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
    adopt(registry, driver, context, up_to, false)
        .await
        .map(|adopted| adopted.names)
}

/// What [`adopt`] recorded.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Adopted {
    pub names: Vec<String>,
    /// Those with an effect the schema cannot show, taken on a person's word.
    pub unverified: Vec<String>,
}

/// Like [`baseline`]. With `accept_unverified`, migrations whose effect
/// cannot be checked, such as raw SQL without `owns`, are recorded because
/// the person says they match. Whatever can be checked is still checked.
pub async fn adopt(
    registry: &Registry,
    driver: &dyn DynDriver,
    context: &RunContext,
    up_to: Version,
    accept_unverified: bool,
) -> Result<Adopted> {
    adopt_database(registry, driver, context, up_to, accept_unverified, None).await
}

/// Like [`adopt`]. A baseline drops nothing, so naming the database it is
/// meant for, with `--confirm`, replaces the guards of a destructive command,
/// also in production (ADR 0026).
pub async fn adopt_database(
    registry: &Registry,
    driver: &dyn DynDriver,
    context: &RunContext,
    up_to: Version,
    accept_unverified: bool,
    database: Option<&str>,
) -> Result<Adopted> {
    guard(driver, context, database)?;
    let compiled = plan::select(registry.compile()?, Some(driver.backend()));
    let ordered = plan::order(compiled)?;
    let chosen: Vec<&Compiled> = ordered.iter().filter(|m| m.meta.version <= up_to).collect();
    if !chosen.iter().any(|m| m.meta.version == up_to) {
        return Err(Error::Baseline(format!("no migration has version {up_to}")));
    }
    let operations: Vec<Operation> = chosen
        .iter()
        .flat_map(|migration| &migration.up)
        .filter(|operation| driver.capability(operation) != Capability::Skip)
        .cloned()
        .collect();
    let missing = driver
        .read_missing(&operations)
        .await
        .map_err(Error::Driver)?;
    let mut session = driver.session().await.map_err(Error::Driver)?;
    let outcome = locked(
        session.as_mut(),
        context,
        &ordered,
        &chosen,
        &missing,
        accept_unverified,
    )
    .await;
    let closed = session.close().await.map_err(Error::Driver);
    let adopted = outcome?;
    closed?;
    Ok(adopted)
}

fn guard(driver: &dyn DynDriver, context: &RunContext, database: Option<&str>) -> Result<()> {
    let target = driver.target();
    // `postgres://user@host:5432/app`, or the path of a SQLite file.
    let actual = target.rsplit(['/', '\\']).next().unwrap_or_default();
    match database {
        None if !context.policy.confirmed => context.policy.check_destructive("baseline"),
        None => context
            .policy
            .check_destructive("baseline")
            .map_err(|error| {
                Error::Refused(format!(
                    "{error}. Or, for a database that is in use, name it: baseline --database {actual} --confirm"
                ))
            }),
        Some(named) if named != actual => Err(Error::Refused(format!(
            "baseline refused: the connection leads to the database `{actual}`, not to `{named}`"
        ))),
        Some(_) if !context.policy.confirmed => Err(Error::Refused(
            "baseline refused: pass --confirm to run it".into(),
        )),
        Some(_) => Ok(()),
    }
}

async fn locked(
    session: &mut dyn DynSession,
    context: &RunContext,
    ordered: &[Compiled],
    chosen: &[&Compiled],
    missing: &[String],
    accept_unverified: bool,
) -> Result<Adopted> {
    session
        .lock(&context.metadata.run_id, &context.policy.lock)
        .await
        .map_err(Error::Driver)?;
    let result = record(
        session,
        context,
        ordered,
        chosen,
        missing,
        accept_unverified,
    )
    .await;
    let unlocked = session.unlock().await.map_err(Error::Driver);
    let adopted = result?;
    unlocked?;
    Ok(adopted)
}

async fn record(
    session: &mut dyn DynSession,
    context: &RunContext,
    ordered: &[Compiled],
    chosen: &[&Compiled],
    missing: &[String],
    accept_unverified: bool,
) -> Result<Adopted> {
    let snapshot = session.snapshot().await.map_err(Error::Driver)?;
    // A first statement that failed changed nothing, so it does not count.
    plan::check_open(ordered, &snapshot)?;
    if !snapshot.applied.is_empty() {
        return Err(Error::Baseline(
            "history is not empty; baseline only adopts a database Migrater has never migrated"
                .into(),
        ));
    }
    let schema = session.inspect().await.map_err(Error::Driver)?;
    let mut wrong = Vec::new();
    let mut unverified: Vec<String> = Vec::new();
    for migration in chosen {
        for operation in &migration.up {
            let name = &migration.meta.name;
            match verify(&schema, operation) {
                Ok(true) => {}
                Ok(false) if unverified.contains(name) => {}
                Ok(false) => unverified.push(name.clone()),
                Err(problem) => wrong.push(format!("{name}: {problem}")),
            }
        }
    }
    if !wrong.is_empty() {
        return Err(Error::Baseline(format!(
            "the database does not match the migrations: {}",
            wrong.join("; ")
        )));
    }
    if !missing.is_empty() {
        return Err(Error::Baseline(format!(
            "the database does not match the migrations: their SQL creates objects that do not exist here: {}. Is this the right database?",
            crate::error::first(missing, 10)
        )));
    }
    if !unverified.is_empty() && !accept_unverified {
        return Err(Error::Baseline(format!(
            "the schema cannot show whether these ran: {}. They hold raw SQL without `owns`, native code or changes to data or keys. If you know that the database matches them, add --accept-unverified",
            unverified.join(", ")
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
    Ok(Adopted {
        names: chosen.iter().map(|m| m.meta.name.clone()).collect(),
        unverified,
    })
}

/// Whether the schema shows an operation's effect: `true` when it does,
/// `false` when it never could, an error when it should and does not.
fn verify(schema: &SchemaSnapshot, operation: &Operation) -> std::result::Result<bool, String> {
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
            Ok(true)
        }
        Operation::AddColumn { table: t, column } => match table(t.as_str()) {
            Some(found) if found.columns.iter().any(|c| c.name == column.name.as_str()) => Ok(true),
            _ => Err(format!("column {t}.{} is missing", column.name)),
        },
        Operation::CreateIndex(index) => match schema.index(index.name.as_str()) {
            Some(found) if found.valid => Ok(true),
            _ => Err(format!("index {} is missing or invalid", index.name)),
        },
        Operation::CreateCollection(c) => schema
            .find(ObjectKind::Collection, c.name.as_str())
            .map(|_| true)
            .ok_or_else(|| format!("collection {} is missing", c.name)),
        Operation::CreateDocumentIndex(index) => schema
            .index(index.name.as_str())
            .map(|_| true)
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
            Ok(true)
        }
        _ => Ok(false),
    }
}
