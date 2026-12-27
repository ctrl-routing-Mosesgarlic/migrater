//! Raw SQL statements that a database refuses inside a transaction, found
//! by their first words so that `migrate:validate` can warn about them.
use migrater_schema::{Backend, Operation};

use crate::split_statements;
use crate::words::words;

/// Each such statement of a raw operation: its line in the text, and what it
/// is.
pub(crate) fn outside_only(operation: &Operation, backend: Backend) -> Vec<(usize, String)> {
    find(operation, backend, refused)
}

/// Each statement of a raw operation that begins or ends a transaction.
pub(crate) fn transaction_control(operation: &Operation, backend: Backend) -> Vec<(usize, String)> {
    find(operation, backend, control)
}

fn find(
    operation: &Operation,
    backend: Backend,
    kind: fn(&[&str], Backend) -> Option<&'static str>,
) -> Vec<(usize, String)> {
    let Operation::RawSql(raw) = operation else {
        return Vec::new();
    };
    if !raw.backends.is_empty() && !raw.backends.contains(&backend) {
        return Vec::new();
    }
    let mut found = Vec::new();
    let mut end = 0;
    for statement in split_statements(&raw.sql, backend) {
        let start = raw.sql[end..]
            .find(&statement)
            .map_or(end, |found| end + found);
        end = start + statement.len();
        let first: Vec<String> = words(&statement, 8)
            .iter()
            .map(|word| word.to_ascii_uppercase())
            .collect();
        let first: Vec<&str> = first.iter().map(String::as_str).collect();
        if let Some(what) = kind(&first, backend) {
            // Comments above a statement belong to it, but not to its line.
            let comments = statement
                .lines()
                .take_while(|line| line.trim().is_empty() || line.trim_start().starts_with("--"))
                .count();
            let line = 1 + raw.sql[..start].matches('\n').count() + comments;
            found.push((line, what.to_owned()));
        }
    }
    found
}

fn control(first: &[&str], _: Backend) -> Option<&'static str> {
    match first {
        // A savepoint stays inside the transaction.
        ["ROLLBACK", rest @ ..] if rest.contains(&"TO") => None,
        ["BEGIN", ..] => Some("BEGIN"),
        ["START", "TRANSACTION", ..] => Some("START TRANSACTION"),
        ["COMMIT", ..] => Some("COMMIT"),
        ["END"] | ["END", "TRANSACTION" | "WORK" | "AND", ..] => Some("END"),
        ["ROLLBACK", ..] => Some("ROLLBACK"),
        ["ABORT", ..] => Some("ABORT"),
        ["PREPARE", "TRANSACTION", ..] => Some("PREPARE TRANSACTION"),
        _ => None,
    }
}

fn refused(first: &[&str], backend: Backend) -> Option<&'static str> {
    if let ["VACUUM", ..] = first {
        return Some("VACUUM");
    }
    if backend != Backend::Postgres {
        return None;
    }
    let concurrently = first.contains(&"CONCURRENTLY");
    match first {
        ["CREATE", "INDEX" | "UNIQUE", ..] if concurrently => Some("CREATE INDEX CONCURRENTLY"),
        ["DROP", "INDEX", ..] if concurrently => Some("DROP INDEX CONCURRENTLY"),
        ["REINDEX", ..] if concurrently => Some("REINDEX CONCURRENTLY"),
        ["ALTER", "TABLE", .., "CONCURRENTLY"] => Some("DETACH PARTITION CONCURRENTLY"),
        ["CREATE", "DATABASE", ..] => Some("CREATE DATABASE"),
        ["DROP", "DATABASE", ..] => Some("DROP DATABASE"),
        ["CREATE", "TABLESPACE", ..] => Some("CREATE TABLESPACE"),
        ["DROP", "TABLESPACE", ..] => Some("DROP TABLESPACE"),
        ["ALTER", "SYSTEM", ..] => Some("ALTER SYSTEM"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_controls_a_transaction() {
        let sql = "BEGIN;\nSAVEPOINT s;\nROLLBACK TO SAVEPOINT s;\nCREATE FUNCTION f() RETURNS void LANGUAGE plpgsql AS $$\nBEGIN\n  COMMIT;\nEND $$;\nSELECT 'COMMIT;';\ncommit work;";
        assert_eq!(
            transaction_control(&Operation::raw_sql(sql), Backend::Postgres),
            [(1, "BEGIN".to_owned()), (9, "COMMIT".to_owned())]
        );
        let trigger = "CREATE TRIGGER t AFTER INSERT ON a BEGIN\n  SELECT 1;\nEND;\nEND;";
        assert_eq!(
            transaction_control(&Operation::raw_sql(trigger), Backend::Sqlite),
            [(4, "END".to_owned())]
        );
    }

    #[test]
    fn finds_the_statement_and_its_line() {
        let sql = "-- one\nSELECT 1;\n\n-- why\nCREATE UNIQUE INDEX CONCURRENTLY i ON t (a);\nCREATE TABLE concurrently (id int);\nSELECT 'VACUUM';\nALTER TABLE p DETACH PARTITION q CONCURRENTLY;";
        assert_eq!(
            outside_only(&Operation::raw_sql(sql), Backend::Postgres),
            [
                (5, "CREATE INDEX CONCURRENTLY".to_owned()),
                (8, "DETACH PARTITION CONCURRENTLY".to_owned())
            ]
        );
        assert!(outside_only(&Operation::raw_sql(sql), Backend::Sqlite).is_empty());
        assert_eq!(
            outside_only(&Operation::raw_sql("vacuum;"), Backend::Sqlite),
            [(1, "VACUUM".to_owned())]
        );
    }
}
