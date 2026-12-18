//! Runs planned work on one session under one lock (§8).
use std::time::{Duration, Instant};

use migrater_schema::{Backend, Operation};

use crate::driver::{Capability, DynDriver, DynSession, DynTx};
use crate::migration::{BoxFuture, CustomContext};
use crate::observe::Event;
use crate::plan::Step;
use crate::report::{StepReport, StepState};
use crate::{
    ConnectionLost, Direction, DriverError, Error, ExecutionReport, HistoryChange, JournalEntry,
    LockBusy, NewRow, Result, RunContext, Snapshot, StepResult, TransactionMode, inventory,
};

/// One unit of work: a migration in one direction, or a project reset.
#[derive(Debug, Clone)]
pub(crate) enum Work {
    Step {
        step: Step,
        direction: Direction,
        batch: i64,
    },
    /// `migrate:fresh`: drop the managed objects and clear history.
    Reset { operations: Vec<Operation> },
}

impl Work {
    fn operations(&self) -> &[Operation] {
        match self {
            Self::Step { step, .. } => &step.operations,
            Self::Reset { operations } => operations,
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Step { step, .. } => &step.name,
            Self::Reset { .. } => "migrate:fresh",
        }
    }

    fn version(&self) -> u64 {
        match self {
            Self::Step { step, .. } => step.version.get(),
            Self::Reset { .. } => 0,
        }
    }

    fn direction(&self) -> Direction {
        match self {
            Self::Step { direction, .. } => *direction,
            Self::Reset { .. } => Direction::Fresh,
        }
    }

    fn transaction(&self) -> TransactionMode {
        match self {
            Self::Step { step, .. } => step.transaction,
            Self::Reset { .. } => TransactionMode::Preferred,
        }
    }

    fn history(&self, duration: Duration) -> HistoryChange {
        match self {
            Self::Step {
                step,
                direction: Direction::Down,
                ..
            } => HistoryChange::Reverted {
                version: step.version,
                objects: inventory::changes(step.version, &step.operations),
            },
            Self::Step { step, batch, .. } => HistoryChange::Applied {
                row: NewRow {
                    version: step.version,
                    name: step.name.clone(),
                    checksum: step.checksum.clone(),
                    down_checksum: step.down_checksum.clone(),
                    batch: *batch,
                    duration_ms: i64::try_from(duration.as_millis()).unwrap_or(i64::MAX),
                },
                objects: inventory::changes(step.version, &step.operations),
            },
            Self::Reset { .. } => HistoryChange::Reset,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Transactional,
    Journaled,
}

/// Decides every unit's mode before the first write. A `Required` step
/// that needs to run outside a transaction is refused here.
fn negotiate(driver: &dyn DynDriver, works: &[Work]) -> Result<Vec<Mode>> {
    let backend = driver.backend();
    works
        .iter()
        .map(|work| {
            let mut outside = None;
            for operation in work.operations() {
                match driver.capability(operation) {
                    Capability::Transactional | Capability::Skip => {}
                    Capability::OutsideTransaction => {
                        outside.get_or_insert(operation.kind());
                    }
                    Capability::Unsupported(_) => {
                        return Err(Error::Unsupported {
                            migration: work.name().to_owned(),
                            operation: operation.kind(),
                            backend,
                        });
                    }
                }
            }
            match (work.transaction(), outside) {
                (TransactionMode::Required, Some(operation)) => Err(Error::TransactionRequired {
                    migration: work.name().to_owned(),
                    operation,
                    backend,
                }),
                (TransactionMode::Disabled, _) | (_, Some(_)) => Ok(Mode::Journaled),
                _ => Ok(Mode::Transactional),
            }
        })
        .collect()
}

/// Checks every unit can run on this backend, without a connection.
pub(crate) fn check_capabilities(driver: &dyn DynDriver, steps: &[Step]) -> Result<()> {
    let works: Vec<Work> = steps
        .iter()
        .map(|step| Work::Step {
            step: step.clone(),
            direction: Direction::Up,
            batch: 1,
        })
        .collect();
    negotiate(driver, &works).map(|_| ())
}

pub(crate) struct Executor<'a> {
    pub driver: &'a dyn DynDriver,
    pub context: &'a RunContext,
}

impl Executor<'_> {
    /// Opens the session, runs everything under the lock, and closes the
    /// session, awaited, on every path before reporting (D2).
    pub(crate) async fn run(
        &self,
        works: Vec<Work>,
        planned_from: &Snapshot,
    ) -> Result<ExecutionReport> {
        let started = Instant::now();
        let modes = negotiate(self.driver, &works)?;
        if self.context.cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let mut session = self.driver.session().await.map_err(Error::Driver)?;
        let outcome = self
            .locked(session.as_mut(), &works, &modes, planned_from)
            .await;
        let closed = session.close().await.map_err(Error::Driver);
        let mut report = outcome?;
        closed?;
        report.duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let batch = report.batch;
        self.context.observer.event(&Event::Committed { batch });
        Ok(report)
    }

    async fn locked(
        &self,
        session: &mut dyn DynSession,
        works: &[Work],
        modes: &[Mode],
        planned_from: &Snapshot,
    ) -> Result<ExecutionReport> {
        let run_id = &self.context.metadata.run_id;
        let lock = session
            .lock(run_id, &self.context.policy.lock)
            .await
            .map_err(|error| match error.downcast::<LockBusy>() {
                Ok(busy) => Error::LockTimeout { waited: busy.0 },
                Err(error) => Error::Driver(error),
            })?;
        self.context.observer.event(&Event::LockAcquired {
            waited: lock.waited,
        });
        let result = self.under_lock(session, works, modes, planned_from).await;
        let unlocked = session.unlock().await.map_err(Error::Driver);
        let mut report = result?;
        unlocked?;
        report.lock_wait_ms = u64::try_from(lock.waited.as_millis()).unwrap_or(u64::MAX);
        Ok(report)
    }

    async fn under_lock(
        &self,
        session: &mut dyn DynSession,
        works: &[Work],
        modes: &[Mode],
        planned_from: &Snapshot,
    ) -> Result<ExecutionReport> {
        // D3: the plan is only valid if history is what it was planned from.
        if session.snapshot().await.map_err(Error::Driver)? != *planned_from {
            return Err(Error::StalePlan);
        }
        let mut report = ExecutionReport::default();
        let mut index = 0;
        while index < works.len() {
            let end = if modes[index] == Mode::Transactional {
                let mut end = index + 1;
                if self.driver.batch_atomic() {
                    while end < works.len() && modes[end] == Mode::Transactional {
                        end += 1;
                    }
                }
                end
            } else {
                index + 1
            };
            let group = &works[index..end];
            let done = if self.context.cancel.is_cancelled() {
                Err(Error::Cancelled)
            } else if modes[index] == Mode::Transactional {
                self.transactional(session, group).await
            } else {
                self.journaled(session, &group[0])
                    .await
                    .map(|step| vec![step])
            };
            match done {
                Ok(steps) => {
                    for (work, step) in group.iter().zip(steps) {
                        if let Work::Step {
                            step: planned,
                            batch,
                            ..
                        } = work
                        {
                            report.applied.push(planned.version);
                            report.batch = Some(*batch);
                        }
                        report.steps.push(step);
                    }
                }
                Err(error) if report.steps.is_empty() => return Err(error),
                Err(error) => {
                    return Err(Error::Partial {
                        completed: report.steps.iter().map(|s| s.name.clone()).collect(),
                        source: Box::new(error),
                    });
                }
            }
            index = end;
        }
        Ok(report)
    }

    /// One transaction for the whole group. Rollback is awaited on purpose:
    /// dropping the transaction would only queue it.
    async fn transactional(
        &self,
        session: &mut dyn DynSession,
        group: &[Work],
    ) -> Result<Vec<StepReport>> {
        let mut tx = session.begin().await.map_err(Error::Driver)?;
        let mut reports = Vec::with_capacity(group.len());
        let mut outcome = Ok(());
        for work in group {
            match self.in_transaction(tx.as_mut(), work).await {
                Ok(report) => reports.push(report),
                Err(error) => {
                    outcome = Err(error);
                    break;
                }
            }
        }
        match outcome {
            Ok(()) => {
                tx.commit().await.map_err(Error::Driver)?;
                Ok(reports)
            }
            Err(error) => {
                tx.rollback().await.map_err(Error::Driver)?;
                Err(error)
            }
        }
    }

    async fn in_transaction(&self, tx: &mut dyn DynTx, work: &Work) -> Result<StepReport> {
        let started = Instant::now();
        let observer = &self.context.observer;
        observer.event(&Event::StepStarted {
            name: work.name(),
            direction: work.direction(),
        });
        let intent = JournalEntry::intent(
            &self.context.metadata.run_id,
            work.version(),
            work.direction(),
            1,
            "transaction",
        );
        tx.journal(&intent).await.map_err(Error::Driver)?;
        let backend = self.driver.backend();
        for (position, operation) in work.operations().iter().enumerate() {
            if self.context.cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let failed = |source: DriverError| Error::Operation {
                migration: work.name().to_owned(),
                operation: position + 1,
                source,
            };
            match (self.driver.capability(operation), operation) {
                (Capability::Skip, _) => {}
                (_, Operation::Custom { label }) => {
                    let Work::Step { step, .. } = work else {
                        continue;
                    };
                    let mut context = TxContext { tx, backend };
                    step.source
                        .0
                        .custom(label, &mut context)
                        .await
                        .map_err(failed)?;
                }
                _ => tx.execute(operation).await.map_err(failed)?,
            }
        }
        let elapsed = started.elapsed();
        tx.record(&work.history(elapsed))
            .await
            .map_err(Error::Driver)?;
        tx.journal(&intent.outcome(StepResult::Ok))
            .await
            .map_err(Error::Driver)?;
        observer.event(&Event::StepFinished {
            name: work.name(),
            duration: elapsed,
        });
        Ok(self.step_report(work, elapsed))
    }

    /// D9: intent, exactly one statement, outcome. The last outcome and the
    /// history row share one small transaction.
    async fn journaled(&self, session: &mut dyn DynSession, work: &Work) -> Result<StepReport> {
        let started = Instant::now();
        let observer = &self.context.observer;
        let run_id = &self.context.metadata.run_id;
        let backend = self.driver.backend();
        observer.event(&Event::StepStarted {
            name: work.name(),
            direction: work.direction(),
        });
        let mut units: Vec<(usize, Unit)> = Vec::new();
        for (position, operation) in work.operations().iter().enumerate() {
            match (self.driver.capability(operation), operation) {
                (Capability::Skip, _) => {}
                (_, Operation::Custom { label }) => {
                    units.push((position, Unit::Custom(label.clone())))
                }
                _ => {
                    let statements =
                        session
                            .statements(operation)
                            .await
                            .map_err(|source| Error::Operation {
                                migration: work.name().to_owned(),
                                operation: position + 1,
                                source,
                            })?;
                    units.extend(statements.into_iter().map(|sql| (position, Unit::Sql(sql))));
                }
            }
        }
        let total = units.len();
        let mut step: u32 = 0;
        for (index, (position, unit)) in units.iter().enumerate() {
            step += 1;
            let detail = format!(
                "{} (operation {})",
                work.operations()[*position].kind(),
                position + 1
            );
            let intent =
                JournalEntry::intent(run_id, work.version(), work.direction(), step, &detail);
            if self.context.cancel.is_cancelled() {
                // Stop before the next statement and say so in the journal.
                session.journal(&intent).await.map_err(Error::Driver)?;
                session
                    .journal(&intent.outcome(StepResult::Failed))
                    .await
                    .map_err(Error::Driver)?;
                return Err(Error::Cancelled);
            }
            session.journal(&intent).await.map_err(Error::Driver)?;
            observer.event(&Event::StatementStarted {
                name: work.name(),
                statement: step,
            });
            let ran = match unit {
                Unit::Sql(sql) => session.run(sql).await,
                Unit::Custom(label) => match work {
                    Work::Step { step: planned, .. } => {
                        let mut context = SessionContext {
                            session: &mut *session,
                            backend,
                        };
                        planned.source.0.custom(label, &mut context).await
                    }
                    Work::Reset { .. } => Ok(()),
                },
            };
            if let Err(source) = ran {
                if source.is::<ConnectionLost>() {
                    // The statement may or may not have happened. Try to say
                    // so; if the connection is gone, the intent alone does.
                    let _ = session
                        .journal(&intent.outcome(StepResult::Ambiguous))
                        .await;
                    return Err(Error::Ambiguous {
                        migration: work.name().to_owned(),
                        step,
                        source,
                    });
                }
                session
                    .journal(&intent.outcome(StepResult::Failed))
                    .await
                    .map_err(Error::Driver)?;
                return Err(Error::StepFailed {
                    migration: work.name().to_owned(),
                    step,
                    source,
                });
            }
            observer.event(&Event::StatementFinished {
                name: work.name(),
                statement: step,
            });
            if index + 1 < total {
                session
                    .journal(&intent.outcome(StepResult::Ok))
                    .await
                    .map_err(Error::Driver)?;
            } else {
                self.finish(session, work, &intent, started.elapsed())
                    .await?;
            }
        }
        if total == 0 {
            let intent =
                JournalEntry::intent(run_id, work.version(), work.direction(), 1, "no statements");
            session.journal(&intent).await.map_err(Error::Driver)?;
            self.finish(session, work, &intent, started.elapsed())
                .await?;
        }
        let elapsed = started.elapsed();
        observer.event(&Event::StepFinished {
            name: work.name(),
            duration: elapsed,
        });
        Ok(self.step_report(work, elapsed))
    }

    async fn finish(
        &self,
        session: &mut dyn DynSession,
        work: &Work,
        intent: &JournalEntry,
        elapsed: Duration,
    ) -> Result<()> {
        let mut tx = session.begin().await.map_err(Error::Driver)?;
        let written = async {
            tx.journal(&intent.outcome(StepResult::Ok)).await?;
            tx.record(&work.history(elapsed)).await
        }
        .await;
        match written {
            Ok(()) => tx.commit().await.map_err(Error::Driver),
            Err(error) => {
                tx.rollback().await.map_err(Error::Driver)?;
                Err(Error::Driver(error))
            }
        }
    }

    fn step_report(&self, work: &Work, elapsed: Duration) -> StepReport {
        let (version, state) = match work {
            Work::Step {
                step,
                direction: Direction::Down,
                ..
            } => (step.version, StepState::Reverted),
            Work::Step { step, .. } => (step.version, StepState::Applied),
            Work::Reset { .. } => (crate::Version::MIN, StepState::Reverted),
        };
        StepReport {
            name: match work {
                Work::Reset { .. } => "fresh".to_owned(),
                Work::Step { .. } => work.name().to_owned(),
            },
            version,
            state,
            duration_ms: Some(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)),
            statements: Vec::new(),
        }
    }
}

enum Unit {
    Sql(String),
    Custom(String),
}

struct TxContext<'t, 'u> {
    tx: &'t mut (dyn DynTx + 'u),
    backend: Backend,
}

impl CustomContext for TxContext<'_, '_> {
    fn backend(&self) -> Backend {
        self.backend
    }

    fn execute<'a>(
        &'a mut self,
        statement: &'a str,
    ) -> BoxFuture<'a, std::result::Result<(), DriverError>> {
        self.tx.run(statement)
    }
}

struct SessionContext<'t> {
    session: &'t mut dyn DynSession,
    backend: Backend,
}

impl CustomContext for SessionContext<'_> {
    fn backend(&self) -> Backend {
        self.backend
    }

    fn execute<'a>(
        &'a mut self,
        statement: &'a str,
    ) -> BoxFuture<'a, std::result::Result<(), DriverError>> {
        self.session.run(statement)
    }
}
