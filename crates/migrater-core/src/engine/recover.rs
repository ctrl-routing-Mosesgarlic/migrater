//! `recover`: reconcile journaled steps an earlier run left unfinished.
use migrater_schema::{ObjectKind, Operation};

use super::journaled::{self, Job};
use crate::driver::{DynDriver, DynSession, SchemaSnapshot};
use crate::plan;
use crate::registry::Compiled;
use crate::{
    Batch, Direction, Error, HistoryChange, JournalEntry, NewRow, OpenStep, Phase, Registry,
    Result, RunContext, RunId, StepResult, inventory,
};

/// What the operator chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoverAction {
    /// Run the step's remaining statements, when the observed schema shows
    /// the interrupted statement either fully applied or not at all.
    Resume,
    /// Record the migration as having finished in its direction.
    MarkApplied,
    /// Record the migration as never having started in its direction.
    MarkRolledBack,
}

impl RecoverAction {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Resume => "resume",
            Self::MarkApplied => "mark-applied",
            Self::MarkRolledBack => "mark-rolled-back",
        }
    }
}

/// One resolved step, for the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub name: String,
    pub direction: Direction,
    pub step: u32,
    pub note: String,
}

/// Resolves every blocking step with `action`, writing a `recover` journal
/// row naming the operator's choice for each. Mark actions are destructive
/// and need the R8 guards; `Resume` never re-runs a statement whose effect
/// the schema already shows.
pub async fn recover(
    registry: &Registry,
    driver: &dyn DynDriver,
    context: &RunContext,
    action: RecoverAction,
) -> Result<Vec<Resolved>> {
    resolve(registry, driver, context, action, None).await
}

/// Like [`recover`], for the one migration the operator names. A mark drops
/// nothing, so the name and `--confirm` are its guard, in production too
/// (ADR 0025).
pub async fn recover_named(
    registry: &Registry,
    driver: &dyn DynDriver,
    context: &RunContext,
    action: RecoverAction,
    migration: &str,
) -> Result<Vec<Resolved>> {
    resolve(registry, driver, context, action, Some(migration)).await
}

async fn resolve(
    registry: &Registry,
    driver: &dyn DynDriver,
    context: &RunContext,
    action: RecoverAction,
    named: Option<&str>,
) -> Result<Vec<Resolved>> {
    let command = format!("recover --{}", action.as_str());
    match (action, named) {
        (RecoverAction::Resume, _) => {}
        (_, None) => context
            .policy
            .check_destructive(&command)
            .map_err(|error| {
                Error::Refused(format!(
                    "{error}. Or check the database, then name the one migration you checked: {command} --migration NAME --confirm"
                ))
            })?,
        (_, Some(name)) if !context.policy.confirmed => {
            return Err(Error::Refused(format!(
                "{command} --migration {name} refused: pass --confirm to run it"
            )));
        }
        (_, Some(_)) => {}
    }
    let compiled = plan::select(registry.compile()?, Some(driver.backend()));
    let mut session = driver.session().await.map_err(Error::Driver)?;
    let outcome = locked(session.as_mut(), driver, context, &compiled, action, named).await;
    let closed = session.close().await.map_err(Error::Driver);
    let resolved = outcome?;
    closed?;
    Ok(resolved)
}

async fn locked(
    session: &mut dyn DynSession,
    driver: &dyn DynDriver,
    context: &RunContext,
    compiled: &[Compiled],
    action: RecoverAction,
    named: Option<&str>,
) -> Result<Vec<Resolved>> {
    session
        .lock(&context.metadata.run_id, &context.policy.lock)
        .await
        .map_err(Error::Driver)?;
    let result = resolve_all(session, driver, context, compiled, action, named).await;
    let unlocked = session.unlock().await.map_err(Error::Driver);
    let resolved = result?;
    unlocked?;
    Ok(resolved)
}

async fn resolve_all(
    session: &mut dyn DynSession,
    driver: &dyn DynDriver,
    context: &RunContext,
    compiled: &[Compiled],
    action: RecoverAction,
    named: Option<&str>,
) -> Result<Vec<Resolved>> {
    let snapshot = session.snapshot().await.map_err(Error::Driver)?;
    let mut open: Vec<Vec<OpenStep>> = Vec::new();
    for step in snapshot.blocking() {
        // A run that stopped between taking a step over and closing it
        // leaves two; the earliest decides, and all are closed together.
        match open
            .iter_mut()
            .find(|group| group[0].version == step.version && group[0].direction == step.direction)
        {
            Some(group) => group.push(step.clone()),
            None => open.push(vec![step.clone()]),
        }
    }
    if let Some(named) = named {
        let names: Vec<String> = open
            .iter()
            .map(|group| step_name(compiled, &group[0]))
            .collect();
        if !names.iter().any(|name| name == named) {
            return Err(Error::Recover(if names.is_empty() {
                format!("`{named}` is not interrupted; nothing is")
            } else {
                format!(
                    "`{named}` is not interrupted; these are: {}",
                    names.join(", ")
                )
            }));
        }
        open.retain(|group| step_name(compiled, &group[0]) == named);
    }
    let mut resolved = Vec::new();
    for group in open {
        let step = &group[0];
        let migration = compiled
            .iter()
            .find(|m| m.meta.version.get() == step.version);
        let name = step_name(compiled, step);
        let close = |note: &str| -> Vec<JournalEntry> {
            group.iter().map(|s| closing(s, action, note)).collect()
        };
        let note = match (action, migration) {
            (_, None) if step.version != 0 => {
                return Err(Error::Recover(format!(
                    "the interrupted step belongs to version {}, which has no definition; restore the migration file first",
                    step.version
                )));
            }
            (RecoverAction::Resume, Some(migration)) => {
                resume(session, driver, context, &snapshot, migration, step, close).await?
            }
            (action, None) => fresh(session, driver, context, action, close).await?,
            (RecoverAction::MarkApplied | RecoverAction::MarkRolledBack, Some(m)) => {
                let finished = action == RecoverAction::MarkApplied;
                let (change, note) = if finished {
                    (finish(&snapshot, m, step.direction), "recorded as finished")
                } else {
                    (None, "recorded as not started")
                };
                if let Some(change) = change {
                    session.record(&change).await.map_err(Error::Driver)?;
                }
                for entry in close(note) {
                    session.journal(&entry).await.map_err(Error::Driver)?;
                }
                note.to_owned()
            }
        };
        resolved.push(Resolved {
            name,
            direction: step.direction,
            step: step.step,
            note,
        });
    }
    Ok(resolved)
}

/// What a person calls the work an open step belongs to.
fn step_name(compiled: &[Compiled], step: &OpenStep) -> String {
    match compiled
        .iter()
        .find(|m| m.meta.version.get() == step.version)
    {
        Some(migration) => migration.meta.name.clone(),
        None if step.version == 0 => "migrate:fresh".to_owned(),
        None => step.version.to_string(),
    }
}

/// An interrupted `migrate:fresh` (version 0). Its drops cannot be undone, so
/// once one has happened the only way that leaves history and tables in
/// agreement is to finish the reset (ADR 0024).
async fn fresh(
    session: &mut dyn DynSession,
    driver: &dyn DynDriver,
    context: &RunContext,
    action: RecoverAction,
    close: impl Fn(&str) -> Vec<JournalEntry>,
) -> Result<String> {
    // It dropped tables, so naming it does not replace the guards.
    context
        .policy
        .check_destructive("recover of migrate:fresh")?;
    let inventory = session.inventory().await.map_err(Error::Driver)?;
    let schema = session.inspect().await.map_err(Error::Driver)?;
    let drops = super::fresh::managed_drops(&inventory, &schema);
    match action {
        RecoverAction::MarkRolledBack if super::fresh::begun(&inventory, &schema) => {
            return Err(Error::Recover(
                "migrate:fresh had already dropped something, so it cannot count as not started; use --resume, which drops the rest and empties the history".into(),
            ));
        }
        RecoverAction::MarkRolledBack => {
            let note = "nothing had been dropped";
            for entry in close(note) {
                session.journal(&entry).await.map_err(Error::Driver)?;
            }
            return Ok(note.to_owned());
        }
        RecoverAction::MarkApplied if !drops.is_empty() => {
            return Err(Error::Recover(
                "migrate:fresh has not dropped everything; use --resume, which drops the rest and empties the history".into(),
            ));
        }
        RecoverAction::Resume | RecoverAction::MarkApplied => {}
    }
    let note = "the reset is finished and the history is empty; run migrate";
    let job = Job {
        name: "migrate:fresh",
        version: 0,
        direction: Direction::Fresh,
        operations: &drops,
        custom: None,
        from: 0,
        takes_over: &close(note),
    };
    journaled::run(session, driver, context, &job, || {
        Some(HistoryChange::Reset)
    })
    .await?;
    Ok(note.to_owned())
}

/// The `recover` row that closes an open step.
fn closing(step: &OpenStep, action: RecoverAction, note: &str) -> JournalEntry {
    JournalEntry {
        run_id: RunId::from_stored(step.run_id.clone()),
        version: step.version,
        direction: Direction::Recover,
        step: step.step,
        phase: Phase::Outcome(StepResult::Ok),
        detail: Some(format!(
            "{} {} statement {}: {note}",
            action.as_str(),
            step.direction.as_str(),
            step.step
        )),
    }
}

/// The history change that says a direction finished, unless history
/// already says so.
fn finish(
    snapshot: &crate::Snapshot,
    migration: &Compiled,
    direction: Direction,
) -> Option<HistoryChange> {
    let applied = snapshot
        .applied
        .iter()
        .any(|row| row.version == migration.meta.version);
    match (direction, applied) {
        (Direction::Up, false) => Some(HistoryChange::Applied {
            row: NewRow {
                version: migration.meta.version,
                name: migration.meta.name.clone(),
                checksum: migration.checksum(),
                down_checksum: migration.down_checksum(),
                batch: Batch::next_after(snapshot.highest_batch()).get(),
                duration_ms: 0,
            },
            objects: inventory::changes(migration.meta.version, &migration.up),
        }),
        (Direction::Down, true) => Some(HistoryChange::Reverted {
            version: migration.meta.version,
            objects: inventory::changes(migration.meta.version, &migration.down),
        }),
        _ => None,
    }
}

/// Whether the schema shows an operation's effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Observed {
    Applied,
    NotApplied,
    Unknown,
}

fn observe(schema: &SchemaSnapshot, operation: &Operation) -> Observed {
    let table = |name: &str| schema.find(ObjectKind::Table, name);
    let has_column = |t: &str, c: &str| table(t).map(|t| t.columns.iter().any(|col| col.name == c));
    let yes = |applied: bool| {
        if applied {
            Observed::Applied
        } else {
            Observed::NotApplied
        }
    };
    match operation {
        Operation::CreateTable(t) => yes(table(t.name.as_str()).is_some()),
        Operation::DropTable(name) => yes(table(name.as_str()).is_none()),
        Operation::RenameTable { from, to } => match (table(from.as_str()), table(to.as_str())) {
            (None, Some(_)) => Observed::Applied,
            (Some(_), None) => Observed::NotApplied,
            _ => Observed::Unknown,
        },
        Operation::AddColumn { table: t, column } => {
            match has_column(t.as_str(), column.name.as_str()) {
                Some(found) => yes(found),
                None => Observed::Unknown,
            }
        }
        Operation::DropColumn { table: t, column } => match has_column(t.as_str(), column.as_str())
        {
            Some(found) => yes(!found),
            None => Observed::Unknown,
        },
        Operation::RenameColumn { table: t, from, to } => {
            match (
                has_column(t.as_str(), from.as_str()),
                has_column(t.as_str(), to.as_str()),
            ) {
                (Some(false), Some(true)) => Observed::Applied,
                (Some(true), Some(false)) => Observed::NotApplied,
                _ => Observed::Unknown,
            }
        }
        Operation::CreateIndex(index) => match schema.index(index.name.as_str()) {
            Some(found) if found.valid => Observed::Applied,
            // An invalid concurrent build must be dropped by hand first.
            Some(_) => Observed::Unknown,
            None => Observed::NotApplied,
        },
        Operation::DropIndex { name, .. } | Operation::DropDocumentIndex { name, .. } => {
            yes(schema.index(name.as_str()).is_none())
        }
        Operation::CreateDocumentIndex(index) => yes(schema.index(index.name.as_str()).is_some()),
        Operation::CreateCollection(c) => yes(schema
            .find(ObjectKind::Collection, c.name.as_str())
            .is_some()),
        Operation::DropCollection(name) => {
            yes(schema.find(ObjectKind::Collection, name.as_str()).is_none())
        }
        _ => Observed::Unknown,
    }
}

async fn resume(
    session: &mut dyn DynSession,
    driver: &dyn DynDriver,
    context: &RunContext,
    snapshot: &crate::Snapshot,
    migration: &Compiled,
    open: &OpenStep,
    close: impl Fn(&str) -> Vec<JournalEntry>,
) -> Result<String> {
    let operations = match open.direction {
        Direction::Up => &migration.up,
        Direction::Down => &migration.down,
        other => {
            return Err(Error::Recover(format!(
                "a {} step cannot be resumed; use --mark-applied or --mark-rolled-back",
                other.as_str()
            )));
        }
    };
    if operations
        .iter()
        .any(|operation| matches!(operation, Operation::Custom { .. }))
    {
        return Err(Error::Recover(format!(
            "`{}` runs native code, which cannot be resumed statement by statement; use --mark-applied or --mark-rolled-back",
            migration.meta.name
        )));
    }
    let positions = journaled::positions(driver, &migration.meta.name, operations)?;
    let index = usize::try_from(open.step)
        .unwrap_or(usize::MAX)
        .saturating_sub(1);
    let from = if index == positions.len() {
        // Every statement had finished; only the history row was missing.
        index
    } else {
        let Some(position) = positions.get(index) else {
            return Err(Error::Recover(format!(
                "`{}` no longer renders statement {}; it may have been edited. Use --mark-applied or --mark-rolled-back",
                migration.meta.name, open.step
            )));
        };
        let schema = session.inspect().await.map_err(Error::Driver)?;
        // An operation that renders to several statements shows its effect
        // only as a whole, so the schema cannot place one statement of it.
        let single = positions.iter().filter(|p| *p == position).count() == 1;
        match observe(&schema, &operations[*position]) {
            Observed::Applied if single => index + 1,
            Observed::NotApplied if single => index,
            _ => {
                return Err(Error::Recover(format!(
                    "cannot tell from the schema whether statement {} of `{}` took effect; inspect the database, then use --mark-applied or --mark-rolled-back",
                    open.step, migration.meta.name
                )));
            }
        }
    };
    let note = if from == positions.len() {
        "every statement had taken effect".to_owned()
    } else {
        format!("resumed from statement {} of {}", from + 1, positions.len())
    };
    let job = Job {
        name: &migration.meta.name,
        version: migration.meta.version.get(),
        direction: open.direction,
        operations,
        custom: None,
        from,
        takes_over: &close(&note),
    };
    journaled::run(session, driver, context, &job, || {
        finish(snapshot, migration, open.direction)
    })
    .await?;
    Ok(note)
}
