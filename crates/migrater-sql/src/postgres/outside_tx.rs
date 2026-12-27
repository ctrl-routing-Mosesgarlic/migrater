//! Statements that cannot run in a transaction: one per call (D10), and
//! after every concurrent index build, a check that no index was left
//! invalid, since `IF NOT EXISTS` reports success over an invalid index.
use migrater_core::{DriverError, StatementError};
use sqlx::AssertSqlSafe;
use sqlx::postgres::PgConnection;

use crate::common::Classify;

pub(crate) async fn run(
    conn: &mut PgConnection,
    schema: &str,
    statement: &str,
) -> Result<(), DriverError> {
    let concurrently = statement.to_ascii_uppercase().contains("CONCURRENTLY");
    let before = if concurrently {
        invalid(conn).await?
    } else {
        Vec::new()
    };
    let ran = sqlx::raw_sql(AssertSqlSafe(statement.to_owned()))
        .execute(&mut *conn)
        .await
        .classified_in(statement);
    if let Err(error) = ran {
        return Err(if concurrently {
            tidy(conn, statement, &before, error).await
        } else {
            error
        });
    }
    if concurrently {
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

/// Every invalid index: its id, its qualified name and its bare name. A
/// build that is still running is one too.
async fn invalid(conn: &mut PgConnection) -> Result<Vec<(i64, String, String)>, DriverError> {
    sqlx::query_as(
        "SELECT c.oid::int8, format('%I.%I', n.nspname, c.relname), c.relname::text
         FROM pg_index i
         JOIN pg_class c ON c.oid = i.indexrelid
         JOIN pg_namespace n ON n.oid = c.relnamespace
         WHERE NOT i.indisvalid",
    )
    .fetch_all(&mut *conn)
    .await
    .classified()
}

/// After a failed concurrent statement: drops the invalid index that this
/// very `CREATE INDEX` made, and names what it cannot drop. An index with
/// another name may be somebody's running build, so it is never touched.
async fn tidy(
    conn: &mut PgConnection,
    statement: &str,
    before: &[(i64, String, String)],
    error: DriverError,
) -> DriverError {
    let error = match error.downcast::<StatementError>() {
        Ok(error) => error,
        Err(error) => return error, // The connection is gone.
    };
    let Ok(after) = invalid(conn).await else {
        return Box::new(error.leaving(
            "may have left an invalid index; look for one with `cargo db schema:inspect`",
        ));
    };
    let name = index_name(statement);
    let (mut left, mut old) = (Vec::new(), Vec::new());
    for (id, qualified, bare) in &after {
        let same = name.as_deref() == Some(bare.as_str());
        if before.iter().any(|(known, ..)| known == id) {
            if same {
                old.push(qualified.clone());
            }
        } else if same {
            let drop = format!("DROP INDEX CONCURRENTLY {qualified}");
            let dropped = sqlx::raw_sql(AssertSqlSafe(drop)).execute(&mut *conn).await;
            if dropped.is_err() {
                left.push(qualified.clone());
            }
        } else if name.is_none() {
            left.push(qualified.clone());
        }
    }
    let list = |names: &[String]| names.join(", ");
    if !left.is_empty() {
        let names = list(&left);
        Box::new(error.leaving(format!(
            "left the invalid index {names}; remove it with DROP INDEX CONCURRENTLY {names}"
        )))
    } else if !old.is_empty() {
        let names = list(&old);
        Box::new(error.leaving(format!(
            "found the invalid index {names}, which an earlier build left; remove it with DROP INDEX CONCURRENTLY {names}"
        )).untouched())
    } else {
        error
    }
}

/// The name in `CREATE [UNIQUE] INDEX CONCURRENTLY [IF NOT EXISTS] name ON`,
/// as PostgreSQL stores it.
fn index_name(statement: &str) -> Option<String> {
    let words = crate::words::words(statement, 9);
    let at = words
        .iter()
        .position(|word| word.eq_ignore_ascii_case("CONCURRENTLY"))?;
    if !words.first()?.eq_ignore_ascii_case("CREATE") {
        return None;
    }
    let mut rest = &words[at + 1..];
    if rest.first()?.eq_ignore_ascii_case("IF") {
        rest = rest.get(3..)?;
    }
    let name = rest.first()?;
    if name.eq_ignore_ascii_case("ON") {
        return None;
    }
    Some(
        match name.strip_prefix('"').and_then(|n| n.strip_suffix('"')) {
            Some(quoted) => quoted.replace("\"\"", "\""),
            None => name.to_lowercase(),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_a_concurrent_build() {
        for (sql, name) in [
            (
                "-- why\nCREATE UNIQUE INDEX CONCURRENTLY Qi ON q1 (a)",
                Some("qi"),
            ),
            (
                "create index concurrently if not exists \"Qi\" on q1(a)",
                Some("Qi"),
            ),
            ("CREATE INDEX CONCURRENTLY ON q1 (a)", None),
            ("REINDEX INDEX CONCURRENTLY qi", None),
        ] {
            assert_eq!(index_name(sql).as_deref(), name, "{sql}");
        }
    }
}
