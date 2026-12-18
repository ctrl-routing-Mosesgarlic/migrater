//! Reads and writes Migrater's tables on one SQLite connection.
use std::time::Duration;

use migrater_core::{
    AppliedRow, Checksum, Direction, DriverError, HistoryChange, InventoryChange, JournalEntry,
    ManagedObject, OpenStep, Phase, SeedRecord, SeedRow, SeedValue, Snapshot, StepResult, Version,
};
use migrater_schema::{Identifier, ObjectRef};
use sqlx::sqlite::SqliteConnection;
use sqlx::{AssertSqlSafe, Row};

use crate::common::Classify;

type Outcome<T> = Result<T, DriverError>;

/// ISO-8601 UTC with milliseconds, from SQLite's own clock.
pub(crate) const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";

pub(crate) async fn table_exists(conn: &mut SqliteConnection, name: &str) -> Outcome<bool> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?)",
    )
    .bind(name)
    .fetch_one(&mut *conn)
    .await
    .classified()
}

/// History rows in recorded order and unfinished journaled steps.
pub(crate) async fn snapshot(conn: &mut SqliteConnection, project: &str) -> Outcome<Snapshot> {
    if !table_exists(conn, "_migrater_history").await? {
        return Ok(Snapshot::default());
    }
    let rows = sqlx::query(
        "SELECT version, name, checksum, down_checksum, batch, ordinal, applied_at
         FROM _migrater_history WHERE project = ? ORDER BY ordinal",
    )
    .bind(project)
    .fetch_all(&mut *conn)
    .await
    .classified()?;
    let applied = rows
        .iter()
        .map(|row| {
            Ok(AppliedRow {
                version: Version::new(u64::try_from(row.try_get::<i64, _>("version")?)?)?,
                name: row.try_get("name")?,
                checksum: Checksum::from_stored(row.try_get("checksum")?),
                down_checksum: Checksum::from_stored(row.try_get("down_checksum")?),
                batch: row.try_get("batch")?,
                ordinal: row.try_get("ordinal")?,
                applied_at: row.try_get("applied_at")?,
            })
        })
        .collect::<Outcome<Vec<_>>>()?;
    let open = sqlx::query(
        "SELECT i.run_id, i.version, i.direction, i.step, o.result
         FROM _migrater_journal i
         LEFT JOIN _migrater_journal o
           ON o.project = i.project AND o.run_id = i.run_id AND o.version = i.version
          AND o.direction = i.direction AND o.step = i.step AND o.phase = 'outcome'
         WHERE i.project = ? AND i.phase = 'intent' AND i.direction IN ('up', 'down', 'fresh')
           AND (o.result IS NULL OR o.result <> 'ok')
           AND NOT EXISTS (
             SELECT 1 FROM _migrater_journal r
             WHERE r.project = i.project AND r.run_id = i.run_id AND r.version = i.version
               AND r.direction = 'recover' AND r.step = i.step)
         ORDER BY i.id",
    )
    .bind(project)
    .fetch_all(&mut *conn)
    .await
    .classified()?;
    let open = open
        .iter()
        .map(|row| {
            let direction: String = row.try_get("direction")?;
            let result: Option<String> = row.try_get("result")?;
            Ok(OpenStep {
                run_id: row.try_get("run_id")?,
                version: u64::try_from(row.try_get::<i64, _>("version")?)?,
                direction: Direction::parse(&direction).ok_or("unknown journal direction")?,
                step: u32::try_from(row.try_get::<i64, _>("step")?)?,
                result: result.as_deref().and_then(StepResult::parse),
            })
        })
        .collect::<Outcome<Vec<_>>>()?;
    Ok(Snapshot { applied, open })
}

pub(crate) async fn inventory(
    conn: &mut SqliteConnection,
    project: &str,
) -> Outcome<Vec<ManagedObject>> {
    if !table_exists(conn, "_migrater_objects").await? {
        return Ok(Vec::new());
    }
    let rows = sqlx::query(
        "SELECT kind, object_name, created_by_version FROM _migrater_objects
         WHERE project = ? ORDER BY created_by_version, rowid",
    )
    .bind(project)
    .fetch_all(&mut *conn)
    .await
    .classified()?;
    rows.iter()
        .map(|row| {
            let kind: String = row.try_get("kind")?;
            let name: String = row.try_get("object_name")?;
            Ok(ManagedObject {
                object: ObjectRef {
                    kind: kind.parse()?,
                    name: Identifier::new(&name)?,
                },
                created_by: Version::new(u64::try_from(
                    row.try_get::<i64, _>("created_by_version")?,
                )?)?,
            })
        })
        .collect()
}

/// Writes one history change. The caller provides the transaction.
pub(crate) async fn record(
    conn: &mut SqliteConnection,
    project: &str,
    run_id: &str,
    change: &HistoryChange,
) -> Outcome<()> {
    match change {
        HistoryChange::Applied { row, objects } => {
            sqlx::query(
                "INSERT INTO _migrater_history
                   (project, version, name, checksum, down_checksum, batch, ordinal, duration_ms, run_id, tool_version)
                 SELECT ?, ?, ?, ?, ?, ?, COALESCE(MAX(ordinal), 0) + 1, ?, ?, ?
                 FROM _migrater_history WHERE project = ?",
            )
            .bind(project)
            .bind(i64::try_from(row.version.get())?)
            .bind(&row.name)
            .bind(row.checksum.as_str())
            .bind(row.down_checksum.as_str())
            .bind(row.batch)
            .bind(row.duration_ms)
            .bind(run_id)
            .bind(env!("CARGO_PKG_VERSION"))
            .bind(project)
            .execute(&mut *conn)
            .await
            .classified()?;
            objects_changed(conn, project, objects).await
        }
        HistoryChange::Reverted { version, objects } => {
            objects_changed(conn, project, objects).await?;
            let version = i64::try_from(version.get())?;
            sqlx::query(
                "DELETE FROM _migrater_objects WHERE project = ? AND created_by_version = ?",
            )
            .bind(project)
            .bind(version)
            .execute(&mut *conn)
            .await
            .classified()?;
            sqlx::query("DELETE FROM _migrater_history WHERE project = ? AND version = ?")
                .bind(project)
                .bind(version)
                .execute(&mut *conn)
                .await
                .classified()?;
            Ok(())
        }
        HistoryChange::Reset => {
            for table in ["_migrater_objects", "_migrater_history", "_migrater_seeds"] {
                sqlx::query(AssertSqlSafe(format!(
                    "DELETE FROM {table} WHERE project = ?"
                )))
                .bind(project)
                .execute(&mut *conn)
                .await
                .classified()?;
            }
            Ok(())
        }
    }
}

async fn objects_changed(
    conn: &mut SqliteConnection,
    project: &str,
    changes: &[InventoryChange],
) -> Outcome<()> {
    for change in changes {
        match change {
            InventoryChange::Add { object, version } => {
                sqlx::query(
                    "INSERT OR REPLACE INTO _migrater_objects
                       (project, kind, schema_name, object_name, created_by_version)
                     VALUES (?, ?, 'main', ?, ?)",
                )
                .bind(project)
                .bind(object.kind.as_str())
                .bind(object.name.as_str())
                .bind(i64::try_from(version.get())?)
                .execute(&mut *conn)
                .await
                .classified()?;
            }
            InventoryChange::Remove(object) => {
                sqlx::query("DELETE FROM _migrater_objects WHERE project = ? AND kind = ? AND object_name = ?")
                    .bind(project)
                    .bind(object.kind.as_str())
                    .bind(object.name.as_str())
                    .execute(&mut *conn)
                    .await
                    .classified()?;
            }
            InventoryChange::Rename { from, to } => {
                sqlx::query(
                    "UPDATE _migrater_objects SET object_name = ?
                     WHERE project = ? AND kind = ? AND object_name = ?",
                )
                .bind(to.name.as_str())
                .bind(project)
                .bind(from.kind.as_str())
                .bind(from.name.as_str())
                .execute(&mut *conn)
                .await
                .classified()?;
            }
        }
    }
    Ok(())
}

pub(crate) async fn journal(
    conn: &mut SqliteConnection,
    project: &str,
    entry: &JournalEntry,
) -> Outcome<()> {
    let (phase, result) = match entry.phase {
        Phase::Intent => ("intent", None),
        Phase::Outcome(result) => ("outcome", Some(result.as_str())),
    };
    sqlx::query(
        "INSERT INTO _migrater_journal (run_id, project, version, direction, step, phase, result, at, detail)
         VALUES (?, ?, ?, ?, ?, ?, ?, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), ?)",
    )
    .bind(entry.run_id.as_str())
    .bind(project)
    .bind(i64::try_from(entry.version)?)
    .bind(entry.direction.as_str())
    .bind(i64::from(entry.step))
    .bind(phase)
    .bind(result)
    .bind(entry.detail.as_deref())
    .execute(&mut *conn)
    .await
    .classified()?;
    Ok(())
}

pub(crate) async fn seeds(conn: &mut SqliteConnection, project: &str) -> Outcome<Vec<SeedRecord>> {
    if !table_exists(conn, "_migrater_seeds").await? {
        return Ok(Vec::new());
    }
    let rows = sqlx::query(
        "SELECT name, checksum, run_count FROM _migrater_seeds WHERE project = ? ORDER BY name",
    )
    .bind(project)
    .fetch_all(&mut *conn)
    .await
    .classified()?;
    rows.iter()
        .map(|row| {
            Ok(SeedRecord {
                name: row.try_get("name")?,
                checksum: Checksum::from_stored(row.try_get("checksum")?),
                run_count: row.try_get("run_count")?,
            })
        })
        .collect()
}

pub(crate) async fn record_seed(
    conn: &mut SqliteConnection,
    project: &str,
    name: &str,
    checksum: &Checksum,
) -> Outcome<()> {
    sqlx::query(
        "INSERT INTO _migrater_seeds (project, name, checksum, run_count) VALUES (?, ?, ?, 1)
         ON CONFLICT (project, name) DO UPDATE SET checksum = excluded.checksum,
           applied_at = CURRENT_TIMESTAMP, run_count = run_count + 1",
    )
    .bind(project)
    .bind(name)
    .bind(checksum.as_str())
    .execute(&mut *conn)
    .await
    .classified()?;
    Ok(())
}

/// Inserts rows with bound values; column names are validated identifiers.
pub(crate) async fn insert_rows(
    conn: &mut SqliteConnection,
    table: &Identifier,
    rows: &[SeedRow],
) -> Outcome<()> {
    for row in rows {
        let columns: Vec<String> = row
            .columns
            .iter()
            .map(|(c, _)| format!("\"{c}\""))
            .collect();
        let marks = vec!["?"; columns.len()].join(", ");
        let sql = format!(
            "INSERT INTO \"{table}\" ({}) VALUES ({marks})",
            columns.join(", ")
        );
        let mut query = sqlx::query(AssertSqlSafe(sql));
        for (_, value) in &row.columns {
            query = match value {
                SeedValue::Null => query.bind(None::<i64>),
                SeedValue::Bool(value) => query.bind(i64::from(*value)),
                SeedValue::Int(value) => query.bind(*value),
                SeedValue::Float(value) => query.bind(value.0),
                SeedValue::Text(value) => query.bind(value.clone()),
            };
        }
        query.execute(&mut *conn).await.classified()?;
    }
    Ok(())
}

/// Takes or renews the project's lease. `Ok(true)` when this owner holds it.
pub(crate) async fn try_lease(
    conn: &mut SqliteConnection,
    project: &str,
    owner: &str,
    lease: Duration,
) -> Outcome<bool> {
    let until = format!(
        "strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+{} seconds')",
        lease.as_secs().max(1)
    );
    sqlx::raw_sql("BEGIN IMMEDIATE")
        .execute(&mut *conn)
        .await
        .classified()?;
    let attempt = async {
        let current = sqlx::query(AssertSqlSafe(format!(
            "SELECT owner, token, expires_at < {NOW} AS expired FROM _migrater_lock WHERE project = ?"
        )))
        .bind(project)
        .fetch_optional(&mut *conn)
        .await
        .classified()?;
        let take = match &current {
            None => {
                sqlx::query(AssertSqlSafe(format!(
                    "INSERT INTO _migrater_lock (project, owner, token, expires_at) VALUES (?, ?, 1, {until})"
                )))
                .bind(project)
                .bind(owner)
                .execute(&mut *conn)
                .await
                .classified()?;
                true
            }
            Some(row) => {
                let holder: String = row.try_get("owner")?;
                let expired: bool = row.try_get("expired")?;
                if holder == owner || expired {
                    sqlx::query(AssertSqlSafe(format!(
                        "UPDATE _migrater_lock SET owner = ?, expires_at = {until},
                           token = CASE WHEN owner = ? THEN token ELSE token + 1 END
                         WHERE project = ?"
                    )))
                    .bind(owner)
                    .bind(owner)
                    .bind(project)
                    .execute(&mut *conn)
                    .await
                    .classified()?;
                    true
                } else {
                    false
                }
            }
        };
        Ok::<bool, DriverError>(take)
    }
    .await;
    match attempt {
        Ok(taken) => {
            sqlx::raw_sql("COMMIT")
                .execute(&mut *conn)
                .await
                .classified()?;
            Ok(taken)
        }
        Err(error) => {
            sqlx::raw_sql("ROLLBACK")
                .execute(&mut *conn)
                .await
                .classified()?;
            Err(error)
        }
    }
}

/// Extends the lease; fails when another run took it over (fencing).
pub(crate) async fn renew(
    conn: &mut SqliteConnection,
    project: &str,
    owner: &str,
    lease: Duration,
) -> Outcome<()> {
    let done = sqlx::query(AssertSqlSafe(format!(
        "UPDATE _migrater_lock SET expires_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+{} seconds')
         WHERE project = ? AND owner = ?",
        lease.as_secs().max(1)
    )))
    .bind(project)
    .bind(owner)
    .execute(&mut *conn)
    .await
    .classified()?;
    if done.rows_affected() == 1 {
        Ok(())
    } else {
        Err(
            "the migration lease was taken over by another run; stopping before the next step"
                .into(),
        )
    }
}

pub(crate) async fn release(
    conn: &mut SqliteConnection,
    project: &str,
    owner: &str,
) -> Outcome<()> {
    sqlx::query("DELETE FROM _migrater_lock WHERE project = ? AND owner = ?")
        .bind(project)
        .bind(owner)
        .execute(&mut *conn)
        .await
        .classified()?;
    Ok(())
}
