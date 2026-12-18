//! `<version>_<name>.up.sql` with `<version>_<name>.down.sql`, plus header
//! directives in the leading `-- migrater:` comment lines.
use migrater_schema::{ObjectRef, Operation, RawSql};
use serde::Deserialize;

use crate::{Error, FileMigration, MigrationMeta, Result, TransactionMode, Version};

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Header {
    #[serde(default)]
    depends_on: Vec<String>,
    transaction: Option<String>,
    #[serde(default)]
    backends: Vec<String>,
    #[serde(default)]
    owns: Vec<String>,
    #[serde(default)]
    draft: bool,
    irreversible: Option<String>,
    #[serde(default)]
    priority: i32,
}

/// Collects `-- migrater: key = value` lines from the top of a file, before
/// the first line that is neither blank nor a comment.
fn header(sql: &str) -> Result<Header> {
    let mut directives = String::new();
    for line in sql.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(comment) = trimmed.strip_prefix("--") else {
            break;
        };
        if let Some(directive) = comment.trim_start().strip_prefix("migrater:") {
            directives.push_str(directive.trim());
            directives.push('\n');
        }
    }
    toml::from_str(&directives).map_err(|error| {
        Error::File(serde::de::Error::custom(format!(
            "invalid `-- migrater:` header: {}",
            error.message()
        )))
    })
}

/// Builds a migration from a pair. SQL bodies pass through unchanged,
/// including dollar-quoted PostgreSQL function bodies; only CRLF is
/// normalised for the checksum.
///
/// ```
/// let pair = migrater_core::parse_sql_pair(
///     20261217000300,
///     "add_phone",
///     "-- migrater: depends_on = [\"create_users\"]\nALTER TABLE users ADD COLUMN phone TEXT;\n",
///     Some("ALTER TABLE users DROP COLUMN phone;\n"),
/// )?;
/// assert_eq!(pair.meta.depends_on, ["create_users"]);
/// # Ok::<(), migrater_core::Error>(())
/// ```
pub fn parse_sql_pair(
    version: u64,
    name: &str,
    up: &str,
    down: Option<&str>,
) -> Result<FileMigration> {
    let header = header(up)?;
    if let Some(down) = down {
        let down_header = self::header(down)?;
        if down_header.draft
            || !down_header.depends_on.is_empty()
            || down_header.transaction.is_some()
            || !down_header.owns.is_empty()
            || down_header.irreversible.is_some()
        {
            return Err(Error::File(serde::de::Error::custom(
                "header directives belong in the .up.sql file; the .down.sql file may only restrict backends",
            )));
        }
    }
    let transaction = match header.transaction.as_deref() {
        None => TransactionMode::default(),
        Some(raw) => TransactionMode::parse(raw).ok_or_else(|| {
            Error::File(serde::de::Error::custom(format!(
                "transaction = \"{raw}\"; expected required, preferred or disabled"
            )))
        })?,
    };
    let backends = header
        .backends
        .iter()
        .map(|backend| backend.parse().map_err(Error::from))
        .collect::<Result<Vec<_>>>()?;
    let owns = header
        .owns
        .iter()
        .map(|raw| raw.parse::<ObjectRef>().map_err(Error::from))
        .collect::<Result<Vec<_>>>()?;
    if down.is_none() && header.irreversible.is_none() && !header.draft {
        return Err(Error::File(serde::de::Error::custom(format!(
            "{version}_{name}.up.sql has no .down.sql; add one or declare `-- migrater: irreversible = \"reason\"`"
        ))));
    }
    let body = |sql: &str, owns: Vec<ObjectRef>| -> Vec<Operation> {
        if is_blank(sql) {
            Vec::new()
        } else {
            vec![Operation::RawSql(RawSql {
                sql: sql.to_owned(),
                backends: backends.clone(),
                owns,
            })]
        }
    };
    Ok(FileMigration {
        meta: MigrationMeta {
            version: Version::new(version)?,
            name: name.to_owned(),
            depends_on: header.depends_on,
            priority: header.priority,
            transaction,
            draft: header.draft,
            irreversible: header.irreversible,
            revision: None,
            backends: backends.clone(),
        },
        up: body(up, owns),
        down: down.map(|sql| body(sql, Vec::new())).unwrap_or_default(),
    })
}

/// True when the file holds only blank lines and `--` comments.
fn is_blank(sql: &str) -> bool {
    sql.lines()
        .map(str::trim)
        .all(|line| line.is_empty() || line.starts_with("--"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_orphans_and_bodies() {
        let draft =
            parse_sql_pair(20261218000000, "x", "-- migrater: draft = true\n", Some("")).unwrap();
        assert!(draft.meta.draft && draft.up.is_empty() && draft.down.is_empty());
        assert!(parse_sql_pair(20261218000000, "x", "SELECT 1;", None).is_err());
        let orphan = parse_sql_pair(
            20261218000000,
            "x",
            "-- migrater: irreversible = \"drops data\"\nDROP TABLE t;",
            None,
        )
        .unwrap();
        assert_eq!(orphan.meta.irreversible.as_deref(), Some("drops data"));
        let function = "CREATE FUNCTION f() RETURNS int AS $$ SELECT 1; $$ LANGUAGE sql;\r\n";
        let pair =
            parse_sql_pair(20261218000000, "f", function, Some("DROP FUNCTION f();")).unwrap();
        assert!(matches!(&pair.up[0], Operation::RawSql(raw) if raw.sql == function));
        assert!(
            parse_sql_pair(
                20261218000000,
                "x",
                "-- migrater: typo = 1\nSELECT 1;",
                Some("")
            )
            .is_err()
        );
    }
}
