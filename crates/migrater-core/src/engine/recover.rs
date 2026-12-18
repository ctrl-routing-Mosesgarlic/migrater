//! `recover`: reconcile journaled steps an earlier run left unfinished.
use migrater_schema::{ObjectKind, Operation};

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
    let open: Vec<OpenStep> = snapshot.blocking().cloned().collect();
    let mut resolved = Vec::new();
    for step in open {
        let migration = compiled
            .iter()
            .find(|m| m.meta.version.get() == step.version);
        let name = migration.map_or_else(|| step.version.to_string(), |m| m.meta.name.clone());
        let note = match (action, migration) {
            (_, None) if step.version != 0 => {
                return Err(Error::Recover(format!(
                    "the interrupted step belongs to version {}, which has no definition; restore the migration file first",
                    step.version
                )));
            }
            (RecoverAction::Resume, Some(migration)) => {
                resume(session, driver, context, &snapshot, migration, &step).await?
            }
            (RecoverAction::Resume, None) => {
                return Err(Error::Recover(
                    "an interrupted migrate:fresh cannot be resumed; inspect the database and use --mark-rolled-back, then run migrate:fresh again".into(),
                ));
            }
            (RecoverAction::MarkApplied, Some(migration)) => {
                mark(session, &snapshot, migration, &step, true).await?;
                "recorded as finished".to_owned()
            }
            (RecoverAction::MarkRolledBack, Some(migration)) => {
                mark(session, &snapshot, migration, &step, false).await?;
                "recorded as not started".to_owned()
            }
            (_, None) => "recorded as resolved".to_owned(),
        };
        close(session, &step, action, &note).await?;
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
async fn close(
    session: &mut dyn DynSession,
    step: &OpenStep,
    action: RecoverAction,
    note: &str,
) -> Result<()> {
    let entry = JournalEntry {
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
    };
    session.journal(&entry).await.map_err(Error::Driver)
}

async fn mark(
    session: &mut dyn DynSession,
    snapshot: &crate::Snapshot,
    migration: &Compiled,
    step: &OpenStep,
    finished: bool,
) -> Result<()> {
    let applied = snapshot
        .applied
        .iter()
        .any(|row| row.version == migration.meta.version);
    let change = match (step.direction, finished, applied) {
        (Direction::Up, true, false) => Some(HistoryChange::Applied {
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
        (Direction::Down, true, true) => Some(HistoryChange::Reverted {
            version: migration.meta.version,
            objects: inventory::changes(migration.meta.version, &migration.down),
        }),
        _ => None,
    };
    if let Some(change) = change {
        session.record(&change).await.map_err(Error::Driver)?;
    }
    Ok(())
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
    let mut statements: Vec<(usize, String)> = Vec::new();
    for (position, operation) in operations.iter().enumerate() {
        if matches!(operation, Operation::Custom { .. }) {
            return Err(Error::Recover(format!(
                "`{}` runs native code, which cannot be resumed statement by statement; use --mark-applied or --mark-rolled-back",
                migration.meta.name
            )));
        }
        if matches!(
            driver.capability(operation),
            crate::driver::Capability::Skip
        ) {
            continue;
        }
        let rendered = session.statements(operation).await.map_err(Error::Driver)?;
        statements.extend(rendered.into_iter().map(|sql| (position, sql)));
    }
    let index = usize::try_from(open.step)
        .unwrap_or(usize::MAX)
        .saturating_sub(1);
    let Some((position, _)) = statements.get(index) else {
        return Err(Error::Recover(format!(
            "`{}` no longer renders statement {}; it may have been edited. Use --mark-applied or --mark-rolled-back",
            migration.meta.name, open.step
        )));
    };
    let schema = session.inspect().await.map_err(Error::Driver)?;
    let start = match (observe(&schema, &operations[*position]), open.result) {
        (Observed::Applied, _) => index + 1,
        (Observed::NotApplied, _) => index,
        (Observed::Unknown, _) => {
            return Err(Error::Recover(format!(
                "cannot tell from the schema whether statement {} of `{}` took effect; inspect the database, then use --mark-applied or --mark-rolled-back",
                open.step, migration.meta.name
            )));
        }
    };
    let run_id = &context.metadata.run_id;
    let version = migration.meta.version.get();
    for (offset, (position, sql)) in statements.iter().enumerate().skip(start) {
        let step = u32::try_from(offset + 1).unwrap_or(u32::MAX);
        let intent = JournalEntry::intent(
            run_id,
            version,
            open.direction,
            step,
            &format!(
                "{} (operation {}, resumed)",
                operations[*position].kind(),
                position + 1
            ),
        );
        session.journal(&intent).await.map_err(Error::Driver)?;
        if let Err(source) = session.run(sql).await {
            session
                .journal(&intent.outcome(StepResult::Failed))
                .await
                .map_err(Error::Driver)?;
            return Err(Error::StepFailed {
                migration: migration.meta.name.clone(),
                step,
                source,
            });
        }
        session
            .journal(&intent.outcome(StepResult::Ok))
            .await
            .map_err(Error::Driver)?;
    }
    mark(session, snapshot, migration, open, true).await?;
    Ok(format!(
        "resumed from statement {} of {}",
        start + 1,
        statements.len()
    ))
}
