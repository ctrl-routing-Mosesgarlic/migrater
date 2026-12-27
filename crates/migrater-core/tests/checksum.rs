//! Stability, CRLF, and every hashed field changes the hash (M10).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use migrater_core::{
    FileMigration, MigrationMeta, Registry, TransactionMode, Version, decode_source, parse_toml,
};
use migrater_schema::{Backend, Operation};
use proptest::prelude::*;

fn checksum(migration: FileMigration) -> String {
    Registry::default().with(migration).compile().unwrap()[0]
        .checksum()
        .to_string()
}

fn base(sql: &str) -> FileMigration {
    FileMigration {
        meta: MigrationMeta::new(Version::new(20_261_218_000_000).unwrap(), "m"),
        up: vec![Operation::raw_sql(sql)],
        down: vec![Operation::raw_sql("DROP TABLE t")],
    }
}

proptest! {
    #[test]
    fn crlf_never_changes_identity_and_content_always_does(lines in proptest::collection::vec("[a-zA-Z0-9][a-zA-Z0-9 ;']{0,19}", 1..6), extra in "[a-z]{1,8}") {
        let lf = lines.join("\n");
        let crlf = lines.join("\r\n");
        prop_assert_eq!(checksum(base(&lf)), checksum(base(&crlf)));
        let changed = format!("{lf}{extra}");
        prop_assert_ne!(checksum(base(&lf)), checksum(base(&changed)));
    }
}

#[test]
fn every_hashed_field_changes_it_and_only_those() {
    let reference = checksum(base("SELECT 1"));
    let mut unhashed = base("SELECT 1");
    unhashed.meta.priority = 7;
    assert_eq!(checksum(unhashed), reference, "priority only breaks ties");
    let edits: Vec<fn(&mut FileMigration)> = vec![
        |m| m.meta.name = "n".into(),
        |m| m.meta.version = Version::new(20_261_218_000_001).unwrap(),
        |m| m.meta.depends_on = vec!["x".into()],
        |m| m.meta.transaction = TransactionMode::Disabled,
        |m| m.meta.revision = Some("2".into()),
        |m| m.meta.backends = vec![Backend::Postgres],
        |m| m.down = vec![Operation::raw_sql("DROP TABLE u")],
        |m| {
            m.down.clear();
            m.meta.irreversible = Some("gone".into());
        },
    ];
    for edit in edits {
        let mut changed = base("SELECT 1");
        edit(&mut changed);
        assert_ne!(checksum(changed), reference);
    }
}

#[test]
fn a_windows_copy_of_a_file_keeps_its_checksum() {
    let unix = "format = 1\nversion = 20261218000000\nname = \"m\"\n[[up]]\nop = \"sql\"\nsql = \"SELECT 1;\\nSELECT 2;\"\n[[down]]\nop = \"sql\"\nsql = \"SELECT 3;\"\n";
    let mut windows = b"\xEF\xBB\xBF".to_vec();
    windows.extend(unix.replace('\n', "\r\n").bytes());
    let a = parse_toml(unix).unwrap();
    let b = parse_toml(decode_source(&windows).unwrap()).unwrap();
    assert_eq!(checksum(a), checksum(b));
    assert!(decode_source(b"\xFE\xFF\x00a").is_err());
    assert!(decode_source(b"ok\xFF").is_err());
}

/// The value every platform must compute (item 09). A change here means
/// applied migrations everywhere would look edited.
#[test]
fn the_checksum_is_the_same_on_every_platform() {
    let toml = "format = 1\nversion = 20261218000000\nname = \"create_users\"\ndepends_on = [\"base\"]\n[[up]]\nop = \"create_table\"\ntable = \"users\"\ncolumns = [{ name = \"id\", type = \"id\" }, { name = \"email\", type = \"string\", len = 80, required = true }]\n[[down]]\nop = \"drop_table\"\ntable = \"users\"\n";
    let migration = parse_toml(toml).unwrap();
    let base = FileMigration {
        meta: MigrationMeta::new(Version::new(20_261_217_000_000).unwrap(), "base"),
        ..base("SELECT 1")
    };
    let compiled = Registry::default()
        .with(base)
        .with(migration)
        .compile()
        .unwrap();
    assert_eq!(
        compiled[1].checksum().to_string(),
        "sha256:v1:589e89a8fdf1db7cf5c7ac3c1f2ee590cebbda34094519ea48d95b6779966276"
    );
}

// M19: the shorthand's columns keep the order of the file without help from
// a feature of `toml`. The checksum is the one the released 0.1.2 recorded.
#[test]
fn shorthand_columns_keep_their_order_and_checksum() {
    let source = "format = 1\nversion = 20260101000100\nname = \"zoo\"\ntable = \"zoo\"\n[columns]\nid = \"id\"\nzebra = \"string!\"\napple = \"string\"\n\"mango\" = \"boolean=true\"\nbear = \"text\"\n";
    let compiled = Registry::default()
        .with(parse_toml(source).unwrap())
        .compile()
        .unwrap();
    assert_eq!(
        compiled[0].checksum().to_string(),
        "sha256:v1:42b7d36cbbd7b375dcb1b03ee8e5a43fef29aaa844e126236365fdefef120203"
    );
}
