//! Migrater's tables on PostgreSQL, always schema-qualified: `search_path`
//! is never relied on for bookkeeping.
use migrater_core::{
    AppliedRow, Checksum, Direction, DriverError, HistoryChange, InventoryChange, JournalEntry,
    ManagedObject, OpenStep, Phase, SeedRecord, SeedRow, SeedValue, Snapshot, StepResult, Version,
};
use migrater_schema::{Identifier, ObjectRef};
use sqlx::postgres::PgConnection;
use sqlx::{AssertSqlSafe, Row};

use crate::bookkeeping;
use crate::common::Classify;

type Outcome<T> = Result<T, DriverError>;

fn q(schema: &str, table: &str) -> String {
    format!("\"{schema}\".\"{table}\"")
}

pub(crate) async fn table_exists(
    conn: &mut PgConnection,
    schema: &str,
    table: &str,
) -> Outcome<bool> {
    sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
        .bind(q(schema, table))
        .fetch_one(&mut *conn)
        .await
        .classified()
}

/// Creates the bookkeeping tables in one transaction on the first write,
/// under the advisory lock. `SET LOCAL search_path` names the schema
/// explicitly for the embedded contract script.
pub(crate) async fn bookkeeping(conn: &mut PgConnection, schema: &str) -> Outcome<()> {
    if table_exists(conn, schema, "_migrater_meta").await? {
        let found: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT COALESCE(MAX(internal_version), 0)::bigint FROM {}",
            q(schema, "_migrater_meta")
        )))
        .fetch_one(&mut *conn)
        .await
        .classified()?;
        return bookkeeping::check_known(found, bookkeeping::POSTGRES);
    }
    sqlx::raw_sql("BEGIN")
        .execute(&mut *conn)
        .await
        .classified()?;
    let created = async {
        sqlx::raw_sql(AssertSqlSafe(format!(
            "SET LOCAL search_path TO \"{schema}\""
        )))
        .execute(&mut *conn)
        .await
        .classified()?;
        for internal in bookkeeping::POSTGRES {
            sqlx::raw_sql(internal.up)
                .execute(&mut *conn)
                .await
                .classified()?;
        }
        Ok::<(), DriverError>(())
    }
    .await;
    match created {
        Ok(()) => sqlx::raw_sql("COMMIT")
            .execute(&mut *conn)
            .await
            .classified()
            .map(|_| ()),
        Err(error) => {
            sqlx::raw_sql("ROLLBACK")
                .execute(&mut *conn)
                .await
                .classified()?;
            Err(error)
        }
    }
}

pub(crate) async fn snapshot(
    conn: &mut PgConnection,
    schema: &str,
    project: &str,
) -> Outcome<Snapshot> {
    if !table_exists(conn, schema, "_migrater_history").await? {
        return Ok(Snapshot::default());
    }
    let rows = sqlx::query(AssertSqlSafe(format!(
        "SELECT version, name, checksum, down_checksum, batch, ordinal,
                to_char(applied_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS') AS applied_at
         FROM {} WHERE project = $1 ORDER BY ordinal",
        q(schema, "_migrater_history")
    )))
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
    let journal = q(schema, "_migrater_journal");
    let open = sqlx::query(AssertSqlSafe(format!(
        "SELECT i.run_id, i.version, i.direction, i.step, o.result
         FROM {journal} i
         LEFT JOIN {journal} o
           ON o.project = i.project AND o.run_id = i.run_id AND o.version = i.version
          AND o.direction = i.direction AND o.step = i.step AND o.phase = 'outcome'
         WHERE i.project = $1 AND i.phase = 'intent' AND i.direction IN ('up', 'down', 'fresh')
           AND (o.result IS NULL OR o.result <> 'ok')
           AND NOT EXISTS (
             SELECT 1 FROM {journal} r
             WHERE r.project = i.project AND r.run_id = i.run_id AND r.version = i.version
               AND r.direction = 'recover' AND r.step = i.step)
         ORDER BY i.id"
    )))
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
                step: u32::try_from(row.try_get::<i32, _>("step")?)?,
                result: result.as_deref().and_then(StepResult::parse),
            })
        })
        .collect::<Outcome<Vec<_>>>()?;
    Ok(Snapshot { applied, open })
}

pub(crate) async fn inventory(
    conn: &mut PgConnection,
    schema: &str,
    project: &str,
) -> Outcome<Vec<ManagedObject>> {
    if !table_exists(conn, schema, "_migrater_objects").await? {
        return Ok(Vec::new());
    }
    let rows = sqlx::query(AssertSqlSafe(format!(
        "SELECT kind, object_name, created_by_version FROM {} WHERE project = $1
         ORDER BY created_by_version, ctid",
        q(schema, "_migrater_objects")
    )))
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

pub(crate) async fn record(
    conn: &mut PgConnection,
    schema: &str,
    project: &str,
    run_id: &str,
    change: &HistoryChange,
) -> Outcome<()> {
    let history = q(schema, "_migrater_history");
    let objects = q(schema, "_migrater_objects");
    match change {
        HistoryChange::Applied {
            row,
            objects: changes,
        } => {
            sqlx::query(AssertSqlSafe(format!(
                "INSERT INTO {history}
                   (project, version, name, checksum, down_checksum, batch, ordinal, duration_ms, run_id, tool_version)
                 SELECT $1, $2, $3, $4, $5, $6, COALESCE(MAX(ordinal), 0) + 1, $7, $8, $9
                 FROM {history} WHERE project = $1"
            )))
            .bind(project)
            .bind(i64::try_from(row.version.get())?)
            .bind(&row.name)
            .bind(row.checksum.as_str())
            .bind(row.down_checksum.as_str())
            .bind(row.batch)
            .bind(row.duration_ms)
            .bind(run_id)
            .bind(env!("CARGO_PKG_VERSION"))
            .execute(&mut *conn)
            .await
            .classified()?;
            objects_changed(conn, schema, project, changes).await
        }
        HistoryChange::Reverted {
            version,
            objects: changes,
        } => {
            objects_changed(conn, schema, project, changes).await?;
            let version = i64::try_from(version.get())?;
            for table in [&objects, &history] {
                let column = if *table == objects {
                    "created_by_version"
                } else {
                    "version"
                };
                sqlx::query(AssertSqlSafe(format!(
                    "DELETE FROM {table} WHERE project = $1 AND {column} = $2"
                )))
                .bind(project)
                .bind(version)
                .execute(&mut *conn)
                .await
                .classified()?;
            }
            Ok(())
        }
        HistoryChange::Reset => {
            for table in [objects, history, q(schema, "_migrater_seeds")] {
                sqlx::query(AssertSqlSafe(format!(
                    "DELETE FROM {table} WHERE project = $1"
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
    conn: &mut PgConnection,
    schema: &str,
    project: &str,
    changes: &[InventoryChange],
) -> Outcome<()> {
    let objects = q(schema, "_migrater_objects");
    for change in changes {
        match change {
            InventoryChange::Add { object, version } => {
                sqlx::query(AssertSqlSafe(format!(
                    "INSERT INTO {objects} (project, kind, schema_name, object_name, created_by_version)
                     VALUES ($1, $2, $3, $4, $5)
                     ON CONFLICT (kind, schema_name, object_name)
                     DO UPDATE SET project = EXCLUDED.project, created_by_version = EXCLUDED.created_by_version"
                )))
                .bind(project)
                .bind(object.kind.as_str())
                .bind(schema)
                .bind(object.name.as_str())
                .bind(i64::try_from(version.get())?)
                .execute(&mut *conn)
                .await
                .classified()?;
            }
            InventoryChange::Remove(object) => {
                sqlx::query(AssertSqlSafe(format!(
                    "DELETE FROM {objects} WHERE project = $1 AND kind = $2 AND object_name = $3"
                )))
                .bind(project)
                .bind(object.kind.as_str())
                .bind(object.name.as_str())
                .execute(&mut *conn)
                .await
                .classified()?;
            }
            InventoryChange::Rename { from, to } => {
                sqlx::query(AssertSqlSafe(format!(
                    "UPDATE {objects} SET object_name = $1 WHERE project = $2 AND kind = $3 AND object_name = $4"
                )))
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
    conn: &mut PgConnection,
    schema: &str,
    project: &str,
    entry: &JournalEntry,
) -> Outcome<()> {
    let (phase, result) = match entry.phase {
        Phase::Intent => ("intent", None),
        Phase::Outcome(result) => ("outcome", Some(result.as_str())),
    };
    sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO {} (run_id, project, version, direction, step, phase, result, detail)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        q(schema, "_migrater_journal")
    )))
    .bind(entry.run_id.as_str())
    .bind(project)
    .bind(i64::try_from(entry.version)?)
    .bind(entry.direction.as_str())
    .bind(i32::try_from(entry.step)?)
    .bind(phase)
    .bind(result)
    .bind(entry.detail.as_deref())
    .execute(&mut *conn)
    .await
    .classified()?;
    Ok(())
}

pub(crate) async fn seeds(
    conn: &mut PgConnection,
    schema: &str,
    project: &str,
) -> Outcome<Vec<SeedRecord>> {
    if !table_exists(conn, schema, "_migrater_seeds").await? {
        return Ok(Vec::new());
    }
    let rows = sqlx::query(AssertSqlSafe(format!(
        "SELECT name, checksum, run_count FROM {} WHERE project = $1 ORDER BY name",
        q(schema, "_migrater_seeds")
    )))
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
    conn: &mut PgConnection,
    schema: &str,
    project: &str,
    name: &str,
    checksum: &Checksum,
) -> Outcome<()> {
    sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO {0} (project, name, checksum, run_count) VALUES ($1, $2, $3, 1)
         ON CONFLICT (project, name) DO UPDATE SET checksum = EXCLUDED.checksum,
           applied_at = CURRENT_TIMESTAMP, run_count = {0}.run_count + 1",
        q(schema, "_migrater_seeds")
    )))
    .bind(project)
    .bind(name)
    .bind(checksum.as_str())
    .execute(&mut *conn)
    .await
    .classified()?;
    Ok(())
}

pub(crate) async fn insert_rows(
    conn: &mut PgConnection,
    schema: &str,
    table: &Identifier,
    rows: &[SeedRow],
) -> Outcome<()> {
    for row in rows {
        let columns: Vec<String> = row
            .columns
            .iter()
            .map(|(c, _)| format!("\"{c}\""))
            .collect();
        let marks: Vec<String> = (1..=columns.len()).map(|i| format!("${i}")).collect();
        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            q(schema, table.as_str()),
            columns.join(", "),
            marks.join(", ")
        );
        let mut query = sqlx::query(AssertSqlSafe(sql));
        for (_, value) in &row.columns {
            query = match value {
                SeedValue::Null => query.bind(None::<String>),
                SeedValue::Bool(value) => query.bind(*value),
                SeedValue::Int(value) => query.bind(*value),
                SeedValue::Float(value) => query.bind(value.0),
                SeedValue::Text(value) => query.bind(value.clone()),
            };
        }
        query.execute(&mut *conn).await.classified()?;
    }
    Ok(())
}
