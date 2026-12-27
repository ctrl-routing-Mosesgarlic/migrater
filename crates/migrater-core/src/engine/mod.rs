//! The typestate engine: `Migrator<Unvalidated>` → `Validated` → `Planned`
//! → `execute()`, which consumes the plan (M7).
mod baseline;
mod execute;
mod fresh;
mod journaled;
mod recover;
mod rollback;
mod seed;

use migrater_schema::Operation;

pub use baseline::{Adopted, adopt, adopt_database, baseline};
use execute::{Executor, Work};
pub use recover::{RecoverAction, Resolved, recover, recover_named};
pub use seed::{SeedOptions, SeedReport, preview as seed_preview, seed};

use crate::plan::{self, Plan, StatusRow, Stopped};
use crate::registry::Compiled;
use crate::report::{StepReport, StepState};
use crate::{Direction, DynDriver, Error, ExecutionReport, Registry, Result, RunContext, Snapshot};

/// State fields are private, so only a transition below can produce a state.
pub struct Unvalidated {
    registry: Registry,
}
pub struct Validated {
    ordered: Vec<Compiled>,
}
pub struct Planned {
    plan: Plan,
    works: Vec<Work>,
    /// The destructive command this plan belongs to, checked at execution.
    guard: Option<&'static str>,
    /// What `migrate:fresh` would drop, for previews.
    reset: Vec<Operation>,
}

pub struct Migrator<State> {
    driver: Box<dyn DynDriver>,
    snapshot: Snapshot,
    context: RunContext,
    state: State,
}

impl Migrator<Unvalidated> {
    /// Starts from a registry, a driver and the snapshot read from it.
    pub fn new(registry: Registry, driver: impl DynDriver + 'static, snapshot: Snapshot) -> Self {
        Self::boxed(registry, Box::new(driver), snapshot)
    }

    /// Like [`Migrator::new`], with a driver chosen at run time.
    pub fn boxed(registry: Registry, driver: Box<dyn DynDriver>, snapshot: Snapshot) -> Self {
        Self {
            driver,
            snapshot,
            context: RunContext::default(),
            state: Unvalidated { registry },
        }
    }

    /// Replaces the default context (production policy, no observer).
    #[must_use]
    pub fn with_context(mut self, context: RunContext) -> Self {
        self.context = context;
        self
    }

    /// Checks identity, duplicates, drafts, shape, references, cycles and
    /// backend capabilities, with no database.
    pub fn validate(self) -> Result<Migrator<Validated>> {
        let backend = self.driver.backend();
        let compiled = plan::select(self.state.registry.compile()?, Some(backend));
        let ordered = plan::order(compiled)?;
        for migration in &ordered {
            for operations in [&migration.up, &migration.down] {
                let step = plan::Step {
                    version: migration.meta.version,
                    name: migration.meta.name.clone(),
                    checksum: migration.checksum(),
                    down_checksum: migration.down_checksum(),
                    transaction: migration.meta.transaction,
                    operations: operations.clone(),
                    source: migration.source.clone(),
                };
                execute::check_capabilities(self.driver.as_ref(), std::slice::from_ref(&step))?;
            }
        }
        Ok(Migrator {
            driver: self.driver,
            snapshot: self.snapshot,
            context: self.context,
            state: Validated { ordered },
        })
    }
}

impl Migrator<Validated> {
    /// Pending migrations as one new batch.
    pub fn plan(self) -> Result<Migrator<Planned>> {
        let allow = self.context.policy.allow_out_of_order;
        let plan = plan::pending(&self.state.ordered, &self.snapshot, allow)?;
        let works = forward(&plan);
        Ok(self.planned(plan, works, None, Vec::new()))
    }

    pub(super) fn planned(
        self,
        plan: Plan,
        works: Vec<Work>,
        guard: Option<&'static str>,
        reset: Vec<Operation>,
    ) -> Migrator<Planned> {
        self.context
            .emit(&crate::observe::Event::Planned { steps: works.len() });
        Migrator {
            driver: self.driver,
            snapshot: self.snapshot,
            context: self.context,
            state: Planned {
                plan,
                works,
                guard,
                reset,
            },
        }
    }
}

pub(super) fn forward(plan: &Plan) -> Vec<Work> {
    plan.steps
        .iter()
        .map(|step| Work::Step {
            step: step.clone(),
            direction: crate::Direction::Up,
            batch: plan.batch,
        })
        .collect()
}

impl Migrator<Planned> {
    /// What a dry run prints. Reading it changes nothing.
    pub fn preview(&self) -> &Plan {
        &self.state.plan
    }

    /// Every unit with the statements it would run, rendered without a
    /// connection. Reading it changes nothing.
    pub fn dry_run(&self) -> Result<ExecutionReport> {
        let mut report = ExecutionReport {
            dry_run: true,
            ..ExecutionReport::default()
        };
        if !self.state.reset.is_empty() {
            report.steps.push(StepReport {
                name: "fresh".into(),
                version: crate::Version::MIN,
                state: StepState::Pending,
                duration_ms: None,
                statements: self.render(&self.state.reset)?,
            });
        }
        for work in &self.state.works {
            let Work::Step { step, batch, .. } = work else {
                continue;
            };
            report.batch = Some(*batch);
            report.steps.push(StepReport {
                name: step.name.clone(),
                version: step.version,
                state: StepState::Pending,
                duration_ms: None,
                statements: self.render(&step.operations)?,
            });
        }
        Ok(report)
    }

    fn render(&self, operations: &[Operation]) -> Result<Vec<String>> {
        let mut statements = Vec::new();
        for operation in operations {
            statements.extend(self.driver.preview(operation).map_err(Error::Driver)?);
        }
        Ok(statements)
    }

    /// The destructive command this plan needs guards for, if any.
    pub fn guarded_command(&self) -> Option<&'static str> {
        self.state.guard
    }

    /// Consumes the plan, so the same plan cannot run twice.
    pub async fn execute(self) -> Result<ExecutionReport> {
        if let Some(command) = self.state.guard {
            self.context.policy.check_destructive(command)?;
        }
        if self.state.works.is_empty() {
            return Ok(ExecutionReport::default());
        }
        Executor {
            driver: self.driver.as_ref(),
            context: &self.context,
        }
        .run(self.state.works, &self.snapshot)
        .await
    }
}

/// The outcome of `migrate:validate`.
#[derive(Debug, Clone, Default)]
pub struct Validation {
    /// Drafts, listed as warnings; they never run.
    pub drafts: Vec<String>,
    /// Finished migrations in the order they would run.
    pub ordered: Vec<String>,
    /// Drift against history; empty offline.
    pub drift: Vec<StatusRow>,
}

/// Checks the registry, graph and capabilities, and, unless `offline`,
/// history drift through a side-effect-free read (D1). Drafts are warnings;
/// a finished migration that depends on a draft is an error.
pub async fn validate(
    registry: &Registry,
    driver: &dyn DynDriver,
    offline: bool,
) -> Result<Validation> {
    let compiled = plan::select(registry.compile()?, Some(driver.backend()));
    plan::graph_identities(&compiled)?;
    let (drafts, finished): (Vec<Compiled>, Vec<Compiled>) =
        compiled.iter().cloned().partition(|m| m.meta.draft);
    for migration in &finished {
        for dependency in &migration.meta.depends_on {
            if drafts.iter().any(|d| {
                &d.meta.name == dependency || d.meta.version.get().to_string() == *dependency
            }) {
                return Err(Error::DraftDependency {
                    migration: migration.meta.name.clone(),
                    dependency: dependency.clone(),
                });
            }
        }
    }
    let ordered = plan::order(finished)?;
    for migration in &ordered {
        for operations in [&migration.up, &migration.down] {
            let step = plan::Step {
                version: migration.meta.version,
                name: migration.meta.name.clone(),
                checksum: migration.checksum(),
                down_checksum: migration.down_checksum(),
                transaction: migration.meta.transaction,
                operations: operations.clone(),
                source: migration.source.clone(),
            };
            execute::check_capabilities(driver, std::slice::from_ref(&step))?;
        }
    }
    let drift = if offline {
        Vec::new()
    } else {
        let snapshot = driver.read_snapshot().await.map_err(Error::Driver)?;
        plan::status(&compiled, &snapshot)
            .into_iter()
            .filter(|row| row.state.is_problem() && row.state != crate::MigrationState::Draft)
            .collect()
    };
    Ok(Validation {
        drafts: drafts.iter().map(|d| d.meta.name.clone()).collect(),
        ordered: ordered.iter().map(|m| m.meta.name.clone()).collect(),
        drift,
    })
}

/// What would fail or go wrong when it runs, although the files are valid:
/// statements that cannot run in the transaction their migration gets, and
/// statements that begin or end one. Reads only the
/// registry.
pub fn warnings(registry: &Registry, driver: &dyn DynDriver) -> Result<Vec<String>> {
    let mut found = Vec::new();
    for migration in plan::select(registry.compile()?, Some(driver.backend())) {
        for (side, operations) in [("up", &migration.up), ("down", &migration.down)] {
            let outside = by_statement(driver, migration.meta.transaction, operations);
            if migration.meta.draft {
                continue;
            }
            for (line, statement) in operations
                .iter()
                .flat_map(|operation| driver.transaction_control(operation))
            {
                let why = if outside {
                    "Migrater runs and records every statement here by itself, so a transaction around several does not hold"
                } else {
                    "Migrater already runs this migration in a transaction, and a file that ends it can be left half done"
                };
                found.push(format!(
                    "`{}` ({side}, line {line}): {statement} should not be here. {why}; remove it",
                    migration.meta.name
                ));
            }
            if outside {
                continue;
            }
            for operation in operations {
                for (line, statement) in driver.outside_only(operation) {
                    found.push(format!(
                        "`{}` ({side}, line {line}): {statement} cannot run inside a transaction; set `transaction = \"disabled\"` for this migration",
                        migration.meta.name
                    ));
                }
            }
        }
    }
    Ok(found)
}

/// Every migration and history row, drafts included, with all drift
/// reported at once. Reads only through `read_snapshot` (D1).
pub async fn status(registry: &Registry, driver: &dyn DynDriver) -> Result<Vec<StatusRow>> {
    let rows = status_with_steps(registry, driver).await?;
    Ok(rows.into_iter().map(|(row, _)| row).collect())
}

/// Like [`status`], and for a migration that stopped part-way, where. There
/// is no answer for one that runs in a transaction: Migrater sends it whole.
pub async fn status_with_steps(
    registry: &Registry,
    driver: &dyn DynDriver,
) -> Result<Vec<(StatusRow, Option<Stopped>)>> {
    let compiled = plan::select(registry.compile()?, Some(driver.backend()));
    plan::graph_identities(&compiled)?;
    let snapshot = driver.read_snapshot().await.map_err(Error::Driver)?;
    let rows = plan::status(&compiled, &snapshot);
    Ok(rows
        .into_iter()
        .map(|row| {
            let stopped = Stopped::find(&snapshot, row.version).filter(|stopped| {
                compiled
                    .iter()
                    .find(|m| m.meta.version == row.version)
                    .is_some_and(|m| {
                        let operations = match stopped.direction {
                            Direction::Down => &m.down,
                            _ => &m.up,
                        };
                        by_statement(driver, m.meta.transaction, operations)
                    })
            });
            (row, stopped)
        })
        .collect())
}

/// Whether these operations run outside a transaction, one at a time.
fn by_statement(
    driver: &dyn DynDriver,
    transaction: crate::TransactionMode,
    operations: &[migrater_schema::Operation],
) -> bool {
    transaction == crate::TransactionMode::Disabled
        || operations
            .iter()
            .any(|operation| driver.capability(operation) == crate::Capability::OutsideTransaction)
}
