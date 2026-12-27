#![cfg(all(feature = "sqlite", feature = "macros"))]
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use migrater::FailureKind;
use migrater::prelude::*;
use migrater::{Driver, Error, Migrator, Operation, Sqlite, TransactionMode};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode};
use sqlx::{ConnectOptions, Connection, Row};

#[derive(Migration)]
#[migration(version = 20261217000100)]
pub struct CreateUsers;

impl Change for CreateUsers {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table("users", |table| {
            table.id();
            table.string("name").not_null();
            table.string("email").unique().not_null();
            table.string("password").not_null();
            table.boolean("active").default(true);
            table.timestamps();
        })
    }

    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("users")
    }
}

#[migrater::migration(
    version = 20261217000200,
    depends_on = "create_users",
    transactional = true
)]
pub struct CreatePosts;

impl Change for CreatePosts {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table("posts", |table| {
            table.id();
            table.big_integer("user_id").references("users", "id");
        })
    }

    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("posts")
    }
}

#[derive(Migration)]
#[migration(version = 20261217000300, name = "broken")]
struct Broken;
impl Change for Broken {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table("half_done", |t| t.id())?;
        schema.raw_sql("INSERT INTO nowhere VALUES (1)");
        Ok(())
    }
    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table("half_done")
    }
}

const USERS_TOML: &str = include_str!("users.toml");

fn users_operation() -> Operation {
    let mut schema = Schema::default();
    CreateUsers.up(&mut schema).unwrap();
    schema.into_operations().remove(0)
}

async fn run(driver: Sqlite, registry: Registry) -> migrater::Result<migrater::Report> {
    let snapshot = driver.read_snapshot().await.map_err(Error::Driver)?;
    Migrator::new(registry, driver, snapshot)
        .validate()?
        .plan()?
        .execute()
        .await
}

async fn tables(path: &std::path::Path) -> Vec<String> {
    let mut conn = SqliteConnectOptions::new()
        .filename(path)
        .connect()
        .await
        .unwrap();
    sqlx::query("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%' AND substr(name, 1, 10) <> '_migrater_' ORDER BY name")
        .fetch_all(&mut conn).await.unwrap().iter().map(|r| r.get(0)).collect()
}

#[test]
fn builder_macro_and_toml_agree() {
    let from_macro = schema! {
        create users {
            id: BigInt [primary, auto_increment],
            name: String(255) [required],
            email: String(255) [unique, required],
            password: String(255) [required],
            active: Boolean [default(true)],
            timestamps
        }
    };
    assert_eq!(from_macro.unwrap(), users_operation());
    assert_eq!(
        migrater::parse_toml(USERS_TOML).unwrap().up,
        [users_operation()]
    );
}

#[test]
fn toml_typos_are_errors() {
    let typo = USERS_TOML.replace("unique = true", "uniqe = true");
    assert!(matches!(migrater::parse_toml(&typo), Err(Error::File(_))));
    let short = USERS_TOML.replace("20261217000100", "202612170001");
    assert!(matches!(
        migrater::parse_toml(&short),
        Err(Error::InvalidVersion(_))
    ));
}

#[test]
fn both_macro_forms_write_the_same_metadata() {
    let (users, posts) = (CreateUsers.meta().unwrap(), CreatePosts.meta().unwrap());
    assert_eq!(
        (users.name.as_str(), posts.name.as_str()),
        ("create_users", "create_posts")
    );
    assert_eq!(posts.depends_on, ["create_users"]);
    assert_eq!(posts.transaction, TransactionMode::Required);
}

#[tokio::test]
async fn applies_in_dependency_order_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    // Registered backwards on purpose.
    let first = run(
        Sqlite::file(&path),
        register_migrations![CreatePosts, CreateUsers],
    )
    .await
    .unwrap();
    assert_eq!(
        first.applied.iter().map(|v| v.get()).collect::<Vec<_>>(),
        [20261217000100, 20261217000200]
    );
    let second = run(
        Sqlite::file(&path),
        register_migrations![CreateUsers, CreatePosts],
    )
    .await
    .unwrap();
    assert_eq!((second.batch, second.applied.len()), (None, 0));
    assert_eq!(tables(&path).await, ["posts", "users"]);
}

#[tokio::test]
async fn preview_creates_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let driver = Sqlite::file(dir.path().join("app.db"));
    let snapshot = driver.read_snapshot().await.unwrap();
    let planned = Migrator::new(register_migrations![CreateUsers], driver, snapshot)
        .validate()
        .unwrap()
        .plan()
        .unwrap();
    assert_eq!(planned.preview().steps.len(), 1);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn failure_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    let error = run(
        Sqlite::file(&path),
        register_migrations![CreateUsers, Broken],
    )
    .await
    .unwrap_err();
    let text = error.to_string();
    assert!(text.starts_with("`broken` failed: "), "{text}");
    assert!(tables(&path).await.is_empty());
}

#[tokio::test]
async fn competing_runners_apply_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    let mut planned = Vec::new();
    for _ in 0..2 {
        let driver = Sqlite::file(&path);
        let snapshot = driver.read_snapshot().await.unwrap();
        planned.push(
            Migrator::new(register_migrations![CreateUsers], driver, snapshot)
                .validate()
                .unwrap()
                .plan()
                .unwrap(),
        );
    }
    let (b, a) = (planned.pop().unwrap(), planned.pop().unwrap());
    let outcomes = tokio::join!(a.execute(), b.execute());
    let outcomes = [outcomes.0, outcomes.1];
    assert_eq!(outcomes.iter().filter(|o| o.is_ok()).count(), 1);
    let loser = outcomes.iter().find_map(|o| o.as_ref().err()).unwrap();
    assert!(matches!(loser, Error::StalePlan));
    assert_eq!(loser.kind(), FailureKind::Contention);
}

struct Node(u64, &'static str, &'static [&'static str], i32);
impl Change for Node {
    fn up(&self, schema: &mut Schema) -> Result {
        schema.create_table(self.1, |t| t.id())
    }
    fn down(&self, schema: &mut Schema) -> Result {
        schema.drop_table(self.1)
    }
}
impl Migration for Node {
    fn meta(&self) -> migrater::Result<migrater::MigrationMeta> {
        Ok(migrater::MigrationMeta {
            version: migrater::Version::new(self.0)?,
            name: self.1.into(),
            depends_on: self.2.iter().map(|s| (*s).to_owned()).collect(),
            priority: self.3,
            transaction: TransactionMode::Preferred,
            draft: false,
            irreversible: None,
            revision: None,
            backends: Vec::new(),
        })
    }
}

async fn planned(registry: Registry) -> migrater::Result<Vec<String>> {
    let plan = Migrator::new(registry, Sqlite::file("unused.db"), Default::default())
        .validate()?
        .plan()?;
    Ok(plan
        .preview()
        .steps
        .iter()
        .map(|s| s.name.clone())
        .collect())
}

#[tokio::test]
async fn planning_is_deterministic_and_explains_failures() {
    let order = planned(register_migrations![
        Node(20260101000004, "d", &["b", "20260101000003"], 0),
        Node(20260101000003, "c", &["a"], 5),
        Node(20260101000002, "b", &["a"], 0),
        Node(20260101000001, "a", &[], 0),
    ])
    .await
    .unwrap();
    assert_eq!(order, ["a", "c", "b", "d"]);

    let cycle = planned(register_migrations![
        Node(20260101000001, "a", &["c"], 0),
        Node(20260101000002, "b", &["a"], 0),
        Node(20260101000003, "c", &["b"], 0),
        Node(20260101000004, "tail", &["c"], 0),
    ])
    .await
    .unwrap_err();
    assert_eq!(cycle.to_string(), "dependency cycle: a -> c -> b -> a");

    let missing = planned(register_migrations![Node(
        20260101000001,
        "a",
        &["ghost"],
        0
    )])
    .await
    .unwrap_err();
    assert_eq!(
        missing.to_string(),
        "`a` depends on `ghost`, which is not registered"
    );
}

#[tokio::test]
async fn edits_to_applied_migrations_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    run(Sqlite::file(&path), register_migrations![CreateUsers])
        .await
        .unwrap();
    let mut edited = migrater::parse_toml(USERS_TOML).unwrap();
    edited.down = vec![Operation::raw_sql("DROP TABLE IF EXISTS users")];
    assert!(matches!(
        run(Sqlite::file(&path), register_migrations![edited]).await,
        Err(Error::Edited(_))
    ));
    // The unedited file has the same checksum as the Rust version.
    let same = migrater::parse_toml(USERS_TOML).unwrap();
    assert!(
        run(Sqlite::file(&path), register_migrations![same])
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    assert!(matches!(
        run(Sqlite::file(&path), register_migrations![]).await,
        Err(Error::MissingDefinition(_))
    ));
}

#[test]
fn sqlite_rejects_unbounded_and_bad_columns() {
    let bad = Schema::table("t", |t| {
        t.string_len("a", 0);
    });
    assert!(bad.is_err());
    let dup = Schema::table("t", |t| {
        t.id();
        t.text("id");
    });
    assert_eq!(
        dup.unwrap_err().to_string(),
        "table `t` declares column `id` twice"
    );
    let inject = Schema::table("t\"; DROP TABLE x;--", |t| t.id());
    assert!(inject.is_err());
}

fn files(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

async fn wal_database(path: &std::path::Path) {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal);
    options.connect().await.unwrap().close().await.unwrap();
}

#[tokio::test]
async fn reads_create_no_files_in_any_journal_mode() {
    // Rollback-journal database.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    run(Sqlite::file(&path), register_migrations![CreateUsers])
        .await
        .unwrap();
    let before = files(dir.path());
    assert_eq!(
        Sqlite::file(&path)
            .read_snapshot()
            .await
            .unwrap()
            .applied
            .len(),
        1
    );
    assert_eq!(files(dir.path()), before);

    // WAL database with no connection open: no sidecars may appear.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    wal_database(&path).await;
    run(Sqlite::file(&path), register_migrations![CreateUsers])
        .await
        .unwrap();
    assert_eq!(files(dir.path()), ["app.db"]);
    assert_eq!(
        Sqlite::file(&path)
            .read_snapshot()
            .await
            .unwrap()
            .applied
            .len(),
        1
    );
    assert_eq!(files(dir.path()), ["app.db"]);
}

#[tokio::test]
async fn reads_see_changes_still_in_the_wal_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    wal_database(&path).await;
    run(Sqlite::file(&path), register_migrations![CreateUsers])
        .await
        .unwrap();
    // A second connection stays open, so the next commit stays in the -wal file.
    let mut open = SqliteConnectOptions::new()
        .filename(&path)
        .connect()
        .await
        .unwrap();
    sqlx::query("SELECT 1").execute(&mut open).await.unwrap();
    run(
        Sqlite::file(&path),
        register_migrations![CreateUsers, CreatePosts],
    )
    .await
    .unwrap();
    let before = files(dir.path());
    assert_eq!(before, ["app.db", "app.db-shm", "app.db-wal"]);
    let snapshot = Sqlite::file(&path).read_snapshot().await.unwrap();
    assert_eq!(
        snapshot.applied.len(),
        2,
        "an immutable read would miss the second row"
    );
    assert_eq!(files(dir.path()), before);
    open.close().await.unwrap();
}

#[tokio::test]
async fn unsafe_reads_are_refused_not_attempted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    wal_database(&path).await;
    std::fs::write(dir.path().join("app.db-wal"), b"").unwrap();
    let before = files(dir.path());
    let refused = Sqlite::file(&path).read_snapshot().await.unwrap_err();
    assert_eq!(Error::Driver(refused).kind(), FailureKind::ReadRefused);
    assert_eq!(files(dir.path()), before);
}

#[tokio::test]
async fn drafts_and_missing_down_sides_never_run() {
    let draft = migrater::parse_toml(
        "format = 1\nversion = 20261218000100\nname = \"add_phone\"\ndraft = true\nup = []\ndown = []\n",
    )
    .unwrap();
    let error = planned(register_migrations![draft]).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "draft migrations cannot run: add_phone; finish them and remove `draft = true`"
    );

    let no_down = USERS_TOML.replace("[[down]]\nop = \"drop_table\"\ntable = \"users\"\n", "");
    let error = planned(register_migrations![
        migrater::parse_toml(&no_down).unwrap()
    ])
    .await
    .unwrap_err();
    assert!(matches!(error, Error::MissingDown(_)));

    let irreversible = no_down.replace(
        "name = \"create_users\"",
        "name = \"create_users\"\nirreversible = \"drops data\"",
    );
    assert_eq!(
        planned(register_migrations![
            migrater::parse_toml(&irreversible).unwrap()
        ])
        .await
        .unwrap(),
        ["create_users"]
    );
}

#[tokio::test]
async fn byte_order_marks_and_crlf_do_not_change_identity() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.db");
    run(Sqlite::file(&path), register_migrations![CreateUsers])
        .await
        .unwrap();
    let mut windows = b"\xEF\xBB\xBF".to_vec();
    windows.extend(USERS_TOML.replace('\n', "\r\n").bytes());
    let same = migrater::parse_toml(migrater::decode_source(&windows).unwrap()).unwrap();
    let report = run(Sqlite::file(&path), register_migrations![same])
        .await
        .unwrap();
    assert!(
        report.applied.is_empty(),
        "the checksum must match the Rust definition"
    );
    let utf16 = migrater::decode_source(b"\xFF\xFEf\x00").unwrap_err();
    assert!(matches!(utf16, Error::Encoding(_)));
}

#[test]
fn the_schema_macro_covers_every_type_and_modifier() {
    use migrater::{DefaultValue, ForeignKeyAction};
    let from_macro = migrater::schema! {
        create orders {
            id: BigInt [primary, auto_increment],
            user_id: BigInt [nullable, references(users.id), on_delete(set_null), on_update(cascade)],
            quantity: Integer [required, default(-1)],
            total: Decimal(10, 2) [required, default(0)],
            code: String(12) [unique, required, default("new")],
            note: Text,
            paid: Boolean [default(false)],
            due: Date,
            token: Uuid [unique],
            extra: Json,
            file: Binary,
            placed_at: Timestamp [required, default(now)],
            timestamps
        }
    }
    .unwrap();
    let from_builder = Schema::table("orders", |t| {
        t.big_integer("id").primary().auto_increment();
        t.big_integer("user_id")
            .nullable()
            .references("users", "id")
            .on_delete(ForeignKeyAction::SetNull)
            .on_update(ForeignKeyAction::Cascade);
        t.integer("quantity").not_null().default(-1);
        t.decimal("total", 10, 2).not_null().default(0);
        t.varchar::<12>("code").unique().not_null().default("new");
        t.text("note");
        t.boolean("paid").default(false);
        t.date("due");
        t.uuid("token").unique();
        t.json("extra");
        t.binary("file");
        t.timestamp("placed_at")
            .not_null()
            .default(DefaultValue::CurrentTimestamp);
        t.timestamps();
    })
    .unwrap();
    assert_eq!(from_macro, from_builder);
}
