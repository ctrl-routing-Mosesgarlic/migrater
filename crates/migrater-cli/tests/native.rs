//! `cargo db` with native Rust migrations (items 23 and 27): the fixture
//! projects `native` and `mixed` built and run through the launcher, and a
//! prebuilt runner named by path.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let (name, target) = (entry.file_name(), to.join(entry.file_name()));
        if name == "target" || name == "var" || name == "Cargo.lock" {
            continue;
        }
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// A copy of a fixture project, as deep below the workspace as the
/// original, so its path dependency on the facade still holds.
fn project(name: &str) -> PathBuf {
    project_as(name, name)
}

/// The same under another name, for tests that run at the same time.
fn project_as(name: &str, run: &str) -> PathBuf {
    let root = workspace().join("target/fixture-runs").join(run);
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    copy(&workspace().join("fixtures/projects").join(name), &root);
    // The versions this workspace is tested with.
    std::fs::copy(
        workspace().join("Cargo.lock"),
        root.join("database/runner/Cargo.lock"),
    )
    .unwrap();
    root
}

fn db(dir: &Path, args: &[&str]) -> (i32, Value, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-db"))
        .args(args)
        .args(["--output", "json"])
        .current_dir(dir)
        .env("CARGO_TARGET_DIR", workspace().join("target/fixture-build"))
        .env_remove("MIGRATER_CONFIG")
        .env_remove("MIGRATER_RUNNER_DEPTH")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let report = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
    (output.status.code().unwrap(), report, stderr)
}

/// Each step's name and state.
fn steps(report: &Value) -> Vec<(String, String)> {
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    report["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| (text(&step["name"]), text(&step["state"])))
        .collect()
}

/// Applies, repeats, reports, rolls back and rebuilds `names`, in order.
fn round_trip(dir: &Path, names: &[&str]) {
    let all = |state: &str| -> Vec<(String, String)> {
        names
            .iter()
            .map(|n| ((*n).to_owned(), state.to_owned()))
            .collect()
    };
    let (code, report, stderr) = db(dir, &["migrate"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(steps(&report), all("applied"));
    let (code, report, _) = db(dir, &["migrate"]);
    assert_eq!((code, steps(&report).len()), (0, 0));
    let (code, report, _) = db(dir, &["migrate:status"]);
    assert_eq!((code, steps(&report)), (0, all("applied")));
    let (code, report, stderr) = db(dir, &["migrate:rollback", "--confirm"]);
    assert_eq!(code, 0, "{stderr}");
    let mut reversed = all("reverted");
    reversed.reverse();
    assert_eq!(steps(&report), reversed);
    let (code, _, stderr) = db(dir, &["migrate:fresh", "--confirm"]);
    assert_eq!(code, 0, "{stderr}");
    let (_, report, _) = db(dir, &["migrate:status"]);
    assert_eq!(steps(&report), all("applied"));
}

#[test]
fn a_native_project_runs_and_names_a_missing_feature() {
    let dir = project("native");
    round_trip(&dir, &["create_users"]);
    // The runner is built with `sqlite` only (item 22).
    let config = std::fs::read_to_string(dir.join("migrater.toml")).unwrap();
    std::fs::write(
        dir.join("postgres.toml"),
        config.replace(
            "backend = \"sqlite\"\npath = \"var/dev.db\"",
            "backend = \"postgres\"\nurl_env = \"PATH\"",
        ),
    )
    .unwrap();
    // Offline validation reaches the runner without an address (M3).
    std::fs::write(
        dir.join("offline.toml"),
        config.replace("path = \"var/dev.db\"", "path = \"var/none/dev.db\""),
    )
    .unwrap();
    let (code, _, stderr) = db(
        &dir,
        &["--config", "offline.toml", "migrate:validate", "--offline"],
    );
    assert_eq!(code, 0, "{stderr}");
    assert!(!dir.join("var/none").exists());
    let (code, json, stderr) = db(&dir, &["--config", "postgres.toml", "migrate"]);
    assert_eq!(code, 7, "{stderr}");
    assert_eq!(json["error"]["kind"], "configuration", "{json}");
    let reason = json["error"]["reason"].as_str().unwrap();
    assert!(reason.contains("`postgres` feature"), "{json}");
    assert!(stderr.contains("`postgres` feature"), "{stderr}");
    // For people: the error once, on stderr, and nothing that sounds like
    // success on stdout.
    let output = Command::new(env!("CARGO_BIN_EXE_cargo-db"))
        .args(["--config", "postgres.toml", "migrate"])
        .current_dir(&dir)
        .env("CARGO_TARGET_DIR", workspace().join("target/fixture-build"))
        .env_remove("MIGRATER_CONFIG")
        .env_remove("MIGRATER_RUNNER_DEPTH")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(7));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr)
            .matches("`postgres` feature")
            .count(),
        1
    );
}

#[test]
fn a_mixed_project_plans_rust_toml_and_sql_together() {
    round_trip(
        &project("mixed"),
        &["create_users", "create_posts", "posts_title_idx"],
    );
}

// M18: the statement also comes through a project's own runner.
#[test]
fn a_runner_names_the_statement_that_failed() {
    let dir = project_as("mixed", "half");
    let files = dir.join("database/migrations");
    std::fs::write(
        files.join("20301231000100_half.up.sql"),
        "-- migrater: transaction = \"disabled\"\nCREATE TABLE half (id INT);\nSELECT * FROM nowhere;\n",
    )
    .unwrap();
    std::fs::write(
        files.join("20301231000100_half.down.sql"),
        "DROP TABLE half;\n",
    )
    .unwrap();
    let (code, _, stderr) = db(&dir, &["migrate"]);
    assert_eq!(code, 1, "{stderr}");
    for (command, expected) in [("migrate:status", 0), ("recover", 5)] {
        let (code, json, stderr) = db(&dir, &[command]);
        assert_eq!(code, expected, "{stderr}");
        let steps = json["steps"].as_array().unwrap();
        let half = steps.iter().find(|step| step["name"] == "half").unwrap();
        assert_eq!((&half["statement"], &half["kept"]), (&2.into(), &1.into()));
    }
}

#[test]
fn a_prebuilt_runner_needs_no_cargo() {
    let build = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["build", "--quiet", "--locked", "-p", "native-runner"])
        .arg("--target-dir")
        .arg(workspace().join("target/fixture-build"))
        .current_dir(workspace())
        .status()
        .unwrap();
    assert!(build.success());
    let runner = workspace()
        .join("target/fixture-build/debug")
        .join(format!("native-runner{}", std::env::consts::EXE_SUFFIX));
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("database/migrations")).unwrap();
    std::fs::write(
        dir.path().join("migrater.toml"),
        format!("format = 1\nproject = \"prebuilt\"\ndefault_connection = \"local\"\n[runner]\ncommand = [{:?}]\n[connections.local]\nbackend = \"sqlite\"\npath = \"app.db\"\nenvironment = \"test\"\nallow_destructive = true\n", runner.display().to_string()),
    )
    .unwrap();
    // The example's own files, plus its two native migrations.
    round_trip(dir.path(), &["create_users", "create_posts"]);
}
