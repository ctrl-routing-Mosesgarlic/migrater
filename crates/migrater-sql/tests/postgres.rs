//! PostgreSQL specifics on a real server (`MIGRATER_TEST_POSTGRES_URL`):
//! schema-qualified objects and bookkeeping, the polled lock, and the
//! `indisvalid` check after a concurrent build (D8, D10).
#![cfg(feature = "postgres")]
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use std::time::Duration;

use migrater_core::config::Tls;
use migrater_core::{
    Driver, Error, FailureKind, FileMigration, LockPolicy, MigrationMeta, Migrator, Registry,
    RunId, Secret, Session, TransactionMode, Version,
};
use migrater_schema::{Operation, Schema};
use migrater_sql::Postgres;
use sqlx::Connection;

/// The server URL; `None` outside CI when unset, an error in CI (R9).
fn server() -> Option<String> {
    match std::env::var("MIGRATER_TEST_POSTGRES_URL") {
        Ok(url) if !url.is_empty() => Some(url),
        _ => {
            assert!(
                std::env::var("CI").as_deref() != Ok("true"),
                "MIGRATER_TEST_POSTGRES_URL is required in CI"
            );
            None
        }
    }
}

async fn database(base: &str, name: &str) -> String {
    let mut conn = sqlx::PgConnection::connect(base).await.unwrap();
    // One statement per call: two in one string form an implicit
    // transaction, which DROP DATABASE refuses (D10).
    for sql in [
        format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"),
        format!("CREATE DATABASE {name}"),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut conn)
            .await
            .unwrap();
    }
    conn.close().await.unwrap();
    let (head, _) = base.rsplit_once('/').unwrap();
    format!("{head}/{name}")
}

fn driver(url: &str) -> Postgres {
    Postgres::connect(&Secret::new(url.to_owned()), "pgtest", Tls::VerifyFull).unwrap()
}

fn users() -> FileMigration {
    let (mut up, mut down) = (Schema::default(), Schema::default());
    up.create_table("users", |t| {
        t.id();
        t.string("email");
    })
    .unwrap();
    down.drop_table("users").unwrap();
    FileMigration {
        meta: MigrationMeta::new(Version::new(20_260_101_000_001).unwrap(), "users"),
        up: up.into_operations(),
        down: down.into_operations(),
    }
}

async fn migrate(
    driver: Postgres,
    migrations: Vec<FileMigration>,
) -> migrater_core::Result<migrater_core::ExecutionReport> {
    let snapshot = driver.read_snapshot().await.map_err(Error::Driver)?;
    let registry = migrations
        .into_iter()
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
async fn a_configured_schema_holds_objects_and_bookkeeping() {
    let Some(base) = server() else { return };
    let url = database(&base, "pg_schema_test").await;
    let mut conn = sqlx::PgConnection::connect(&url).await.unwrap();
    sqlx::raw_sql("CREATE SCHEMA app")
        .execute(&mut conn)
        .await
        .unwrap();
    migrate(driver(&url).schema(Some("app")), vec![users()])
        .await
        .unwrap();
    let found: Vec<String> = sqlx::query_scalar("SELECT table_name::text FROM information_schema.tables WHERE table_schema = 'app' ORDER BY 1")
        .fetch_all(&mut conn).await.unwrap();
    assert!(
        found.contains(&"users".to_owned()) && found.contains(&"_migrater_history".to_owned()),
        "{found:?}"
    );
    let public: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'public'",
    )
    .fetch_one(&mut conn)
    .await
    .unwrap();
    assert_eq!(public, 0, "search_path was not relied on");
    conn.close().await.unwrap();
}

#[tokio::test]
async fn a_held_lock_makes_the_waiter_give_up_with_nothing_written() {
    let Some(base) = server() else { return };
    let url = database(&base, "pg_lock_test").await;
    let holder = driver(&url);
    let mut session = holder.session().await.unwrap();
    session
        .lock(&RunId::generate(), &LockPolicy::default())
        .await
        .unwrap();
    let error = migrate(driver(&url), vec![users()]).await.unwrap_err();
    assert_eq!(error.kind(), FailureKind::Contention, "{error}");
    session.unlock().await.unwrap();
    session.close().await.unwrap();
    migrate(driver(&url), vec![users()]).await.unwrap();
}

#[tokio::test]
async fn an_invalid_index_left_by_a_concurrent_build_is_caught() {
    let Some(base) = server() else { return };
    let url = database(&base, "pg_invalid_test").await;
    migrate(driver(&url), vec![users()]).await.unwrap();
    let mut conn = sqlx::PgConnection::connect(&url).await.unwrap();
    sqlx::raw_sql("INSERT INTO users (email) VALUES ('a'), ('a')")
        .execute(&mut conn)
        .await
        .unwrap();
    // A failed unique concurrent build leaves an invalid index behind.
    assert!(
        sqlx::raw_sql("CREATE UNIQUE INDEX CONCURRENTLY users_email_key ON users (email)")
            .execute(&mut conn)
            .await
            .is_err()
    );
    conn.close().await.unwrap();
    let mut index = FileMigration {
        meta: MigrationMeta::new(Version::new(20_260_101_000_002).unwrap(), "email_key"),
        up: vec![Operation::raw_sql(
            "CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS users_email_key ON users (email)",
        )],
        down: vec![Operation::raw_sql(
            "DROP INDEX CONCURRENTLY users_email_key",
        )],
    };
    index.meta.transaction = TransactionMode::Disabled;
    let error = migrate(driver(&url), vec![users(), index])
        .await
        .unwrap_err();
    assert_eq!(error.kind(), FailureKind::StepFailed, "{error}");
    let chain = format!("{:?}", error);
    assert!(
        chain.contains("invalid after a concurrent build"),
        "{chain}"
    );
}

// A server that offers TLS must not meet a build without it: remote
// connections require TLS (R8, ADR 0008). `LOCALHOST` resolves like
// `localhost` but is not on the list of names that may skip it.
#[tokio::test]
async fn remote_connections_have_tls() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0; 8];
        socket.read_exact(&mut request).await.unwrap();
        // "Yes, start TLS", then whatever the client sends first.
        socket.write_all(b"S").await.unwrap();
        let mut hello = [0; 1];
        socket.read_exact(&mut hello).await.map(|_| hello[0])
    });
    let url = format!("postgres://app:x@LOCALHOST:{port}/app");
    let _ = driver(&url).read_snapshot().await;
    assert_eq!(
        server.await.unwrap().ok(),
        Some(0x16),
        "the client starts a TLS handshake"
    );
}
