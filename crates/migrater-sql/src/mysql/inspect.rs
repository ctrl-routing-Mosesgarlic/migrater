//! The actual schema, from `information_schema`, for the current database.
use migrater_core::{
    DriverError, InspectedColumn, InspectedIndex, InspectedObject, SchemaSnapshot,
};
use migrater_schema::ObjectKind;
use sqlx::Row;
use sqlx::mysql::MySqlConnection;

use crate::common::Classify;

pub(crate) async fn inspect(conn: &mut MySqlConnection) -> Result<SchemaSnapshot, DriverError> {
    let tables = sqlx::query(
        "SELECT CAST(table_name AS CHAR) AS name, CAST(table_type AS CHAR) AS kind FROM information_schema.tables
         WHERE table_schema = DATABASE() ORDER BY table_name",
    )
    .fetch_all(&mut *conn)
    .await
    .classified()?;
    let mut snapshot = SchemaSnapshot::default();
    for table in tables {
        let name: String = table.try_get("name")?;
        let kind: String = table.try_get("kind")?;
        let columns = sqlx::query(
            "SELECT CAST(column_name AS CHAR) AS name, CAST(column_type AS CHAR) AS ty,
                    is_nullable = 'YES' AS nullable, column_key = 'PRI' AS pk,
                    CAST(column_default AS CHAR) AS dflt
             FROM information_schema.columns
             WHERE table_schema = DATABASE() AND table_name = ? ORDER BY ordinal_position",
        )
        .bind(&name)
        .fetch_all(&mut *conn)
        .await
        .classified()?
        .iter()
        .map(|c| {
            Ok(InspectedColumn {
                name: c.try_get("name")?,
                ty: c.try_get("ty")?,
                nullable: c.try_get::<i64, _>("nullable")? == 1,
                primary: c.try_get::<i64, _>("pk")? == 1,
                default: c.try_get("dflt")?,
            })
        })
        .collect::<Result<Vec<_>, DriverError>>()?;
        let rows = sqlx::query(
            "SELECT CAST(index_name AS CHAR) AS name, non_unique = 0 AS uniq,
                    CAST(GROUP_CONCAT(column_name ORDER BY seq_in_index SEPARATOR ',') AS CHAR) AS cols
             FROM information_schema.statistics
             WHERE table_schema = DATABASE() AND table_name = ? AND index_name <> 'PRIMARY'
             GROUP BY index_name, non_unique ORDER BY index_name",
        )
        .bind(&name)
        .fetch_all(&mut *conn)
        .await
        .classified()?;
        let indexes = rows
            .iter()
            .map(|i| {
                let cols: String = i.try_get("cols")?;
                Ok(InspectedIndex {
                    name: i.try_get("name")?,
                    columns: cols.split(',').map(str::to_owned).collect(),
                    unique: i.try_get::<i64, _>("uniq")? == 1,
                    valid: true,
                })
            })
            .collect::<Result<Vec<_>, DriverError>>()?;
        let constraints = sqlx::query(
            "SELECT CAST(CONCAT(LOWER(REPLACE(constraint_type, ' ', '_')), ' ', constraint_name) AS CHAR) AS c
             FROM information_schema.table_constraints
             WHERE table_schema = DATABASE() AND table_name = ? AND constraint_type NOT IN ('PRIMARY KEY', 'CHECK')
             ORDER BY constraint_name",
        )
        .bind(&name)
        .fetch_all(&mut *conn)
        .await
        .classified()?
        .iter()
        .map(|row| row.try_get("c").map_err(DriverError::from))
        .collect::<Result<Vec<String>, DriverError>>()?;
        snapshot.objects.push(InspectedObject {
            kind: if kind == "VIEW" {
                ObjectKind::View
            } else {
                ObjectKind::Table
            },
            name,
            columns,
            indexes,
            constraints,
        });
    }
    Ok(snapshot)
}
