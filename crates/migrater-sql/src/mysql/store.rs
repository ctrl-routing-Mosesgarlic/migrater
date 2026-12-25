//! Migrater's tables on MySQL, in the connection's current database.
use migrater_core::{
    AppliedRow, Checksum, Direction, DriverError, HistoryChange, InventoryChange, JournalEntry,
    ManagedObject, OpenStep, Phase, SeedRecord, SeedRow, SeedValue, Snapshot, StepResult, Version,
};
use migrater_schema::{Identifier, ObjectRef};
use sqlx::mysql::MySqlConnection;
use sqlx::{AssertSqlSafe, Row};

use crate::bookkeeping;
use crate::common::Classify;

type Outcome<T> = Result<T, DriverError>;

pub(crate) async fn table_exists(conn: &mut MySqlConnection, table: &str) -> Outcome<bool> {
    let found: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = DATABASE() AND table_name = ?",
    )
    .bind(table)
    .fetch_one(&mut *conn)
    .await
    .classified()?;
    Ok(found > 0)
}

/// Creates or upgrades the bookkeeping tables under the named lock. Every
/// MySQL DDL statement commits on its own (D14), so each runs alone, and
/// one whose effect is already there is skipped. Each internal migration
/// writes its meta row last, so a run stopped anywhere is finished by the
/// next one.
pub(crate) async fn bookkeeping(conn: &mut MySqlConnection) -> Outcome<()> {
    let mut found = 0;
    if table_exists(conn, "_migrater_meta").await? {
        found = sqlx::query_scalar::<_, Option<i64>>(
            "SELECT CAST(MAX(internal_version) AS SIGNED) FROM _migrater_meta",
        )
        .fetch_one(&mut *conn)
        .await
        .classified()?
        .unwrap_or(0);
    }
    bookkeeping::check_known(found, bookkeeping::MYSQL)?;
    for internal in bookkeeping::MYSQL.iter().filter(|i| i.version > found) {
        for statement in crate::split_statements(internal.up, migrater_schema::Backend::Mysql) {
            if !in_place(conn, &statement).await? {
                sqlx::raw_sql(AssertSqlSafe(statement))
                    .execute(&mut *conn)
                    .await
                    .classified()?;
            }
        }
    }
    Ok(())
}

/// Whether an internal statement's effect is already there. Inserts are
/// written to be safe to repeat.
async fn in_place(conn: &mut MySqlConnection, statement: &str) -> Outcome<bool> {
    let words: Vec<&str> = statement
        .lines()
        .filter(|line| !line.trim_start().starts_with("--"))
        .flat_map(str::split_whitespace)
        .take(6)
        .collect();
    match words[..] {
        ["CREATE", "TABLE", table, ..] => table_exists(conn, table).await,
        ["ALTER", "TABLE", table, "ADD", "COLUMN", column] => {
            let found: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM information_schema.columns WHERE table_schema = DATABASE() AND table_name = ? AND column_name = ?",
            )
            .bind(table)
            .bind(column)
            .fetch_one(&mut *conn)
            .await
            .classified()?;
            Ok(found > 0)
        }
        // MySQL shows a trigger only to an account that may drop it. One
        // that stays only refuses what the seal refuses as well.
        ["DROP", "TRIGGER", trigger] => {
            let found: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM information_schema.triggers WHERE trigger_schema = DATABASE() AND trigger_name = ?",
            )
            .bind(trigger)
            .fetch_one(&mut *conn)
            .await
            .classified()?;
            Ok(found == 0)
        }
        ["INSERT", "INTO", ..] => Ok(false),
        _ => Err(format!("unexpected internal statement: {statement}").into()),
    }
}

pub(crate) async fn snapshot(conn: &mut MySqlConnection, project: &str) -> Outcome<Snapshot> {
    // The tables are created one by one (D14). Until both are there, no run
    // has recorded anything.
    for table in ["_migrater_history", "_migrater_journal"] {
        if !table_exists(conn, table).await? {
            return Ok(Snapshot::default());
        }
    }
    let rows = sqlx::query(
        "SELECT version, CAST(name AS CHAR) AS name, CAST(checksum AS CHAR) AS checksum,
                CAST(down_checksum AS CHAR) AS down_checksum, batch, ordinal,
                CAST(DATE_FORMAT(applied_at, '%Y-%m-%d %H:%i:%s') AS CHAR) AS applied_at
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
        "SELECT CAST(i.run_id AS CHAR) AS run_id, i.version, CAST(i.direction AS CHAR) AS direction,
                i.step, CAST(o.result AS CHAR) AS result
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
                step: u32::try_from(row.try_get::<i32, _>("step")?)?,
                result: result.as_deref().and_then(StepResult::parse),
            })
        })
        .collect::<Outcome<Vec<_>>>()?;
    Ok(Snapshot { applied, open })
}

pub(crate) async fn inventory(
    conn: &mut MySqlConnection,
    project: &str,
) -> Outcome<Vec<ManagedObject>> {
    if !table_exists(conn, "_migrater_objects").await? {
        return Ok(Vec::new());
    }
    let rows = sqlx::query(
        "SELECT CAST(kind AS CHAR) AS kind, CAST(object_name AS CHAR) AS object_name, created_by_version
         FROM _migrater_objects WHERE project = ? ORDER BY created_by_version, object_name",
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

pub(crate) async fn record(
    conn: &mut MySqlConnection,
    project: &str,
    run_id: &str,
    change: &HistoryChange,
) -> Outcome<()> {
    match change {
        HistoryChange::Applied { row, objects } => {
            let next: i64 = sqlx::query_scalar(
                "SELECT CAST(COALESCE(MAX(ordinal), 0) + 1 AS SIGNED) FROM _migrater_history WHERE project = ? FOR UPDATE",
            )
            .bind(project)
            .fetch_one(&mut *conn)
            .await
            .classified()?;
            sqlx::query(
                "INSERT INTO _migrater_history
                   (project, version, name, checksum, down_checksum, batch, ordinal, duration_ms, run_id, tool_version)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(project)
            .bind(i64::try_from(row.version.get())?)
            .bind(&row.name)
            .bind(row.checksum.as_str())
            .bind(row.down_checksum.as_str())
            .bind(row.batch)
            .bind(next)
            .bind(row.duration_ms)
            .bind(run_id)
            .bind(env!("CARGO_PKG_VERSION"))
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
    conn: &mut MySqlConnection,
    project: &str,
    changes: &[InventoryChange],
) -> Outcome<()> {
    for change in changes {
        match change {
            InventoryChange::Add { object, version } => {
                sqlx::query(
                    "INSERT INTO _migrater_objects (project, kind, schema_name, object_name, created_by_version)
                     VALUES (?, ?, DATABASE(), ?, ?) AS new
                     ON DUPLICATE KEY UPDATE project = new.project, created_by_version = new.created_by_version",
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
                sqlx::query("UPDATE _migrater_objects SET object_name = ? WHERE project = ? AND kind = ? AND object_name = ?")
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

/// Appends one row and seals it. The caller provides the transaction, so no
/// row is ever left unsealed.
pub(crate) async fn journal(
    conn: &mut MySqlConnection,
    project: &str,
    entry: &JournalEntry,
) -> Outcome<()> {
    let (phase, result) = match entry.phase {
        Phase::Intent => ("intent", None),
        Phase::Outcome(result) => ("outcome", Some(result.as_str())),
    };
    sqlx::query(
        "INSERT INTO _migrater_journal (run_id, project, version, direction, step, phase, result, detail)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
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
    // From here on InnoDB refuses to change or delete the row (ADR 0023).
    sqlx::query(
        "INSERT INTO _migrater_journal_seals (journal_id, seal)
         SELECT id, seal FROM _migrater_journal WHERE id = LAST_INSERT_ID()",
    )
    .execute(&mut *conn)
    .await
    .classified()?;
    Ok(())
}

pub(crate) async fn seeds(conn: &mut MySqlConnection, project: &str) -> Outcome<Vec<SeedRecord>> {
    if !table_exists(conn, "_migrater_seeds").await? {
        return Ok(Vec::new());
    }
    let rows = sqlx::query(
        "SELECT CAST(name AS CHAR) AS name, CAST(checksum AS CHAR) AS checksum, run_count
         FROM _migrater_seeds WHERE project = ? ORDER BY name",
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
    conn: &mut MySqlConnection,
    project: &str,
    name: &str,
    checksum: &Checksum,
) -> Outcome<()> {
    sqlx::query(
        "INSERT INTO _migrater_seeds (project, name, checksum, run_count) VALUES (?, ?, ?, 1) AS new
         ON DUPLICATE KEY UPDATE checksum = new.checksum, applied_at = CURRENT_TIMESTAMP(6),
           run_count = _migrater_seeds.run_count + 1",
    )
    .bind(project)
    .bind(name)
    .bind(checksum.as_str())
    .execute(&mut *conn)
    .await
    .classified()?;
    Ok(())
}

pub(crate) async fn insert_rows(
    conn: &mut MySqlConnection,
    table: &Identifier,
    rows: &[SeedRow],
) -> Outcome<()> {
    for row in rows {
        let columns: Vec<String> = row.columns.iter().map(|(c, _)| format!("`{c}`")).collect();
        let marks = vec!["?"; columns.len()].join(", ");
        let sql = format!(
            "INSERT INTO `{table}` ({}) VALUES ({marks})",
            columns.join(", ")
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
