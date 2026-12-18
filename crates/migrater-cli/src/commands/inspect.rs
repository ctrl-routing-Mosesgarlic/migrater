//! `schema:inspect`: the actual schema, read without side effects (D1).
use migrater::Result;

use super::Context;
use crate::output::{Outcome, human};

pub async fn run(context: &Context<'_>) -> Result<Outcome> {
    let database = context.database(false, false).await?;
    let inspector = database.inspector().await?;
    human::schema(&context.printer, inspector.schema());
    Ok(Outcome {
        objects: Some(human::objects(inspector.schema())),
        ..Outcome::default()
    })
}
