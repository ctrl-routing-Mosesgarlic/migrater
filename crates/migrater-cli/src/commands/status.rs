//! `migrate:status`: every migration's state, all drift at once. Writes nothing.
use migrater::Result;

use super::Context;
use crate::output::{Line, Outcome, human};

pub async fn run(context: &Context<'_>) -> Result<Outcome> {
    let database = context.database(false, false).await?;
    let registry = database.registry()?;
    let rows = database.status_with_steps(&registry).await?;
    human::status(&context.printer, &rows);
    Ok(Outcome {
        steps: rows
            .iter()
            .map(|(row, stopped)| Line {
                name: row.name.clone(),
                state: row.state.as_str(),
                duration_ms: None,
                stopped: stopped.map(|at| (at.statement, at.kept)),
            })
            .collect(),
        ..Outcome::default()
    })
}
