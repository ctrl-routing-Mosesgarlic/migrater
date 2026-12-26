//! `migrate`: pending migrations as one batch; a second run writes nothing.
use migrater::Result;

use super::{Context, lines, print_done, print_plan};
use crate::output::Outcome;

pub async fn run(
    context: &Context<'_>,
    dry_run: bool,
    seed: bool,
    allow_out_of_order: bool,
) -> Result<Outcome> {
    let database = context.database(false, allow_out_of_order).await?;
    let registry = database.registry()?;
    if !dry_run {
        database.prepare_to_write().await?;
    }
    let planned = database
        .migrator(registry.clone())
        .await?
        .validate()?
        .plan()?;
    if dry_run {
        let report = planned.dry_run()?;
        print_plan(&context.printer, "apply", &report);
        return Ok(Outcome {
            dry_run: true,
            batch: report.batch,
            steps: lines(&report.steps),
            ..Outcome::default()
        });
    }
    let report = planned.execute().await?;
    let mut outcome = print_done(&context.printer, "Applied", &report);
    if seed {
        let seeded = super::seed::execute(context, &database, &registry, None, false).await?;
        outcome.steps.extend(seeded.steps);
        outcome.notes.extend(seeded.notes);
    }
    Ok(outcome)
}
