//! Splits a SQL script into single statements, so a journaled step runs
//! exactly one (D9, D10). Quotes, comments and PostgreSQL dollar quoting are
//! respected; text passes through unchanged.

/// Statements in order, trimmed, without empty or comment-only pieces.
///
/// ```
/// let parts = migrater_sql::split_statements(
///     "CREATE TABLE t (a TEXT DEFAULT ';'); -- one; two\nCREATE FUNCTION f() RETURNS int AS $$ SELECT 1; $$ LANGUAGE sql;",
/// );
/// assert_eq!(parts.len(), 2);
/// assert!(parts[1].ends_with("LANGUAGE sql"));
/// ```
pub fn split_statements(script: &str) -> Vec<String> {
    let bytes = script.as_bytes();
    let mut statements = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' | b'"' | b'`' => i = skip_quoted(bytes, i),
            b'-' if bytes.get(i + 1) == Some(&b'-') => i = skip_line(bytes, i),
            b'#' => i = skip_line(bytes, i),
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = script[i + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |end| i + 2 + end + 2);
            }
            b'$' => match dollar_tag(script, i) {
                Some(tag) => {
                    let body = i + tag.len();
                    i = script[body..]
                        .find(tag)
                        .map_or(bytes.len(), |end| body + end + tag.len());
                }
                None => i += 1,
            },
            b';' => {
                push(&mut statements, &script[start..i]);
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    push(&mut statements, &script[start..]);
    statements
}

fn push(statements: &mut Vec<String>, piece: &str) {
    let meaningful = piece.lines().any(|line| {
        let line = line.trim();
        !line.is_empty() && !line.starts_with("--") && !line.starts_with('#')
    });
    if meaningful {
        statements.push(piece.trim().to_owned());
    }
}

fn skip_quoted(bytes: &[u8], open: usize) -> usize {
    let quote = bytes[open];
    let mut i = open + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && quote == b'\'' {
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
        let parts = split_statements(script);
        assert_eq!(parts.len(), 3, "{parts:?}");
        assert_eq!(parts[0], "INSERT INTO t VALUES ('a;b', 'it''s')");
        assert!(parts[2].starts_with("DO $body$"));
        assert_eq!(
            split_statements("-- only a comment;\n"),
            Vec::<String>::new()
        );
        assert_eq!(split_statements("SELECT $1; SELECT 2").len(), 2);
    }
}
