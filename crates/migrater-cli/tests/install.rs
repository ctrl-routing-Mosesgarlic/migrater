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
}
