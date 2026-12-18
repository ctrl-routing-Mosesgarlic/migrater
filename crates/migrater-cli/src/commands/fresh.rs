//! `migrate:fresh`: drops only managed objects, resets history, replays (D17).
use migrater::Result;

use super::{Context, lines, print_done, print_plan};
use crate::output::Outcome;

pub async fn run(
    context: &Context<'_>,
    seed: bool,
    dry_run: bool,
    confirm: bool,
) -> Result<Outcome> {
    let database = context.database(confirm, false).await?;
    let registry = database.registry()?;
    let planned = database
        .migrator(registry.clone())
        .await?
        .validate()?
        .plan_fresh()
        .await?;
    let preview = planned.dry_run()?;
    if dry_run {
        print_plan(
            &context.printer,
            "drop the managed objects, reset history and apply",
            &preview,
        );
        return Ok(Outcome {
            dry_run: true,
            steps: lines(&preview.steps),
            ..Outcome::default()
        });
    }
    let drops: Vec<String> = preview
        .steps
        .iter()
        .filter(|step| step.name == "fresh")
        .flat_map(|step| step.statements.clone())
        .collect();
    crate::guard::announce(
        &context.printer,
        &database,
        "migrate:fresh",
        Some(planned.preview()),
        &drops,
    );
    let report = planned.execute().await?;
    let mut outcome = print_done(&context.printer, "Fresh", &report);
    if seed {
        let seeded = super::seed::execute(context, &database, &registry, None, false).await?;
        outcome.steps.extend(seeded.steps);
    }
    Ok(outcome)
}
