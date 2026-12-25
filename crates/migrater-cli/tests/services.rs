//! `cargo db` as a process whose database connection is lost mid-statement
//! (item 29): `ambiguous_outcome` exits with 5 and `recover` resolves it.
//! Needs `MIGRATER_TEST_POSTGRES_URL` and `MIGRATER_TEST_MYSQL_URL` (R9).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use sqlx::{AssertSqlSafe, Connection, Row};

fn server(variable: &str) -> Option<String> {
    match std::env::var(variable) {
        Ok(url) if !url.is_empty() => Some(url),
        _ => {
            assert!(
                std::env::var("CI").as_deref() != Ok("true"),
                "{variable} is required in CI"
            );
            None
        }
    }
}

fn project(dir: &Path, backend: &str, slow: &str) {
    std::fs::write(
        dir.join("migrater.toml"),
        format!("format = 1\nproject = \"shop\"\ndefault_connection = \"main\"\n[connections.main]\nbackend = \"{backend}\"\nurl_env = \"SHOP_URL\"\nenvironment = \"test\"\nallow_destructive = true\n"),
    )
    .unwrap();
    let migrations = dir.join("database/migrations");
    std::fs::create_dir_all(&migrations).unwrap();
    std::fs::write(
        migrations.join("20261217000100_slow.up.sql"),
        format!("-- migrater: transaction = \"disabled\"\n-- migrater: owns = [\"table:first\"]\nCREATE TABLE first (id INT);\n{slow};\n"),
    )
    .unwrap();
    std::fs::write(
        migrations.join("20261217000100_slow.down.sql"),
        "DROP TABLE first;\n",
    )
    .unwrap();
}

fn db(dir: &Path, url: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-db"));
    command
        .current_dir(dir)
        .env("SHOP_URL", url)
        .env_remove("MIGRATER_CONFIG")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn check(output: &Output, code: i32, stderr: &str) {
    let shown = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(code), "{shown}");
    assert!(shown.contains(stderr), "{shown}");
}

/// After the loss: exit 5 with guidance, every write blocked, then recover.
fn resolves(dir: &Path, url: &str, lost: &Output) {
    check(lost, 5, "cargo db recover");
    check(lost, 5, "connection lost");
    assert!(lost.stdout.is_empty(), "diagnostics go to stderr only");
    check(&db(dir, url).arg("migrate").output().unwrap(), 5, "recover");
    let marked = db(dir, url)
        .args(["recover", "--mark-applied", "--confirm"])
        .output()
        .unwrap();
    check(&marked, 0, "");
    check(&db(dir, url).arg("migrate").output().unwrap(), 0, "");
}

#[tokio::test]
async fn a_killed_postgres_session_exits_5() {
    let Some(base) = server("MIGRATER_TEST_POSTGRES_URL") else {
        return;
    };
    let mut admin = sqlx::PgConnection::connect(&base).await.unwrap();
    for sql in [
        "DROP DATABASE IF EXISTS cli_ambiguous WITH (FORCE)",
        "CREATE DATABASE cli_ambiguous",
    ] {
        sqlx::raw_sql(sql).execute(&mut admin).await.unwrap();
    }
    let url = format!("{}/cli_ambiguous", base.rsplit_once('/').unwrap().0);
    let dir = tempfile::tempdir().unwrap();
    project(dir.path(), "postgres", "SELECT pg_sleep(300)");
    let child = db(dir.path(), &url).arg("migrate").spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let killed = sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = 'cli_ambiguous' AND state = 'active' AND query LIKE '%pg_sleep%'")
            .fetch_all(&mut admin).await.unwrap();
        if !killed.is_empty() {
            break;
        }
        assert!(Instant::now() < deadline, "the statement never started");
        tokio::task::yield_now().await;
    }
    resolves(dir.path(), &url, &child.wait_with_output().unwrap());
    admin.close().await.unwrap();
}

/// A new MySQL database and the URL of an account with rights on it alone.
async fn ordinary(admin: &mut sqlx::MySqlConnection, base: &str, name: &str) -> String {
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS {name}; CREATE DATABASE {name}; DROP USER IF EXISTS '{name}'@'%'; CREATE USER '{name}'@'%' IDENTIFIED BY 'ordinary-91'; GRANT ALL PRIVILEGES ON {name}.* TO '{name}'@'%'"
    )))
    .execute(admin)
    .await
    .unwrap();
    let (scheme, rest) = base.split_once("://").unwrap();
    let server = rest.rsplit_once('@').map_or(rest, |(_, server)| server);
    let host = server.split_once('/').map_or(server, |(host, _)| host);
    format!("{scheme}://{name}:ordinary-91@{host}/{name}")
}

// Error 1419: the commands an ordinary account runs first, through the binary.
#[tokio::test]
async fn an_ordinary_mysql_account_migrates_and_rolls_back() {
    let Some(base) = server("MIGRATER_TEST_MYSQL_URL") else {
        return;
    };
    let mut admin = sqlx::MySqlConnection::connect(&base).await.unwrap();
    let url = ordinary(&mut admin, &base, "cli_ordinary").await;
    let dir = tempfile::tempdir().unwrap();
    project(dir.path(), "mysql", "SELECT 1");
    for args in [
        &["migrate:status"][..],
        &["migrate"],
        &["migrate:rollback", "--confirm"],
        &["migrate"],
        &["migrate:fresh", "--confirm"],
    ] {
        check(&db(dir.path(), &url).args(args).output().unwrap(), 0, "");
    }
    admin.close().await.unwrap();
}

#[tokio::test]
async fn a_killed_mysql_session_exits_5() {
    let Some(base) = server("MIGRATER_TEST_MYSQL_URL") else {
        return;
    };
    let mut admin = sqlx::MySqlConnection::connect(&base).await.unwrap();
    let url = ordinary(&mut admin, &base, "cli_ambiguous").await;
    let dir = tempfile::tempdir().unwrap();
    project(dir.path(), "mysql", "DO SLEEP(300)");
    let child = db(dir.path(), &url).arg("migrate").spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        // The named lock (D13) belongs to this session, so killing it is
        // also how the lock is lost (item 20).
        let running = sqlx::query("SELECT id FROM information_schema.processlist WHERE db = 'cli_ambiguous' AND info LIKE 'DO SLEEP%'")
            .fetch_all(&mut admin).await.unwrap();
        if let Some(row) = running.first() {
            let id: u64 = row.get(0);
            sqlx::raw_sql(AssertSqlSafe(format!("KILL {id}")))
                .execute(&mut admin)
                .await
                .unwrap();
            break;
        }
        assert!(Instant::now() < deadline, "the statement never started");
        tokio::task::yield_now().await;
    }
    resolves(dir.path(), &url, &child.wait_with_output().unwrap());
    admin.close().await.unwrap();
}
