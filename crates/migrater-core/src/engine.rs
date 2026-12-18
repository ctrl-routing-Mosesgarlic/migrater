use crate::driver::{DynSession, DynTx};
use crate::migration::Compiled;
use crate::{DynDriver, Error, Plan, Registry, Result, Snapshot, Version, plan};

/// State fields are private, so only a transition below can produce a state.
pub struct Unvalidated {
    registry: Registry,
}
pub struct Validated {
    ordered: Vec<Compiled>,
}
pub struct Planned {
    plan: Plan,
}

pub struct Migrator<State> {
    driver: Box<dyn DynDriver>,
    snapshot: Snapshot,
    state: State,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub batch: Option<i64>,
    pub applied: Vec<Version>,
}

impl Migrator<Unvalidated> {
    pub fn new(registry: Registry, driver: impl DynDriver + 'static, snapshot: Snapshot) -> Self {
        Self {
            driver: Box::new(driver),
            snapshot,
            state: Unvalidated { registry },
        }
    }

    pub fn validate(self) -> Result<Migrator<Validated>> {
        let ordered = plan::order(self.state.registry.compile()?)?;
        Ok(Migrator {
            driver: self.driver,
            snapshot: self.snapshot,
            state: Validated { ordered },
        })
    }
}

impl Migrator<Validated> {
    pub fn plan(self) -> Result<Migrator<Planned>> {
        let plan = plan::pending(&self.state.ordered, &self.snapshot)?;
        Ok(Migrator {
            driver: self.driver,
            snapshot: self.snapshot,
            state: Planned { plan },
        })
    }
}

impl Migrator<Planned> {
    /// What a dry run prints. Reading it changes nothing.
    pub fn preview(&self) -> &Plan {
        &self.state.plan
    }

    /// Consumes the plan, so the same plan cannot run twice.
    pub async fn execute(self) -> Result<Report> {
        let plan = self.state.plan;
        if plan.steps.is_empty() {
            return Ok(Report {
                batch: None,
                applied: Vec::new(),
            });
        }
        let mut session = self.driver.session().await.map_err(Error::Driver)?;
        let outcome = locked(session.as_mut(), &plan, &self.snapshot).await;
        // Closed on every path, and awaited, before anything is reported.
        let closed = session.close().await.map_err(Error::Driver);
        outcome?;
        closed?;
        let applied = plan.steps.iter().map(|step| step.version).collect();
        Ok(Report {
            batch: Some(plan.batch),
            applied,
        })
    }
}

/// Lock, recheck, apply and commit, or roll back. Rollback is awaited on
/// purpose: dropping the transaction would only queue it.
async fn locked(session: &mut dyn DynSession, plan: &Plan, planned_from: &Snapshot) -> Result<()> {
    let mut tx = session.begin_locked().await.map_err(Error::Driver)?;
    match apply(tx.as_mut(), plan, planned_from).await {
        Ok(()) => tx.commit().await.map_err(Error::Driver),
        Err(error) => {
            tx.rollback().await.map_err(Error::Driver)?;
            Err(error)
        }
    }
}

async fn apply(tx: &mut dyn DynTx, plan: &Plan, planned_from: &Snapshot) -> Result<()> {
    if tx.snapshot().await.map_err(Error::Driver)? != *planned_from {
        return Err(Error::StalePlan);
    }
    for step in &plan.steps {
        for (operation, body) in step.operations.iter().enumerate() {
            tx.execute(body).await.map_err(|source| Error::Operation {
                migration: step.name.clone(),
                operation: operation + 1,
                source,
            })?;
        }
        tx.record(step, plan.batch).await.map_err(Error::Driver)?;
    }
    Ok(())
}
