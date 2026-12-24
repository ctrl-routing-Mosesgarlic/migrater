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
use sqlx::Connection;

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
