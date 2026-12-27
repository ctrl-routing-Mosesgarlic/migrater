//! `cargo-db` as a process: exit codes, the stdout/stderr split, report v1
//! JSON, guards, redaction and the launcher depth guard (C1–C6, R8).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers are outside #[test] functions"
)]

use std::path::Path;

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;

fn db(dir: &Path) -> Command {
    let mut command = Command::cargo_bin("cargo-db").unwrap();
    command
        .current_dir(dir)
        .env_remove("MIGRATER_CONFIG")
        .env_remove("MIGRATER_RUNNER_DEPTH")
        .env("NO_COLOR", "1");
    command
}

fn schema() -> jsonschema::Validator {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/report.v1.schema.json");
    jsonschema::validator_for(
        &serde_json::from_str::<Value>(&std::fs::read_to_string(path).unwrap()).unwrap(),
    )
    .unwrap()
}

/// Runs with `--output json` and returns the one document on stdout.
fn report(command: &mut Command, code: i32) -> Value {
    let output = command.arg("--output").arg("json").output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(text.lines().count(), 1, "exactly one document: {text}");
    let value: Value = serde_json::from_str(&text).unwrap();
    assert!(schema().is_valid(&value), "not report v1: {value}");
    assert_eq!(value["exit_code"], code);
    value
}

const USERS: &str = "format = 1\nversion = 20261217000100\nname = \"create_users\"\n[[up]]\nop = \"create_table\"\ntable = \"users\"\ncolumns = [{ name = \"id\", type = \"id\" }]\n[[down]]\nop = \"drop_table\"\ntable = \"users\"\n";

#[test]
fn the_one_command_parses_like_cargo_runs_it() {
    let dir = tempfile::tempdir().unwrap();
    db(dir.path())
        .args(["db", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage: cargo db"));
    db(dir.path())
        .args(["--version"])
        .assert()
        .success()
        .stdout(predicate::str::contains(env!("CARGO_PKG_VERSION")));
    db(dir.path()).args(["db", "nope"]).assert().code(2);
    db(dir.path())
        .args(["db", "db", "migrate"])
        .assert()
        .code(2);
    db(dir.path())
        .args(["migrate:rollback", "--steps", "0"])
        .assert()
        .code(2);
    db(dir.path())
        .args(["migrate", "--format", "toml"])
        .assert()
        .code(2);
}

#[test]
fn a_missing_configuration_is_exit_7_on_stderr() {
    let dir = tempfile::tempdir().unwrap();
    db(dir.path())
        .arg("migrate:status")
        .assert()
        .code(7)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("cargo db init"));
    let json = report(db(dir.path()).arg("migrate:status"), 7);
    assert_eq!(json["command"], "migrate:status");
}

#[test]
fn the_developer_contract_runs_on_sqlite() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    db(root)
        .args(["init", "--backend", "sqlite", "--format", "toml"])
        .assert()
        .success();
    db(root)
        .arg("init")
        .assert()
        .code(6)
        .stderr(predicate::str::contains("nothing was overwritten"));
    db(root)
        .args(["make:migration", "create_users"])
        .assert()
        .success();
    let draft = std::fs::read_dir(root.join("database/migrations"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    db(root)
        .arg("migrate")
        .assert()
        .code(3)
        .stderr(predicate::str::contains("create_users"));
    let status = report(db(root).arg("migrate:status"), 0);
    assert_eq!(status["steps"][0]["state"], "draft");
    std::fs::remove_file(&draft).unwrap();
    std::fs::write(
        root.join("database/migrations/20261217000100_create_users.toml"),
        USERS,
    )
    .unwrap();
    db(root).arg("migrate:validate").assert().success();
    db(root)
        .args(["migrate", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains("CREATE TABLE \"users\""));
    assert!(
        !root.join("var/dev.db").exists(),
        "a dry run writes nothing (D1)"
    );
    let applied = report(db(root).arg("migrate"), 0);
    assert_eq!(
        (
            applied["batch"].as_i64(),
            applied["steps"][0]["state"].as_str()
        ),
        (Some(1), Some("applied"))
    );
    let again = report(db(root).arg("migrate"), 0);
    assert_eq!(again["steps"], Value::Array(Vec::new()));
    db(root)
        .arg("schema:inspect")
        .assert()
        .success()
        .stdout(predicate::str::contains("table users"));
    db(root)
        .args(["make:seeder", "demo_users"])
        .assert()
        .success();
    std::fs::write(
        root.join("database/seeders/demo_users.toml"),
        "format = 1\nname = \"demo_users\"\ntable = \"users\"\nrows = [{ id = 7 }]\n",
    )
    .unwrap();
    db(root)
        .arg("seed")
        .assert()
        .success()
        .stdout(predicate::str::contains("Seeded demo_users"));
    db(root)
        .arg("seed")
        .assert()
        .success()
        .stdout(predicate::str::contains("Skipped demo_users"));
    db(root)
        .args(["migrate:rollback", "--steps", "1"])
        .assert()
        .code(6)
        .stderr(predicate::str::contains("--confirm"));
    db(root)
        .args(["migrate:rollback", "--steps", "1", "--confirm"])
        .assert()
        .success();
    db(root).arg("migrate").assert().success();
    db(root)
        .args(["migrate:refresh", "--confirm"])
        .assert()
        .success();
    db(root)
        .args(["migrate:fresh", "--confirm", "--seed"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Seeded demo_users"));
    // An unset environment counts as production (ADR 0007).
    let config = std::fs::read_to_string(root.join("migrater.toml"))
        .unwrap()
        .replace("environment = \"development\"\n", "");
    std::fs::write(root.join("migrater.toml"), config).unwrap();
    db(root)
        .args(["migrate:fresh", "--confirm"])
        .assert()
        .code(6)
        .stderr(predicate::str::contains("production"));
    db(root)
        .arg("debug-migrations")
        .assert()
        .success()
        .stdout(predicate::str::contains("environment: production (unset)"));
}

#[test]
fn two_migrations_made_in_one_second_get_distinct_versions() {
    let dir = tempfile::tempdir().unwrap();
    db(dir.path()).arg("init").assert().success();
    db(dir.path())
        .args(["make:migration", "first"])
        .assert()
        .success();
    db(dir.path())
        .args(["make:migration", "second"])
        .assert()
        .success();
    let mut versions: Vec<String> = std::fs::read_dir(dir.path().join("database/migrations"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy()[..14].to_owned())
        .collect();
    versions.sort();
    versions.dedup();
    assert_eq!(versions.len(), 2, "a collision bumps one second");
    let status = report(db(dir.path()).arg("migrate:status"), 0);
    assert_eq!(
        status["steps"].as_array().unwrap().len(),
        2,
        "each draft loads once"
    );
    db(dir.path())
        .args(["make:migration", "first"])
        .assert()
        .success();
    db(dir.path())
        .args(["make:migration", "../escape"])
        .assert()
        .code(3);
}

#[test]
fn a_planted_password_appears_in_no_output() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("migrater.toml"),
        "format = 1\nproject = \"shop\"\ndefault_connection = \"remote\"\n[connections.remote]\nbackend = \"postgres\"\nurl_env = \"SHOP_URL\"\n",
    )
    .unwrap();
    for (args, json) in [
        (vec!["migrate:status"], false),
        (vec!["debug-migrations"], false),
        (vec!["migrate"], true),
    ] {
        let mut command = db(dir.path());
        command.args(&args).env(
            "SHOP_URL",
            "postgres://app:planted-password-91@127.0.0.1:1/shop?password=planted-password-91",
        );
        if json {
            command.args(["--output", "json"]);
        }
        let output = command.output().unwrap();
        let all = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            !all.contains("planted-password-91"),
            "{args:?} leaked the password: {all}"
        );
    }
    db(dir.path())
        .arg("migrate:status")
        .assert()
        .code(7)
        .stderr(predicate::str::contains("$SHOP_URL"));
}

#[test]
fn a_launcher_inside_a_runner_refuses() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("migrater.toml"),
        "format = 1\nproject = \"shop\"\ndefault_connection = \"local\"\n[runner]\ncommand = [\"definitely-not-run\"]\n[connections.local]\nbackend = \"sqlite\"\npath = \"app.db\"\nenvironment = \"test\"\n",
    )
    .unwrap();
    db(dir.path())
        .arg("migrate")
        .env("MIGRATER_RUNNER_DEPTH", "1")
        .assert()
        .code(7)
        .stderr(predicate::str::contains("nested launches are refused"));
    db(dir.path())
        .arg("migrate")
        .env("MIGRATER_RUNNER_DEPTH", "")
        .assert()
        .code(7);
    db(dir.path())
        .arg("migrate")
        .assert()
        .code(7)
        .stderr(predicate::str::contains("cannot start the runner"));
}

/// One `tests/cmd/*.toml` case: arguments, exit code, exact stdout and stderr.
#[derive(serde::Deserialize)]
struct Case {
    bin: Bin,
    args: Vec<String>,
    status: Status,
    stdout: String,
    stderr: String,
}

#[derive(serde::Deserialize)]
struct Bin {
    name: String,
}

#[derive(serde::Deserialize)]
struct Status {
    code: i32,
}

#[test]
fn command_cases() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cmd");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    paths.sort();
    assert!(!paths.is_empty());
    let cwd = tempfile::tempdir().unwrap();
    for path in paths {
        let case: Case = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(case.bin.name, "cargo-db");
        let output = db(cwd.path()).args(&case.args).output().unwrap();
        let shown = path.display();
        assert_eq!(output.status.code(), Some(case.status.code), "{shown}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            case.stdout.trim_start_matches('\n'),
            "{shown}: stdout"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            case.stderr.trim_start_matches('\n'),
            "{shown}: stderr"
        );
    }
}

/// A project with the users migration applied, plus an independent
/// connection to its database.
async fn applied() -> (tempfile::TempDir, sqlx::SqliteConnection) {
    use sqlx::ConnectOptions;
    let dir = tempfile::tempdir().unwrap();
    db(dir.path()).arg("init").assert().success();
    std::fs::write(
        dir.path()
            .join("database/migrations/20261217000100_create_users.toml"),
        USERS,
    )
    .unwrap();
    db(dir.path()).arg("migrate").assert().success();
    let conn = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(dir.path().join("var/dev.db"))
        .connect()
        .await
        .unwrap();
    (dir, conn)
}

#[tokio::test]
async fn each_exit_code_comes_from_its_failure() {
    use sqlx::Connection;
    // Contention (4): a live lease held by another run.
    let (dir, mut conn) = applied().await;
    sqlx::raw_sql("INSERT INTO _migrater_lock (project, owner, token, expires_at) VALUES ((SELECT project FROM _migrater_history LIMIT 1), 'other', 1, '2999-01-01T00:00:00.000Z')")
        .execute(&mut conn).await.unwrap();
    std::fs::write(
        dir.path()
            .join("database/migrations/20261217000200_create_posts.toml"),
        USERS
            .replace("20261217000100", "20261217000200")
            .replace("create_users", "create_posts")
            .replace("\"users\"", "\"posts\""),
    )
    .unwrap();
    db(dir.path())
        .args(["migrate", "--lock-wait", "300ms"])
        .assert()
        .code(4)
        .stderr(predicate::str::contains("lock"));
    sqlx::raw_sql("DELETE FROM _migrater_lock")
        .execute(&mut conn)
        .await
        .unwrap();
    // Recovery required (5): an intent with no outcome.
    sqlx::raw_sql("INSERT INTO _migrater_journal (run_id, project, version, direction, step, phase, at) VALUES ('crashed', (SELECT project FROM _migrater_history LIMIT 1), 20261217000200, 'up', 2, 'intent', '2026-12-18T00:00:00Z')")
        .execute(&mut conn).await.unwrap();
    conn.close().await.unwrap();
    db(dir.path())
        .arg("migrate")
        .assert()
        .code(5)
        .stderr(predicate::str::contains("cargo db recover"));
    let status = report(db(dir.path()).arg("migrate:status"), 0);
    assert_eq!(status["steps"][1]["state"], "interrupted");
    db(dir.path()).arg("recover").assert().code(5);
    db(dir.path())
        .args(["recover", "--mark-rolled-back", "--confirm"])
        .assert()
        .success();
    db(dir.path()).arg("migrate").assert().success();
}

#[tokio::test]
async fn a_read_that_would_create_files_is_refused_with_exit_8() {
    use sqlx::{ConnectOptions, Connection};
    let dir = tempfile::tempdir().unwrap();
    db(dir.path()).arg("init").assert().success();
    std::fs::create_dir_all(dir.path().join("var")).unwrap();
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(dir.path().join("var/dev.db"))
        .create_if_missing(true)
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
    options.connect().await.unwrap().close().await.unwrap();
    std::fs::write(dir.path().join("var/dev.db-wal"), b"").unwrap();
    let before = std::fs::read(dir.path().join("var/dev.db")).unwrap();
    report(db(dir.path()).arg("migrate:status"), 8);
    assert_eq!(
        std::fs::read(dir.path().join("var/dev.db")).unwrap(),
        before
    );
    assert!(
        !dir.path().join("var/dev.db-shm").exists(),
        "nothing was created"
    );
}

#[tokio::test]
async fn read_only_files_stay_untouched_and_edits_are_refused() {
    use sqlx::Connection;
    let (dir, conn) = applied().await;
    conn.close().await.unwrap();
    let file = dir.path().join("var/dev.db");
    let mut permissions = std::fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&file, permissions).unwrap();
    let before = std::fs::read(&file).unwrap();
    db(dir.path()).arg("migrate:status").assert().success();
    db(dir.path()).arg("schema:inspect").assert().success();
    assert_eq!(std::fs::read(&file).unwrap(), before);
    let path = dir
        .path()
        .join("database/migrations/20261217000100_create_users.toml");
    std::fs::write(
        &path,
        USERS.replace(
            "\"id\" }",
            "\"id\" }, { name = \"extra\", type = \"text\" }",
        ),
    )
    .unwrap();
    let status = report(db(dir.path()).arg("migrate:status"), 0);
    assert_eq!(status["steps"][0]["state"], "changed");
    db(dir.path()).arg("migrate:validate").assert().code(3);
    db(dir.path())
        .arg("migrate")
        .assert()
        .code(3)
        .stderr(predicate::str::contains("edited"));
}

#[test]
fn a_seed_failure_after_migrations_keeps_the_migrations() {
    let dir = tempfile::tempdir().unwrap();
    db(dir.path()).arg("init").assert().success();
    std::fs::write(
        dir.path()
            .join("database/migrations/20261217000100_create_users.toml"),
        USERS,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("database/seeders/ghosts.toml"),
        "format = 1\nname = \"ghosts\"\ntable = \"ghosts\"\nrows = [{ id = 1 }]\n",
    )
    .unwrap();
    db(dir.path())
        .args(["migrate", "--seed"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("ghosts"));
    let status = report(db(dir.path()).arg("migrate:status"), 0);
    assert_eq!(
        status["steps"][0]["state"], "applied",
        "the migrations committed before the seeders ran"
    );
    std::fs::write(dir.path().join("database/seeders/needs.toml"), "format = 1\nname = \"needs\"\ntable = \"users\"\ndepends_on = [\"missing\"]\nrows = [{ id = 1 }]\n").unwrap();
    db(dir.path())
        .args(["seed", "needs"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("missing"));
}

#[tokio::test]
async fn baseline_adopts_only_what_it_verified() {
    use sqlx::{ConnectOptions, Connection};
    let dir = tempfile::tempdir().unwrap();
    db(dir.path()).arg("init").assert().success();
    std::fs::write(
        dir.path()
            .join("database/migrations/20261217000100_create_users.toml"),
        USERS,
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("var")).unwrap();
    let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(dir.path().join("var/dev.db"))
        .create_if_missing(true)
        .connect()
        .await
        .unwrap();
    sqlx::raw_sql("CREATE TABLE legacy (id INTEGER)")
        .execute(&mut conn)
        .await
        .unwrap();
    db(dir.path())
        .args(["baseline", "--version", "20261217000100", "--confirm"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("users is missing"));
    sqlx::raw_sql("CREATE TABLE users (id INTEGER PRIMARY KEY, kept TEXT); INSERT INTO users (kept) VALUES ('row')").execute(&mut conn).await.unwrap();
    db(dir.path())
        .args(["baseline", "--version", "20261217000100"])
        .assert()
        .code(6);
    db(dir.path())
        .args(["baseline", "--version", "20261217000100", "--confirm"])
        .assert()
        .success();
    let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(kept, 1, "baseline preserves rows");
    conn.close().await.unwrap();
    let status = report(db(dir.path()).arg("migrate:status"), 0);
    assert_eq!(status["steps"][0]["state"], "applied");
    db(dir.path())
        .args(["baseline", "--version", "20261217000100", "--confirm"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("history is not empty"));
}

#[test]
fn every_failure_kind_maps_to_its_contract_code() {
    let contract: toml::Value = toml::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/exit-codes.toml"),
        )
        .unwrap(),
    )
    .unwrap();
    for kind in migrater::FailureKind::ALL {
        let debug = format!("{kind:?}");
        let mut snake = String::new();
        for (i, c) in debug.chars().enumerate() {
            if c.is_uppercase() && i > 0 {
                snake.push('_');
            }
            snake.push(c.to_ascii_lowercase());
        }
        let name = contract["kinds"][&snake].as_str().unwrap();
        let code = contract["codes"][name].as_integer().unwrap();
        assert_eq!(i64::from(migrater_cli::exit::code(kind)), code, "{kind:?}");
    }
}

// Item 05: the generated file itself, finished by hand, becomes a plan.
#[test]
fn a_finished_draft_plans_and_applies() {
    let dir = tempfile::tempdir().unwrap();
    db(dir.path()).arg("init").assert().success();
    db(dir.path())
        .args(["make:migration", "create_users"])
        .assert()
        .success();
    let folder = dir.path().join("database/migrations");
    let path = std::fs::read_dir(folder)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let draft = std::fs::read_to_string(&path).unwrap();
    let mut finished: String = draft
        .lines()
        .filter(|line| {
            !line.starts_with("draft") && !line.starts_with("up") && !line.starts_with("down")
        })
        .map(|line| format!("{line}\n"))
        .collect();
    assert_ne!(finished, draft);
    finished += USERS.split_once("name = \"create_users\"\n").unwrap().1;
    std::fs::write(&path, finished).unwrap();
    let applied = report(db(dir.path()).arg("migrate"), 0);
    assert_eq!(applied["steps"][0]["state"], "applied");
}

// Item 15: two processes at once; the migration is applied exactly once.
#[tokio::test]
async fn two_competing_processes_apply_once() {
    use sqlx::{ConnectOptions, Connection};
    let dir = tempfile::tempdir().unwrap();
    db(dir.path()).arg("init").assert().success();
    std::fs::write(
        dir.path()
            .join("database/migrations/20261217000100_create_users.toml"),
        USERS,
    )
    .unwrap();
    let start = || {
        std::process::Command::new(assert_cmd::cargo::cargo_bin("cargo-db"))
            .arg("migrate")
            .current_dir(dir.path())
            .env_remove("MIGRATER_CONFIG")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    };
    // Every one succeeds: it applied, or it waited and found nothing to do.
    for child in [start(), start(), start(), start()] {
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let mut conn = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(dir.path().join("var/dev.db"))
        .connect()
        .await
        .unwrap();
    let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _migrater_history")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    assert_eq!(rows, 1);
}

// Item 29: a server that does not answer is `database` (exit 1), with the
// diagnostics on stderr and one JSON document on stdout.
#[test]
fn an_unreachable_server_exits_1() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("migrater.toml"),
        "format = 1\nproject = \"shop\"\ndefault_connection = \"remote\"\n[connections.remote]\nbackend = \"mysql\"\nurl_env = \"SHOP_URL\"\nenvironment = \"test\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(dir.path().join("database/migrations")).unwrap();
    std::fs::write(
        dir.path()
            .join("database/migrations/20261217000100_create_users.toml"),
        USERS,
    )
    .unwrap();
    let url = "mysql://root@127.0.0.1:1/shop";
    db(dir.path())
        .arg("migrate")
        .env("SHOP_URL", url)
        .assert()
        .code(1)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("database error"));
    report(db(dir.path()).arg("migrate").env("SHOP_URL", url), 1);
}

// Item 28: a deliberate rerun, a changed seeder and a preview.
#[tokio::test]
async fn seeders_run_again_only_when_asked() {
    use sqlx::Connection;
    let (dir, mut conn) = applied().await;
    let path = dir.path().join("database/seeders/demo.toml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let seeder = "format = 1\nname = \"demo\"\ntable = \"users\"\nrows = [{ id = 7 }]\n";
    std::fs::write(&path, seeder).unwrap();
    db(dir.path())
        .args(["seed", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains("demo"));
    let count = "SELECT COUNT(*) FROM users";
    let rows: i64 = sqlx::query_scalar(count)
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(rows, 0, "a preview writes nothing");
    db(dir.path()).arg("seed").assert().success();
    std::fs::write(&path, seeder.replace('7', "8")).unwrap();
    db(dir.path())
        .arg("seed")
        .assert()
        .success()
        .stdout(predicate::str::contains("changed since it was seeded"));
    db(dir.path()).args(["seed", "--rerun"]).assert().success();
    let rows: i64 = sqlx::query_scalar(count)
        .fetch_one(&mut conn)
        .await
        .unwrap();
    assert_eq!(rows, 2);
    // The same row again: the seeder fails, exit 1, and says it rolled back.
    db(dir.path())
        .args(["seed", "--rerun"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("rolled back"));
    conn.close().await.unwrap();
}

// Item 23: a standalone project needs no compiler, or anything else on PATH.
#[test]
fn a_standalone_project_runs_without_a_compiler() {
    let dir = tempfile::tempdir().unwrap();
    db(dir.path()).arg("init").assert().success();
    std::fs::write(
        dir.path()
            .join("database/migrations/20261217000100_create_users.toml"),
        USERS,
    )
    .unwrap();
    db(dir.path())
        .arg("migrate")
        .env("PATH", "")
        .assert()
        .success();
}

// `migrate status` is a natural slip for `migrate:status`; still exit 2.
#[test]
fn a_word_after_migrate_suggests_the_real_command() {
    let dir = tempfile::tempdir().unwrap();
    let stderr = |args: &[&str]| {
        let output = db(dir.path()).args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    for word in ["status", "rollback", "refresh", "fresh", "validate"] {
        let tip = format!("did you mean `migrate:{word}`?");
        for args in [
            vec!["db", "migrate", word],
            vec!["migrate", "--connection", "mysql", word, "--confirm"],
        ] {
            let text = stderr(&args);
            assert!(text.contains(&tip), "{args:?}: {text}");
            assert!(text.contains(&format!("unexpected argument '{word}'")));
        }
    }
    // Only for a real command, and only after `migrate`.
    for args in [["migrate", "nonsense"], ["migrate:status", "fresh"]] {
        let text = stderr(&args);
        assert!(!text.contains("did you mean"), "{args:?}: {text}");
    }
}

// A runner file without its marker comments: nothing is created or changed,
// and the message names that file, not migrater.toml.
#[test]
fn a_missing_marker_leaves_nothing_behind_and_names_its_file() {
    for (file, marker) in [
        ("mod.rs", "// migrater:modules:end"),
        ("registry.rs", "// migrater:registry:start"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        db(dir.path())
            .args(["init", "--format", "rust"])
            .assert()
            .success();
        let folder = dir.path().join("database/runner/src/migrations");
        let path = folder.join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(marker), "{file}");
        std::fs::write(&path, text.replace(marker, "")).unwrap();
        let before = snapshot(&folder);
        let output = db(dir.path())
            .args(["make:migration", "add_phone", "--format", "rust"])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(snapshot(&folder), before, "{file}: {stderr}");
        assert_eq!(output.status.code(), Some(3), "{stderr}");
        assert!(stderr.contains(file) && stderr.contains(marker), "{stderr}");
        assert!(!stderr.contains("migrater.toml"), "{stderr}");
    }
}

/// Every file in a folder with its text.
fn snapshot(dir: &Path) -> std::collections::BTreeMap<String, String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            (path.display().to_string(), text)
        })
        .collect()
}

// M6: the reason comes first and once, then what stays applied.
#[test]
fn a_failure_starts_with_what_failed_and_why() {
    let dir = tempfile::tempdir().unwrap();
    db(dir.path()).arg("init").assert().success();
    let folder = dir.path().join("database/migrations");
    for (version, name) in [("100", "one"), ("200", "two")] {
        std::fs::write(
            folder.join(format!("20261217000{version}_{name}.toml")),
            USERS
                .replace("20261217000100", &format!("20261217000{version}"))
                .replace("create_users", name)
                .replace("\"users\"", &format!("\"{name}\"")),
        )
        .unwrap();
    }
    std::fs::write(
        folder.join("20261217000300_bad.up.sql"),
        "-- migrater: transaction = \"disabled\"\nSELECT 1;\nINSERT INTO nowhere VALUES (1);\n",
    )
    .unwrap();
    std::fs::write(folder.join("20261217000300_bad.down.sql"), "SELECT 1;\n").unwrap();
    let output = db(dir.path()).arg("migrate").output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stderr).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with("error: `bad` failed: "), "{text}");
    assert_eq!(text.matches("no such table: nowhere").count(), 1, "{text}");
    assert!(lines[0].contains("no such table: nowhere"), "{text}");
    assert!(text.contains("Kept from this run: one, two"), "{text}");
    assert!(
        text.contains("1 earlier statement(s) of `bad` are kept"),
        "{text}"
    );
}

// A killed SQLite run leaves its rollback journal. `migrate:status` still
// refuses to touch it (D1), but the next `migrate` must not be stuck.
#[test]
fn migrate_works_after_a_killed_sqlite_run() {
    let dir = tempfile::tempdir().unwrap();
    db(dir.path()).arg("init").assert().success();
    let folder = dir.path().join("database/migrations");
    let up = folder.join("20261217000100_a.up.sql");
    std::fs::write(&up, "CREATE TABLE a (id INTEGER);\nINSERT INTO a WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 4000000000) SELECT i FROM n;\n").unwrap();
    std::fs::write(folder.join("20261217000100_a.down.sql"), "DROP TABLE a;\n").unwrap();
    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("cargo-db"))
        .arg("migrate")
        .current_dir(dir.path())
        .env_remove("MIGRATER_CONFIG")
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // Killed once it has written into the database file itself.
    let file = dir.path().join("var/dev.db");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while std::fs::metadata(&file).map_or(0, |m| m.len()) < 3_000_000 {
        assert!(std::time::Instant::now() < deadline, "it never wrote");
        std::thread::yield_now();
    }
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(dir.path().join("var/dev.db-journal").exists());
    std::fs::write(&up, "CREATE TABLE a (id INTEGER);\n").unwrap();
    db(dir.path()).arg("migrate:status").assert().code(8);
    db(dir.path())
        .args(["migrate", "--dry-run"])
        .assert()
        .code(8);
    // The dead run's lease on the lock has to end first.
    db(dir.path())
        .args(["migrate", "--lock-wait", "2m"])
        .assert()
        .success();
    let status = report(db(dir.path()).arg("migrate:status"), 0);
    assert_eq!(status["steps"][0]["state"], "applied");
}

// M3: `--offline` checks files, so it needs no address on any backend. The
// same command without it still says what is missing.
#[test]
fn offline_validation_needs_no_database_address() {
    for backend in ["postgres", "mysql", "mongodb"] {
        let dir = tempfile::tempdir().unwrap();
        db(dir.path())
            .args(["init", "--backend", backend])
            .assert()
            .success();
        let folder = dir.path().join("database/migrations");
        let operation = if backend == "mongodb" {
            "[[up]]\nop = \"create_collection\"\ncollection = \"users\"\n[[down]]\nop = \"drop_collection\"\ncollection = \"users\"\n"
        } else {
            USERS.split_once("name = \"create_users\"\n").unwrap().1
        };
        let file = folder.join("20261217000100_create_users.toml");
        let text =
            format!("format = 1\nversion = 20261217000100\nname = \"create_users\"\n{operation}");
        std::fs::write(&file, &text).unwrap();
        let validate = |offline: bool| {
            let mut command = db(dir.path());
            command.arg("migrate:validate").env_remove("DATABASE_URL");
            if offline {
                command.arg("--offline");
            }
            command.assert()
        };
        validate(true)
            .success()
            .stdout(predicate::str::contains("1 migration(s) valid (offline)"));
        validate(false)
            .code(7)
            .stderr(predicate::str::contains("DATABASE_URL"));
        // It still checks what the backend can run.
        std::fs::write(
            &file,
            text.replace("format = 1", "format = 1\ntransaction = \"required\""),
        )
        .unwrap();
        let checked = validate(true);
        if backend != "postgres" {
            checked
                .code(3)
                .stderr(predicate::str::contains("requires a transaction"));
        }
    }
}

// M4 through the command: the way out in production, and what it takes.
#[tokio::test]
async fn an_interrupted_step_in_production_is_resolved_by_name() {
    use sqlx::Connection;
    let (dir, mut conn) = applied().await;
    let folder = dir.path().join("database/migrations");
    std::fs::write(
        folder.join("20261217000200_slow.up.sql"),
        "-- migrater: transaction = \"disabled\"\nCREATE TABLE s (id INTEGER);\nINSERT INTO s VALUES (1);\n",
    )
    .unwrap();
    std::fs::write(
        folder.join("20261217000200_slow.down.sql"),
        "DROP TABLE s;\n",
    )
    .unwrap();
    sqlx::raw_sql("INSERT INTO _migrater_journal (run_id, project, version, direction, step, phase, at) VALUES ('killed', (SELECT project FROM _migrater_history LIMIT 1), 20261217000200, 'up', 2, 'intent', '2026-12-26T00:00:00Z')")
        .execute(&mut conn).await.unwrap();
    conn.close().await.unwrap();
    let config = std::fs::read_to_string(dir.path().join("migrater.toml")).unwrap();
    std::fs::write(
        dir.path().join("migrater.toml"),
        config
            .replace(
                "environment = \"development\"",
                "environment = \"production\"",
            )
            .replace("allow_destructive = true", "allow_destructive = false"),
    )
    .unwrap();
    let recover = |args: &[&str], code: i32| {
        let output = db(dir.path()).arg("recover").args(args).output().unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.status.code(), Some(code), "{args:?}: {text}");
        text
    };
    assert!(recover(&[], 5).contains("--migration slow"));
    assert!(recover(&["--mark-applied", "--confirm"], 6).contains("--migration NAME"));
    recover(&["--mark-applied", "--migration", "slow"], 6);
    recover(
        &["--mark-applied", "--migration", "create_users", "--confirm"],
        3,
    );
    recover(&["--mark-applied", "--migration", "slow", "--confirm"], 0);
    let status = report(db(dir.path()).arg("migrate:status"), 0);
    assert_eq!(status["steps"][1]["state"], "applied");
    db(dir.path())
        .args(["migrate:fresh", "--confirm"])
        .assert()
        .code(6);
}

// M11 through the command: a warning, not a failure, also offline.
#[test]
fn validate_warns_about_statements_that_need_no_transaction() {
    let dir = tempfile::tempdir().unwrap();
    db(dir.path()).arg("init").assert().success();
    let folder = dir.path().join("database/migrations");
    std::fs::write(
        folder.join("20261217000100_tidy.up.sql"),
        "SELECT 1;\nVACUUM;\n",
    )
    .unwrap();
    std::fs::write(folder.join("20261217000100_tidy.down.sql"), "SELECT 1;\n").unwrap();
    for args in [
        &["migrate:validate"][..],
        &["migrate:validate", "--offline"],
    ] {
        db(dir.path())
            .args(args)
            .assert()
            .success()
            .stderr(predicate::str::contains(
                "warning: `tidy` (up, line 2): VACUUM cannot run inside a transaction",
            ));
        let json = report(db(dir.path()).args(args), 0);
        assert!(
            json["notes"][0].as_str().unwrap().contains("VACUUM"),
            "{json}"
        );
    }
}

// M15: a pipeline gets the migration, the kind and the reason as fields, and
// a command that succeeds has no `error`.
#[test]
fn a_failure_in_json_gives_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("migrater.toml"),
        "format = 1\nproject = \"p\"\ndefault_connection = \"main\"\n[connections.main]\nbackend = \"sqlite\"\npath = \"a.db\"\nenvironment = \"test\"\n",
    )
    .unwrap();
    let files = dir.path().join("database/migrations");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("20261227000100_c.down.sql"), "SELECT 1;").unwrap();
    let up = files.join("20261227000100_c.up.sql");
    std::fs::write(&up, "SELECT 1;\nSELECT * FROM nowhere;\n").unwrap();
    let failed = report(db(dir.path()).arg("migrate"), 1);
    let error = &failed["error"];
    assert_eq!(error["kind"], "transaction_aborted", "{failed}");
    assert_eq!(error["migration"], "c");
    assert!(error["reason"].as_str().unwrap().contains("nowhere"));
    assert_eq!(error["details"][0], "Nothing of `c` was kept.");
    // SQLite names no line, and none is made up.
    assert!(error.get("line").is_none());
    std::fs::write(&up, "SELECT 1;\n").unwrap();
    assert!(
        report(db(dir.path()).arg("migrate"), 0)
            .get("error")
            .is_none()
    );
    let refused = report(db(dir.path()).arg("migrate:fresh"), 6);
    assert_eq!(refused["error"]["kind"], "refused");
}

// M18: `migrate:status` and `recover` name the statement that failed and how
// many before it are kept, for people and in JSON.
#[test]
fn a_stopped_migration_shows_its_statement() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("migrater.toml"),
        "format = 1\nproject = \"p\"\ndefault_connection = \"main\"\n[connections.main]\nbackend = \"sqlite\"\npath = \"a.db\"\nenvironment = \"test\"\n",
    )
    .unwrap();
    let files = dir.path().join("database/migrations");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("20261227000100_c.down.sql"), "SELECT 1;").unwrap();
    std::fs::write(
        files.join("20261227000100_c.up.sql"),
        "-- migrater: transaction = \"disabled\"\nCREATE TABLE a (id INT);\nCREATE TABLE b (id INT);\nSELECT * FROM nowhere;\n",
    )
    .unwrap();
    db(dir.path()).arg("migrate").assert().code(1);
    for (command, code) in [("migrate:status", 0), ("recover", 5)] {
        let step = report(db(dir.path()).arg(command), code)["steps"][0].clone();
        assert_eq!(step["state"], "failed");
        assert_eq!((&step["statement"], &step["kept"]), (&3.into(), &2.into()));
        db(dir.path())
            .arg(command)
            .assert()
            .code(code)
            .stdout(predicate::str::contains(
                "statement 3 failed; 2 statements before it are kept",
            ));
    }
}
