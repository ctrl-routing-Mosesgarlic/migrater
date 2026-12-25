//! Splits a SQL script into single statements, so a journaled step runs
//! exactly one (D9, D10). Quotes, comments, PostgreSQL dollar quoting and
//! `BEGIN ... END` bodies are respected; text passes through unchanged.
use migrater_schema::Backend;

/// Statements in order, trimmed, without empty or comment-only pieces.
///
/// ```
/// use migrater_schema::Backend;
/// let parts = migrater_sql::split_statements(
///     "CREATE TABLE t (a TEXT DEFAULT ';'); -- one; two\nCREATE FUNCTION f() RETURNS int AS $$ SELECT 1; $$ LANGUAGE sql;",
///     Backend::Postgres,
/// );
/// assert_eq!(parts.len(), 2);
/// assert!(parts[1].ends_with("LANGUAGE sql"));
/// ```
pub fn split_statements(script: &str, backend: Backend) -> Vec<String> {
    let mysql = backend == Backend::Mysql;
    let bytes = script.as_bytes();
    let mut statements = Vec::new();
    let mut start = 0;
    let mut body = Body::default();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"' | b'`') => {
                // MySQL strings escape with a backslash; in PostgreSQL only
                // E'...' strings do, and in SQLite none.
                let escapes = quote != b'`'
                    && (mysql
                        || (quote == b'\'' && backend == Backend::Postgres && is_e(bytes, i)));
                i = skip_quoted(bytes, i, escapes);
            }
            b'-' if bytes.get(i + 1) == Some(&b'-') => i = skip_line(bytes, i),
            // A comment in MySQL; an operator in PostgreSQL (`#>`).
            b'#' if mysql => i = skip_line(bytes, i),
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = script[i + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |end| i + 2 + end + 2);
            }
            b'$' if backend == Backend::Postgres => match dollar_tag(script, i) {
                Some(tag) => {
                    let quoted = i + tag.len();
                    i = script[quoted..]
                        .find(tag)
                        .map_or(bytes.len(), |end| quoted + end + tag.len());
                }
                None => i += 1,
            },
            b';' if body.depth == 0 => {
                push(&mut statements, &script[start..i], mysql);
                i += 1;
                start = i;
                body = Body::default();
            }
            b';' => {
                body.after_end = false;
                i += 1;
            }
            b if b.is_ascii_alphabetic() || b == b'_' => {
                let end = bytes[i..]
                    .iter()
                    .position(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))
                    .map_or(bytes.len(), |len| i + len);
                // `new.end` is a column, not a keyword.
                if i == 0 || bytes[i - 1] != b'.' {
                    body.word(&script[i..end].to_ascii_uppercase());
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    push(&mut statements, &script[start..], mysql);
    statements
}

/// How deep the scan is inside the `BEGIN ... END` body of a trigger or
/// routine, whose semicolons do not end the statement.
#[derive(Default)]
struct Body {
    words: usize,
    create: bool,
    routine: bool,
    depth: usize,
    after_end: bool,
}

impl Body {
    fn word(&mut self, word: &str) {
        self.words += 1;
        if self.words == 1 {
            self.create = word == "CREATE";
        }
        if !self.create {
            return;
        }
        if !self.routine {
            // Before the name: CREATE [OR REPLACE | TEMP | DEFINER = ...].
            self.routine = matches!(word, "TRIGGER" | "PROCEDURE" | "FUNCTION" | "EVENT");
            // CREATE TABLE and the rest never have a body.
            self.create = self.routine
                || !matches!(
                    word,
                    "TABLE" | "INDEX" | "VIEW" | "TYPE" | "SEQUENCE" | "SCHEMA" | "DATABASE"
                );
            return;
        }
        let after_end = std::mem::take(&mut self.after_end);
        match word {
            // END IF, END LOOP and the like close a block BEGIN never opened.
            "IF" | "LOOP" | "WHILE" | "REPEAT" if after_end => self.depth += 1,
            "CASE" if after_end => {}
            "BEGIN" | "CASE" => self.depth += 1,
            "END" if self.depth > 0 => {
                self.depth -= 1;
                self.after_end = true;
            }
            _ => {}
        }
    }
}

/// Whether the quote at `at` opens a PostgreSQL `E'...'` string.
fn is_e(bytes: &[u8], at: usize) -> bool {
    at > 0
        && matches!(bytes[at - 1], b'e' | b'E')
        && (at == 1 || !(bytes[at - 2].is_ascii_alphanumeric() || bytes[at - 2] == b'_'))
}

fn push(statements: &mut Vec<String>, piece: &str, mysql: bool) {
    let meaningful = piece.lines().any(|line| {
        let line = line.trim();
        !line.is_empty() && !line.starts_with("--") && !(mysql && line.starts_with('#'))
    });
    if meaningful {
        statements.push(piece.trim().to_owned());
    }
}

fn skip_quoted(bytes: &[u8], open: usize, escapes: bool) -> usize {
    let quote = bytes[open];
    let mut i = open + 1;
    while i < bytes.len() {
        if escapes && bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            if bytes.get(i + 1) == Some(&quote) {
                i += 2;
                continue;
            }
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn skip_line(bytes: &[u8], from: usize) -> usize {
    bytes[from..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(bytes.len(), |end| from + end + 1)
}

/// `$$` or `$tag$` starting at `at`.
fn dollar_tag(script: &str, at: usize) -> Option<&str> {
    let rest = &script[at + 1..];
    let end = rest.find('$')?;
    let tag = &rest[..end];
    let valid = tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !tag.starts_with(|c: char| c.is_ascii_digit());
    valid.then(|| &script[at..at + end + 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_comments_and_dollar_bodies_hold_together() {
        let script = "INSERT INTO t VALUES ('a;b', 'it''s');\n/* x; y */ SELECT \"a;b\";\nDO $body$ BEGIN PERFORM 1; END $body$;\n-- trailing; comment\n";
        let parts = split_statements(script, Backend::Postgres);
        assert_eq!(parts.len(), 3, "{parts:?}");
        assert_eq!(parts[0], "INSERT INTO t VALUES ('a;b', 'it''s')");
        assert!(parts[2].starts_with("DO $body$"));
        assert_eq!(
            split_statements("-- only a comment;\n", Backend::Postgres),
            Vec::<String>::new()
        );
        assert_eq!(
            split_statements("SELECT $1; SELECT 2", Backend::Postgres).len(),
            2
        );
    }

    #[test]
    fn each_backend_reads_its_own_lexical_rules() {
        // `#>` is a PostgreSQL operator; `#` starts a MySQL comment.
        let json = "SELECT d #> '{a}'; SELECT 2";
        assert_eq!(split_statements(json, Backend::Postgres).len(), 2);
        assert_eq!(
            split_statements("SELECT 1 # a; b\n; SELECT 2", Backend::Mysql).len(),
            2
        );
        // A backslash is ordinary text outside MySQL and E'...'.
        let path = r"INSERT INTO t VALUES ('C:\'); SELECT 2";
        assert_eq!(split_statements(path, Backend::Postgres).len(), 2);
        assert_eq!(split_statements(path, Backend::Sqlite).len(), 2);
        let escaped = r"SELECT E'a\';b'; SELECT 2";
        assert_eq!(split_statements(escaped, Backend::Postgres).len(), 2);
        assert_eq!(
            split_statements(r"SELECT 'a\';b'; SELECT 2", Backend::Mysql).len(),
            2
        );
    }

    #[test]
    fn a_routine_body_stays_whole() {
        let script = "CREATE DEFINER = `root` PROCEDURE p() BEGIN\n  IF 1 THEN SELECT 1; END IF;\n  CASE 1 WHEN 1 THEN SELECT 2; END CASE;\n  BEGIN SELECT 3; END;\n  IF 1 THEN SELECT 5; END IF;\nEND; SELECT 4;";
        let parts = split_statements(script, Backend::Mysql);
        assert_eq!(parts.len(), 2, "{parts:?}");
        assert!(parts[0].ends_with("END"));
        assert_eq!(parts[1], "SELECT 4");
        // A plain transaction script is not a body.
        assert_eq!(
            split_statements("BEGIN; SELECT 1; END;", Backend::Sqlite).len(),
            3
        );
        // Nor is a table with an `event` column.
        assert_eq!(
            split_statements(
                "CREATE TABLE t (event INT, begin INT); SELECT 1",
                Backend::Sqlite
            )
            .len(),
            2
        );
    }
}
