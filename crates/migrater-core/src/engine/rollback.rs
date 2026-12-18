//! Inverse plans: rollback of the last batches, and refresh.
use std::collections::BTreeSet;

use super::execute::Work;
use super::{Migrator, Planned, Validated, forward};
use crate::plan::{self, Plan};
use crate::{Result, Snapshot};

impl Migrator<Validated> {
    /// The last `batches` batches, undone in recorded order.
    pub fn plan_rollback(self, batches: u32) -> Result<Migrator<Planned>> {
        let plan = plan::rollback(&self.state.ordered, &self.snapshot, batches)?;
        let works = backward(&plan);
        Ok(self.planned(plan, works, Some("migrate:rollback"), Vec::new()))
    }

    /// Every batch down in recorded order, then everything up as batch 1.
    pub fn plan_refresh(self) -> Result<Migrator<Planned>> {
        let batches: BTreeSet<i64> = self.snapshot.applied.iter().map(|row| row.batch).collect();
        let count = u32::try_from(batches.len()).unwrap_or(u32::MAX);
        let mut works = Vec::new();
        if count > 0 {
            let down = plan::rollback(&self.state.ordered, &self.snapshot, count)?;
            works.extend(backward(&down));
        }
        let up = plan::pending(&self.state.ordered, &Snapshot::default(), true)?;
        works.extend(forward(&up));
        Ok(self.planned(up, works, Some("migrate:refresh"), Vec::new()))
    }
}

pub(super) fn backward(plan: &Plan) -> Vec<Work> {
    plan.steps
        .iter()
        .map(|step| Work::Step {
            step: step.clone(),
            direction: crate::Direction::Down,
            batch: plan.batch,
        })
        .collect()
}
