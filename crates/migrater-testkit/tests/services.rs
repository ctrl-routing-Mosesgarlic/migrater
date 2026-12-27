//! The driver contract (D1–D20) on every backend, through the public
//! facade, observed through independent connections. SQLite always runs;
//! PostgreSQL, MySQL and MongoDB run against `MIGRATER_TEST_*_URL` servers
//! and fail in CI when the URL is unset (R9).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test helpers are outside #[test] functions"
)]

use std::sync::Arc;
use std::time::Duration;

use migrater::{
    Backend, Database, Environment, Error, Event, FailureKind, FileMigration, MigrationObserver,
    MigrationState, Operation, RecoverAction, Registry, ResolvedConfig, Schema, Secret,
    TransactionMode, Version,
};
use migrater_testkit::proxy::Proxy;
use migrater_testkit::{contract, crash, observe, services};
use mongodb::bson::{Bson, DateTime, Document, doc};
use sqlx::{Connection, Row};

/// One fresh database on one server.
struct Fixture {
    backend: Backend,
    /// The `MIGRATER_TEST_*_URL` this came from.
    service: String,
    url: String,
    project: String,
    _dir: Option<tempfile::TempDir>,
}

fn replace_database(url: &str, name: &str) -> String {
    let (head, tail) = url.split_once("://").unwrap();
    let (authority, rest) = tail.split_once('/').unwrap_or((tail, ""));
    let query = rest
        .split_once('?')
        .map(|(_, q)| format!("?{q}"))
        .unwrap_or_default();
    format!("{head}://{authority}/{name}{query}")
}

async fn fixture(backend: Backend, service: &str) -> Option<Fixture> {
    let project = observe::unique("p");
    if backend == Backend::Sqlite {
        let dir = tempfile::tempdir().unwrap();
        let url = dir.path().join("app.db").display().to_string();
        return Some(Fixture {
            backend,
            service: service.to_owned(),
            url,
            project,
            _dir: Some(dir),
        });
    }
    let base = services::require(service).unwrap()?;
    let name = observe::unique("migrater");
    match backend {
        Backend::Postgres => {
            let mut conn = sqlx::PgConnection::connect(&base).await.unwrap();
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
                .execute(&mut conn)
                .await
                .unwrap();
            conn.close().await.unwrap();
        }
        Backend::Mysql => {
            // An ordinary account, with rights on its own database only and
            // the binary log on: administrators hide error 1419 (ADR 0023).
            let mut conn = sqlx::MySqlConnection::connect(&base).await.unwrap();
            let (log, trust): (i64, i64) = sqlx::query_as(
                "SELECT CAST(@@log_bin AS SIGNED), CAST(@@log_bin_trust_function_creators AS SIGNED)",
            )
            .fetch_one(&mut conn)
            .await
            .unwrap();
            assert_eq!((log, trust), (1, 0), "the server hides error 1419");
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "CREATE DATABASE {name}; DROP USER IF EXISTS '{name}'@'%'; CREATE USER '{name}'@'%' IDENTIFIED BY 'ordinary-91'; GRANT ALL PRIVILEGES ON {name}.* TO '{name}'@'%'"
            )))
            .execute(&mut conn)
            .await
            .unwrap();
            conn.close().await.unwrap();
        }
        _ => {}
    }
    let mut url = replace_database(&base, &name);
    if backend == Backend::Mysql {
        let (scheme, rest) = url.split_once("://").unwrap();
        let server = rest.rsplit_once('@').map_or(rest, |(_, server)| server);
        url = format!("{scheme}://{name}:ordinary-91@{server}");
    }
    Some(Fixture {
        backend,
        service: service.to_owned(),
        url,
        project,
        _dir: None,
    })
}

impl Fixture {
    fn config(&self) -> ResolvedConfig {
        let config = match self.backend {
            Backend::Sqlite => ResolvedConfig::sqlite(&self.project, &self.url).unwrap(),
            backend => {
                ResolvedConfig::url(&self.project, backend, Secret::new(self.url.clone())).unwrap()
            }
        };
        let mut config = config.with_environment(Environment::Test, true);
        config.connection.lock_wait = Duration::from_secs(2);
        config
    }

    async fn database(&self) -> Database {
        Database::connect(self.config())
            .await
            .unwrap()
            .with_context(|mut context| {
                context.policy = context.policy.confirmed(true);
                context
            })
    }

    /// A second, empty database on the same server.
    async fn another(&self) -> Self {
        fixture(self.backend, &self.service).await.unwrap()
    }

    /// The same database through a proxy that can be cut.
    fn proxied(&self) -> (Proxy, Self) {
        let (head, tail) = self.url.split_once("://").unwrap();
        let (authority, rest) = tail.split_once('/').unwrap();
        let (user, server) = match authority.rsplit_once('@') {
            Some((user, server)) => (format!("{user}@"), server),
            None => (String::new(), authority),
        };
        let proxy = Proxy::start(server).unwrap();
        let mut url = format!("{head}://{user}{}/{rest}", proxy.address());
        if self.backend == Backend::Mongodb {
            // The driver's 30-second search for a server is not under test.
            url += if rest.contains('?') { "&" } else { "?" };
            url += "serverSelectionTimeoutMS=5000";
        }
        let fixture = Self {
            backend: self.backend,
            service: self.service.clone(),
            url,
            project: self.project.clone(),
            _dir: None,
        };
        (proxy, fixture)
    }

    fn sql(&self) -> bool {
        self.backend.is_sql()
    }

    /// User objects, as an independent connection sees them.
    async fn objects(&self) -> Vec<String> {
        let mut names: Vec<String> = match self.backend {
            Backend::Sqlite => {
                if !std::path::Path::new(&self.url).exists() {
                    return Vec::new();
                }
                let mut conn = sqlx::SqliteConnection::connect(&format!("sqlite://{}", self.url))
                    .await
                    .unwrap();
                let rows = sqlx::query("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
                    .fetch_all(&mut conn).await.unwrap();
                conn.close().await.unwrap();
                rows.iter().map(|r| r.get::<String, _>(0)).collect()
            }
            Backend::Postgres => {
                let mut conn = sqlx::PgConnection::connect(&self.url).await.unwrap();
                let rows = sqlx::query("SELECT table_name::text FROM information_schema.tables WHERE table_schema = current_schema()")
                    .fetch_all(&mut conn).await.unwrap();
                conn.close().await.unwrap();
                rows.iter().map(|r| r.get::<String, _>(0)).collect()
            }
            Backend::Mysql => {
                let mut conn = sqlx::MySqlConnection::connect(&self.url).await.unwrap();
                let rows = sqlx::query("SELECT CAST(table_name AS CHAR) FROM information_schema.tables WHERE table_schema = DATABASE()")
                    .fetch_all(&mut conn).await.unwrap();
                conn.close().await.unwrap();
                rows.iter().map(|r| r.get::<String, _>(0)).collect()
            }
            _ => {
                let client = mongodb::Client::with_uri_str(&self.url).await.unwrap();
                let db = client.default_database().unwrap();
                let names = db.list_collection_names().await.unwrap();
                client.shutdown().await;
                names
            }
        };
        names.sort();
        names
    }

    async fn user_objects(&self) -> Vec<String> {
        self.objects()
            .await
            .into_iter()
            .filter(|n| !observe::is_bookkeeping(n))
            .collect()
    }

    async fn history(&self) -> i64 {
        if !self
            .objects()
            .await
            .iter()
            .any(|n| n == "_migrater_history")
        {
            return 0;
        }
        match self.backend {
            Backend::Sqlite => {
                let mut conn = sqlx::SqliteConnection::connect(&format!("sqlite://{}", self.url))
                    .await
                    .unwrap();
                let n = sqlx::query_scalar("SELECT COUNT(*) FROM _migrater_history")
                    .fetch_one(&mut conn)
                    .await
                    .unwrap();
                conn.close().await.unwrap();
                n
            }
            Backend::Postgres => {
                let mut conn = sqlx::PgConnection::connect(&self.url).await.unwrap();
                let n = sqlx::query_scalar("SELECT COUNT(*) FROM _migrater_history")
                    .fetch_one(&mut conn)
                    .await
                    .unwrap();
                conn.close().await.unwrap();
                n
            }
            Backend::Mysql => {
                let mut conn = sqlx::MySqlConnection::connect(&self.url).await.unwrap();
                let n = sqlx::query_scalar("SELECT COUNT(*) FROM _migrater_history")
                    .fetch_one(&mut conn)
                    .await
                    .unwrap();
                conn.close().await.unwrap();
                n
            }
            _ => {
                let client = mongodb::Client::with_uri_str(&self.url).await.unwrap();
                let n = client
                    .default_database()
                    .unwrap()
                    .collection::<Document>("_migrater_history")
                    .count_documents(doc! {})
                    .await
                    .unwrap();
                client.shutdown().await;
                i64::try_from(n).unwrap()
            }
        }
    }

    /// Creates an object Migrater does not manage.
    async fn unmanaged(&self, name: &str) {
        match self.backend {
            Backend::Sqlite | Backend::Postgres | Backend::Mysql => {
                let sql = format!("CREATE TABLE {name} (id INTEGER)");
                self.execute(&sql).await;
            }
            _ => {
                let client = mongodb::Client::with_uri_str(&self.url).await.unwrap();
                client
                    .default_database()
                    .unwrap()
                    .create_collection(name)
                    .await
                    .unwrap();
                client.shutdown().await;
            }
        }
    }

    async fn drop_unmanaged(&self, name: &str) {
        match self.backend {
            Backend::Sqlite | Backend::Postgres | Backend::Mysql => {
                self.execute(&format!("DROP TABLE {name}")).await
            }
            _ => {
                let client = mongodb::Client::with_uri_str(&self.url).await.unwrap();
                client
                    .default_database()
                    .unwrap()
                    .collection::<Document>(name)
                    .drop()
                    .await
                    .unwrap();
                client.shutdown().await;
            }
        }
    }

    async fn execute(&self, sql: &str) {
        self.try_execute(sql).await.unwrap();
    }

    async fn try_execute(&self, sql: &str) -> Result<(), sqlx::Error> {
        let sql = sqlx::AssertSqlSafe(sql.to_owned());
        match self.backend {
            Backend::Sqlite => {
                let mut conn =
                    sqlx::SqliteConnection::connect(&format!("sqlite://{}?mode=rwc", self.url))
                        .await
                        .unwrap();
                sqlx::raw_sql(sql).execute(&mut conn).await?;
                conn.close().await
            }
            Backend::Postgres => {
                let mut conn = sqlx::PgConnection::connect(&self.url).await.unwrap();
                sqlx::raw_sql(sql).execute(&mut conn).await?;
                conn.close().await
            }
            _ => {
                let mut conn = sqlx::MySqlConnection::connect(&self.url).await.unwrap();
                sqlx::raw_sql(sql).execute(&mut conn).await?;
                conn.close().await
            }
        }
    }
}

/// A reversible migration creating one table or collection.
fn create(fixture: &Fixture, version: u64, name: &str) -> FileMigration {
    let (mut up, mut down) = (Schema::default(), Schema::default());
    if fixture.sql() {
        up.create_table(name, |t| t.id()).unwrap();
        down.drop_table(name).unwrap();
    } else {
        up.create_collection(name, None).unwrap();
        down.drop_collection(name).unwrap();
    }
    FileMigration {
        meta: migrater::MigrationMeta::new(Version::new(version).unwrap(), name),
        up: up.into_operations(),
        down: down.into_operations(),
    }
}

/// Creates one object, then fails at its second operation.
fn broken(fixture: &Fixture, version: u64) -> FileMigration {
    let mut migration = create(fixture, version, "half_done");
    migration.meta.name = "broken".into();
    if fixture.sql() {
        migration
            .up
            .push(Operation::raw_sql("INSERT INTO nowhere VALUES (1)"));
    } else {
        let mut schema = Schema::default();
        schema.set_validator("nowhere", None).unwrap();
        migration.up.extend(schema.into_operations());
    }
    migration
}

fn registry(migrations: Vec<FileMigration>) -> Registry {
    migrations
        .into_iter()
        .fold(Registry::default(), Registry::with)
}

async fn migrate(
    fixture: &Fixture,
    migrations: Vec<FileMigration>,
) -> migrater::Result<migrater::ExecutionReport> {
    fixture
        .database()
        .await
        .migrator(registry(migrations))
        .await?
        .validate()?
        .plan()?
        .execute()
        .await
}

// D1: status and dry runs create no database, table or file.
async fn reads_create_nothing(fixture: Fixture) {
    let database = fixture.database().await;
    let migrations = vec![create(&fixture, 20_260_101_000_001, "users")];
    let before = fixture
        ._dir
        .as_ref()
        .map(|d| migrater_testkit::fsdiff::Snapshot::of(d.path()).unwrap());
    let rows = database
        .status(&registry(migrations.clone()))
        .await
        .unwrap();
    assert_eq!(rows[0].state, MigrationState::Pending);
    let planned = database
        .migrator(registry(migrations))
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan()
        .unwrap();
    assert_eq!(planned.dry_run().unwrap().steps.len(), 1);
    database.inspector().await.unwrap();
    if let (Some(before), Some(dir)) = (before, &fixture._dir) {
        assert!(
            before
                .changes(&migrater_testkit::fsdiff::Snapshot::of(dir.path()).unwrap())
                .is_empty()
        );
    }
    assert!(
        fixture.objects().await.is_empty(),
        "a read created {:?}",
        fixture.objects().await
    );
}

// D2 and idempotence: a second run writes nothing; on SQLite no WAL
// sidecar is left once the run reports.
async fn the_session_is_closed_before_reporting(fixture: Fixture) {
    let migrations = vec![
        create(&fixture, 20_260_101_000_001, "users"),
        create(&fixture, 20_260_101_000_002, "posts"),
    ];
    let first = migrate(&fixture, migrations.clone()).await.unwrap();
    assert_eq!((first.batch, first.applied.len()), (Some(1), 2));
    if let Some(dir) = &fixture._dir {
        let files = migrater_testkit::fsdiff::Snapshot::of(dir.path())
            .unwrap()
            .names();
        assert_eq!(files, ["app.db"]);
    }
    let second = migrate(&fixture, migrations).await.unwrap();
    assert!(second.applied.is_empty());
    assert_eq!(fixture.user_objects().await, ["posts", "users"]);
    assert_eq!(fixture.history().await, 2);
}

// D3: two runners planned from the same history; exactly one applies.
async fn competing_runners_apply_once(fixture: Fixture) {
    let migrations = vec![create(&fixture, 20_260_101_000_001, "users")];
    let a = fixture
        .database()
        .await
        .migrator(registry(migrations.clone()))
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan()
        .unwrap();
    let b = fixture
        .database()
        .await
        .migrator(registry(migrations))
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan()
        .unwrap();
    let (a, b) = tokio::join!(a.execute(), b.execute());
    let outcomes = [a, b];
    assert_eq!(outcomes.iter().filter(|o| o.is_ok()).count(), 1);
    let loser = outcomes.iter().find_map(|o| o.as_ref().err()).unwrap();
    assert_eq!(loser.kind(), FailureKind::Contention, "{loser}");
    assert_eq!(fixture.history().await, 1);
}

// D7, D9, D14, D16, D20: a failing step leaves what its backend promises,
// and the lock is free at once afterwards.
async fn the_lock_is_free_after_a_failure(fixture: Fixture) {
    let good = create(&fixture, 20_260_101_000_001, "users");
    let error = migrate(
        &fixture,
        vec![good.clone(), broken(&fixture, 20_260_101_000_002)],
    )
    .await
    .unwrap_err();
    match fixture.backend {
        Backend::Sqlite => {
            assert_eq!(error.kind(), FailureKind::TransactionAborted, "{error}");
            assert!(
                fixture.user_objects().await.is_empty(),
                "the whole batch rolls back"
            );
            assert_eq!(fixture.history().await, 0);
        }
        Backend::Postgres => {
            assert_eq!(error.kind(), FailureKind::TransactionAborted, "{error}");
            assert!(
                matches!(&error, Error::Partial { completed, .. } if completed == &["users"]),
                "{error}"
            );
            assert_eq!(fixture.user_objects().await, ["users"]);
            assert_eq!(fixture.history().await, 1);
        }
        _ => {
            assert_eq!(error.kind(), FailureKind::StepFailed, "{error}");
            assert_eq!(fixture.history().await, 1);
            assert!(
                fixture
                    .user_objects()
                    .await
                    .contains(&"half_done".to_owned()),
                "the first statement persisted and is journaled"
            );
            let blocked = migrate(
                &fixture,
                vec![good.clone(), broken(&fixture, 20_260_101_000_002)],
            )
            .await
            .unwrap_err();
            assert_eq!(blocked.kind(), FailureKind::RecoveryRequired, "{blocked}");
            let database = fixture.database().await;
            let registry = registry(vec![good.clone(), broken(&fixture, 20_260_101_000_002)]);
            database
                .recover(&registry, RecoverAction::MarkRolledBack)
                .await
                .unwrap();
        }
    }
    // It waits 2 seconds at most, and a lock that is not released lasts
    // a minute, so succeeding proves that it was free.
    migrate(&fixture, vec![good]).await.unwrap();
}

// D17: fresh refuses unmanaged objects and drops only managed ones.
async fn fresh_drops_only_managed_objects(fixture: Fixture) {
    let migrations = vec![create(&fixture, 20_260_101_000_001, "users")];
    migrate(&fixture, migrations.clone()).await.unwrap();
    fixture.unmanaged("external_notes").await;
    let database = fixture.database().await;
    let refused = database
        .migrator(registry(migrations.clone()))
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan_fresh()
        .await;
    assert!(
        matches!(refused, Err(Error::Unmanaged(ref names)) if names.iter().any(|n| n.ends_with("external_notes")))
    );
    fixture.drop_unmanaged("external_notes").await;
    let report = database
        .migrator(registry(migrations))
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan_fresh()
        .await
        .unwrap()
        .execute()
        .await
        .unwrap();
    assert_eq!(report.applied.len(), 1);
    assert_eq!(fixture.user_objects().await, ["users"]);
    assert_eq!(fixture.history().await, 1);
}

// D18: an irreversible step refuses the whole rollback before any write.
async fn rollback_refuses_unsafe_plans(fixture: Fixture) {
    let users = create(&fixture, 20_260_101_000_001, "users");
    let mut legacy = create(&fixture, 20_260_101_000_002, "legacy");
    migrate(&fixture, vec![users.clone()]).await.unwrap();
    legacy.down.clear();
    legacy.meta.irreversible = Some("drops archived data".into());
    migrate(&fixture, vec![users.clone(), legacy.clone()])
        .await
        .unwrap();
    let database = fixture.database().await;
    let refused = database
        .migrator(registry(vec![users.clone(), legacy.clone()]))
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan_rollback(2);
    assert!(matches!(refused, Err(Error::Irreversible(..))));
    assert_eq!(fixture.history().await, 2);
    // Without guards, the same rollback refuses at execution.
    let unguarded = Database::connect(
        fixture
            .config()
            .with_environment(Environment::Production, true),
    )
    .await
    .unwrap();
    let plan = unguarded
        .migrator(registry(vec![users.clone(), legacy.clone()]))
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan_rollback(1);
    assert!(plan.is_err());
    let one = database.migrator(registry(vec![users.clone()])).await;
    assert!(matches!(
        one.and_then(|m| m.validate())
            .and_then(|m| m.plan_rollback(1)),
        Err(Error::MissingDefinition(_))
    ));
}

// D20: each failure kind comes from the failure, not the message.
async fn failures_are_classified(fixture: Fixture) {
    let mut draft = create(&fixture, 20_260_101_000_001, "users");
    draft.meta.draft = true;
    assert_eq!(
        migrate(&fixture, vec![draft]).await.unwrap_err().kind(),
        FailureKind::Validation
    );
    let production = Database::connect(
        fixture
            .config()
            .with_environment(Environment::Production, true),
    )
    .await
    .unwrap();
    migrate(
        &fixture,
        vec![create(&fixture, 20_260_101_000_001, "users")],
    )
    .await
    .unwrap();
    let refused = production
        .migrator(registry(vec![create(
            &fixture,
            20_260_101_000_001,
            "users",
        )]))
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan_rollback(1)
        .unwrap()
        .execute()
        .await
        .unwrap_err();
    assert_eq!(refused.kind(), FailureKind::Refused);
    assert_eq!(fixture.history().await, 1);
}

/// Aborts the process at the fault point it was started with.
struct Abort;

impl MigrationObserver for Abort {
    fn event(&self, event: &Event<'_>) {
        use crash::FaultPoint;
        let here = match event {
            Event::StepStarted { .. } => FaultPoint::BeforeJournal,
            Event::StatementStarted { statement, .. } => FaultPoint::BeforeStatement(*statement),
            Event::StatementFinished { statement, .. } => FaultPoint::AfterStatement(*statement),
            Event::StepFinished { .. } => FaultPoint::AfterHistory,
            _ => return,
        };
        if FaultPoint::current() == Some(here) {
            crash::now();
        }
    }
}

/// One journaled migration with one statement per name.
fn journaled(fixture: &Fixture, names: &[&str]) -> FileMigration {
    let mut whole = create(fixture, 20_260_101_000_001, names[0]);
    for name in &names[1..] {
        let mut next = create(fixture, 20_260_101_000_001, name);
        whole.up.append(&mut next.up);
        next.down.append(&mut whole.down);
        whole.down = next.down;
    }
    whole.meta.transaction = TransactionMode::Disabled;
    whole
}

const TWO: [&str; 2] = ["first", "second"];

/// Runs in the child process only, with the fault point set.
#[tokio::test]
async fn crash_child() {
    let (Some(_), Ok(spec)) = (
        crash::FaultPoint::current(),
        std::env::var("MIGRATER_TEST_CRASH_TARGET"),
    ) else {
        return;
    };
    let mut parts = spec.splitn(3, '|');
    let backend: Backend = parts.next().unwrap().parse().unwrap();
    let project = parts.next().unwrap().to_owned();
    let url = parts.next().unwrap().to_owned();
    let fixture = Fixture {
        backend,
        service: String::new(),
        url,
        project,
        _dir: None,
    };
    // A short lease, so the parent can take over once the child is dead.
    let database = fixture.database().await.with_context(|mut c| {
        c.policy.lock.lease = Duration::from_secs(1);
        c.with_observer(Arc::new(Abort))
    });
    let _ = database
        .migrator(registry(vec![journaled(&fixture, &TWO)]))
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan()
        .unwrap()
        .execute()
        .await;
    exit_without_crashing();
}

fn exit_without_crashing() {
    std::process::exit(99);
}

// D9: a statement whose outcome was never written blocks every write
// until `recover`, which resumes from what the schema shows.
async fn an_interrupted_statement_blocks_until_recover(fixture: Fixture) {
    interrupted(&fixture, crash::FaultPoint::AfterStatement(1)).await;
    // The last statement ran, but neither its outcome nor history was written.
    interrupted(
        &fixture.another().await,
        crash::FaultPoint::AfterStatement(2),
    )
    .await;
}

// D9 with the process killed after the intent row, before the statement:
// recover sees the effect absent and runs the statement.
async fn a_crash_before_the_statement_is_resumed(fixture: Fixture) {
    interrupted(&fixture, crash::FaultPoint::BeforeStatement(1)).await;
    // Between two statements: the first one's outcome is written, and the
    // half-applied migration must not look pending.
    interrupted(
        &fixture.another().await,
        crash::FaultPoint::BeforeStatement(2),
    )
    .await;
}

// Item 18: before the first journal write nothing happened, and after the
// last one everything did; neither needs `recover`.
async fn a_crash_outside_the_journal_needs_no_recovery(fixture: Fixture) {
    crash_at(&fixture, crash::FaultPoint::BeforeJournal);
    assert!(fixture.user_objects().await.is_empty());
    let report = migrate(&fixture, vec![journaled(&fixture, &TWO)])
        .await
        .unwrap();
    assert_eq!(report.applied.len(), 1);
    let fixture = fixture.another().await;
    crash_at(&fixture, crash::FaultPoint::AfterHistory);
    assert_eq!(fixture.history().await, 1);
    let report = migrate(&fixture, vec![journaled(&fixture, &TWO)])
        .await
        .unwrap();
    assert!(report.applied.is_empty());
}

/// Runs the migration in a child process that dies at `point`.
fn crash_at(fixture: &Fixture, point: crash::FaultPoint) {
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "crash_child",
            "--nocapture",
            "--test-threads",
            "1",
        ])
        .env(crash::VARIABLE, point.to_string())
        .env(
            "MIGRATER_TEST_CRASH_TARGET",
            format!("{}|{}|{}", fixture.backend, fixture.project, fixture.url),
        )
        .status()
        .unwrap();
    assert!(
        !status.success() && status.code() != Some(99),
        "the child must die at {point}: {status}"
    );
}

/// Asserts that every write is blocked, resumes, and checks the result.
async fn recovers(fixture: &Fixture, names: &[&str]) {
    let all = || registry(vec![journaled(fixture, names)]);
    let database = fixture.database().await;
    let rows = database.status(&all()).await.unwrap();
    assert_eq!(rows[0].state, MigrationState::Interrupted);
    let blocked = migrate(fixture, vec![journaled(fixture, names)])
        .await
        .unwrap_err();
    assert_eq!(blocked.kind(), FailureKind::RecoveryRequired);
    let resolved = database
        .recover(&all(), RecoverAction::Resume)
        .await
        .unwrap();
    assert_eq!(resolved.len(), 1, "{resolved:?}");
    applied_once(fixture, names).await;
}

async fn applied_once(fixture: &Fixture, names: &[&str]) {
    let mut expected: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
    expected.sort();
    assert_eq!(fixture.user_objects().await, expected);
    assert_eq!(fixture.history().await, 1);
    let again = migrate(fixture, vec![journaled(fixture, names)])
        .await
        .unwrap();
    assert!(again.applied.is_empty(), "nothing is left to do");
}

async fn interrupted(fixture: &Fixture, point: crash::FaultPoint) {
    crash_at(fixture, point);
    recovers(fixture, &TWO).await;
}

/// Calls a function on every event.
struct On<F>(F);

impl<F: Fn(&Event<'_>) + Send + Sync> MigrationObserver for On<F> {
    fn event(&self, event: &Event<'_>) {
        (self.0)(event);
    }
}

/// Runs `migrations` with an observer, on this fixture.
async fn observed(
    fixture: &Fixture,
    migrations: Vec<FileMigration>,
    observer: impl Fn(&Event<'_>) + Send + Sync + 'static,
) -> migrater::Result<migrater::ExecutionReport> {
    fixture
        .database()
        .await
        .with_context(|mut context| {
            // Short, so a lease outliving its lost owner is soon free.
            context.policy.lock.lease = Duration::from_secs(1);
            context.with_observer(Arc::new(On(observer)))
        })
        .migrator(registry(migrations))
        .await?
        .validate()?
        .plan()?
        .execute()
        .await
}

// Items 19, 20 and 29: the connection drops before or after a journaled
// statement. Nobody can say what happened, so the kind is ambiguous (exit
// 5), the lock is free again, and `recover` finishes the work.
async fn a_lost_connection_is_an_ambiguous_outcome(fixture: Fixture) {
    if fixture.backend == Backend::Sqlite {
        return; // A file has no connection to lose; the crash cases cover it.
    }
    for after in [false, true] {
        let fixture = fixture.another().await;
        let (proxy, proxied) = fixture.proxied();
        let error = observed(
            &proxied,
            vec![journaled(&fixture, &TWO)],
            move |event| match event {
                Event::StatementStarted { statement: 2, .. } if !after => proxy.cut(),
                Event::StatementFinished { statement: 2, .. } if after => proxy.cut(),
                _ => {}
            },
        )
        .await
        .unwrap_err();
        assert_eq!(error.kind(), FailureKind::AmbiguousOutcome, "{error:?}");
        assert!(matches!(error, Error::Ambiguous { step: 2, .. }));
        recovers(&fixture, &TWO).await;
    }
}

// Item 29: a server that cannot be reached is a database error (exit 1).
async fn an_unreachable_server_is_a_database_error(fixture: Fixture) {
    if fixture.backend == Backend::Sqlite {
        // The same kind from a file that is not a database.
        std::fs::write(&fixture.url, [b'x'; 4096]).unwrap();
        let error = migrate(&fixture, vec![create(&fixture, 20_260_101_000_001, "a")])
            .await
            .unwrap_err();
        assert_eq!(error.kind(), FailureKind::Database, "{error:?}");
        return;
    }
    let (proxy, proxied) = fixture.proxied();
    proxy.cut();
    let error = migrate(&proxied, vec![create(&fixture, 20_260_101_000_001, "a")])
        .await
        .unwrap_err();
    assert_eq!(error.kind(), FailureKind::Database, "{error:?}");
    assert!(fixture.objects().await.is_empty());
}

// Item 18: a resume that fails leaves one step to resolve, and the next
// resume never repeats what the first one finished.
async fn a_failed_resume_can_be_resumed(fixture: Fixture) {
    if !fixture.sql() {
        return; // MongoDB commands skip what exists, so none of them fails.
    }
    let names = ["one", "two", "three"];
    let cancel = migrater::CancelToken::default();
    let stop = cancel.clone();
    let database = fixture.database().await.with_context(move |mut context| {
        context.cancel = cancel;
        context.with_observer(Arc::new(On(move |event: &Event<'_>| {
            if matches!(event, Event::StatementFinished { statement: 1, .. }) {
                stop.cancel();
            }
        })))
    });
    let all = || registry(vec![journaled(&fixture, &names)]);
    let plan = database.migrator(all()).await.unwrap();
    let error = plan.validate().unwrap().plan().unwrap().execute().await;
    assert!(matches!(error, Err(Error::Cancelled)), "{error:?}");
    assert_eq!(fixture.user_objects().await, ["one"]);
    // Statement 3 fails, because its table is already there.
    fixture.unmanaged("three").await;
    let database = fixture.database().await;
    let error = database
        .recover(&all(), RecoverAction::Resume)
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::StepFailed { step: 3, .. }),
        "{error}"
    );
    fixture.drop_unmanaged("three").await;
    let resolved = database
        .recover(&all(), RecoverAction::Resume)
        .await
        .unwrap();
    assert_eq!(resolved.len(), 1);
    applied_once(&fixture, &names).await;
}

/// Every table or collection of an applied migration is there, and nothing
/// else is: history and tables agree.
async fn agrees(fixture: &Fixture, all: &[FileMigration], context: &str) {
    let rows = fixture
        .database()
        .await
        .status(&registry(all.to_vec()))
        .await
        .unwrap();
    let mut expected: Vec<String> = rows
        .iter()
        .filter(|row| row.state == MigrationState::Applied)
        .map(|row| row.name.clone())
        .collect();
    expected.sort();
    assert_eq!(
        fixture.user_objects().await,
        expected,
        "{context}: {rows:?}"
    );
}

async fn fresh(
    database: &Database,
    all: &[FileMigration],
) -> migrater::Result<migrater::ExecutionReport> {
    let plan = database.migrator(registry(all.to_vec())).await?;
    plan.validate()?.plan_fresh().await?.execute().await
}

// M2: wherever a fresh stops, history and tables agree, or every write is
// blocked until `recover --resume` finishes the reset, and then they agree.
async fn a_fresh_stopped_anywhere_never_disagrees(fixture: Fixture) {
    // Stop at the n-th event, until a run gets to its end.
    for stop_at in 1.. {
        assert!(stop_at < 60, "the run never finished");
        let fixture = fixture.another().await;
        let all = three(&fixture);
        migrate(&fixture, all.to_vec()).await.unwrap();
        let cancel = migrater::CancelToken::default();
        let (stop, seen) = (cancel.clone(), std::sync::atomic::AtomicU32::new(0));
        let database = fixture.database().await.with_context(move |mut context| {
            context.cancel = cancel;
            context.with_observer(Arc::new(On(move |_: &Event<'_>| {
                if seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 == stop_at {
                    stop.cancel();
                }
            })))
        });
        let finished = fresh(&database, &all).await.is_ok();
        settles(&fixture, &all, &format!("cancelled at event {stop_at}")).await;
        if finished {
            break;
        }
    }
}

// The same with a process that is killed, as `kill -9` would.
async fn a_fresh_killed_anywhere_never_disagrees(fixture: Fixture) {
    for kill_at in 1.. {
        assert!(kill_at < 60, "the run never finished");
        let fixture = fixture.another().await;
        let all = three(&fixture);
        migrate(&fixture, all.to_vec()).await.unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "fresh_child", "--test-threads", "1"])
            .env("MIGRATER_TEST_KILL_AT", kill_at.to_string())
            .env(
                "MIGRATER_TEST_CRASH_TARGET",
                format!("{}|{}|{}", fixture.backend, fixture.project, fixture.url),
            )
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        settles(&fixture, &all, &format!("killed at event {kill_at}")).await;
        if status.code() == Some(99) {
            break; // It got to the end.
        }
    }
}

/// Runs in the child process only.
#[tokio::test]
async fn fresh_child() {
    let (Ok(kill_at), Ok(spec)) = (
        std::env::var("MIGRATER_TEST_KILL_AT"),
        std::env::var("MIGRATER_TEST_CRASH_TARGET"),
    ) else {
        return;
    };
    let kill_at: u32 = kill_at.parse().unwrap();
    let mut parts = spec.splitn(3, '|');
    let fixture = Fixture {
        backend: parts.next().unwrap().parse().unwrap(),
        service: String::new(),
        project: parts.next().unwrap().to_owned(),
        url: parts.next().unwrap().to_owned(),
        _dir: None,
    };
    let seen = std::sync::atomic::AtomicU32::new(0);
    let database = fixture.database().await.with_context(move |mut context| {
        context.policy.lock.lease = Duration::from_secs(1);
        context.with_observer(Arc::new(On(move |_: &Event<'_>| {
            if seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 == kill_at {
                crash::now();
            }
        })))
    });
    fresh(&database, &three(&fixture)).await.unwrap();
    exit_without_crashing();
}

/// Three migrations. The last runs outside a transaction, so PostgreSQL
/// cannot do a whole fresh in one either.
fn three(fixture: &Fixture) -> [FileMigration; 3] {
    let mut last = create(fixture, 20_260_101_000_003, "c_three");
    last.meta.transaction = TransactionMode::Disabled;
    [
        create(fixture, 20_260_101_000_001, "a_one"),
        create(fixture, 20_260_101_000_002, "b_two"),
        last,
    ]
}

/// Right after the stop, history and tables agree, or an interrupted step
/// says where they do not and blocks every write until `recover`.
async fn settles(fixture: &Fixture, all: &[FileMigration], context: &str) {
    let database = fixture.database().await;
    let everything = || registry(all.to_vec());
    if let Err(error) = database.status(&everything()).await {
        // SQLite: the killed transaction's journal is still there. Reads
        // refuse it; a writer lets SQLite undo it.
        assert_eq!(fixture.backend, Backend::Sqlite, "{context}: {error}");
        assert_eq!(error.kind(), FailureKind::ReadRefused, "{context}");
        database.prepare_to_write().await.unwrap();
    }
    let reset = database.interrupted_fresh().await.unwrap();
    let step = database
        .status(&everything())
        .await
        .unwrap()
        .into_iter()
        .any(|row| {
            matches!(
                row.state,
                MigrationState::Interrupted | MigrationState::Failed
            )
        });
    if !reset && !step {
        agrees(fixture, all, context).await;
    } else {
        // A lock or lease of the stopped run may take a moment to end.
        let mut blocked = migrate(fixture, all.to_vec()).await.unwrap_err();
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while blocked.kind() == FailureKind::Contention && std::time::Instant::now() < deadline {
            blocked = migrate(fixture, all.to_vec()).await.unwrap_err();
        }
        assert_eq!(blocked.kind(), FailureKind::RecoveryRequired, "{context}");
        if reset {
            let dropped = fixture.user_objects().await.len() < all.len();
            let marked = database
                .recover(&everything(), RecoverAction::MarkRolledBack)
                .await;
            assert_eq!(marked.is_err(), dropped, "{context}: {marked:?}");
            if dropped {
                database
                    .recover(&everything(), RecoverAction::Resume)
                    .await
                    .unwrap();
                assert!(fixture.user_objects().await.is_empty(), "{context}");
            }
        } else {
            // Resume looks at the schema, so it cannot be told wrong.
            database
                .recover(&everything(), RecoverAction::Resume)
                .await
                .unwrap();
        }
    }
    assert!(!database.interrupted_fresh().await.unwrap(), "{context}");
    agrees(fixture, all, context).await;
    migrate(fixture, all.to_vec()).await.unwrap();
    agrees(fixture, all, context).await;
    assert_eq!(fixture.history().await, 3, "{context}");
}

// M2: a replay that fails changes nothing where one transaction can hold
// the whole fresh. PostgreSQL emptied the history and kept the tables.
async fn a_failed_fresh_changes_nothing_in_one_transaction(fixture: Fixture) {
    if !matches!(fixture.backend, Backend::Sqlite | Backend::Postgres) {
        return; // Neither MySQL nor MongoDB can undo a dropped table.
    }
    let users = create(&fixture, 20_260_101_000_001, "users");
    migrate(&fixture, vec![users.clone()]).await.unwrap();
    fixture
        .execute("INSERT INTO users (id) VALUES (41), (42)")
        .await;
    let all = [users, broken(&fixture, 20_260_101_000_002)];
    let error = fresh(&fixture.database().await, &all).await.unwrap_err();
    assert_eq!(error.kind(), FailureKind::TransactionAborted, "{error:?}");
    // The rows are still there, so the table was never replaced.
    fixture.execute("DELETE FROM users WHERE id = 41").await;
    assert!(
        fixture
            .try_execute("INSERT INTO users (id) VALUES (42)")
            .await
            .is_err()
    );
    agrees(&fixture, &all[..1], "after the failure").await;
}

// Items 17 and 20: a fresh stopped part-way either rolled back or blocks
// until resolved; running it again then completes it.
async fn an_interrupted_fresh_is_finished_by_the_next(fixture: Fixture) {
    let migrations = vec![
        create(&fixture, 20_260_101_000_001, "users"),
        create(&fixture, 20_260_101_000_002, "posts"),
    ];
    migrate(&fixture, migrations.clone()).await.unwrap();
    let atomic = matches!(fixture.backend, Backend::Sqlite | Backend::Postgres);
    let cancel = migrater::CancelToken::default();
    let stop = cancel.clone();
    let database = fixture.database().await.with_context(move |mut context| {
        context.cancel = cancel;
        context.with_observer(Arc::new(On(move |event: &Event<'_>| {
            let halfway = match event {
                Event::StepStarted { .. } => atomic,
                Event::StatementFinished { statement, .. } => *statement == 1,
                _ => false,
            };
            if halfway {
                stop.cancel();
            }
        })))
    });
    let error = fresh(&database, &migrations).await.unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error:?}");
    let database = fixture.database().await;
    if atomic {
        assert_eq!(fixture.user_objects().await, ["posts", "users"]);
    } else {
        assert_eq!(
            fixture.user_objects().await,
            ["users"],
            "one drop had committed"
        );
        let blocked = fresh(&database, &migrations).await.unwrap_err();
        assert_eq!(blocked.kind(), FailureKind::RecoveryRequired, "{blocked}");
        database
            .recover(&registry(migrations.clone()), RecoverAction::Resume)
            .await
            .unwrap();
    }
    let report = fresh(&database, &migrations).await.unwrap();
    assert_eq!(report.applied.len(), 2);
    assert_eq!(fixture.user_objects().await, ["posts", "users"]);
    assert_eq!(fixture.history().await, 2);
}

// One `Database` serves many runs, as in an embedding application: the same
// migration goes up, down and up again without colliding in the journal.
async fn one_handle_runs_many_times(fixture: Fixture) {
    let all = || registry(vec![journaled(&fixture, &TWO)]);
    let database = fixture.database().await;
    for _ in 0..2 {
        let plan = database.migrator(all()).await.unwrap().validate().unwrap();
        plan.plan().unwrap().execute().await.unwrap();
        assert_eq!(fixture.history().await, 1);
        let plan = database.migrator(all()).await.unwrap().validate().unwrap();
        plan.plan_rollback(1).unwrap().execute().await.unwrap();
        assert!(fixture.user_objects().await.is_empty());
    }
}

// A column's `references` is a real foreign key on every SQL backend, in a
// new table and on an added column. MySQL 8.4 accepts the inline form and
// ignores it without a word.
async fn column_references_are_enforced(fixture: Fixture) {
    if !fixture.sql() {
        return; // MongoDB has no foreign keys.
    }
    let (mut up, mut down) = (Schema::default(), Schema::default());
    up.create_table("users", |t| t.id()).unwrap();
    up.create_table("posts", |t| {
        t.id();
        t.big_integer("user_id")
            .not_null()
            .references("users", "id")
            .on_delete(migrater::ForeignKeyAction::Cascade);
    })
    .unwrap();
    up.alter_table("posts", |t| {
        t.add_columns(|t| {
            t.big_integer("editor_id").references("users", "id");
        });
    })
    .unwrap();
    down.drop_table("posts").unwrap();
    down.drop_table("users").unwrap();
    let posts = FileMigration {
        meta: migrater::MigrationMeta::new(Version::new(20_260_101_000_001).unwrap(), "posts"),
        up: up.into_operations(),
        down: down.into_operations(),
    };
    migrate(&fixture, vec![posts]).await.unwrap();
    fixture
        .execute("INSERT INTO users (id) VALUES (1), (2)")
        .await;
    fixture
        .execute("INSERT INTO posts (user_id, editor_id) VALUES (1, 2)")
        .await;
    for orphan in [
        "INSERT INTO posts (user_id) VALUES (99)",
        "INSERT INTO posts (user_id, editor_id) VALUES (1, 99)",
        "DELETE FROM users WHERE id = 2",
    ] {
        assert!(fixture.try_execute(orphan).await.is_err(), "{orphan}");
    }
    // The action came along too.
    fixture.execute("DELETE FROM users WHERE id = 1").await;
    fixture.execute("DELETE FROM users WHERE id = 2").await;
}

/// A SQL file as a migration.
fn sql_file(version: u64, name: &str, up: &str, down: &str) -> FileMigration {
    migrater::parse_sql_pair(version, name, up, Some(down)).unwrap()
}

// M2 as reported: raw SQL made something the inventory does not know, where
// the check for unmanaged tables does not look. Refused before any write.
async fn a_fresh_that_cannot_run_twice_is_refused(fixture: Fixture) {
    let (up, down, left) = match fixture.backend {
        Backend::Postgres => (
            "CREATE SCHEMA core;\nCREATE TABLE core.a (id int);\nINSERT INTO core.a VALUES (1);",
            "DROP SCHEMA core CASCADE;",
            vec!["schema core", "table core.a"],
        ),
        Backend::Mysql => (
            "CREATE PROCEDURE p() SELECT 1;",
            "DROP PROCEDURE p;",
            vec!["procedure p"],
        ),
        _ => return, // SQLite sees every object; MongoDB has no raw SQL.
    };
    let all = [sql_file(20_260_101_000_001, "raw", up, down)];
    migrate(&fixture, all.to_vec()).await.unwrap();
    let database = fixture.database().await;
    let error = fresh(&database, &all).await.unwrap_err();
    assert!(
        matches!(&error, Error::Leftovers(names) if *names == left),
        "{error}"
    );
    assert_eq!(error.kind(), FailureKind::Validation);
    assert_eq!(fixture.history().await, 1, "nothing was written");
    // SQL that can run twice is not refused.
    let fixture = fixture.another().await;
    let twice = match fixture.backend {
        Backend::Postgres => up.replace(
            "CREATE SCHEMA",
            "DROP SCHEMA IF EXISTS core CASCADE; CREATE SCHEMA",
        ),
        _ => format!("DROP PROCEDURE IF EXISTS p; {up}"),
    };
    let all = [sql_file(20_260_101_000_001, "raw", &twice, down)];
    migrate(&fixture, all.to_vec()).await.unwrap();
    fresh(&fixture.database().await, &all).await.unwrap();
    assert_eq!(fixture.history().await, 1);
}

// M2: what the check cannot see still cannot separate history and tables,
// and sharing a transaction changes nothing for the migrations in it.
#[tokio::test]
async fn postgres_a_shared_fresh_behaves_like_separate_transactions() {
    let Some(fixture) = fixture(Backend::Postgres, "postgres").await else {
        return;
    };
    let hidden = "DO $$ BEGIN EXECUTE 'CREATE SCHEMA ' || 'hidden'; END $$;";
    let all = [
        create(&fixture, 20_260_101_000_001, "users"),
        sql_file(20_260_101_000_002, "hidden", hidden, "DROP SCHEMA hidden;"),
    ];
    migrate(&fixture, all.to_vec()).await.unwrap();
    let error = fresh(&fixture.database().await, &all).await.unwrap_err();
    assert_eq!(error.kind(), FailureKind::TransactionAborted, "{error:?}");
    assert_eq!(fixture.history().await, 2, "the history came back");
    assert_eq!(fixture.user_objects().await, ["users"]);

    let fixture = fixture.another().await;
    let all = [
        sql_file(
            20_260_101_000_001,
            "parent",
            "-- migrater: owns = [\"table:parent\", \"table:child\"]\nSET LOCAL search_path = pg_catalog;\nCREATE TABLE public.parent (id int PRIMARY KEY);\nCREATE TABLE public.child (id int REFERENCES public.parent (id) DEFERRABLE INITIALLY DEFERRED);\nINSERT INTO public.child VALUES (1);\nINSERT INTO public.parent VALUES (1);",
            "DROP TABLE child; DROP TABLE parent;",
        ),
        // Needs the default search_path back, and no pending trigger events.
        sql_file(
            20_260_101_000_002,
            "wider",
            "ALTER TABLE child ADD COLUMN note text;\nINSERT INTO child VALUES (2, 'x');\nINSERT INTO parent VALUES (2);",
            "ALTER TABLE child DROP COLUMN note;",
        ),
    ];
    migrate(&fixture, all.to_vec()).await.unwrap();
    fresh(&fixture.database().await, &all).await.unwrap();
    assert_eq!(fixture.history().await, 2);
    assert_eq!(fixture.user_objects().await, ["child", "parent"]);
}

// M4: in production a person can finish an interrupted step by naming it.
// Without the name, with a wrong one or without --confirm it is refused.
async fn a_named_step_can_be_marked_in_production(fixture: Fixture) {
    let all = || registry(vec![journaled(&fixture, &TWO)]);
    let cancel = migrater::CancelToken::default();
    let stop = cancel.clone();
    let database = fixture.database().await.with_context(move |mut context| {
        context.cancel = cancel;
        context.with_observer(Arc::new(On(move |event: &Event<'_>| {
            if matches!(event, Event::StatementFinished { statement: 1, .. }) {
                stop.cancel();
            }
        })))
    });
    let plan = database.migrator(all()).await.unwrap().validate().unwrap();
    assert!(plan.plan().unwrap().execute().await.is_err());
    let production = |confirmed: bool| {
        let config = fixture
            .config()
            .with_environment(Environment::Production, false);
        async move {
            Database::connect(config)
                .await
                .unwrap()
                .with_context(|mut context| {
                    context.policy = context.policy.confirmed(confirmed);
                    context
                })
        }
    };
    let mark = RecoverAction::MarkRolledBack;
    let refused = production(true)
        .await
        .recover(&all(), mark)
        .await
        .unwrap_err();
    assert_eq!(refused.kind(), FailureKind::Refused);
    assert!(refused.to_string().contains("--migration"), "{refused}");
    let refused = production(false)
        .await
        .recover_named(&all(), mark, "first")
        .await
        .unwrap_err();
    assert_eq!(refused.kind(), FailureKind::Refused);
    let wrong = production(true)
        .await
        .recover_named(&all(), mark, "other")
        .await
        .unwrap_err();
    assert_eq!(wrong.kind(), FailureKind::Validation);
    assert!(
        wrong.to_string().contains("first"),
        "it says which one: {wrong}"
    );
    fixture.drop_unmanaged("first").await;
    production(true)
        .await
        .recover_named(&all(), mark, "first")
        .await
        .unwrap();
    applied_or_applies(&fixture).await;
}

/// Nothing blocks any more: the migration runs.
async fn applied_or_applies(fixture: &Fixture) {
    migrate(fixture, vec![journaled(fixture, &TWO)])
        .await
        .unwrap();
    applied_once(fixture, &TWO).await;
}

// M5: of several runs at once one applies, and the others wait, look again
// and find nothing to do. None of them fails.
async fn runs_at_once_all_succeed(fixture: Fixture) {
    let all = registry(vec![
        create(&fixture, 20_260_101_000_001, "users"),
        create(&fixture, 20_260_101_000_002, "posts"),
    ]);
    let run = async || {
        let mut config = fixture.config();
        config.connection.lock_wait = Duration::from_secs(60);
        Database::connect(config).await.unwrap().migrate(&all).await
    };
    let (a, b, c) = tokio::join!(run(), run(), run());
    let mut applied: Vec<usize> = [a, b, c]
        .into_iter()
        .map(|report| report.unwrap().applied.len())
        .collect();
    applied.sort_unstable();
    assert_eq!(applied, [0, 0, 2]);
    assert_eq!(fixture.history().await, 2);
}

// M7: what cannot be checked needs a person's word, and only that. What can
// be checked still is.
async fn baseline_takes_a_persons_word_only_for_what_it_cannot_check(fixture: Fixture) {
    let table = create(&fixture, 20_260_101_000_001, "users");
    let mut unseen = create(&fixture, 20_260_101_000_002, "unseen");
    unseen.up = if fixture.sql() {
        vec![Operation::raw_sql("INSERT INTO users (id) VALUES (7)")]
    } else {
        let mut schema = Schema::default();
        schema.set_validator("users", None).unwrap();
        schema.into_operations()
    };
    let all = registry(vec![table, unseen]);
    let version = Version::new(20_260_101_000_002).unwrap();
    let database = fixture.database().await;
    // `users` is missing, and that no word can replace.
    let error = database.adopt(&all, version, true).await.unwrap_err();
    assert!(error.to_string().contains("users is missing"), "{error}");
    fixture.unmanaged("users").await;
    let error = database.baseline(&all, version).await.unwrap_err();
    let text = error.to_string();
    assert!(
        text.contains("unseen") && text.contains("--accept-unverified"),
        "{text}"
    );
    assert_eq!(fixture.history().await, 0);
    let adopted = database.adopt(&all, version, true).await.unwrap();
    assert_eq!(adopted.names, ["users", "unseen"]);
    assert_eq!(adopted.unverified, ["unseen"]);
    assert!(database.migrate(&all).await.unwrap().applied.is_empty());
}

// M11: a statement that cannot run in the transaction it would get is
// warned about, with no database needed, and really does fail there.
async fn a_statement_that_needs_no_transaction_is_warned_about(fixture: Fixture) {
    let (setup, statement) = match fixture.backend {
        Backend::Postgres => (
            "CREATE TABLE d (id int);",
            "CREATE INDEX CONCURRENTLY d_id ON d (id);",
        ),
        Backend::Sqlite => ("CREATE TABLE d (id int);", "VACUUM;"),
        // Everything runs outside a transaction there.
        Backend::Mysql => ("CREATE TABLE d (id int);", "OPTIMIZE TABLE d;"),
        _ => return,
    };
    let database = fixture.database().await;
    let plain = [
        sql_file(20_260_101_000_001, "d", setup, "DROP TABLE d;"),
        sql_file(
            20_260_101_000_002,
            "later",
            &format!("SELECT 1;\n{statement}"),
            "SELECT 1;",
        ),
    ];
    let warnings = |all: &[FileMigration]| database.warnings(&registry(all.to_vec())).unwrap();
    if fixture.backend == Backend::Mysql {
        assert!(warnings(&plain).is_empty());
        migrate(&fixture, plain.to_vec()).await.unwrap();
        return;
    }
    let found = warnings(&plain);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("`later`") && found[0].contains("line 2"),
        "{found:?}"
    );
    assert!(
        migrate(&fixture, plain.to_vec()).await.is_err(),
        "the warning is right"
    );
    let outside = [
        plain[0].clone(),
        sql_file(
            20_260_101_000_002,
            "later",
            &format!("-- migrater: transaction = \"disabled\"\n{statement}"),
            "SELECT 1;",
        ),
    ];
    assert!(warnings(&outside).is_empty());
    migrate(&fixture, outside.to_vec()).await.unwrap();
}

/// A dump made by the released 0.1.0, and the migrations it had applied.
fn released(version: &str, file: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(version)
        .join(file)
}

async fn restore(fixture: &Fixture, version: &str) {
    if fixture.sql() {
        let dump = std::fs::read_to_string(released(version, &format!("{}.sql", fixture.backend)))
            .unwrap();
        fixture.execute(&dump).await;
        return;
    }
    let dump: Document =
        serde_json::from_str(&std::fs::read_to_string(released(version, "mongodb.json")).unwrap())
            .unwrap();
    let client = mongodb::Client::with_uri_str(&fixture.url).await.unwrap();
    let db = client.default_database().unwrap();
    for (name, collection) in &dump {
        let collection = collection.as_document().unwrap();
        let mut create = doc! { "create": name };
        create.extend(collection.get_document("options").unwrap().clone());
        db.run_command(create).await.unwrap();
        let indexes = collection.get_array("indexes").unwrap();
        if !indexes.is_empty() {
            db.run_command(doc! { "createIndexes": name, "indexes": indexes })
                .await
                .unwrap();
        }
        let docs = collection.get_array("docs").unwrap();
        if !docs.is_empty() {
            db.run_command(doc! { "insert": name, "documents": docs })
                .await
                .unwrap();
        }
    }
    client.shutdown().await;
}

// A database migrated with 0.1.0 keeps working: the same history and
// checksums, and every command that changes it.
async fn a_database_of_0_1_0_keeps_working(fixture: Fixture) {
    keeps_working(fixture, "v0.1.0").await;
}

async fn a_database_of_0_1_1_keeps_working(fixture: Fixture) {
    keeps_working(fixture, "v0.1.1").await;
}

async fn a_database_of_0_1_2_keeps_working(fixture: Fixture) {
    keeps_working(fixture, "v0.1.2").await;
}

async fn keeps_working(fixture: Fixture, version: &str) {
    let fixture = Fixture {
        project: "upgrade".to_owned(),
        ..fixture
    };
    restore(&fixture, version).await;
    let folder = if fixture.sql() { "migrations" } else { "mongo" };
    let files = migrater::DirectorySource::new(released("v0.1.0", folder));
    let all = migrater::Source::load(&files).unwrap();
    let count = i64::try_from(all.len()).unwrap();
    let database = fixture.database().await;
    let states = async |database: &Database, all: &Registry| -> Vec<MigrationState> {
        database
            .status(all)
            .await
            .unwrap()
            .iter()
            .map(|row| row.state)
            .collect()
    };
    assert!(
        states(&database, &all)
            .await
            .iter()
            .all(|s| *s == MigrationState::Applied),
        "no checksum changed"
    );
    assert_eq!(fixture.history().await, count);
    let nothing = database.migrate(&all).await.unwrap();
    assert!(nothing.applied.is_empty());
    // One more, the newest batch undone, and it again.
    let more = all
        .clone()
        .with(create(&fixture, 20_260_201_000_001, "later"));
    assert_eq!(database.migrate(&more).await.unwrap().applied.len(), 1);
    let plan = database
        .migrator(more.clone())
        .await
        .unwrap()
        .validate()
        .unwrap();
    plan.plan_rollback(1).unwrap().execute().await.unwrap();
    assert_eq!(fixture.history().await, count);
    // Everything from the start, with the objects that version recorded.
    let plan = database
        .migrator(more.clone())
        .await
        .unwrap()
        .validate()
        .unwrap();
    plan.plan_fresh().await.unwrap().execute().await.unwrap();
    assert_eq!(fixture.history().await, count + 1);
    assert_eq!(fixture.user_objects().await, ["later", "notes", "users"]);
    assert!(
        states(&database, &more)
            .await
            .iter()
            .all(|s| *s == MigrationState::Applied)
    );
}

// M12: a file that ends its own transaction keeps what came before, and the
// failure says so instead of "nothing was kept".
async fn a_file_that_ends_its_transaction_is_told_so(fixture: Fixture) {
    if !fixture.sql() {
        return; // No SQL files.
    }
    let committed = "CREATE TABLE q1 (a INT);\nCOMMIT;\nCREATE TABLE q2 (a INT);\n";
    let bad = sql_file(
        20_260_101_000_001,
        "bad",
        &format!("{committed}SELECT * FROM nowhere;"),
        "SELECT 1;",
    );
    let error = migrate(&fixture, vec![bad.clone()]).await.unwrap_err();
    let text = error.explain().join("\n");
    assert!(text.contains("nowhere"), "{text}");
    assert!(!text.contains("Nothing of"), "{text}");
    assert!(text.contains("cargo db recover"), "{text}");
    assert_eq!(error.kind(), FailureKind::StepFailed);
    // PostgreSQL undoes what follows the COMMIT in the same text.
    let kept = fixture.user_objects().await;
    assert_eq!(kept[0], "q1", "{kept:?}");
    let blocked = migrate(&fixture, vec![bad]).await.unwrap_err();
    assert_eq!(blocked.kind(), FailureKind::RecoveryRequired);
    // Without a failure it is applied, and says that.
    let fixture = fixture.another().await;
    let good = sql_file(
        20_260_101_000_001,
        "good",
        committed,
        "DROP TABLE q1; DROP TABLE q2;",
    );
    let report = migrate(&fixture, vec![good]).await.unwrap();
    assert_eq!(report.applied.len(), 1);
    assert_eq!(fixture.history().await, 1);
    // And an ordinary failure still says that nothing was kept, truly.
    if matches!(fixture.backend, Backend::Sqlite | Backend::Postgres) {
        let fixture = fixture.another().await;
        let plain = sql_file(
            20_260_101_000_001,
            "plain",
            "CREATE TABLE q1 (a INT);\nSELECT * FROM nowhere;",
            "SELECT 1;",
        );
        let error = migrate(&fixture, vec![plain]).await.unwrap_err();
        assert!(
            error
                .explain()
                .join("\n")
                .contains("Nothing of `plain` was kept")
        );
        assert!(fixture.user_objects().await.is_empty());
    }
}

// M12: a first statement that may do something and then fail does not claim
// that nothing was kept.
async fn an_uncertain_failure_claims_nothing(fixture: Fixture) {
    let users = create(&fixture, 20_260_101_000_001, "users");
    let mut step = create(&fixture, 20_260_101_000_002, "step");
    step.meta.transaction = TransactionMode::Disabled;
    match fixture.backend {
        Backend::Postgres => {
            fixture.execute("CREATE PROCEDURE half() LANGUAGE plpgsql AS $$ BEGIN CREATE TABLE left_over (a int); COMMIT; PERFORM 1/0; END $$").await;
            step.up = vec![Operation::raw_sql("CALL half()")];
        }
        Backend::Mysql => {
            fixture.execute("CREATE PROCEDURE half() BEGIN CREATE TABLE left_over (a int); SELECT * FROM nowhere; END").await;
            step.up = vec![Operation::raw_sql("CALL half()")];
        }
        Backend::Sqlite => return, // One statement is always all or nothing.
        _ => {
            let mut schema = Schema::default();
            schema
                .update_documents(
                    "users",
                    migrater::Document::object(),
                    migrater::Document::object()
                        .with("$inc", migrater::Document::object().with("n", 1)),
                )
                .unwrap();
            step.up = schema.into_operations();
        }
    }
    migrate(&fixture, vec![users.clone()]).await.unwrap();
    if !fixture.sql() {
        let client = mongodb::Client::with_uri_str(&fixture.url).await.unwrap();
        client
            .default_database()
            .unwrap()
            .collection::<Document>("users")
            .insert_many([doc! { "n": 1 }, doc! { "n": "text" }])
            .await
            .unwrap();
        client.shutdown().await;
    }
    let error = migrate(&fixture, vec![users, step]).await.unwrap_err();
    let text = error.explain().join("\n");
    assert!(!text.contains("Nothing of"), "{text}");
    assert!(text.contains("may have left"), "{text}");
}

// M12 as reported: the build cleans up after itself, so the next run works.
#[tokio::test]
async fn postgres_a_failed_concurrent_build_leaves_no_index() {
    let Some(fixture) = fixture(Backend::Postgres, "postgres").await else {
        return;
    };
    let table = sql_file(
        20_260_101_000_001,
        "a",
        "CREATE TABLE q1 (a int); INSERT INTO q1 VALUES (1), (1);",
        "DROP TABLE q1;",
    );
    let index = sql_file(
        20_260_101_000_002,
        "c",
        "-- migrater: transaction = \"disabled\"\nCREATE UNIQUE INDEX CONCURRENTLY qi ON q1 (a);",
        "DROP INDEX qi;",
    );
    let invalid = async || -> Vec<String> {
        let mut conn = sqlx::PgConnection::connect(&fixture.url).await.unwrap();
        let names = sqlx::query_scalar(
            "SELECT indexrelid::regclass::text FROM pg_index WHERE NOT indisvalid",
        )
        .fetch_all(&mut conn)
        .await
        .unwrap();
        conn.close().await.unwrap();
        names
    };
    let error = migrate(&fixture, vec![table.clone(), index.clone()])
        .await
        .unwrap_err();
    let text = error.explain().join("\n");
    assert!(text.contains("could not create unique index"), "{text}");
    assert!(text.contains("Nothing of `c` was kept"), "{text}");
    assert!(invalid().await.is_empty(), "and that is true");
    fixture
        .execute("DELETE FROM q1 WHERE ctid = (SELECT min(ctid) FROM q1)")
        .await;
    migrate(&fixture, vec![table.clone(), index.clone()])
        .await
        .unwrap();
    assert!(invalid().await.is_empty());

    // One that an earlier version left is not ours to drop; it is named.
    let fixture = fixture.another().await;
    migrate(&fixture, vec![table.clone()]).await.unwrap();
    assert!(
        fixture
            .try_execute("CREATE UNIQUE INDEX CONCURRENTLY qi ON q1 (a)")
            .await
            .is_err()
    );
    let error = migrate(&fixture, vec![table, index]).await.unwrap_err();
    let text = error.explain().join("\n");
    assert!(
        text.contains("DROP INDEX CONCURRENTLY") && text.contains("qi"),
        "{text}"
    );
    assert!(!text.contains("Nothing of"), "{text}");
}

// M13: a live database is adopted by naming it. Without the name, with the
// name of another database or without --confirm it is refused.
async fn a_named_database_can_be_adopted_in_production(fixture: Fixture) {
    let all = registry(vec![create(&fixture, 20_260_101_000_001, "users")]);
    let version = Version::new(20_260_101_000_001).unwrap();
    fixture.unmanaged("users").await;
    let name = fixture
        .url
        .rsplit(['/', '\\'])
        .next()
        .unwrap()
        .split('?')
        .next()
        .unwrap()
        .to_owned();
    let adopt = async |confirmed: bool, named: Option<&str>| {
        Database::connect(
            fixture
                .config()
                .with_environment(Environment::Production, false),
        )
        .await
        .unwrap()
        .with_context(|mut context| {
            context.policy = context.policy.confirmed(confirmed);
            context
        })
        .adopt_database(&all, version, false, named)
        .await
    };
    for (confirmed, named) in [
        (true, None),
        (false, Some(name.as_str())),
        (true, Some("other")),
    ] {
        let refused = adopt(confirmed, named).await.unwrap_err();
        assert_eq!(refused.kind(), FailureKind::Refused, "{refused}");
    }
    let hint = adopt(true, None).await.unwrap_err().to_string();
    assert!(hint.contains("--database"), "{hint}");
    assert_eq!(fixture.history().await, 0, "nothing was written");
    assert_eq!(adopt(true, Some(&name)).await.unwrap().names, ["users"]);
    assert_eq!(fixture.history().await, 1);
}

// M14: an empty database is not adopted on a person's word, when the raw SQL
// says what it creates. What a later file drops or renames is not missed.
async fn an_empty_database_is_not_adopted(fixture: Fixture) {
    if !fixture.sql() {
        return; // No SQL files; collections are checked already.
    }
    let make = |version, name, up: &str| sql_file(version, name, up, "SELECT 1;");
    let one = "CREATE TABLE q1 (a INT);\nCREATE TABLE old (a INT);\nCREATE TABLE gone (a INT);\n";
    let two =
        "INSERT INTO q1 VALUES (1);\nDROP TABLE gone;\nALTER TABLE old RENAME TO fresh_name;\n";
    let all = registry(vec![
        make(20_260_101_000_001, "one", one),
        make(20_260_101_000_002, "two", two),
    ]);
    let version = Version::new(20_260_101_000_002).unwrap();
    let database = fixture.database().await;
    for word in [true, false] {
        let error = database.adopt(&all, version, word).await.unwrap_err();
        let text = error.to_string();
        assert!(text.contains("table q1"), "{text}");
        assert!(!text.contains("gone") && !text.contains("old"), "{text}");
    }
    assert_eq!(fixture.history().await, 0);
    fixture.execute("CREATE TABLE q1 (a INT)").await;
    let adopted = database.adopt(&all, version, true).await.unwrap();
    assert_eq!(adopted.unverified, ["one", "two"]);
}

// M16: a file that begins or ends a transaction itself is warned about.
async fn transaction_control_in_a_file_is_warned_about(fixture: Fixture) {
    if !fixture.sql() {
        return; // No SQL files.
    }
    let database = fixture.database().await;
    let up = "CREATE TABLE q1 (a INT);\n-- why: COMMIT\nCOMMIT;\nCREATE TABLE q2 (a INT);";
    let file = sql_file(20_260_101_000_001, "c", up, "SELECT 'COMMIT';");
    let warnings = database.warnings(&registry(vec![file])).unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].starts_with("`c` (up, line 3): COMMIT"),
        "{warnings:?}"
    );
}

// M6: the error's own text, as a program logs it, starts with the migration
// that failed and the reason, not with what succeeded.
async fn the_text_of_a_failure_starts_with_the_reason(fixture: Fixture) {
    let error = migrate(
        &fixture,
        vec![
            create(&fixture, 20_260_101_000_001, "users"),
            broken(&fixture, 20_260_101_000_002),
        ],
    )
    .await
    .unwrap_err();
    let text = error.to_string();
    assert!(text.starts_with("`broken` failed: "), "{text}");
    // SQLite runs all pending migrations in one transaction: none is kept.
    let kept = matches!(error, Error::Partial { .. });
    assert_eq!(kept, fixture.backend != Backend::Sqlite, "{text}");
    assert_eq!(text.ends_with("Kept from this run: users"), kept, "{text}");
    let reason = error.explain()[0].clone();
    assert!(text.starts_with(&reason), "{text} / {reason}");
    assert_eq!(text.matches(&reason).count(), 1, "said once: {text}");
}

/// A migration outside a transaction that fails at its first or second
/// statement, on a database where `users` exists.
fn stops_at(fixture: &Fixture, statement: usize) -> FileMigration {
    let mut whole = if statement == 1 {
        journaled(fixture, &["users"])
    } else {
        journaled(fixture, &["first", "users"])
    };
    if !fixture.sql() {
        // Creating a collection that exists succeeds, so something else fails.
        let mut schema = Schema::default();
        schema
            .update_documents(
                "users",
                migrater::Document::object(),
                migrater::Document::object().with("$nosuch", migrater::Document::object()),
            )
            .unwrap();
        whole.up.truncate(statement - 1);
        whole.up.append(&mut schema.into_operations());
    }
    whole
}

// M17: a `migrate` that failed at its first statement changed nothing, so it
// does not stand in the way of a baseline.
async fn a_failed_first_migrate_does_not_block_a_baseline(fixture: Fixture) {
    fixture.unmanaged("users").await;
    let all = registry(vec![stops_at(&fixture, 1)]);
    let version = Version::new(20_260_101_000_001).unwrap();
    let database = fixture.database().await;
    for _ in 0..2 {
        database.migrate(&all).await.unwrap_err();
    }
    assert_eq!(fixture.history().await, 0);
    database.adopt(&all, version, true).await.unwrap();
    assert_eq!(fixture.history().await, 1);
    assert!(database.migrate(&all).await.unwrap().applied.is_empty());
    let again = database.adopt(&all, version, true).await.unwrap_err();
    assert!(
        again.to_string().contains("history is not empty"),
        "{again}"
    );
}

// M17, the other side: a half-finished step still blocks, and the refusal
// names it and the way out.
async fn a_half_finished_step_still_blocks_a_baseline(fixture: Fixture) {
    fixture.unmanaged("users").await;
    let half = stops_at(&fixture, 2);
    let name = half.meta.name.clone();
    let all = registry(vec![half]);
    let version = Version::new(20_260_101_000_001).unwrap();
    let database = fixture.database().await;
    database.migrate(&all).await.unwrap_err();
    let refused = database.adopt(&all, version, true).await.unwrap_err();
    assert_eq!(refused.kind(), FailureKind::RecoveryRequired);
    let text = refused.to_string();
    assert!(
        text.contains(&name) && text.contains("statement 2"),
        "{text}"
    );
    assert_eq!(fixture.history().await, 0);
    database
        .recover(&all, RecoverAction::MarkRolledBack)
        .await
        .unwrap();
    database.adopt(&all, version, true).await.unwrap();
    assert_eq!(fixture.history().await, 1);
}

/// Checks that a baseline is refused, writes nothing, and works once the
/// step is resolved.
async fn blocks_until_recovered(fixture: &Fixture, all: &Registry, version: u64) {
    let version = Version::new(version).unwrap();
    let database = fixture.database().await;
    let again = database.migrate(all).await.unwrap_err();
    assert_eq!(again.kind(), FailureKind::RecoveryRequired, "{again}");
    let refused = database.adopt(all, version, true).await.unwrap_err();
    assert_eq!(refused.kind(), FailureKind::RecoveryRequired, "{refused}");
    assert_eq!(fixture.history().await, 0);
    database
        .recover(all, RecoverAction::MarkRolledBack)
        .await
        .unwrap();
    database.adopt(all, version, true).await.unwrap();
}

// M20: a first statement that fails half-way is not "nothing happened". It
// blocks the next run and a baseline until a person has looked.
async fn a_first_statement_that_may_be_half_done_blocks(fixture: Fixture) {
    let mut step = create(&fixture, 20_260_101_000_001, "step");
    step.meta.transaction = TransactionMode::Disabled;
    match fixture.backend {
        Backend::Postgres => {
            fixture
                .execute("CREATE PROCEDURE half() LANGUAGE plpgsql AS $$ BEGIN CREATE TABLE left_over (a int); COMMIT; PERFORM 1/0; END $$")
                .await;
            step.up = vec![Operation::raw_sql("CALL half()")];
        }
        Backend::Mysql => {
            fixture
                .execute("CREATE PROCEDURE half() BEGIN CREATE TABLE left_over (a int); SELECT * FROM nowhere; END")
                .await;
            step.up = vec![Operation::raw_sql("CALL half()")];
        }
        Backend::Sqlite => return, // One statement is always all or nothing.
        _ => {
            let mut schema = Schema::default();
            schema
                .update_documents(
                    "users",
                    migrater::Document::object(),
                    migrater::Document::object()
                        .with("$inc", migrater::Document::object().with("n", 1)),
                )
                .unwrap();
            step.up = schema.into_operations();
            let client = mongodb::Client::with_uri_str(&fixture.url).await.unwrap();
            client
                .default_database()
                .unwrap()
                .collection::<Document>("users")
                .insert_many([doc! { "n": 1 }, doc! { "n": "text" }])
                .await
                .unwrap();
            client.shutdown().await;
        }
    }
    let all = registry(vec![step]);
    let database = fixture.database().await;
    database.migrate(&all).await.unwrap_err();
    blocks_until_recovered(&fixture, &all, 20_260_101_000_001).await;
}

// M17: a process killed before or after its first statement blocks a
// baseline on every database.
async fn a_killed_run_still_blocks_a_baseline(fixture: Fixture) {
    for point in [
        crash::FaultPoint::BeforeStatement(1),
        crash::FaultPoint::AfterStatement(1),
    ] {
        let fixture = fixture.another().await;
        crash_at(&fixture, point);
        for name in TWO {
            if !fixture.user_objects().await.contains(&name.to_owned()) {
                fixture.unmanaged(name).await;
            }
        }
        let all = registry(vec![journaled(&fixture, &TWO)]);
        blocks_until_recovered(&fixture, &all, 20_260_101_000_001).await;
    }
}

// M18: the status says at which statement a migration stopped, and how many
// before it are kept; but not for a file that runs whole.
async fn the_status_says_where_a_migration_stopped(fixture: Fixture) {
    fixture.unmanaged("users").await;
    let all = registry(vec![stops_at(&fixture, 2)]);
    let database = fixture.database().await;
    database.migrate(&all).await.unwrap_err();
    let rows = database.status_with_steps(&all).await.unwrap();
    assert_eq!(rows[0].0.state, MigrationState::Failed);
    let stopped = rows[0].1.unwrap();
    assert_eq!((stopped.statement, stopped.kept), (2, 1));
    assert!(stopped.failed);
    assert_eq!(
        stopped.to_string(),
        "statement 2 failed; 1 statement before it is kept"
    );
    if !matches!(fixture.backend, Backend::Postgres | Backend::Sqlite) {
        return;
    }
    let fixture = fixture.another().await;
    let all = registry(vec![sql_file(
        20_260_101_000_001,
        "c",
        "CREATE TABLE q1 (a INT);\nCOMMIT;\nSELECT * FROM nowhere;",
        "SELECT 1;",
    )]);
    let database = fixture.database().await;
    database.migrate(&all).await.unwrap_err();
    let rows = database.status_with_steps(&all).await.unwrap();
    assert_eq!(rows[0].0.state, MigrationState::Interrupted);
    assert_eq!(rows[0].1, None, "nobody knows the statement");
}

/// An error and everything that caused it, one line each.
fn chain(error: &Error) -> String {
    let mut text = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        text += &format!("\n{cause}");
        source = cause.source();
    }
    text
}

// M1: PostgreSQL also sends the line of its own source file, and MySQL
// counts from the start of one statement. Only the line in the migration
// helps, so an error names that one or none.
async fn a_database_error_names_the_line_of_the_file(fixture: Fixture) {
    if !fixture.sql() {
        return; // MongoDB runs commands, not a file of SQL.
    }
    let file = |sql: &str, transaction| {
        let mut migration =
            migrater::parse_sql_pair(20_260_101_000_001, "bad", sql, Some("SELECT 1;")).unwrap();
        migration.meta.transaction = transaction;
        migration
    };
    for transaction in [TransactionMode::Preferred, TransactionMode::Disabled] {
        let fixture = fixture.another().await;
        // `é` is two bytes: PostgreSQL counts characters.
        let syntax = "-- é\nSELECT 1;\nSELECT 1;\n\n-- five\nCREATE\n  TABEL x();\n";
        let error = migrate(&fixture, vec![file(syntax, transaction)])
            .await
            .unwrap_err();
        let text = chain(&error);
        assert!(text.contains("TABEL"), "{text}");
        if fixture.backend == Backend::Sqlite {
            assert!(!text.contains("at line"), "{text}");
        } else {
            // No other line anywhere, and said once in the error's own text.
            let lines = text.matches("at line").count();
            assert_eq!(text.matches("at line 7").count(), lines, "{text}");
            assert_eq!(error.to_string().matches("at line 7").count(), 1, "{text}");
        }
    }
    // Nothing in the file to point at.
    let fixture = fixture.another().await;
    let twice = "CREATE TABLE a (id INT);\nCREATE TABLE a (id INT);\n";
    let error = migrate(&fixture, vec![file(twice, TransactionMode::Preferred)])
        .await
        .unwrap_err();
    assert!(!chain(&error).contains("at line"), "{}", chain(&error));
}

// Item 29: an observer sees the run and cannot change it, even by failing.
async fn an_observer_cannot_change_the_outcome(fixture: Fixture) {
    let quiet = migrate(&fixture, vec![journaled(&fixture, &TWO)])
        .await
        .unwrap();
    let other = fixture.another().await;
    let loud = observed(&other, vec![journaled(&other, &TWO)], |_| {
        std::panic::resume_unwind(Box::new("an observer bug"))
    })
    .await
    .unwrap();
    assert_eq!(loud.applied, quiet.applied);
    assert_eq!(loud.batch, quiet.batch);
    applied_once(&other, &TWO).await;
}

/// Cancels the run as soon as its first step starts.
struct CancelOnStart(migrater::CancelToken);

impl MigrationObserver for CancelOnStart {
    fn event(&self, event: &Event<'_>) {
        if matches!(event, Event::StepStarted { .. }) {
            self.0.cancel();
        }
    }
}

// D20, items 12 and 15: a cancel stops at the next safe point; nothing of a
// transactional step remains, and the lock is free immediately.
async fn cancellation_stops_at_a_safe_point_and_frees_the_lock(fixture: Fixture) {
    let migrations = vec![
        create(&fixture, 20_260_101_000_001, "users"),
        create(&fixture, 20_260_101_000_002, "posts"),
    ];
    let cancel = migrater::CancelToken::default();
    let observer = Arc::new(CancelOnStart(cancel.clone()));
    let database = fixture.database().await.with_context(move |mut context| {
        context.cancel = cancel;
        context.with_observer(observer)
    });
    let error = database
        .migrator(registry(migrations.clone()))
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan()
        .unwrap()
        .execute()
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::Cancelled | Error::Partial { .. }),
        "{error}"
    );
    if fixture.backend == Backend::Sqlite || fixture.backend == Backend::Postgres {
        assert!(
            fixture.user_objects().await.is_empty(),
            "a cancelled transaction leaves nothing"
        );
    }
    let rows = fixture
        .database()
        .await
        .status(&registry(migrations.clone()))
        .await
        .unwrap();
    if rows.iter().all(|row| row.state == MigrationState::Pending) {
        // It waits 2 seconds at most, and a lock that is not released lasts
        // a minute, so succeeding proves that it was free.
        migrate(&fixture, migrations).await.unwrap();
    } else {
        assert!(
            rows.iter().any(|row| row.state == MigrationState::Failed
                || row.state == MigrationState::Interrupted),
            "{rows:?}"
        );
    }
}

// D18, item 16: three batches, the last two undone in recorded order; a
// down side that fails changes nothing.
async fn rollback_spans_batches_and_a_failing_down_changes_nothing(fixture: Fixture) {
    let a = create(&fixture, 20_260_101_000_001, "a_table");
    let b = create(&fixture, 20_260_101_000_002, "b_table");
    let c = create(&fixture, 20_260_101_000_003, "c_table");
    migrate(&fixture, vec![a.clone()]).await.unwrap();
    migrate(&fixture, vec![a.clone(), b.clone()]).await.unwrap();
    migrate(&fixture, vec![a.clone(), b.clone(), c.clone()])
        .await
        .unwrap();
    let all = || registry(vec![a.clone(), b.clone(), c.clone()]);
    let database = fixture.database().await;
    let too_many = database
        .migrator(all())
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan_rollback(4);
    assert!(matches!(
        too_many,
        Err(Error::TooManySteps {
            requested: 4,
            available: 3
        })
    ));
    let report = database
        .migrator(all())
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan_rollback(2)
        .unwrap()
        .execute()
        .await
        .unwrap();
    let names: Vec<&str> = report.steps.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["c_table", "b_table"]);
    assert_eq!(fixture.user_objects().await, ["a_table"]);
    if fixture.sql() {
        // Applied with this down side, so the checksum matches; it fails.
        let mut failing = create(&fixture, 20_260_101_000_004, "d_table");
        failing
            .down
            .insert(0, Operation::raw_sql("DELETE FROM nowhere"));
        migrate(&fixture, vec![a.clone(), failing.clone()])
            .await
            .unwrap();
        let error = database
            .migrator(registry(vec![a.clone(), failing]))
            .await
            .unwrap()
            .validate()
            .unwrap()
            .plan_rollback(1)
            .unwrap()
            .execute()
            .await
            .unwrap_err();
        assert!(
            matches!(
                error.kind(),
                FailureKind::TransactionAborted | FailureKind::StepFailed
            ),
            "{error}"
        );
        assert!(
            fixture.user_objects().await.contains(&"d_table".to_owned()),
            "the failed down left d_table in place"
        );
    }
}

// D17, item 17: a fresh whose replay fails leaves the data as it was,
// where the backend can run the reset in one transaction (SQLite).
#[tokio::test]
async fn sqlite_a_failed_fresh_keeps_the_data() {
    let fixture = fixture(Backend::Sqlite, "sqlite").await.unwrap();
    let users = create(&fixture, 20_260_101_000_001, "users");
    migrate(&fixture, vec![users.clone()]).await.unwrap();
    fixture
        .execute("INSERT INTO users (id) VALUES (41), (42)")
        .await;
    let mut replay = users.clone();
    replay
        .up
        .push(Operation::raw_sql("INSERT INTO nowhere VALUES (1)"));
    // The edited definition is refused before any write...
    let database = fixture.database().await;
    let edited = database
        .migrator(registry(vec![replay]))
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan_fresh()
        .await;
    assert!(matches!(edited, Err(Error::Edited(_))));
    // ...and a replay that fails rolls the whole reset back.
    let broken = broken(&fixture, 20_260_101_000_002);
    let error = database
        .migrator(registry(vec![users, broken]))
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan_fresh()
        .await
        .unwrap()
        .execute()
        .await
        .unwrap_err();
    assert_eq!(error.kind(), FailureKind::TransactionAborted, "{error}");
    let mut conn = sqlx::SqliteConnection::connect(&format!("sqlite://{}", fixture.url))
        .await
        .unwrap();
    let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    assert_eq!(kept, 2, "the reset was rolled back with the failed replay");
    assert_eq!(fixture.history().await, 1);
}

// Item 21: SQL operations and required transactions are refused on
// MongoDB at validation, before any write.
#[tokio::test]
async fn mongodb_refuses_sql_and_required_transactions_before_writing() {
    let Some(fixture) = fixture(Backend::Mongodb, "mongodb").await else {
        return;
    };
    let sql = FileMigration {
        meta: migrater::MigrationMeta::new(
            Version::new(20_260_101_000_001).unwrap(),
            "sql_on_mongo",
        ),
        up: vec![Operation::raw_sql("CREATE TABLE t (id INT)")],
        down: vec![Operation::raw_sql("DROP TABLE t")],
    };
    let error = migrate(&fixture, vec![sql]).await.unwrap_err();
    assert!(
        matches!(
            error,
            Error::Unsupported {
                backend: Backend::Mongodb,
                ..
            }
        ),
        "{error}"
    );
    let mut required = create(&fixture, 20_260_101_000_002, "users");
    required.meta.transaction = TransactionMode::Required;
    let error = migrate(&fixture, vec![required]).await.unwrap_err();
    assert!(
        matches!(error, Error::TransactionRequired { .. }),
        "{error}"
    );
    assert!(fixture.objects().await.is_empty(), "nothing was written");
}

// Item 28: a document seeder inserts rows once, and again when asked.
#[tokio::test]
async fn mongodb_document_seeders_run_once() {
    use migrater::SeedRegistry;
    let Some(fixture) = fixture(Backend::Mongodb, "mongodb").await else {
        return;
    };
    let users = registry(vec![create(&fixture, 20_260_101_000_001, "users")]);
    let plan = fixture
        .database()
        .await
        .migrator(users.clone())
        .await
        .unwrap();
    plan.validate()
        .unwrap()
        .plan()
        .unwrap()
        .execute()
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("demo.toml"),
        "format = 1\nname = \"demo\"\ntable = \"users\"\nrows = [{ email = \"a@example.com\" }]\n",
    )
    .unwrap();
    let seeds: SeedRegistry = migrater::discover_seeders(dir.path()).unwrap();
    let database = fixture.database().await;
    let mut options = migrater::SeedOptions::default();
    let first = database.seed(&users, &seeds, &options).await.unwrap();
    assert_eq!(first.seeded, ["demo"]);
    let second = database.seed(&users, &seeds, &options).await.unwrap();
    assert_eq!((second.seeded.len(), second.skipped.len()), (0, 1));
    options.rerun = true;
    database.seed(&users, &seeds, &options).await.unwrap();
    let client = mongodb::Client::with_uri_str(&fixture.url).await.unwrap();
    let count = client
        .default_database()
        .unwrap()
        .collection::<Document>("users")
        .count_documents(doc! { "email": "a@example.com" })
        .await
        .unwrap();
    client.shutdown().await;
    assert_eq!(count, 2, "once, then the deliberate rerun");
}

macro_rules! suite {
    ($module:ident, $backend:expr, $service:literal) => {
        mod $module {
            use super::*;

            macro_rules! case {
                ($name:ident) => {
                    #[tokio::test]
                    async fn $name() {
                        if let Some(fixture) = fixture($backend, $service).await {
                            super::$name(fixture).await;
                        }
                    }
                };
            }

            case!(reads_create_nothing);
            case!(the_session_is_closed_before_reporting);
            case!(competing_runners_apply_once);
            case!(runs_at_once_all_succeed);
            case!(the_lock_is_free_after_a_failure);
            case!(fresh_drops_only_managed_objects);
            case!(rollback_refuses_unsafe_plans);
            case!(failures_are_classified);
            case!(an_interrupted_statement_blocks_until_recover);
            case!(a_crash_before_the_statement_is_resumed);
            case!(a_crash_outside_the_journal_needs_no_recovery);
            case!(a_lost_connection_is_an_ambiguous_outcome);
            case!(an_unreachable_server_is_a_database_error);
            case!(a_named_step_can_be_marked_in_production);
            case!(baseline_takes_a_persons_word_only_for_what_it_cannot_check);
            case!(a_statement_that_needs_no_transaction_is_warned_about);
            case!(a_database_of_0_1_0_keeps_working);
            case!(a_database_of_0_1_1_keeps_working);
            case!(a_database_of_0_1_2_keeps_working);
            case!(a_file_that_ends_its_transaction_is_told_so);
            case!(an_uncertain_failure_claims_nothing);
            case!(a_named_database_can_be_adopted_in_production);
            case!(an_empty_database_is_not_adopted);
            case!(transaction_control_in_a_file_is_warned_about);
            case!(the_text_of_a_failure_starts_with_the_reason);
            case!(a_failed_first_migrate_does_not_block_a_baseline);
            case!(a_half_finished_step_still_blocks_a_baseline);
            case!(the_status_says_where_a_migration_stopped);
            case!(a_first_statement_that_may_be_half_done_blocks);
            case!(a_killed_run_still_blocks_a_baseline);
            case!(a_failed_resume_can_be_resumed);
            case!(a_fresh_killed_anywhere_never_disagrees);
            case!(a_fresh_stopped_anywhere_never_disagrees);
            case!(a_fresh_that_cannot_run_twice_is_refused);
            case!(a_failed_fresh_changes_nothing_in_one_transaction);
            case!(an_interrupted_fresh_is_finished_by_the_next);
            case!(one_handle_runs_many_times);
            case!(column_references_are_enforced);
            case!(a_database_error_names_the_line_of_the_file);
            case!(an_observer_cannot_change_the_outcome);
            case!(cancellation_stops_at_a_safe_point_and_frees_the_lock);
            case!(rollback_spans_batches_and_a_failing_down_changes_nothing);
        }
    };
}

suite!(sqlite, Backend::Sqlite, "sqlite");
suite!(postgres, Backend::Postgres, "postgres");
suite!(mysql, Backend::Mysql, "mysql");
suite!(mongodb_replica_set, Backend::Mongodb, "mongodb");
suite!(mongodb_standalone, Backend::Mongodb, "mongodb_standalone");

#[test]
fn cases_cover_the_contract() {
    let source = include_str!("services.rs");
    for name in contract::names() {
        assert!(
            source.contains(&format!("case!({name});")),
            "no case for {name}"
        );
    }
}

// D8: a waiter polls, so it never deadlocks with the holder's concurrent
// index build.
#[tokio::test]
async fn postgres_concurrent_index_with_a_waiting_runner() {
    let Some(fixture) = fixture(Backend::Postgres, "postgres").await else {
        return;
    };
    migrate(
        &fixture,
        vec![create(&fixture, 20_260_101_000_001, "users")],
    )
    .await
    .unwrap();
    fixture
        .execute("INSERT INTO users SELECT FROM generate_series(1, 200000)")
        .await;
    let mut index = Schema::default();
    index
        .create_index("users_id_idx", "users", &["id"], |i| {
            i.concurrently();
        })
        .unwrap();
    let mut drop = Schema::default();
    drop.drop_index_concurrently("users", "users_id_idx")
        .unwrap();
    let build = FileMigration {
        meta: migrater::MigrationMeta::new(
            Version::new(20_260_101_000_002).unwrap(),
            "users_id_idx",
        ),
        up: index.into_operations(),
        down: drop.into_operations(),
    };
    let all = vec![create(&fixture, 20_260_101_000_001, "users"), build];
    let holder = fixture
        .database()
        .await
        .migrator(registry(all.clone()))
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan()
        .unwrap();
    let mut waiting = fixture.config();
    waiting.connection.lock_wait = Duration::from_secs(60);
    let waiter = Database::connect(waiting)
        .await
        .unwrap()
        .migrator(registry(all))
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan()
        .unwrap();
    let (held, waited) = tokio::time::timeout(Duration::from_secs(120), async {
        tokio::join!(holder.execute(), async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            waiter.execute().await
        })
    })
    .await
    .expect("no deadlock");
    held.unwrap();
    assert_eq!(waited.unwrap_err().kind(), FailureKind::Contention);
    let mut conn = sqlx::PgConnection::connect(&fixture.url).await.unwrap();
    let valid: bool = sqlx::query_scalar(
        "SELECT indisvalid FROM pg_index WHERE indexrelid = 'users_id_idx'::regclass",
    )
    .fetch_one(&mut conn)
    .await
    .unwrap();
    assert!(valid);
    conn.close().await.unwrap();
}

// D15: an expired lease is taken over with a new token; a live one makes
// the run wait and then give up with nothing written.
async fn lease(fixture: Fixture) {
    let client = mongodb::Client::with_uri_str(&fixture.url).await.unwrap();
    let db = client.default_database().unwrap();
    let leases = db.collection::<Document>("_migrater_lock");
    let past = DateTime::from_millis(DateTime::now().timestamp_millis() - 60_000);
    leases
        .insert_one(
            doc! { "_id": &fixture.project, "owner": "ghost", "token": 5_i64, "expires_at": past },
        )
        .await
        .unwrap();
    migrate(
        &fixture,
        vec![create(&fixture, 20_260_101_000_001, "users")],
    )
    .await
    .unwrap();
    let journal = db
        .collection::<Document>("_migrater_journal")
        .find_one(doc! { "project": &fixture.project })
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        journal.get("token"),
        Some(&Bson::Int64(6)),
        "the takeover bumped the fencing token"
    );
    assert!(
        leases
            .find_one(doc! { "_id": &fixture.project })
            .await
            .unwrap()
            .is_none(),
        "released after the run"
    );
    let future = DateTime::from_millis(DateTime::now().timestamp_millis() + 600_000);
    leases.insert_one(doc! { "_id": &fixture.project, "owner": "ghost", "token": 9_i64, "expires_at": future }).await.unwrap();
    let contended = migrate(
        &fixture,
        vec![
            create(&fixture, 20_260_101_000_001, "users"),
            create(&fixture, 20_260_101_000_002, "posts"),
        ],
    )
    .await
    .unwrap_err();
    assert_eq!(contended.kind(), FailureKind::Contention);
    assert_eq!(fixture.history().await, 1);
    client.shutdown().await;
}

#[tokio::test]
async fn mongodb_lease_takeover_and_contention() {
    if let Some(fixture) = fixture(Backend::Mongodb, "mongodb").await {
        lease(fixture).await;
    }
}

#[tokio::test]
async fn mongodb_standalone_lease_takeover_and_contention() {
    if let Some(fixture) = fixture(Backend::Mongodb, "mongodb_standalone").await {
        lease(fixture).await;
    }
}
