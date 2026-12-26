//! Statements that cannot run in a transaction: one per call (D10), and
//! after every concurrent index build, a check that no index was left
//! invalid, since `IF NOT EXISTS` reports success over an invalid index.
use migrater_core::DriverError;
use sqlx::AssertSqlSafe;
use sqlx::postgres::PgConnection;

use crate::common::Classify;

pub(crate) async fn run(
    conn: &mut PgConnection,
    schema: &str,
    statement: &str,
) -> Result<(), DriverError> {
    sqlx::raw_sql(AssertSqlSafe(statement.to_owned()))
        .execute(&mut *conn)
        .await
        .classified_in(statement)?;
    if statement.to_ascii_uppercase().contains("CONCURRENTLY") {
        let invalid: Vec<String> = sqlx::query_scalar(
            "SELECT c.relname FROM pg_index i
             JOIN pg_class c ON c.oid = i.indexrelid
             JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = $1 AND NOT i.indisvalid",
        )
        .bind(schema)
        .fetch_all(&mut *conn)
        .await
        .classified()?;
        if !invalid.is_empty() {
            return Err(format!(
                "index {} is invalid after a concurrent build; drop it with DROP INDEX CONCURRENTLY, then run `cargo db recover`",
                invalid.join(", ")
            )
            .into());
        }
    }
    Ok(())
}
