//! Runs planned work on one session under one lock (§8).
use std::time::{Duration, Instant};

use migrater_schema::{Backend, Operation};

use super::journaled::{self, Job};
use crate::driver::{Capability, DynDriver, DynSession, DynTx};
use crate::migration::{BoxFuture, CustomContext};
use crate::observe::Event;
use crate::plan::Step;
use crate::report::{StepReport, StepState};
use crate::{
    Direction, DriverError, Error, ExecutionReport, HistoryChange, JournalEntry, LockBusy, NewRow,
    Result, RunContext, Snapshot, StepResult, TransactionMode, inventory,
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
        self.context.emit(&Event::Committed { batch });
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
        self.context.emit(&Event::LockAcquired {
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
        // A fresh is one transaction where the backend allows it, so that a
        // replay that fails brings back the tables and the history.
        let fresh = matches!(works.first(), Some(Work::Reset { .. }));
        let mut report = ExecutionReport::default();
        let mut index = 0;
        while index < works.len() {
            let end = if modes[index] == Mode::Transactional {
                let mut end = index + 1;
                if self.driver.batch_atomic() || (fresh && self.driver.reset_atomic()) {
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
        for (index, work) in group.iter().enumerate() {
            let mut done = self.in_transaction(tx.as_mut(), work).await;
            if done.is_ok()
                && index + 1 < group.len()
                && let Err(source) = tx.settle().await
            {
                done = Err(Error::Operation {
                    migration: work.name().to_owned(),
                    operation: work.operations().len(),
                    source,
                });
            }
            match done {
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
                // Report the cause. If the rollback fails too, the
                // connection is gone and the server rolls back.
                let _ = tx.rollback().await;
                Err(self.ended_itself(session, group, error).await)
            }
        }
    }

    /// SQL and native code can end the transaction they run in. Then this
    /// run's intent is still in the journal after the rollback.
    async fn ended_itself(
        &self,
        session: &mut dyn DynSession,
        group: &[Work],
        error: Error,
    ) -> Error {
        let foreign = group
            .iter()
            .flat_map(Work::operations)
            .any(|operation| matches!(operation, Operation::RawSql(_) | Operation::Custom { .. }));
        let Error::Operation {
            migration,
            operation,
            source,
        } = error
        else {
            return error;
        };
        let run_id = self.context.metadata.run_id.as_str();
        let kept = foreign
            && session
                .snapshot()
                .await
                .is_ok_and(|snapshot| snapshot.open.iter().any(|step| step.run_id == run_id));
        if kept {
            Error::TransactionEnded { migration, source }
        } else {
            Error::Operation {
                migration,
                operation,
                source,
            }
        }
    }

    async fn in_transaction(&self, tx: &mut dyn DynTx, work: &Work) -> Result<StepReport> {
        let started = Instant::now();
        self.context.emit(&Event::StepStarted {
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
                (_, Operation::RawSql(_)) => tx
                    .execute(operation)
                    .await
                    .map_err(|e| failed(journaled::below(e, 0)))?,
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
        self.context.emit(&Event::StepFinished {
            name: work.name(),
            duration: elapsed,
        });
        Ok(self.step_report(work, elapsed))
    }

    async fn journaled(&self, session: &mut dyn DynSession, work: &Work) -> Result<StepReport> {
        let started = Instant::now();
        self.context.emit(&Event::StepStarted {
            name: work.name(),
            direction: work.direction(),
        });
        let job = Job {
            name: work.name(),
            version: work.version(),
            direction: work.direction(),
            operations: work.operations(),
            custom: Some(work),
            from: 0,
            takes_over: &[],
        };
        journaled::run(session, self.driver, self.context, &job, || {
            Some(work.history(started.elapsed()))
        })
        .await?;
        let elapsed = started.elapsed();
        self.context.emit(&Event::StepFinished {
            name: work.name(),
            duration: elapsed,
        });
        Ok(self.step_report(work, elapsed))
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

pub(super) struct SessionContext<'t> {
    pub(super) session: &'t mut dyn DynSession,
    pub(super) backend: Backend,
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
