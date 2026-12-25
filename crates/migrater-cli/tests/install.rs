//! `cargo install` into a clean root, then the real `cargo db` through
//! Cargo's own dispatch, from a directory with no Cargo.toml (item 03).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use std::path::Path;
use std::process::Command;

#[test]
fn cargo_dispatches_the_installed_binary() {
    let root = tempfile::tempdir().unwrap();
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(&cargo)
        .args([
            "install",
            "--locked",
            "--offline",
            "--debug",
            "--quiet",
            "--path",
        ])
        .arg(workspace.join("crates/migrater-cli"))
        .arg("--root")
        .arg(root.path())
        .arg("--target-dir")
        .arg(workspace.join("target/install-test"))
        .status()
        .unwrap();
    assert!(status.success());
    let bin = root.path().join("bin");
    let installed: Vec<String> = std::fs::read_dir(&bin)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    let expected = if cfg!(windows) {
        "cargo-db.exe"
    } else {
        "cargo-db"
    };
    assert_eq!(installed, [expected], "exactly one binary, cargo-db");

    let outside = tempfile::tempdir().unwrap();
    let path = std::env::join_paths(
        std::iter::once(bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let run = |args: &[&str]| {
        Command::new(&cargo)
            .args(args)
            .current_dir(outside.path())
            .env("PATH", &path)
            .env_remove("MIGRATER_CONFIG")
            .output()
            .unwrap()
    };
    let help = run(&["db", "--help"]);
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("Usage: cargo db"));
    let version = run(&["db", "--version"]);
    assert!(String::from_utf8_lossy(&version.stdout).contains(env!("CARGO_PKG_VERSION")));
    assert_eq!(run(&["db", "nope"]).status.code(), Some(2));
    assert!(
        run(&["db", "migrate:status", "--help"]).status.success(),
        "colon syntax"
    );
    assert_eq!(
        run(&["db", "migrate:status"]).status.code(),
        Some(7),
        "no Cargo.toml and no migrater.toml anywhere"
    );
    let mg = run(&["mg", "--help"]);
    assert!(!mg.status.success());
    assert!(String::from_utf8_lossy(&mg.stderr).contains("no such command"));

    // Item 17: every guard of a destructive command, through the installed
    // binary.
    let config = outside.path().join("migrater.toml");
    let migrations = outside.path().join("database/migrations");
    let write = |settings: &str| {
        std::fs::write(&config, format!("format = 1\nproject = \"app\"\ndefault_connection = \"local\"\n[connections.local]\nbackend = \"sqlite\"\npath = \"app.db\"\n{settings}")).unwrap();
    };
    std::fs::create_dir_all(&migrations).unwrap();
    std::fs::write(
        migrations.join("20261217000100_users.up.sql"),
        "-- migrater: owns = [\"table:users\"]\nCREATE TABLE users (id INTEGER);\n",
    )
    .unwrap();
    std::fs::write(
        migrations.join("20261217000100_users.down.sql"),
        "DROP TABLE users;\n",
    )
    .unwrap();
    let fresh = |code: i32, says: &str, args: &[&str]| {
        let output = run(&[&["db", "migrate:fresh"], args].concat());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(code), "{stderr}");
        assert!(stderr.contains(says), "{says}: {stderr}");
    };
    write("environment = \"test\"\nallow_destructive = true\n");
    let migrated = run(&["db", "migrate"]);
    assert!(
        migrated.status.success(),
        "{}",
        String::from_utf8_lossy(&migrated.stderr)
    );
    fresh(6, "--confirm", &[]);
    write("environment = \"test\"\n");
    fresh(6, "allow_destructive", &["--confirm"]);
    write("environment = \"production\"\nallow_destructive = true\n");
    fresh(6, "production", &["--confirm"]);
    write("allow_destructive = true\n");
    fresh(6, "production", &["--confirm"]);
    write("environment = \"test\"\nallow_destructive = true\n");
    fresh(0, "", &["--confirm"]);
}
