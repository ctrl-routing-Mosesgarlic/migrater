//! The 12-step table rebuild from the SQLite manual, for changes `ALTER
//! TABLE` cannot make (D5). Foreign keys go off before `BEGIN`, are read
//! back, and are checked before `COMMIT`; the `sqlite_sequence` high-water
//! mark is restored.
use migrater_core::DriverError;
use migrater_schema::{Column, Constraint, Identifier, Operation};
use sqlx::sqlite::SqliteConnection;
use sqlx::{AssertSqlSafe, Row};

use crate::common::Classify;
use crate::render::Dialect;
use crate::render::sqlite::Sqlite;

/// The first line of every rebuild script, so `run` can recognise one.
pub(crate) const MARKER: &str = "-- migrater: rebuild table ";

/// Whether SQLite needs a rebuild for this operation.
pub(crate) fn needed(operation: &Operation) -> bool {
    match operation {
        Operation::ChangeColumn { .. }
        | Operation::AddPrimaryKey { .. }
        | Operation::AddForeignKey { .. }
        | Operation::AddCheck { .. }
        | Operation::DropConstraint { .. } => true,
        // ADD COLUMN cannot add UNIQUE or PRIMARY KEY columns, a NOT NULL
        // column without a default, or a non-constant default.
        Operation::AddColumn { column, .. } => {
            column.unique
                || column.primary
                || (!column.nullable && column.default.is_none())
                || matches!(
                    column.default,
                    Some(migrater_schema::DefaultValue::CurrentTimestamp)
                )
        }
        _ => false,
    }
}

fn table_of(operation: &Operation) -> Option<&Identifier> {
    match operation {
        Operation::ChangeColumn { table, .. }
        | Operation::AddPrimaryKey { table, .. }
        | Operation::AddForeignKey { table, .. }
        | Operation::AddCheck { table, .. }
        | Operation::DropConstraint { table, .. }
        | Operation::AddColumn { table, .. } => Some(table),
        _ => None,
    }
}

/// A one-line description for dry runs, which have no connection.
pub(crate) fn describe(operation: &Operation) -> String {
    match table_of(operation) {
        Some(table) => format!("{MARKER}{table} ({})", operation.kind()),
        None => format!("{MARKER}? ({})", operation.kind()),
    }
}

/// Splits `CREATE TABLE x (...)` into its top-level column and constraint
/// definitions.
fn definitions(create: &str) -> Result<Vec<String>, DriverError> {
    let open = create
        .find('(')
        .ok_or("unreadable CREATE TABLE statement")?;
    let close = create
        .rfind(')')
        .ok_or("unreadable CREATE TABLE statement")?;
    let body = &create[open + 1..close];
    let mut parts = Vec::new();
    let (mut depth, mut start, mut quote) = (0_i32, 0, None::<char>);
    for (i, c) in body.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"' | '`') => quote = Some(c),
            (None, '[') => quote = Some(']'),
            (None, '(') => depth += 1,
            (None, ')') => depth -= 1,
            (None, ',') if depth == 0 => {
                parts.push(body[start..i].trim().to_owned());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(body[start..].trim().to_owned());
    Ok(parts.into_iter().filter(|p| !p.is_empty()).collect())
}

fn first_word(definition: &str) -> String {
    let word = definition
        .split(|c: char| c.is_whitespace() || c == '(')
        .next()
        .unwrap_or_default();
    word.trim_matches(|c| matches!(c, '"' | '`' | '[' | ']'))
        .to_owned()
}

fn is_constraint(definition: &str) -> bool {
    let word = first_word(definition).to_ascii_uppercase();
    matches!(
        word.as_str(),
        "CONSTRAINT" | "PRIMARY" | "UNIQUE" | "CHECK" | "FOREIGN"
    )
}

/// The name of a `CONSTRAINT name ...` definition.
fn constraint_name(definition: &str) -> Option<String> {
    let mut words = definition.split_whitespace();
    let first = words.next()?;
    if !first.eq_ignore_ascii_case("CONSTRAINT") {
        return None;
    }
    Some(
        words
            .next()?
            .trim_matches(|c| matches!(c, '"' | '`' | '[' | ']'))
            .to_owned(),
    )
}

/// The ` REFERENCES ...` tail of a column definition, kept across a change.
fn references_tail(definition: &str) -> Option<&str> {
    let upper = definition.to_ascii_uppercase();
    upper.find(" REFERENCES ").map(|at| &definition[at..])
}

/// Renders the statements between `BEGIN` and `COMMIT`, reading the
/// current table definition through the session.
pub(crate) async fn script(
    conn: &mut SqliteConnection,
    operation: &Operation,
) -> Result<String, DriverError> {
    let table = table_of(operation).ok_or("not a rebuild operation")?;
    let create: Option<String> =
        sqlx::query_scalar("SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = ?")
            .bind(table.as_str())
            .fetch_optional(&mut *conn)
            .await
            .classified()?;
    let create = create.ok_or_else(|| format!("table {table} does not exist"))?;
    let mut parts = definitions(&create)?;
    let old_columns: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
            .bind(table.as_str())
            .fetch_all(&mut *conn)
            .await
            .classified()?;
    let dialect = Sqlite;
    let constraint = |c: Constraint| dialect.constraint(&c);
    let mut dropped_index = None;
    match operation {
        Operation::ChangeColumn { column, .. } => {
            let at = parts
                .iter()
                .position(|p| !is_constraint(p) && first_word(p) == column.name.as_str())
                .ok_or_else(|| format!("table {table} has no column {}", column.name))?;
            parts[at] = changed(&parts[at], column)?;
        }
        Operation::AddColumn { column, .. } => {
            let at = parts
                .iter()
                .position(|p| is_constraint(p))
                .unwrap_or(parts.len());
            parts.insert(at, dialect.column(column)?);
        }
        Operation::AddPrimaryKey { name, columns, .. } => {
            if parts
                .iter()
                .any(|p| p.to_ascii_uppercase().contains("PRIMARY KEY"))
            {
                return Err(format!("table {table} already has a primary key").into());
            }
            parts.push(format!(
                "CONSTRAINT {} PRIMARY KEY ({})",
                dialect.quote(name.as_str()),
                dialect.list(columns)
            ));
        }
        Operation::AddForeignKey { key, .. } => {
            parts.push(constraint(Constraint::ForeignKey(key.clone()))?)
        }
        Operation::AddCheck {
            name, expression, ..
        } => parts.push(constraint(Constraint::Check {
            name: name.clone(),
            expression: expression.clone(),
        })?),
        Operation::DropConstraint { name, .. } => {
            let before = parts.len();
            parts.retain(|p| constraint_name(p).as_deref() != Some(name.as_str()));
            if parts.len() == before {
                let index: Option<String> = sqlx::query_scalar(
                    "SELECT name FROM sqlite_schema WHERE type = 'index' AND tbl_name = ? AND name = ?",
                )
                .bind(table.as_str())
                .bind(name.as_str())
                .fetch_optional(&mut *conn)
                .await
                .classified()?;
                return match index {
                    Some(index) => Ok(format!("DROP INDEX \"{index}\"")),
                    None => Err(format!("table {table} has no constraint named {name}").into()),
                };
            }
            dropped_index = Some(name.as_str().to_owned());
        }
        _ => return Err("not a rebuild operation".into()),
    }
    let new_columns: Vec<String> = parts
        .iter()
        .filter(|p| !is_constraint(p))
        .map(|p| first_word(p))
        .collect();
    let copied: Vec<String> = old_columns
        .iter()
        .filter(|c| new_columns.contains(c))
        .map(|c| format!("\"{c}\""))
        .collect();
    let others: Vec<(String, String)> = sqlx::query(
        "SELECT name, sql FROM sqlite_schema WHERE tbl_name = ? AND type IN ('index', 'trigger') AND sql IS NOT NULL",
    )
    .bind(table.as_str())
    .fetch_all(&mut *conn)
    .await
    .classified()?
    .iter()
    .map(|row| Ok((row.try_get("name")?, row.try_get("sql")?)))
    .collect::<Result<_, DriverError>>()?;
    let sequence = if crate::sqlite::store::table_exists(conn, "sqlite_sequence").await? {
        sqlx::query_scalar::<_, i64>("SELECT seq FROM sqlite_sequence WHERE name = ?")
            .bind(table.as_str())
            .fetch_optional(&mut *conn)
            .await
            .classified()?
    } else {
        None
    };
    let replacement = format!("\"_migrater_new_{table}\"");
    let mut steps = vec![
        format!("CREATE TABLE {replacement} (\n  {}\n)", parts.join(",\n  ")),
        format!(
            "INSERT INTO {replacement} ({0}) SELECT {0} FROM \"{table}\"",
            copied.join(", ")
        ),
        format!("DROP TABLE \"{table}\""),
        format!("ALTER TABLE {replacement} RENAME TO \"{table}\""),
    ];
    steps.extend(
        others
            .into_iter()
            .filter(|(name, _)| dropped_index.as_deref() != Some(name.as_str()))
            .map(|(_, sql)| sql),
    );
    if let Some(seq) = sequence {
        steps.push(format!(
            "DELETE FROM sqlite_sequence WHERE name = '{table}'"
        ));
        steps.push(format!(
            "INSERT INTO sqlite_sequence (name, seq) VALUES ('{table}', {seq})"
        ));
    }
    Ok(format!("{MARKER}{table}\n{};", steps.join(";\n")))
}

fn changed(old: &str, column: &Column) -> Result<String, DriverError> {
    let mut definition = Sqlite.column(column)?;
    let upper = old.to_ascii_uppercase();
    if upper.split_whitespace().any(|word| word == "UNIQUE") && !column.unique {
        definition += " UNIQUE";
    }
    if column.references.is_none()
        && let Some(tail) = references_tail(old)
    {
        definition += tail;
    }
    Ok(definition)
}

async fn pragma(
    conn: &mut SqliteConnection,
    name: &'static str,
    on: bool,
) -> Result<(), DriverError> {
    let set = format!("PRAGMA {name} = {}", if on { "ON" } else { "OFF" });
    sqlx::raw_sql(AssertSqlSafe(set))
        .execute(&mut *conn)
        .await
        .classified()?;
    if name == "foreign_keys" {
        let value: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&mut *conn)
            .await
            .classified()?;
        if (value == 1) != on {
            return Err(format!(
                "PRAGMA foreign_keys did not change to {on}; the connection is inside a transaction"
            )
            .into());
        }
    }
    Ok(())
}

/// Runs a rebuild script: foreign keys off and read back, then `BEGIN
/// IMMEDIATE`, the steps, `foreign_key_check`, `COMMIT`, and foreign keys
/// back on, read back. An error after the script started rolls back.
pub(crate) async fn run(conn: &mut SqliteConnection, script: &str) -> Result<(), DriverError> {
    if !script.starts_with(MARKER) || script.starts_with(&format!("{MARKER}?")) {
        return Err("not a rebuild script".into());
    }
    pragma(conn, "foreign_keys", false).await?;
    pragma(conn, "legacy_alter_table", true).await?;
    let outcome = async {
        sqlx::raw_sql("BEGIN IMMEDIATE")
            .execute(&mut *conn)
            .await
            .classified()?;
        let applied = async {
            sqlx::raw_sql(AssertSqlSafe(script.to_owned()))
                .execute(&mut *conn)
                .await
                .classified()?;
            let broken = sqlx::query("SELECT \"table\", parent FROM pragma_foreign_key_check")
                .fetch_all(&mut *conn)
                .await
                .classified()?;
            if let Some(row) = broken.first() {
                let child: String = row.try_get("table")?;
                let parent: String = row.try_get("parent")?;
                return Err::<(), DriverError>(
                    format!("the rebuild would break foreign keys from {child} to {parent}").into(),
                );
            }
            Ok(())
        }
        .await;
        match applied {
            Ok(()) => sqlx::raw_sql("COMMIT")
                .execute(&mut *conn)
                .await
                .classified()
                .map(|_| ()),
            Err(error) => {
                sqlx::raw_sql("ROLLBACK")
                    .execute(&mut *conn)
                    .await
                    .classified()?;
                Err(error)
            }
        }
    }
    .await;
    pragma(conn, "legacy_alter_table", false).await?;
    pragma(conn, "foreign_keys", true).await?;
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn definitions_split_at_top_level() {
        let parts = definitions(
            "CREATE TABLE \"t\" (\n  \"a\" TEXT CHECK (length(\"a\") <= 5),\n  \"b,c\" TEXT DEFAULT 'x,y',\n  CONSTRAINT \"k\" UNIQUE (\"a\")\n)",
        )
        .unwrap();
        assert_eq!(parts.len(), 3);
        assert_eq!(first_word(&parts[1]), "b,c");
        assert_eq!(constraint_name(&parts[2]).as_deref(), Some("k"));
        assert!(is_constraint(&parts[2]) && !is_constraint(&parts[0]));
    }
}
