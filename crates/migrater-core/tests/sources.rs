//! The TOML and SQL loaders agree with `contracts/` (R10): every example the
//! schema accepts loads, and every one it rejects is refused.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use std::path::Path;

use migrater_core::{DirectorySource, Error, Source, parse_seeder, parse_toml};
use serde_json::Value;

fn schema(name: &str) -> jsonschema::Validator {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts")
        .join(name);
    let value: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    jsonschema::validator_for(&value).unwrap()
}

fn as_json(source: &str) -> Value {
    serde_json::to_value(toml::from_str::<toml::Value>(source).unwrap()).unwrap()
}

const ACCEPTED: [&str; 4] = [
    "format = 1\nversion = 20261217000100\nname = \"create_users\"\n[[up]]\nop = \"create_table\"\ntable = \"users\"\ncolumns = [{ name = \"id\", type = \"id\" }, { name = \"email\", type = \"string\", unique = true, required = true }]\ntimestamps = true\n[[down]]\nop = \"drop_table\"\ntable = \"users\"\n",
    "format = 1\nversion = 20261218110000\nname = \"add_phone\"\ndraft = true\nup = []\ndown = []\n",
    "format = 1\nversion = 20251201005633\ntable = \"users\"\n[columns]\nid = \"id\"\nemail = \"string!unique\"\nactive = \"boolean=true\"\ntimestamps = true\n",
    "format = 1\nversion = 20261217000200\nname = \"drop_legacy\"\nirreversible = \"drops data\"\n[[up]]\nop = \"drop_table\"\ntable = \"legacy\"\n",
];

const REJECTED: [&str; 5] = [
    "format = 1\nversion = 202612170001\nname = \"short\"\ndraft = true\nup = []\ndown = []\n",
    "format = 1\nversion = 20261217000100\nname = \"x\"\nup = []\ndown = []\n",
    "format = 1\nversion = 20261217000100\nname = \"x\"\n[[up]]\nop = \"drop_table\"\ntable = \"t\"\n",
    "format = 1\nversion = 20261217000100\nname = \"x\"\nuniqe = true\ndraft = true\nup = []\ndown = []\n",
    "format = 2\nversion = 20261217000100\nname = \"x\"\ndraft = true\nup = []\ndown = []\n",
];

fn loads(source: &str) -> bool {
    match parse_toml(source) {
        Ok(file) => {
            let registry = migrater_core::Registry::default().with(file.clone());
            let compiled = registry.compile();
            compiled.is_ok()
                && (file.meta.draft
                    || (!file.up.is_empty()
                        && (file.meta.irreversible.is_some() || !file.down.is_empty())))
        }
        Err(_) => false,
    }
}

#[test]
fn loader_and_schema_agree() {
    let validator = schema("migration-file.v1.schema.json");
    for source in ACCEPTED {
        assert!(
            validator.is_valid(&as_json(source)),
            "schema refused {source}"
        );
        assert!(loads(source), "loader refused {source}");
    }
    for source in REJECTED {
        let valid = toml::from_str::<toml::Value>(source)
            .is_ok_and(|_| validator.is_valid(&as_json(source)));
        assert!(!valid, "schema accepted {source}");
        assert!(!loads(source), "loader accepted {source}");
    }
}

#[test]
fn seeders_agree_with_their_schema() {
    let validator = schema("seeder-file.v1.schema.json");
    let good = "format = 1\nname = \"demo\"\ntable = \"users\"\nrows = [{ name = \"Example\" }]\n";
    let draft = "format = 1\nname = \"demo\"\ndraft = true\nrows = []\n";
    let bad = "format = 1\nname = \"demo\"\nrows = [{ name = \"Example\" }]\n";
    for (source, ok) in [(good, true), (draft, true), (bad, false)] {
        assert_eq!(validator.is_valid(&as_json(source)), ok, "{source}");
        assert_eq!(parse_seeder(source).is_ok(), ok, "{source}");
    }
}

#[test]
fn discovery_rejects_orphans_duplicates_and_bad_names() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    std::fs::write(path.join("20261217000100_create_users.toml"), ACCEPTED[0]).unwrap();
    std::fs::write(path.join("README.md"), "ignored").unwrap();
    assert_eq!(DirectorySource::new(path).load().unwrap().len(), 1);

    std::fs::write(path.join("20261217000100_other.up.sql"), "SELECT 1;").unwrap();
    std::fs::write(path.join("20261217000100_other.down.sql"), "SELECT 2;").unwrap();
    assert!(
        matches!(DirectorySource::new(path).load(), Err(Error::Discovery(m)) if m.contains("used by both"))
    );
    std::fs::remove_file(path.join("20261217000100_other.up.sql")).unwrap();
    assert!(
        matches!(DirectorySource::new(path).load(), Err(Error::Discovery(m)) if m.contains("no matching .up.sql"))
    );
    std::fs::remove_file(path.join("20261217000100_other.down.sql")).unwrap();

    std::fs::write(path.join("2026_short.toml"), ACCEPTED[0]).unwrap();
    assert!(DirectorySource::new(path).load().is_err());
    std::fs::remove_file(path.join("2026_short.toml")).unwrap();

    std::fs::write(path.join("20261217000200_wrong_name.toml"), ACCEPTED[3]).unwrap();
    assert!(
        DirectorySource::new(path).load().is_err(),
        "file name and contents disagree"
    );
}

#[test]
fn dollar_quoted_sql_is_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let body =
        "CREATE FUNCTION f() RETURNS int AS $$\nBEGIN\n  RETURN 1;\nEND;\n$$ LANGUAGE plpgsql;\n";
    std::fs::write(dir.path().join("20261217000300_f.up.sql"), body).unwrap();
    std::fs::write(
        dir.path().join("20261217000300_f.down.sql"),
        "DROP FUNCTION f();",
    )
    .unwrap();
    let compiled = DirectorySource::new(dir.path())
        .load()
        .unwrap()
        .compile()
        .unwrap();
    assert!(
        matches!(&compiled[0].up[0], migrater_schema::Operation::RawSql(raw) if raw.sql == body)
    );
}
