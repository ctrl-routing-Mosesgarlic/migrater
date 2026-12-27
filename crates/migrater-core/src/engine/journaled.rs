//! Runs one unit of work outside a transaction, statement by statement (D9).
//!
//! From the first intent to the history row there is always an open journal
//! step: the next statement's intent is written together with the outcome of
//! the one before it. A crash anywhere in between therefore blocks the next
//! run instead of leaving half a migration that looks pending.

use migrater_schema::{Backend, Operation};

use super::execute::{SessionContext, Work};
use crate::driver::{Capability, DynDriver, DynSession};
use crate::observe::Event;
use crate::{
    ConnectionLost, Direction, DriverError, Error, HistoryChange, JournalEntry, Result, RunContext,
    StatementError, StepResult,
};

/// What to run, and which open journal steps it takes over.
pub(super) struct Job<'a> {
    pub name: &'a str,
    pub version: u64,
    pub direction: Direction,
    pub operations: &'a [Operation],
    /// The migration whose `custom` steps may run; `recover` has none.
    pub custom: Option<&'a Work>,
    /// Statements before this one already took effect.
    pub from: usize,
    /// `recover` rows closing the steps this job takes over.
    pub takes_over: &'a [JournalEntry],
}

/// The operation each statement belongs to, in order. Uses `preview`, so an
/// operation the backend cannot express is refused before the first write.
pub(super) fn positions(
    driver: &dyn DynDriver,
    name: &str,
    operations: &[Operation],
) -> Result<Vec<usize>> {
    let mut positions = Vec::new();
    for (position, operation) in operations.iter().enumerate() {
        let count = match (driver.capability(operation), operation) {
            (Capability::Skip, _) => 0,
            (_, Operation::Custom { .. }) => 1,
            _ => driver
                .preview(operation)
                .map_err(|source| Error::Operation {
                    migration: name.to_owned(),
                    operation: position + 1,
                    source,
                })?
                .len(),
        };
        positions.extend(std::iter::repeat_n(position, count));
    }
    Ok(positions)
}

fn number(index: usize) -> u32 {
    u32::try_from(index + 1).unwrap_or(u32::MAX)
}

pub(super) async fn run(
    session: &mut dyn DynSession,
    driver: &dyn DynDriver,
    context: &RunContext,
    job: &Job<'_>,
    history: impl FnOnce() -> Option<HistoryChange>,
) -> Result<()> {
    let positions = positions(driver, job.name, job.operations)?;
    let intent = |index: usize| {
        let detail = match positions.get(index) {
            Some(position) => format!(
                "{} (operation {})",
                job.operations[*position].kind(),
                position + 1
            ),
            None => "no statements left".to_owned(),
        };
        JournalEntry::intent(
            &context.metadata.run_id,
            job.version,
            job.direction,
            number(index),
            &detail,
        )
    };
    let mut current = intent(job.from);
    session.journal(&current).await.map_err(Error::Driver)?;
    for entry in job.takes_over {
        session.journal(entry).await.map_err(Error::Driver)?;
    }
    let mut rendered: (usize, Vec<String>) = (usize::MAX, Vec::new());
    for index in job.from..positions.len() {
        let step = number(index);
        if context.cancel.is_cancelled() {
            // Stop before the next statement and say so in the journal.
            session
                .journal(&current.outcome(StepResult::Failed))
                .await
                .map_err(Error::Driver)?;
            return Err(Error::Cancelled);
        }
        context.emit(&Event::StatementStarted {
            name: job.name,
            statement: step,
        });
        let position = positions[index];
        let first = positions.partition_point(|p| *p < position);
        let ran = statement(
            session,
            driver.backend(),
            job,
            position,
            index - first,
            &mut rendered,
        )
        .await;
        if let Err(source) = ran {
            if source.is::<ConnectionLost>() {
                // The statement may or may not have happened. Try to say so;
                // if the connection is gone, the intent alone does.
                let _ = session
                    .journal(&current.outcome(StepResult::Ambiguous))
                    .await;
                return Err(ambiguous(job, step, source));
            }
            let operation = &job.operations[position];
            let statement = source.downcast_ref::<StatementError>();
            let said = statement.and_then(StatementError::left).map(str::to_owned);
            let clean = !matches!(operation, Operation::Custom { .. })
                && rendered.0 == position
                && rendered
                    .1
                    .get(index - first)
                    .is_some_and(|sql| driver.fails_cleanly(operation, sql));
            let changed = statement
                .and_then(StatementError::changed)
                .unwrap_or(!clean);
            // `failed` at the first statement means that nothing happened, so
            // the next run may start again. If that is not certain, a person
            // decides with `recover` (M20).
            let result = if changed && step == 1 {
                StepResult::Ambiguous
            } else {
                StepResult::Failed
            };
            session
                .journal(&current.outcome(result))
                .await
                .map_err(Error::Driver)?;
            let left = said.or_else(|| {
                changed.then(|| "may have left something behind; look at the database".to_owned())
            });
            let migration = job.name.to_owned();
            return Err(match left {
                Some(left) => Error::StepLeft {
                    migration,
                    step,
                    left,
                    source,
                },
                None => Error::StepFailed {
                    migration,
                    step,
                    source,
                },
            });
        }
        context.emit(&Event::StatementFinished {
            name: job.name,
            statement: step,
        });
        if index + 1 < positions.len() {
            let next = intent(index + 1);
            // Intent first, so a server without transactions also always
            // has an open step.
            let rows = [&next, &current.outcome(StepResult::Ok)];
            together(session, None, &rows)
                .await
                .map_err(|error| unrecorded(job, step, error))?;
            current = next;
        }
    }
    let change = history();
    let last = u32::try_from(positions.len()).unwrap_or(u32::MAX);
    together(
        session,
        change.as_ref(),
        &[&current.outcome(StepResult::Ok)],
    )
    .await
    .map_err(|error| unrecorded(job, last.max(1), error))
}

/// Renders an operation only when its turn comes: a SQLite rebuild reads the
/// table as the statements before it left it.
async fn statement(
    session: &mut dyn DynSession,
    backend: Backend,
    job: &Job<'_>,
    position: usize,
    offset: usize,
    rendered: &mut (usize, Vec<String>),
) -> std::result::Result<(), DriverError> {
    let operation = &job.operations[position];
    if let Operation::Custom { label } = operation {
        let Some(Work::Step { step, .. }) = job.custom else {
            return Err("native code cannot run here".into());
        };
        let mut context = SessionContext {
            session: &mut *session,
            backend,
        };
        return step.source.0.custom(label, &mut context).await;
    }
    if rendered.0 != position {
        *rendered = (position, session.statements(operation).await?);
    }
    let sql = rendered
        .1
        .get(offset)
        .ok_or("the driver rendered fewer statements than it previewed")?;
    session.run(sql).await.map_err(|error| match operation {
        Operation::RawSql(raw) => below(error, lines_before(&raw.sql, &rendered.1[..=offset])),
        _ => error,
    })
}

/// How many lines of `text` come before the last of `statements`, which are
/// pieces of it in order.
fn lines_before(text: &str, statements: &[String]) -> usize {
    let (mut start, mut end) = (0, 0);
    for statement in statements {
        if let Some(found) = text[end..].find(statement.as_str()) {
            start = end + found;
            end = start + statement.len();
        }
    }
    text[..start].matches('\n').count()
}

/// Makes a database error count its line from the start of the file.
pub(super) fn below(error: DriverError, lines: usize) -> DriverError {
    match error.downcast::<StatementError>() {
        Ok(error) => Box::new(error.below(lines)),
        Err(error) => error,
    }
}

/// Writes a history change and journal rows in one small transaction. The
/// change goes first, so a server without transactions keeps the step open
/// until everything else is written.
async fn together(
    session: &mut dyn DynSession,
    change: Option<&HistoryChange>,
    rows: &[&JournalEntry],
) -> std::result::Result<(), DriverError> {
    let mut tx = session.begin().await?;
    let written = async {
        if let Some(change) = change {
            tx.record(change).await?;
        }
        for row in rows {
            tx.journal(row).await?;
        }
        Ok(())
    }
    .await;
    match written {
        Ok(()) => tx.commit().await,
        Err(error) => {
            // The write error is the cause worth reporting. An open
            // transaction ends with the session, which is closed next.
            let _ = tx.rollback().await;
            Err(error)
        }
    }
}

fn ambiguous(job: &Job<'_>, step: u32, source: DriverError) -> Error {
    Error::Ambiguous {
        migration: job.name.to_owned(),
        step,
        source,
    }
}

/// The statement ran, but recording that failed: its intent stays open, so
/// the next run needs `recover`, whatever the reason was.
fn unrecorded(job: &Job<'_>, step: u32, error: DriverError) -> Error {
    ambiguous(job, step, error)
}
