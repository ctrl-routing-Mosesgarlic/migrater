//! What raw SQL would create a second time (ADR 0024). `migrate:fresh` drops
//! the objects in its inventory; anything else that raw SQL created stays,
//! and a plain `CREATE` of it then fails.
use std::collections::BTreeSet;

use migrater_schema::{Backend, Operation};

use crate::split_statements;
use crate::words::words;

/// One object a statement creates, and fails to create twice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Created {
    pub kind: &'static str,
    pub schema: Option<String>,
    pub name: String,
}

impl std::fmt::Display for Created {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ", self.kind)?;
        if let Some(schema) = &self.schema {
            write!(f, "{schema}.")?;
        }
        f.write_str(&self.name)
    }
}

/// Words that may stand between `CREATE` and the kind of object.
const MODIFIERS: [&str; 7] = [
    "UNLOGGED",
    "MATERIALIZED",
    "RECURSIVE",
    "FOREIGN",
    "TRUSTED",
    "PROCEDURAL",
    "AGGREGATE",
];

/// The objects these operations create and cannot create twice, in order.
/// It stops at native code, which may do anything, and leaves out what an
/// earlier statement mentions while dropping something.
pub(crate) fn created(operations: &[Operation], backend: Backend) -> Vec<Created> {
    let mut found = Vec::new();
    let mut dropping = BTreeSet::new();
    for operation in operations {
        let raw = match operation {
            Operation::RawSql(raw) => raw,
            Operation::Custom { .. } => break,
            _ => continue,
        };
        for statement in split_statements(&raw.sql, backend) {
            if let Some(object) = parse(&statement, backend) {
                let mentioned = |name: &str| dropping.contains(&name.to_lowercase());
                let gone =
                    mentioned(&object.name) || object.schema.as_deref().is_some_and(mentioned);
                if !gone && !found.contains(&object) {
                    found.push(object);
                }
            }
            if statement.to_ascii_uppercase().contains("DROP") {
                dropping.extend(mentions(&statement));
            }
        }
    }
    found
}

/// What must exist once all of these operations have run, as far as the text
/// shows. Anything uncertain is left out, because a wrong answer here would
/// refuse a database that is right.
pub(crate) fn lasting(operations: &[Operation], backend: Backend) -> Vec<Created> {
    let mut gone = BTreeSet::new();
    let mut drops = false;
    let mut elsewhere = false;
    for operation in operations {
        match operation {
            Operation::Custom { .. } => return Vec::new(), // It may drop anything.
            Operation::RawSql(raw) => {
                for statement in split_statements(&raw.sql, backend) {
                    let text = statement.to_ascii_uppercase();
                    let drop = text.contains("DROP");
                    drops |= drop;
                    if drop || text.contains("RENAME") || text.contains("SET SCHEMA") {
                        gone.extend(mentions(&statement));
                    }
                    elsewhere |= text.contains("SEARCH_PATH")
                        || words(&statement, 1)
                            .iter()
                            .any(|w| w.eq_ignore_ascii_case("USE"));
                }
            }
            Operation::DropTable(name) => {
                drops = true;
                gone.insert(name.as_str().to_lowercase());
            }
            Operation::RenameTable { from, .. } => {
                gone.insert(from.as_str().to_lowercase());
            }
            _ => {}
        }
    }
    let is_gone = |name: &str| gone.contains(&name.to_lowercase());
    let mut found = created(operations, backend);
    found.retain(|object| {
        // A drop can take a view, a type or a function along unnamed.
        let stays = !drops || matches!(object.kind, "schema" | "table" | "role" | "extension");
        let home = object.schema.is_some()
            || !elsewhere
            || matches!(object.kind, "schema" | "role" | "extension");
        stays && home && !is_gone(&object.name) && !object.schema.as_deref().is_some_and(is_gone)
    });
    found
}

/// Every name a text mentions, in lower case.
pub(crate) fn mentions(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}

/// The names a reset drops, in lower case.
#[cfg(any(feature = "postgres", feature = "mysql"))]
pub(crate) fn dropped(reset: &[Operation]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for operation in reset {
        match operation {
            Operation::DropTable(name) => {
                names.insert(name.as_str().to_lowercase());
            }
            Operation::RawSql(raw) => names.extend(mentions(&raw.sql)),
            _ => {}
        }
    }
    names
}

fn parse(statement: &str, backend: Backend) -> Option<Created> {
    let words = words(statement, 16);
    let mut words = words.iter().map(String::as_str).peekable();
    let is = |word: &str, expected: &str| word.eq_ignore_ascii_case(expected);
    if !words.next().is_some_and(|w| is(w, "CREATE")) {
        return None;
    }
    let kind = loop {
        let word = words.next()?.to_ascii_uppercase();
        match word.as_str() {
            "DEFINER" => {
                // MySQL: DEFINER = user@host
                words.next_if(|w| *w == "=");
                words.next()?;
                while words.next_if(|w| w.starts_with('@')).is_some() {}
            }
            _ if MODIFIERS.contains(&word.as_str()) => {}
            // In PostgreSQL a database is no schema, and an event trigger and
            // a user mapping are neither events nor roles.
            "DATABASE" | "EVENT" if backend == Backend::Postgres => return None,
            "SCHEMA" | "DATABASE" => break "schema",
            "TABLE" => break "table",
            "VIEW" => break "view",
            "SEQUENCE" => break "sequence",
            "TYPE" | "DOMAIN" => break "type",
            "FUNCTION" => break "function",
            "PROCEDURE" => break "procedure",
            "EVENT" => break "event",
            "EXTENSION" => break "extension",
            "ROLE" | "USER" => break "role",
            // OR REPLACE runs twice; TEMP goes with the session; indexes,
            // triggers and policies go with their table.
            _ => return None,
        }
    };
    if words.next_if(|w| is(w, "IF")).is_some() {
        return None; // IF NOT EXISTS
    }
    let name = words.next()?;
    if is(name, "AUTHORIZATION") || (is(name, "MAPPING") && kind == "role") {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for part in dotted(name) {
        parts.push(match unquoted(&part) {
            Some(quoted) => quoted,
            None if backend == Backend::Postgres => part.to_lowercase(),
            None => part,
        });
    }
    let name = parts.pop().filter(|name| !name.is_empty())?;
    Some(Created {
        kind,
        schema: parts.pop(),
        name,
    })
}

/// Splits `"a.b".c` into `"a.b"` and `c`.
fn dotted(name: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut quote = None;
    for c in name.chars() {
        match quote {
            None if c == '.' => {
                parts.push(String::new());
                continue;
            }
            None if matches!(c, '"' | '`') => quote = Some(c),
            Some(end) if c == end => quote = None,
            _ => {}
        }
        if let Some(part) = parts.last_mut() {
            part.push(c);
        }
    }
    parts
}

fn unquoted(part: &str) -> Option<String> {
    let quote = part.chars().next().filter(|c| matches!(c, '"' | '`'))?;
    Some(part.trim_matches(quote).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(sql: &str, backend: Backend) -> Vec<String> {
        created(&[Operation::raw_sql(sql)], backend)
            .iter()
            .map(Created::to_string)
            .collect()
    }

    #[test]
    fn finds_what_cannot_be_created_twice() {
        let sql = "-- CREATE TABLE no (id int);\nCREATE SCHEMA core;\nCREATE TABLE core.A (id int); /* x */ CREATE UNLOGGED TABLE \"Core\".\"b.c\" (id int);\nCREATE TYPE mood AS ENUM ('CREATE TABLE q');\nCREATE FUNCTION f(int) RETURNS int AS $$ CREATE TABLE g(); $$ LANGUAGE sql; CREATE ROLE app;";
        assert_eq!(
            names(sql, Backend::Postgres),
            [
                "schema core",
                "table core.a",
                "table Core.b.c",
                "type mood",
                "function f",
                "role app"
            ]
        );
        assert_eq!(
            names(
                "CREATE DEFINER = `root`@`%` PROCEDURE `P`() SELECT 1; CREATE EVENT e ON SCHEDULE EVERY 1 DAY DO SELECT 1",
                Backend::Mysql
            ),
            ["procedure P", "event e"]
        );
    }

    #[test]
    fn only_what_surely_lasts_is_missed() {
        let lasting = |sql: &str| -> Vec<String> {
            lasting(&[Operation::raw_sql(sql)], Backend::Postgres)
                .iter()
                .map(Created::to_string)
                .collect()
        };
        assert_eq!(
            lasting(
                "CREATE SCHEMA core; CREATE TABLE core.a (id int); CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1';"
            ),
            ["schema core", "table core.a", "function f"]
        );
        for sql in [
            "CREATE TABLE a (id int); DROP TABLE a;",
            "CREATE TABLE a (id int); ALTER TABLE a RENAME TO b;",
            "CREATE TABLE a (id int); ALTER TABLE a SET SCHEMA core;",
            "CREATE TABLE core.a (id int); DROP SCHEMA core CASCADE;",
            "CREATE VIEW v AS SELECT 1; DROP TABLE t CASCADE;",
            "SET search_path = core; CREATE TABLE a (id int);",
            "CREATE SCHEMA AUTHORIZATION joe;",
            "CREATE DATABASE other;",
            "CREATE USER MAPPING FOR joe SERVER s;",
            "CREATE EVENT TRIGGER t ON ddl_command_end EXECUTE FUNCTION f();",
        ] {
            assert_eq!(lasting(sql), [""; 0], "{sql}");
        }
    }

    #[test]
    fn leaves_out_what_runs_twice() {
        for sql in [
            "CREATE SCHEMA IF NOT EXISTS core",
            "CREATE OR REPLACE FUNCTION f() RETURNS int AS $$ SELECT 1 $$ LANGUAGE sql",
            "CREATE TEMP TABLE t (id int)",
            "CREATE INDEX i ON t (id)",
            "DROP SCHEMA IF EXISTS core CASCADE; CREATE SCHEMA core; CREATE TABLE core.t (id int)",
            "DO $$ BEGIN DROP TABLE IF EXISTS t; END $$; CREATE TABLE t (id int)",
            "INSERT INTO t VALUES (1)",
        ] {
            assert_eq!(names(sql, Backend::Postgres), [""; 0], "{sql}");
        }
    }
}
