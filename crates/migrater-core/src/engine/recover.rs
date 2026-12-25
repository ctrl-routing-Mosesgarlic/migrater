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
    if action != RecoverAction::Resume {
        context
            .policy
            .check_destructive(&format!("recover --{}", action.as_str()))?;
    }
    let compiled = plan::select(registry.compile()?, Some(driver.backend()));
    let mut session = driver.session().await.map_err(Error::Driver)?;
    let outcome = locked(session.as_mut(), driver, context, &compiled, action).await;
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
) -> Result<Vec<Resolved>> {
    session
        .lock(&context.metadata.run_id, &context.policy.lock)
        .await
        .map_err(Error::Driver)?;
    let result = resolve_all(session, driver, context, compiled, action).await;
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
    let mut resolved = Vec::new();
    for group in open {
        let step = &group[0];
        let migration = compiled
            .iter()
            .find(|m| m.meta.version.get() == step.version);
        let name = migration.map_or_else(|| step.version.to_string(), |m| m.meta.name.clone());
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
            (RecoverAction::Resume, None) => {
                return Err(Error::Recover(
                    "an interrupted migrate:fresh cannot be resumed; inspect the database and use --mark-rolled-back, then run migrate:fresh again".into(),
                ));
            }
            (RecoverAction::MarkApplied | RecoverAction::MarkRolledBack, migration) => {
                let finished = action == RecoverAction::MarkApplied;
                let (change, note) = match migration {
                    Some(m) if finished => {
                        (finish(&snapshot, m, step.direction), "recorded as finished")
                    }
                    Some(_) => (None, "recorded as not started"),
                    None => (None, "recorded as resolved"),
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
