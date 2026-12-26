//! `migrate:rollback` and `migrate:refresh`, guarded (R8, C6).
use migrater::Result;

use super::{Context, lines, print_done, print_plan};
use crate::output::Outcome;

pub async fn rollback(
    context: &Context<'_>,
    steps: u32,
    dry_run: bool,
    confirm: bool,
) -> Result<Outcome> {
    let database = context.database(confirm, false).await?;
    let registry = database.registry()?;
    if !dry_run {
        database.prepare_to_write().await?;
    }
    let planned = database
        .migrator(registry)
        .await?
        .validate()?
        .plan_rollback(steps)?;
    if dry_run {
        let report = planned.dry_run()?;
        print_plan(&context.printer, "roll back", &report);
        return Ok(Outcome {
            dry_run: true,
            steps: lines(&report.steps),
            ..Outcome::default()
        });
    }
    crate::guard::announce(
        &context.printer,
        &database,
        "migrate:rollback",
        Some(planned.preview()),
        &[],
    );
    let report = planned.execute().await?;
    Ok(print_done(&context.printer, "Rolled back", &report))
}

pub async fn refresh(
    context: &Context<'_>,
    seed: bool,
    dry_run: bool,
    confirm: bool,
) -> Result<Outcome> {
    let database = context.database(confirm, false).await?;
    let registry = database.registry()?;
    if !dry_run {
        database.prepare_to_write().await?;
    }
    let planned = database
        .migrator(registry.clone())
        .await?
        .validate()?
        .plan_refresh()?;
    if dry_run {
        let report = planned.dry_run()?;
        print_plan(
            &context.printer,
            "roll back every batch, then apply",
            &report,
        );
        return Ok(Outcome {
            dry_run: true,
            steps: lines(&report.steps),
            ..Outcome::default()
        });
    }
    crate::guard::announce(
        &context.printer,
        &database,
        "migrate:refresh",
        Some(planned.preview()),
        &[],
    );
    let report = planned.execute().await?;
    let mut outcome = print_done(&context.printer, "Refreshed", &report);
    if seed {
        let seeded = super::seed::execute(context, &database, &registry, None, false).await?;
        outcome.steps.extend(seeded.steps);
    }
    Ok(outcome)
}
