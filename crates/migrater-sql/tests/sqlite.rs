//! SQLite specifics: the D1 read matrix, the D5 rebuild with its cascade
//! regression and sequence restore, and unique keys as indexes.
#![cfg(feature = "sqlite")]
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use std::path::Path;

use migrater_core::{
    Driver, Error, FailureKind, FileMigration, MigrationMeta, Migrator, Registry, Version,
};
use migrater_schema::{ForeignKeyAction, Operation, Schema};
use migrater_sql::Sqlite;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode};
use sqlx::{ConnectOptions, Connection};

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn migration(version: u64, name: &str, up: Schema, down: Schema) -> FileMigration {
    FileMigration {
        meta: MigrationMeta::new(Version::new(version).unwrap(), name),
        up: up.into_operations(),
        down: down.into_operations(),
    }
}

async fn migrate(
    path: &Path,
    migrations: Vec<FileMigration>,
) -> migrater_core::Result<migrater_core::ExecutionReport> {
    let driver = Sqlite::file(path);
    let snapshot = driver.read_snapshot().await.map_err(Error::Driver)?;
    let registry = migrations
        .into_iter()
        .fold(Registry::default(), Registry::with);
    Migrator::new(registry, driver, snapshot)
        .validate()?
        .plan()?
        .execute()
        .await
}

async fn query(path: &Path, sql: &str) -> i64 {
    let mut conn = SqliteConnectOptions::new()
        .filename(path)
        .connect()
        .await
        .unwrap();
    let value = sqlx::query_scalar(sqlx::AssertSqlSafe(sql.to_owned()))
        .fetch_one(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    value
}

async fn run(path: &Path, sql: &str) {
    let mut conn = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .foreign_keys(true)
        .connect()
        .await
        .unwrap();
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
        .execute(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
}

#[tokio::test]
async fn every_row_of_the_read_table_changes_nothing() {
    // No file: empty history, and still no file.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    assert!(
        Sqlite::file(&path)
            .read_snapshot()
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    assert!(files(dir.path()).is_empty());

    // A zero-byte file reads as empty.
    std::fs::write(&path, b"").unwrap();
    assert!(
        Sqlite::file(&path)
            .read_schema()
            .await
            .unwrap()
            .objects
            .is_empty()
    );
    assert_eq!(files(dir.path()), ["app.db"]);

    // Rollback-journal mode with a -journal file: refused, nothing touched.
    std::fs::remove_file(&path).unwrap();
    run(&path.with_extension("db"), "CREATE TABLE t (id INTEGER)").await;
    std::fs::write(dir.path().join("app.db-journal"), b"").unwrap();
    let refused = Sqlite::file(&path).read_snapshot().await.unwrap_err();
    assert_eq!(Error::Driver(refused).kind(), FailureKind::ReadRefused);
    assert_eq!(files(dir.path()), ["app.db", "app.db-journal"]);
    std::fs::remove_file(dir.path().join("app.db-journal")).unwrap();

    // Not a database at all.
    let other = dir.path().join("notes.db");
    std::fs::write(
        &other,
        b"plain text, not SQLite, long enough to have a header of one hundred bytes...........",
    )
    .unwrap();
    assert!(Sqlite::file(&other).read_snapshot().await.is_err());
}

#[tokio::test]
async fn wal_reads_use_the_sidecars_or_none_and_refuse_half() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    let options = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal);
    options.connect().await.unwrap().close().await.unwrap();
    let mut users = Schema::default();
    users.create_table("users", |t| t.id()).unwrap();
    let mut drop = Schema::default();
    drop.drop_table("users").unwrap();
    migrate(
        &path,
        vec![migration(20_260_101_000_001, "users", users, drop)],
    )
    .await
    .unwrap();
    assert_eq!(
        files(dir.path()),
        ["app.db"],
        "the run closed its connection before reporting (D2)"
    );
    assert_eq!(
        Sqlite::file(&path)
            .read_snapshot()
            .await
            .unwrap()
            .applied
            .len(),
        1
    );
    assert_eq!(
        files(dir.path()),
        ["app.db"],
        "an immutable read created no sidecar"
    );
    std::fs::write(dir.path().join("app.db-shm"), b"").unwrap();
    let refused = Sqlite::file(&path).read_inventory().await.unwrap_err();
    assert_eq!(Error::Driver(refused).kind(), FailureKind::ReadRefused);
    assert_eq!(files(dir.path()), ["app.db", "app.db-shm"]);
}

#[tokio::test]
async fn a_rebuild_keeps_cascade_children_and_the_sequence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    let mut up = Schema::default();
    up.create_table("parent", |t| {
        t.id();
        t.string("name");
    })
    .unwrap();
    up.create_table("child", |t| {
        t.id();
        t.big_integer("parent_id")
            .not_null()
            .references("parent", "id")
            .on_delete(ForeignKeyAction::Cascade);
    })
    .unwrap();
    let mut down = Schema::default();
    down.drop_table("child").unwrap();
    down.drop_table("parent").unwrap();
    let tables = migration(20_260_101_000_001, "tables", up, down);
    migrate(&path, vec![tables.clone()]).await.unwrap();
    run(&path, "INSERT INTO parent (name) VALUES ('a'), ('b'), ('c'); INSERT INTO child (parent_id) VALUES (1), (2), (3); DELETE FROM child WHERE parent_id = 3; DELETE FROM parent WHERE id = 3").await;

    // ADD CHECK needs the 12-step rebuild of the parent table.
    let mut check = Schema::default();
    check
        .alter_table("parent", |t| {
            t.add_check("parent_name_set", "name IS NOT NULL")
        })
        .unwrap();
    let mut uncheck = Schema::default();
    uncheck
        .alter_table("parent", |t| t.drop_constraint("parent_name_set"))
        .unwrap();
    let rebuild = migration(20_260_101_000_002, "parent_check", check, uncheck);
    assert!(matches!(&rebuild.up[0], Operation::AddCheck { .. }));
    migrate(&path, vec![tables.clone(), rebuild.clone()])
        .await
        .unwrap();

    assert_eq!(
        query(&path, "SELECT COUNT(*) FROM child").await,
        2,
        "D5: dropping the old parent did not cascade"
    );
    assert_eq!(query(&path, "SELECT COUNT(*) FROM parent").await, 2);
    assert_eq!(
        query(
            &path,
            "SELECT seq FROM sqlite_sequence WHERE name = 'parent'"
        )
        .await,
        3,
        "the high-water mark survives"
    );
    run(&path, "INSERT INTO parent (name) VALUES ('d')").await;
    assert_eq!(query(&path, "SELECT MAX(id) FROM parent").await, 4);
    assert!(query(&path, "SELECT COUNT(*) FROM pragma_foreign_key_check").await == 0);

    // The check is real, and enforcement is back on for the next session.
    let mut conn = SqliteConnectOptions::new()
        .filename(&path)
        .foreign_keys(true)
        .connect()
        .await
        .unwrap();
    assert!(
        sqlx::raw_sql("INSERT INTO parent (name) VALUES (NULL)")
            .execute(&mut conn)
            .await
            .is_err()
    );
    assert!(
        sqlx::raw_sql("INSERT INTO child (parent_id) VALUES (99)")
            .execute(&mut conn)
            .await
            .is_err()
    );
    conn.close().await.unwrap();
}

#[tokio::test]
async fn unique_keys_are_indexes_and_drop_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    let mut up = Schema::default();
    up.create_table("users", |t| {
        t.id();
        t.string("email");
    })
    .unwrap();
    up.alter_table("users", |t| t.add_unique("users_email_key", &["email"]))
        .unwrap();
    let mut down = Schema::default();
    down.alter_table("users", |t| t.drop_constraint("users_email_key"))
        .unwrap();
    down.drop_table("users").unwrap();
    let users = migration(20_260_101_000_001, "users", up, down);
    migrate(&path, vec![users.clone()]).await.unwrap();
    let mut conn = SqliteConnectOptions::new()
        .filename(&path)
        .connect()
        .await
        .unwrap();
    sqlx::raw_sql("INSERT INTO users (email) VALUES ('a')")
        .execute(&mut conn)
        .await
        .unwrap();
    assert!(
        sqlx::raw_sql("INSERT INTO users (email) VALUES ('a')")
            .execute(&mut conn)
            .await
            .is_err()
    );
    conn.close().await.unwrap();
    let driver = Sqlite::file(&path);
    let snapshot = driver.read_snapshot().await.unwrap();
    let mut context = migrater_core::RunContext::default();
    context.policy = context.policy.clone().confirmed(true);
    context.policy.environment = migrater_core::Environment::Test;
    context.policy.allow_destructive = true;
    Migrator::new(Registry::default().with(users), driver, snapshot)
        .with_context(context)
        .validate()
        .unwrap()
        .plan_rollback(1)
        .unwrap()
        .execute()
        .await
        .unwrap();
    assert_eq!(
        query(
            &path,
            "SELECT COUNT(*) FROM sqlite_schema WHERE name IN ('users', 'users_email_key')"
        )
        .await,
        0
    );
}
