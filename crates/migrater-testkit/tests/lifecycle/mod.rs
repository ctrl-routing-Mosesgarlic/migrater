//! Narrow SQLite reference cases for the Forge fixtures. This is a test oracle, not a CLI.
use super::*;
use migrater_testkit::permits_destructive_write;
use sha2::{Digest, Sha256};
use sqlx::{
    AssertSqlSafe, ConnectOptions, Connection, SqliteConnection, sqlite::SqliteConnectOptions,
};
use std::{collections::BTreeSet, io::Write};
use tempfile::tempdir;
const UP: &str = include_str!("../../../../contracts/history/sqlite/0001_bookkeeping.up.sql");
const DOWN: &str = include_str!("../../../../contracts/history/sqlite/0001_bookkeeping.down.sql");
pub(super) async fn connect(path: &Path) -> sqlx::Result<SqliteConnection> {
    SqliteConnectOptions::new()
        .filename(path)
        .foreign_keys(true)
        .create_if_missing(true)
        .connect()
        .await
}
fn forge() -> PathBuf {
    root().join("fixtures/java-forge")
}
fn cases() -> Result<Value> {
    read_toml(root().join("fixtures/regressions/lifecycle.toml"))
}
fn expected() -> Result<Value> {
    read_toml(forge().join("expected.toml"))
}

#[derive(Clone)]
struct Fixture {
    version: i64,
    name: String,
    dependencies: Vec<String>,
    table: String,
    create: String,
    drop: String,
    checksum: String,
    down_checksum: String,
}
fn digest(input: &Value) -> String {
    let hex: String = Sha256::digest(input.to_string().as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("sha256:v1:{hex}")
}
fn filename(version: i64, name: &str) -> String {
    format!("{version}_{name}.toml")
}

fn valid_version(v: i64) -> bool {
    let year = v / 10_000_000_000;
    let month = v / 100_000_000 % 100;
    let day = v / 1_000_000 % 100;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return false,
    };
    (1970..=9999).contains(&year)
        && (1..=days).contains(&day)
        && v / 10000 % 100 < 24
        && v / 100 % 100 < 60
        && v % 100 < 60
}

#[derive(serde::Deserialize)]
struct Metadata {
    version: i64,
    name: String,
    #[serde(default)]
    depends_on: Vec<String>,
}

// The input is restricted to the translated test documents, never an application directory.
fn discover(dir: &Path) -> Result<Vec<Fixture>> {
    let mut names = BTreeSet::new();
    let mut versions = BTreeSet::new();
    let mut out = Vec::new();
    for file in fs::read_dir(dir)? {
        let path = file?.path();
        if path.extension().is_none_or(|x| x != "toml") {
            continue;
        }
        let m = read_toml(&path)?;
        validate("migration-file", &m)?;
        let Metadata {
            version,
            name,
            depends_on,
        } = serde_json::from_value(m.clone())?;
        if !valid_version(version) {
            return Err("invalid timestamp".into());
        }
        if path.file_name().and_then(|f| f.to_str()) != Some(filename(version, &name).as_str()) {
            return Err("identity mismatch".into());
        }
        if !names.insert(name.to_owned()) || !versions.insert(version) {
            return Err("duplicate identity".into());
        }
        if m["draft"] == true {
            continue;
        }
        let op = &m["up"][0];
        let table = op["table"].as_str().ok_or("missing table")?;
        if op["op"] != "create_table"
            || m["up"].as_array().is_none_or(|a| a.len() != 1)
            || m["down"] != json!([{"op":"drop_table","table":table}])
        {
            return Err("unexpected fixture operations".into());
        }
        let mut columns = Vec::new();
        for col in op["columns"].as_array().ok_or("missing columns")? {
            let key = col["name"].as_str().ok_or("missing name")?;
            let ty = match col["type"].as_str() {
                Some("id") => "INTEGER PRIMARY KEY AUTOINCREMENT",
                Some("big_integer") => "INTEGER",
                Some("string") => "TEXT",
                _ => return Err("unexpected fixture type".into()),
            };
            let mut ddl = format!("\"{key}\" {ty}");
            if col["required"] == true {
                ddl.push_str(" NOT NULL");
            }
            if col["unique"] == true {
                ddl.push_str(" UNIQUE");
            }
            if let Some(reference) = col["references"].as_str() {
                let (target, column) = reference.split_once('.').ok_or("invalid reference")?;
                ddl.push_str(&format!(" REFERENCES \"{target}\"(\"{column}\")"));
            }
            columns.push(ddl);
        }
        if op["timestamps"] == true {
            for field in ["created_at", "updated_at"] {
                columns.push(format!("{field} TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP"));
            }
        }
        out.push(Fixture {
            version,
            name,
            dependencies: depends_on,
            table: table.into(),
            create: format!("CREATE TABLE \"{table}\" ({})", columns.join(", ")),
            drop: format!("DROP TABLE \"{table}\""),
            checksum: digest(&m),
            down_checksum: digest(&m["down"]),
        });
    }
    out.sort_by_key(|m| m.version);
    for m in &out {
        for dep in &m.dependencies {
            if !out
                .iter()
                .any(|candidate| candidate.name == *dep || candidate.version.to_string() == *dep)
            {
                return Err("missing or draft dependency".into());
            }
        }
    }
    Ok(out)
}

#[test]
fn generation_and_discovery_share_one_path_and_identity() -> Result {
    let config = super::formats::project_path(&forge().join("migrater.toml"))?;
    let dir = tempdir()?;
    let dest = dir.path().join(config.strip_prefix(forge())?);
    fs::create_dir(&dest)?;
    let source = discover(&config)?;
    for m in &source {
        let file = filename(m.version, &m.name);
        let path = dest.join(&file);
        fs::File::create_new(&path)?.write_all(&fs::read(config.join(&file))?)?;
        assert_eq!(
            fs::File::create_new(&path).unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
    }
    let expected = expected()?;
    let loaded = discover(&dest)?;
    let names: Vec<_> = loaded.iter().map(|m| &m.name).collect();
    assert_eq!(json!(names), expected["order"]);
    assert_eq!(
        json!(names.iter().rev().collect::<Vec<_>>()),
        expected["reverse"]
    );
    for m in &loaded {
        let data = read_toml(dest.join(filename(m.version, &m.name)))?;
        assert_eq!(data["depends_on"], expected["dependencies"][&m.name]);
    }
    let bad = dest.join(filename(source[0].version, "duplicate"));
    fs::write(
        &bad,
        format!(
            "format=1\nname='duplicate'\nversion={}\ndraft=true\nup=[]\ndown=[]",
            source[0].version
        ),
    )?;
    assert!(discover(&dest).is_err());
    Ok(())
}
#[test]
fn drafts_validate_identity_and_cannot_satisfy_dependencies() -> Result {
    let dir = tempdir()?;
    let path = dir.path();
    let old = observations()?;
    assert_eq!(old["discovery"]["sql_matches"], 0);
    assert_eq!(old["discovery"]["nosql_accepted"], false);
    for (version, name, backend) in [
        (20240229235959_i64, "create_users", "sqlite"),
        (20240301000000, "create_users_collection", "mongodb"),
    ] {
        fs::write(
            path.join(filename(version, name)),
            format!(
                "format=1\nname='{name}'\nversion={version}\nbackends=['{backend}']\ndraft=true\nup=[]\ndown=[]"
            ),
        )?;
    }
    assert!(discover(path)?.is_empty());
    for (v, name, error) in [
        (20230229010101_i64, "other", "invalid timestamp"),
        (20240229240000, "other", "invalid timestamp"),
        (20240228000000, "create_users", "duplicate identity"),
    ] {
        let file = path.join(filename(v, name));
        fs::write(
            &file,
            format!("format=1\nname='{name}'\nversion={v}\ndraft=true\nup=[]\ndown=[]"),
        )?;
        assert_eq!(
            discover(path)
                .err()
                .ok_or("accepted invalid draft")?
                .to_string(),
            error
        );
        fs::remove_file(file)?;
    }
    let posts = filename(20251201005900, "create_posts");
    fs::copy(forge().join("migrations").join(&posts), path.join(&posts))?;
    assert_eq!(
        discover(path)
            .err()
            .ok_or("accepted draft dependency")?
            .to_string(),
        "missing or draft dependency"
    );
    fs::rename(
        path.join(posts),
        path.join(filename(20251201005900, "wrong")),
    )?;
    assert_eq!(
        discover(path)
            .err()
            .ok_or("accepted wrong filename")?
            .to_string(),
        "identity mismatch"
    );
    Ok(())
}

async fn status(db: &mut SqliteConnection) -> sqlx::Result<Vec<(i64, String, i64)>> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='_migrater_history')",
    )
    .fetch_one(&mut *db)
    .await?;
    if !exists {
        return Ok(vec![]);
    }
    sqlx::query_as("SELECT version,checksum,batch FROM _migrater_history WHERE project='forge' ORDER BY ordinal").fetch_all(db).await
}
async fn event(
    db: &mut SqliteConnection,
    m: &Fixture,
    phase: &str,
    run: &str,
    direction: &str,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO _migrater_journal(project,run_id,version,direction,step,phase,result)
       VALUES('forge',?1,?2,?3,1,?4,CASE WHEN ?4='outcome' THEN 'ok' END)",
    )
    .bind(run)
    .bind(m.version)
    .bind(direction)
    .bind(phase)
    .execute(db)
    .await?;
    Ok(())
}
async fn install(
    db: &mut SqliteConnection,
    list: &[Fixture],
    start: usize,
    batch: i64,
    run: &str,
) -> Result {
    for (i, m) in list.iter().enumerate().skip(start) {
        event(db, m, "intent", run, "up").await?;
        sqlx::raw_sql(AssertSqlSafe(m.create.as_str()))
            .execute(&mut *db)
            .await?;
        sqlx::query("INSERT INTO _migrater_history(project,version,name,checksum,down_checksum,batch,ordinal,duration_ms,run_id,tool_version)
            VALUES('forge',?,?,?,?,?,?,0,?,'contract')")
            .bind(m.version).bind(&m.name).bind(&m.checksum).bind(&m.down_checksum).bind(batch).bind(i64::try_from(i+1)?).bind(run).execute(&mut *db).await?;
        sqlx::query("INSERT INTO _migrater_objects VALUES ('forge','table','main',?,?)")
            .bind(&m.table)
            .bind(m.version)
            .execute(&mut *db)
            .await?;
        event(db, m, "outcome", run, "up").await?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Action {
    Apply,
    Rollback(i64),
    Fresh,
}
async fn exercise(db: &mut SqliteConnection, list: &[Fixture], action: Action) -> Result {
    // The disposable test project has explicitly opted in.
    checked(db, list, action, Some("test"), true, true).await
}

async fn check_journal(db: &mut SqliteConnection) -> Result {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='_migrater_journal')",
    )
    .fetch_one(&mut *db)
    .await?;
    if exists {
        let blocked: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM _migrater_journal i
             LEFT JOIN _migrater_journal o ON o.project=i.project AND o.run_id=i.run_id
             AND o.version=i.version AND o.direction=i.direction AND o.step=i.step AND o.phase='outcome'
             WHERE i.project='forge' AND i.phase='intent' AND (o.id IS NULL OR o.result!='ok'))"
        ).fetch_one(db).await?;
        if blocked {
            return Err("recovery required".into());
        }
    }
    Ok(())
}

async fn check_inventory(db: &mut SqliteConnection, applied: &[Fixture]) -> Result {
    let extra:i64=sqlx::query_scalar(
        "SELECT count(*) FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*'
         AND name NOT IN ('_migrater_meta','_migrater_history','_migrater_journal','_migrater_objects',
             '_migrater_seeds','_migrater_lock','_migrater_journal_update','_migrater_journal_delete')
         AND NOT EXISTS(SELECT 1 FROM _migrater_objects WHERE project='forge' AND schema_name='main'
             AND object_name=sqlite_schema.name AND kind=sqlite_schema.type)"
    ).fetch_one(&mut *db).await?;
    if extra != 0 {
        return Err("unmanaged objects".into());
    }
    let inventory: Vec<(i64, String)> = sqlx::query_as(
        "SELECT created_by_version,object_name FROM _migrater_objects WHERE project='forge'
         AND schema_name='main' AND kind='table' ORDER BY created_by_version",
    )
    .fetch_all(db)
    .await?;
    if inventory
        .iter()
        .map(|(v, t)| (*v, t))
        .ne(applied.iter().map(|m| (m.version, &m.table)))
    {
        return Err("inventory mismatch".into());
    }
    Ok(())
}

async fn checked(
    db: &mut SqliteConnection,
    list: &[Fixture],
    action: Action,
    environment: Option<&str>,
    allowed: bool,
    confirmed: bool,
) -> Result {
    if !matches!(action, Action::Apply)
        && !permits_destructive_write(environment, allowed, confirmed)
    {
        return Err("refused guard".into());
    }
    check_journal(db).await?;
    let history = status(db).await?;
    if history.len() > list.len()
        || history
            .iter()
            .zip(list)
            .any(|((v, c, _), m)| *v != m.version || *c != m.checksum)
    {
        return Err("history drift".into());
    }
    if matches!(action, Action::Apply) && history.len() == list.len() {
        return Ok(());
    }
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let result = locked(&mut tx, list, action, &history).await;
    if result.is_ok() {
        tx.commit().await?;
    } else {
        tx.rollback().await?;
    }
    result
}

async fn locked(
    db: &mut SqliteConnection,
    list: &[Fixture],
    action: Action,
    history: &[(i64, String, i64)],
) -> Result {
    check_journal(db).await?;
    if status(db).await? != history {
        return Err("stale plan".into());
    }
    let initialized: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='_migrater_meta')",
    )
    .fetch_one(&mut *db)
    .await?;
    if !initialized {
        sqlx::raw_sql(UP).execute(&mut *db).await?;
    }
    let run: String = sqlx::query_scalar("SELECT hex(randomblob(16))")
        .fetch_one(&mut *db)
        .await?;
    let last = history.last().map_or(0, |r| r.2);
    let steps = match action {
        Action::Apply => 0,
        Action::Fresh => {
            check_inventory(db, &list[..history.len()]).await?;
            last
        }
        Action::Rollback(n) if n > 0 && n <= last => n,
        _ => return Err("invalid batch count".into()),
    };
    for ((_, _, batch), m) in history.iter().zip(list).rev() {
        if *batch <= last - steps {
            break;
        }
        let (direction, sql) = if matches!(action, Action::Fresh) {
            ("fresh", format!("DROP TABLE \"{}\"", m.table))
        } else {
            ("down", m.drop.clone())
        };
        event(db, m, "intent", &run, direction).await?;
        sqlx::raw_sql(AssertSqlSafe(sql.as_str()))
            .execute(&mut *db)
            .await?;
        sqlx::query("DELETE FROM _migrater_objects WHERE project='forge' AND created_by_version=?")
            .bind(m.version)
            .execute(&mut *db)
            .await?;
        sqlx::query("DELETE FROM _migrater_history WHERE project='forge' AND version=?")
            .bind(m.version)
            .execute(&mut *db)
            .await?;
        event(db, m, "outcome", &run, direction).await?;
    }
    match action {
        Action::Apply => install(db, list, history.len(), last + 1, &run).await,
        Action::Fresh => install(db, list, 0, 1, &run).await,
        Action::Rollback(_) => Ok(()),
    }
}

#[tokio::test]
async fn destructive_writes_require_all_guards_and_matching_inventory() -> Result {
    let mut db = SqliteConnection::connect("sqlite::memory:").await?;
    let mut list = discover(&forge().join("migrations"))?;
    exercise(&mut db, &list, Action::Apply).await?;
    sqlx::query("INSERT INTO forms(name) VALUES('retained')")
        .execute(&mut db)
        .await?;
    for (env, allowed, confirmed) in [
        (None, true, true),
        (Some("production"), true, true),
        (Some("other"), true, true),
        (Some("test"), false, true),
        (Some("test"), true, false),
    ] {
        for action in [Action::Rollback(1), Action::Fresh] {
            assert_eq!(
                checked(&mut db, &list, action, env, allowed, confirmed)
                    .await
                    .unwrap_err()
                    .to_string(),
                "refused guard"
            );
        }
    }
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT name FROM forms")
            .fetch_one(&mut db)
            .await?,
        "retained"
    );
    list[0].drop = "INVALID DOWN".into();
    exercise(&mut db, &list, Action::Fresh).await?;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM forms")
            .fetch_one(&mut db)
            .await?,
        0
    );
    assert_eq!(status(&mut db).await?.len(), 3);
    sqlx::query("CREATE TABLE _migrater_extra(id INTEGER)")
        .execute(&mut db)
        .await?;
    assert_eq!(
        exercise(&mut db, &list, Action::Fresh)
            .await
            .unwrap_err()
            .to_string(),
        "unmanaged objects"
    );
    Ok(())
}

#[tokio::test]
async fn unresolved_intent_or_ambiguous_result_blocks_even_an_idempotent_apply() -> Result {
    let mut db = SqliteConnection::connect("sqlite::memory:").await?;
    let list = discover(&forge().join("migrations"))?;
    exercise(&mut db, &list, Action::Apply).await?;
    event(&mut db, &list[0], "intent", "interrupted", "down").await?;
    for ambiguous in [false, true] {
        if ambiguous {
            sqlx::query("INSERT INTO _migrater_journal(project,run_id,version,direction,step,phase,result)
            SELECT project,run_id,version,direction,step,'outcome','ambiguous' FROM _migrater_journal WHERE run_id='interrupted'").execute(&mut db).await?;
        }
        for action in [Action::Apply, Action::Fresh, Action::Rollback(1)] {
            assert_eq!(
                exercise(&mut db, &list, action)
                    .await
                    .unwrap_err()
                    .to_string(),
                "recovery required"
            );
        }
        assert_eq!(status(&mut db).await?.len(), 3);
    }
    Ok(())
}

#[tokio::test]
async fn real_schema_history_and_journal_match_the_fixture_and_apply_once() -> Result {
    let dir = tempdir()?;
    let path = dir.path().join("forge.db");
    let mut db = connect(&path).await?;
    let mut observer = SqliteConnectOptions::new()
        .filename(&path)
        .read_only(true)
        .connect()
        .await?;
    let list = discover(&forge().join("migrations"))?;
    let before = fs::read(&path)?;
    assert!(status(&mut observer).await?.is_empty());
    assert_eq!(before, fs::read(&path)?);
    for prefix in cases()?["prefixes"].as_array().unwrap() {
        let count = usize::try_from(prefix.as_u64().unwrap())?;
        exercise(&mut db, &list[..count], Action::Apply).await?;
    }
    let expected = expected()?;
    for (n, batch) in expected["batches"].as_array().unwrap().iter().enumerate() {
        let names: Vec<String> =
            sqlx::query_scalar("SELECT name FROM _migrater_history WHERE batch=? ORDER BY ordinal")
                .bind(i64::try_from(n + 1)?)
                .fetch_all(&mut observer)
                .await?;
        assert_eq!(&json!(names), batch);
    }
    for m in &list {
        let columns: Vec<String> =
            sqlx::query_scalar("SELECT name FROM pragma_table_info(?) ORDER BY cid")
                .bind(&m.table)
                .fetch_all(&mut observer)
                .await?;
        assert_eq!(json!(columns), expected["columns"][&m.table]);
    }
    assert!(
        sqlx::query("INSERT INTO posts(user_id) VALUES (77)")
            .execute(&mut db)
            .await
            .is_err()
    );
    let bytes = fs::read(&path)?;
    exercise(&mut db, &list, Action::Apply).await?;
    assert_eq!(bytes, fs::read(&path)?);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM _migrater_journal")
            .fetch_one(&mut observer)
            .await?,
        6
    );
    assert!(
        sqlx::query("DELETE FROM _migrater_journal")
            .execute(&mut db)
            .await
            .is_err()
    );
    assert!(exercise(&mut db, &list[..2], Action::Apply).await.is_err());
    let mut changed = list.clone();
    changed[0].checksum = digest(&json!("edited"));
    assert!(exercise(&mut db, &changed, Action::Fresh).await.is_err());
    assert_eq!(bytes, fs::read(&path)?);
    Ok(())
}

#[tokio::test]
async fn rollback_uses_recorded_batches_and_reverses_dependencies() -> Result {
    let list = discover(&forge().join("migrations"))?;
    for n in cases()?["rollback_steps"].as_array().unwrap() {
        let mut db = SqliteConnection::connect("sqlite::memory:").await?;
        exercise(&mut db, &list[..2], Action::Apply).await?;
        exercise(&mut db, &list, Action::Apply).await?;
        assert!(exercise(&mut db, &list, Action::Rollback(3)).await.is_err());
        let steps = n.as_i64().unwrap();
        exercise(&mut db, &list, Action::Rollback(steps)).await?;
        let remaining = status(&mut db).await?;
        assert_eq!(remaining.len(), if steps == 1 { 2 } else { 0 });
        let order:Vec<i64>=sqlx::query_scalar("SELECT version FROM _migrater_journal WHERE direction='down' AND phase='outcome' ORDER BY id").fetch_all(&mut db).await?;
        assert_eq!(
            order,
            list[remaining.len()..]
                .iter()
                .rev()
                .map(|m| m.version)
                .collect::<Vec<_>>()
        );
    }
    Ok(())
}

#[tokio::test]
async fn failed_batch_and_failed_rebuild_are_atomic_and_fresh_refuses_unmanaged() -> Result {
    let dir = tempdir()?;
    let path = dir.path().join("demo.db");
    let mut db = connect(&path).await?;
    let mut observer = connect(&path).await?;
    let mut list = discover(&forge().join("migrations"))?;
    let cases = cases()?;
    list[1].create = cases["bad_second_create"].as_str().unwrap().into();
    assert!(exercise(&mut db, &list, Action::Apply).await.is_err());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM sqlite_schema")
            .fetch_one(&mut observer)
            .await?,
        0
    );
    exercise(&mut db, &list[..1], Action::Apply).await?;
    let row = cases["preserved_row"].as_str().unwrap();
    sqlx::query("INSERT INTO users(name,email,password) VALUES(?,'a','')")
        .bind(row)
        .execute(&mut db)
        .await?;
    assert!(exercise(&mut db, &list, Action::Fresh).await.is_err());
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT name FROM users")
            .fetch_one(&mut observer)
            .await?,
        row
    );
    assert_eq!(status(&mut observer).await?.len(), 1);
    sqlx::query("CREATE TABLE external_notes(id INTEGER)")
        .execute(&mut db)
        .await?;
    let before = fs::read(&path)?;
    assert_eq!(
        exercise(&mut db, &list[..1], Action::Fresh)
            .await
            .unwrap_err()
            .to_string(),
        "unmanaged objects"
    );
    assert_eq!(fs::read(&path)?, before);
    Ok(())
}

#[tokio::test]
async fn internal_migrations_round_trip() -> Result {
    let mut db = SqliteConnection::connect("sqlite::memory:").await?;
    for _ in 0..2 {
        sqlx::raw_sql(UP).execute(&mut db).await?;
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name GLOB '_migrater_*'"
            )
            .fetch_one(&mut db)
            .await?,
            6
        );
        sqlx::raw_sql(DOWN).execute(&mut db).await?;
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM sqlite_schema WHERE name GLOB '_migrater_*'"
            )
            .fetch_one(&mut db)
            .await?,
            0
        );
    }
    Ok(())
}

#[tokio::test]
async fn competing_writer_sees_no_uncommitted_history_and_stale_plan_is_refused() -> Result {
    let dir = tempdir()?;
    let file = dir.path().join("race.db");
    let list = discover(&forge().join("migrations"))?;
    let mut first = connect(&file).await?;
    let mut second = connect(&file).await?;
    sqlx::query("PRAGMA busy_timeout=0")
        .execute(&mut second)
        .await?;
    let stale = status(&mut second).await?;
    let mut writer = first.begin_with("BEGIN IMMEDIATE").await?;
    locked(&mut writer, &list, Action::Apply, &stale).await?;
    assert_eq!(status(&mut second).await?, stale);
    let busy = sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut second)
        .await
        .unwrap_err();
    assert_eq!(
        busy.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("5")
    );
    writer.commit().await?;
    let mut waiter = second.begin_with("BEGIN IMMEDIATE").await?;
    assert_eq!(
        locked(&mut waiter, &list, Action::Apply, &stale)
            .await
            .unwrap_err()
            .to_string(),
        "stale plan"
    );
    waiter.rollback().await?;
    assert_eq!(status(&mut second).await?.len(), list.len());
    Ok(())
}
