//! MySQL specifics on a real server (`MIGRATER_TEST_MYSQL_URL`): the named
//! lock, and DDL that commits on its own (D13, D14).
#![cfg(feature = "mysql")]
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use std::time::Duration;

use migrater_core::config::Tls;
use migrater_core::{
    Driver, Error, FailureKind, FileMigration, LockPolicy, MigrationMeta, MigrationState, Migrator,
    Registry, RunId, Secret, Session, Version,
};
use migrater_schema::{Operation, Schema};
use migrater_sql::Mysql;
use sqlx::{Connection, MySqlConnection};

fn server() -> Option<String> {
    match std::env::var("MIGRATER_TEST_MYSQL_URL") {
        Ok(url) if !url.is_empty() => Some(url),
        _ => {
            assert!(
                std::env::var("CI").as_deref() != Ok("true"),
                "MIGRATER_TEST_MYSQL_URL is required in CI"
            );
            None
        }
    }
}

async fn database(base: &str, name: &str) -> String {
    let mut conn = sqlx::MySqlConnection::connect(base).await.unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS {name}; CREATE DATABASE {name}"
    )))
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    let (head, _) = base.rsplit_once('/').unwrap();
    format!("{head}/{name}")
}

fn driver(url: &str) -> Mysql {
    Mysql::connect(&Secret::new(url.to_owned()), "mytest", Tls::VerifyFull).unwrap()
}

fn table(version: u64, name: &str) -> FileMigration {
    let (mut up, mut down) = (Schema::default(), Schema::default());
    up.create_table(name, |t| t.id()).unwrap();
    down.drop_table(name).unwrap();
    FileMigration {
        meta: MigrationMeta::new(Version::new(version).unwrap(), name),
        up: up.into_operations(),
        down: down.into_operations(),
    }
}

async fn migrate(
    driver: Mysql,
    migrations: &[FileMigration],
) -> migrater_core::Result<migrater_core::ExecutionReport> {
    let snapshot = driver.read_snapshot().await.map_err(Error::Driver)?;
    let registry = migrations
        .iter()
        .cloned()
        .fold(Registry::default(), Registry::with);
    let mut context = migrater_core::RunContext::default();
    context.policy.lock.wait = Duration::from_millis(600);
    Migrator::new(registry, driver, snapshot)
        .with_context(context)
        .validate()?
        .plan()?
        .execute()
        .await
}

#[tokio::test]
async fn a_held_named_lock_makes_the_waiter_give_up() {
    let Some(base) = server() else { return };
    let url = database(&base, "my_lock_test").await;
    let mut session = driver(&url).session().await.unwrap();
    session
        .lock(&RunId::generate(), &LockPolicy::default())
        .await
        .unwrap();
    let error = migrate(driver(&url), &[table(20_260_101_000_001, "users")])
        .await
        .unwrap_err();
    assert_eq!(error.kind(), FailureKind::Contention, "{error}");
    session.unlock().await.unwrap();
    session.close().await.unwrap();
    migrate(driver(&url), &[table(20_260_101_000_001, "users")])
        .await
        .unwrap();
}

#[tokio::test]
async fn ddl_that_committed_is_reported_and_blocks_until_recover() {
    let Some(base) = server() else { return };
    let url = database(&base, "my_ddl_test").await;
    let mut broken = table(20_260_101_000_001, "first");
    broken.up.push(Operation::raw_sql(
        "CREATE TABLE second (id INT); CREATE TABLE first (id INT)",
    ));
    let error = migrate(driver(&url), std::slice::from_ref(&broken))
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::StepFailed { step: 3, .. }),
        "statement 3 failed after two committed: {error}"
    );
    let mut conn = sqlx::MySqlConnection::connect(&url).await.unwrap();
    let tables: Vec<String> = sqlx::query_scalar("SELECT CAST(table_name AS CHAR) FROM information_schema.tables WHERE table_schema = DATABASE() AND table_name IN ('first', 'second') ORDER BY 1")
        .fetch_all(&mut conn).await.unwrap();
    assert_eq!(
        tables,
        ["first", "second"],
        "MySQL DDL commits implicitly (D14)"
    );
    conn.close().await.unwrap();
    let registry = Registry::default().with(broken.clone());
    let rows = migrater_core::status(&registry, &driver(&url))
        .await
        .unwrap();
    assert_eq!(rows[0].state, MigrationState::Failed);
    assert_eq!(
        migrate(driver(&url), &[broken]).await.unwrap_err().kind(),
        FailureKind::RecoveryRequired
    );
}

/// The bookkeeping of the version that still created triggers.
const WITH_TRIGGERS: &str = include_str!("fixtures/mysql_0001_with_triggers.sql");

/// A new database with an ordinary account: every right on its own database
/// and none outside it. MySQL must have its binary log on and trust nobody,
/// as it is delivered; otherwise these tests would prove nothing.
async fn ordinary(base: &str, name: &str) -> (String, String) {
    let root = database(base, name).await;
    let mut admin = MySqlConnection::connect(&root).await.unwrap();
    let settings: (i64, i64) = sqlx::query_as(
        "SELECT CAST(@@log_bin AS SIGNED), CAST(@@log_bin_trust_function_creators AS SIGNED)",
    )
    .fetch_one(&mut admin)
    .await
    .unwrap();
    assert_eq!(settings, (1, 0), "the server hides error 1419");
    run(
        &mut admin,
        &format!(
            "DROP USER IF EXISTS '{name}'@'%'; CREATE USER '{name}'@'%' IDENTIFIED BY 'ordinary-91'; GRANT ALL PRIVILEGES ON {name}.* TO '{name}'@'%'"
        ),
    )
    .await
    .unwrap();
    admin.close().await.unwrap();
    let (scheme, rest) = root.split_once("://").unwrap();
    let server = rest.rsplit_once('@').map_or(rest, |(_, server)| server);
    (
        root.clone(),
        format!("{scheme}://{name}:ordinary-91@{server}"),
    )
}

async fn run(conn: &mut MySqlConnection, sql: &str) -> Result<(), sqlx::Error> {
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(conn)
        .await
        .map(|_| ())
}

#[tokio::test]
async fn an_ordinary_password_account_logs_in() {
    let Some(base) = server() else { return };
    let (_, url) = ordinary(&base, "my_login_test").await;
    // Its first login ever, so the server has no cached password for it.
    assert!(
        driver(&url)
            .read_snapshot()
            .await
            .unwrap()
            .applied
            .is_empty()
    );
}

#[tokio::test]
async fn an_ordinary_account_migrates_with_the_binary_log_on() {
    let Some(base) = server() else { return };
    let (_, url) = ordinary(&base, "my_ordinary_test").await;
    let users = [table(20_260_101_000_001, "users")];
    let report = migrate(driver(&url), &users).await.unwrap();
    assert_eq!(report.applied.len(), 1);
    assert!(
        migrate(driver(&url), &users)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
}

/// Every statement that creates today's bookkeeping, in order.
fn bookkeeping() -> Vec<String> {
    migrater_sql::bookkeeping::MYSQL
        .iter()
        .flat_map(|internal| {
            migrater_sql::split_statements(internal.up, migrater_schema::Backend::Mysql)
        })
        .collect()
}

/// Migrates as the ordinary account and checks the bookkeeping is whole:
/// the newest version, no trigger, and every journal row sealed.
async fn finishes(url: &str, context: &str) {
    let users = [table(20_260_101_000_001, "users")];
    let report = migrate(driver(url), &users).await;
    assert!(report.is_ok(), "{context}: {report:?}");
    let mut conn = MySqlConnection::connect(url).await.unwrap();
    let state: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT CAST((SELECT MAX(internal_version) FROM _migrater_meta) AS SIGNED),
                (SELECT COUNT(*) FROM information_schema.triggers WHERE trigger_schema = DATABASE()),
                (SELECT COUNT(*) FROM _migrater_journal j LEFT JOIN _migrater_journal_seals s
                  ON s.journal_id = j.id AND s.seal = j.seal WHERE s.journal_id IS NULL),
                (SELECT COUNT(*) FROM _migrater_history)",
    )
    .fetch_one(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    assert_eq!(state, (2, 0, 0, 1), "{context}");
}

#[tokio::test]
async fn tables_left_behind_by_the_version_with_triggers_do_not_block() {
    let Some(base) = server() else { return };
    let (_, url) = ordinary(&base, "my_leftover_test").await;
    let mut conn = MySqlConnection::connect(&url).await.unwrap();
    // What that version did: one statement at a time, until MySQL refused.
    let mut refused = None;
    for statement in migrater_sql::split_statements(WITH_TRIGGERS, migrater_schema::Backend::Mysql)
    {
        if let Err(error) = run(&mut conn, &statement).await {
            refused = Some(error.to_string());
            break;
        }
    }
    let refused = refused.unwrap();
    assert!(refused.contains("1419"), "{refused}");
    conn.close().await.unwrap();
    finishes(&url, "after error 1419").await;
}

#[tokio::test]
async fn a_database_of_the_version_with_triggers_is_upgraded() {
    let Some(base) = server() else { return };
    let (root, url) = ordinary(&base, "my_upgrade_test").await;
    let mut admin = MySqlConnection::connect(&root).await.unwrap();
    // An administrator could create the triggers, and that version ran.
    run(&mut admin, WITH_TRIGGERS).await.unwrap();
    run(&mut admin, "INSERT INTO _migrater_journal (run_id, project, version, direction, step, phase, result, detail) VALUES ('old', 'mytest', 7, 'up', 1, 'intent', NULL, 'kept'), ('old', 'mytest', 7, 'up', 1, 'outcome', 'ok', 'kept')").await.unwrap();
    finishes(&url, "a complete older database").await;
    let kept: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM _migrater_journal WHERE detail = 'kept'")
            .fetch_one(&mut admin)
            .await
            .unwrap();
    assert_eq!(kept, 2, "old journal rows are kept");
    assert!(
        run(
            &mut admin,
            "DELETE FROM _migrater_journal WHERE run_id = 'old'"
        )
        .await
        .is_err()
    );
    admin.close().await.unwrap();
}

#[tokio::test]
async fn a_first_step_stopped_anywhere_is_finished_by_the_next_run() {
    let Some(base) = server() else { return };
    let statements = bookkeeping();
    for done in 0..=statements.len() {
        let (_, url) = ordinary(&base, "my_partial_test").await;
        let mut conn = MySqlConnection::connect(&url).await.unwrap();
        for statement in statements[..done]
            .iter()
            .filter(|s| !s.contains("DROP TRIGGER"))
        {
            run(&mut conn, statement).await.unwrap();
        }
        conn.close().await.unwrap();
        finishes(&url, &format!("stopped after {done} statements")).await;
    }
}

#[tokio::test]
async fn journal_rows_cannot_be_changed_or_removed() {
    let Some(base) = server() else { return };
    let (root, url) = ordinary(&base, "my_append_test").await;
    finishes(&url, "a new database").await;
    for account in [&url, &root] {
        let mut conn = MySqlConnection::connect(account).await.unwrap();
        for change in [
            "UPDATE _migrater_journal SET result = 'failed' WHERE phase = 'outcome'",
            "UPDATE _migrater_journal SET detail = 'edited'",
            "UPDATE _migrater_journal SET at = '2000-01-01'",
            "UPDATE _migrater_journal SET version = version + 1",
            "DELETE FROM _migrater_journal",
            "TRUNCATE TABLE _migrater_journal",
            "DROP TABLE _migrater_journal",
        ] {
            assert!(run(&mut conn, change).await.is_err(), "{change}");
        }
        conn.close().await.unwrap();
    }
}
