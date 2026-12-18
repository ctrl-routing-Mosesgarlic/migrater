use super::*;
use sqlx::{Connection, SqliteConnection};
use std::io::{ErrorKind, Read};
use tempfile::tempdir;

#[derive(Debug, thiserror::Error)]
enum InspectionError {
    #[error("no inspection session")]
    Unavailable,
    #[error("unsafe read")]
    Unsafe,
    #[error("inspection failed")]
    Query(#[from] sqlx::Error),
    #[error("filesystem inspection failed")]
    Io(#[from] std::io::Error),
}
type Inspection<T> = std::result::Result<T, InspectionError>;

// Consumer-side capability probe. Form validation stays outside the engine.
async fn email_taken(
    db: Option<&mut SqliteConnection>,
    email: &str,
    ignore: Option<i64>,
) -> Inspection<bool> {
    let db = db.ok_or(InspectionError::Unavailable)?;
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM users WHERE email=?1 AND (?2 IS NULL OR id<>?2))",
    )
    .bind(email)
    .bind(ignore)
    .fetch_one(db)
    .await?)
}

#[tokio::test]
async fn ignore_excludes_only_the_owner_and_lookup_errors_are_not_absence() -> Result {
    let old = observations()?;
    assert_eq!(old["validation"]["ignored_queries"], 0);
    assert_eq!(old["validation"]["default_column"], "id");
    assert_eq!(old["validation"]["duplicate_accepted"], true);
    assert_eq!(old["validation"]["missing_executor_accepted"], true);
    let mut db = SqliteConnection::connect("sqlite::memory:").await?;
    assert!(matches!(
        email_taken(None, "a", None).await,
        Err(InspectionError::Unavailable)
    ));
    assert!(matches!(
        email_taken(Some(&mut db), "a", None).await,
        Err(InspectionError::Query(_))
    ));
    sqlx::raw_sql(
        "CREATE TABLE users(id INTEGER PRIMARY KEY, email TEXT UNIQUE);
                   INSERT INTO users VALUES(1,'a'),(2,'b');",
    )
    .execute(&mut db)
    .await?;
    assert!(!email_taken(Some(&mut db), "a", Some(1)).await?);
    assert!(email_taken(Some(&mut db), "b", Some(1)).await?);
    assert!(email_taken(Some(&mut db), "b", None).await?);
    assert!(!email_taken(Some(&mut db), "c", None).await?);
    sqlx::query("INSERT INTO users VALUES(3,'c')")
        .execute(&mut db)
        .await?;
    let error = sqlx::query("INSERT INTO users VALUES(4,'c')")
        .execute(&mut db)
        .await
        .unwrap_err();
    assert!(
        error
            .as_database_error()
            .is_some_and(|e| e.is_unique_violation())
    );
    Ok(())
}

// Refusal preflight only. A clean header alone cannot prove an arbitrary live file is safe.
fn check_snapshot(path: &Path) -> Inspection<bool> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sibling = path.as_os_str().to_owned();
        sibling.push(suffix);
        if Path::new(&sibling).try_exists()? {
            return Err(InspectionError::Unsafe);
        }
    }
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let mut header = [0; 20];
    file.read_exact(&mut header)?;
    if &header[..16] != b"SQLite format 3\0" || header[18..] != [1, 1] {
        return Err(InspectionError::Unsafe);
    }
    Ok(true)
}
#[tokio::test]
async fn wal_without_sidecars_refuses_before_open_and_leaves_files_unchanged() -> Result {
    let dir = tempdir()?;
    let file = dir.path().join("app.db");
    assert!(!check_snapshot(&file)?);
    assert!(!file.exists());
    let mut db = super::lifecycle::connect(&file).await?;
    sqlx::raw_sql("PRAGMA journal_mode=WAL; CREATE TABLE x(id INTEGER);")
        .execute(&mut db)
        .await?;
    assert!(matches!(
        check_snapshot(&file),
        Err(InspectionError::Unsafe)
    ));
    db.close().await?;
    let bytes = fs::read(&file)?;
    assert_eq!(bytes[18..20], [2, 2]);
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    assert!(matches!(
        check_snapshot(&file),
        Err(InspectionError::Unsafe)
    ));
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    assert_eq!(bytes, fs::read(&file)?);
    Ok(())
}

#[tokio::test]
async fn rebuild_preserves_children_high_water_mark_and_enforcement() -> Result {
    let mut db = SqliteConnection::connect("sqlite::memory:").await?;
    sqlx::raw_sql(
        "PRAGMA foreign_keys=ON;
        CREATE TABLE p(id INTEGER PRIMARY KEY AUTOINCREMENT);
        CREATE TABLE c(pid INTEGER REFERENCES p(id) ON DELETE CASCADE);
        INSERT INTO p VALUES (1),(8); DELETE FROM p WHERE id=8; INSERT INTO c VALUES (1);",
    )
    .execute(&mut db)
    .await?;
    // Negative control from the Java investigation.
    let mut bad = db.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::raw_sql("PRAGMA foreign_keys=OFF; DROP TABLE p")
        .execute(&mut *bad)
        .await?;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM c")
            .fetch_one(&mut *bad)
            .await?,
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pragma_foreign_key_check")
            .fetch_one(&mut *bad)
            .await?,
        0
    );
    bad.rollback().await?;
    sqlx::query("PRAGMA foreign_keys=OFF")
        .execute(&mut db)
        .await?;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("PRAGMA foreign_keys")
            .fetch_one(&mut db)
            .await?,
        0
    );
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let max: i64 = sqlx::query_scalar("SELECT seq FROM sqlite_sequence WHERE name='p'")
        .fetch_one(&mut *tx)
        .await?;
    sqlx::raw_sql(
        "CREATE TABLE new_p(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT);
            INSERT INTO new_p(id) SELECT id FROM p; DROP TABLE p; ALTER TABLE new_p RENAME TO p;",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE sqlite_sequence SET seq=? WHERE name='p'")
        .bind(max)
        .execute(&mut *tx)
        .await?;
    assert!(
        sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(&mut *tx)
            .await?
            .is_empty()
    );
    tx.commit().await?;
    sqlx::query("PRAGMA foreign_keys=ON")
        .execute(&mut db)
        .await?;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT pid FROM c")
            .fetch_one(&mut db)
            .await?,
        1
    );
    assert_eq!(
        sqlx::query("INSERT INTO p DEFAULT VALUES")
            .execute(&mut db)
            .await?
            .last_insert_rowid(),
        9
    );
    assert!(
        sqlx::query("INSERT INTO c VALUES(99)")
            .execute(&mut db)
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn drop_column_and_composite_key_are_observable() -> Result {
    let old = observations()?;
    let mut db = SqliteConnection::connect("sqlite::memory:").await?;
    sqlx::query("CREATE TABLE example(id INTEGER PRIMARY KEY, obsolete TEXT)")
        .execute(&mut db)
        .await?;
    for (sql, expected) in [
        (old["sqlite"]["drop"].as_str().unwrap(), 1),
        ("ALTER TABLE example DROP COLUMN obsolete", 0),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&mut db)
            .await?;
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM pragma_table_info('example') WHERE name='obsolete'"
            )
            .fetch_one(&mut db)
            .await?,
            expected
        );
    }
    assert!(
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            old["sqlite"]["composite"].as_str().unwrap()
        ))
        .execute(&mut db)
        .await
        .is_err()
    );
    sqlx::raw_sql(
        "CREATE TABLE pair(a INTEGER NOT NULL,b INTEGER NOT NULL, PRIMARY KEY(a,b));
            INSERT INTO pair VALUES(1,1),(1,2);",
    )
    .execute(&mut db)
    .await?;
    assert!(
        sqlx::query("INSERT INTO pair VALUES(1,1)")
            .execute(&mut db)
            .await
            .is_err()
    );
    Ok(())
}

fn bounded<T>(
    max_retries: u64,
    mut step: impl FnMut() -> std::result::Result<T, &'static str>,
) -> Result<T> {
    let rules = read_toml(root().join("contracts/execution.v1.toml"))?;
    let retryable = rules["retryable"]
        .as_array()
        .ok_or("missing retry policy")?;
    let mut remaining = max_retries;
    loop {
        match step() {
            Ok(value) => return Ok(value),
            Err(kind) if remaining > 0 && retryable.iter().any(|k| k == kind) => remaining -= 1,
            Err(kind) => return Err(kind.into()),
        }
    }
}

#[test]
fn successful_unit_is_never_replayed_and_commit_retry_is_local() -> Result {
    let old = observations()?;
    let retries = old["retry"]["max_retries"].as_u64().unwrap();
    let mut calls = 0;
    bounded(retries, || {
        calls += 1;
        Ok(())
    })?;
    assert_eq!(calls, 1);
    for kind in [
        "ambiguous",
        "connection_lost",
        "transaction_aborted",
        "recovery_required",
        "unknown",
    ] {
        let mut tries = 0;
        assert!(
            bounded::<()>(retries, || {
                tries += 1;
                Err(kind)
            })
            .is_err()
        );
        assert_eq!(tries, 1);
    }
    let mut attempts = 0;
    assert!(
        bounded::<()>(retries, || {
            attempts += 1;
            Err("lock_contended")
        })
        .is_err()
    );
    assert_eq!(attempts, 3);
    let mut commits = 0;
    bounded(retries, || {
        commits += 1;
        if commits == 1 {
            Err("sqlite_commit_busy")
        } else {
            Ok(())
        }
    })?;
    assert_eq!((calls, commits), (1, 2));
    Ok(())
}

#[test]
fn destructive_policy_defaults_closed_and_lease_uses_server_time() -> Result {
    let policy = read_toml(root().join("contracts/execution.v1.toml"))?;
    for command in [
        "migrate:rollback",
        "migrate:refresh",
        "migrate:fresh",
        "recover",
        "baseline",
    ] {
        assert!(
            policy["destructive"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c == command)
        );
    }
    let predicate: Value = serde_json::from_str(&fs::read_to_string(
        root().join("contracts/mongodb-takeover.v1.json"),
    )?)?;
    assert_eq!(predicate, json!({"$expr":{"$lt":["$expires_at","$$NOW"]}}));
    Ok(())
}

#[tokio::test]
async fn busy_sqlite_commit_retries_only_commit_on_the_original_session() -> Result {
    let dir = tempdir()?;
    let file = dir.path().join("busy.db");
    let mut writer = super::lifecycle::connect(&file).await?;
    sqlx::raw_sql(
        "PRAGMA journal_mode=DELETE; PRAGMA busy_timeout=0; CREATE TABLE effects(id INTEGER)",
    )
    .execute(&mut writer)
    .await?;
    let mut reader = super::lifecycle::connect(&file).await?;
    let mut snapshot = reader.begin().await?;
    let count = "SELECT count(*) FROM effects";
    assert_eq!(
        sqlx::query_scalar::<_, i64>(count)
            .fetch_one(&mut *snapshot)
            .await?,
        0
    );

    // Keep the transaction open after BUSY. A consuming commit API would lose that handle.
    sqlx::raw_sql("BEGIN IMMEDIATE; INSERT INTO effects VALUES(1)")
        .execute(&mut writer)
        .await?;
    let busy = sqlx::query("COMMIT")
        .execute(&mut writer)
        .await
        .unwrap_err();
    assert_eq!(
        busy.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("5")
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(count)
            .fetch_one(&mut writer)
            .await?,
        1
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(count)
            .fetch_one(&mut *snapshot)
            .await?,
        0
    );
    snapshot.rollback().await?;
    sqlx::query("COMMIT").execute(&mut writer).await?;
    assert_eq!(
        sqlx::query_scalar::<_, i64>(count)
            .fetch_one(&mut reader)
            .await?,
        1
    );
    Ok(())
}
