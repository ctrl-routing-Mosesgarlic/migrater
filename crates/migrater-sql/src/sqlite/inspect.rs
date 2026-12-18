//! The actual schema, from `sqlite_schema` and the table-valued pragmas.
use migrater_core::{
    BoxFuture, DriverError, InspectedColumn, InspectedIndex, InspectedObject, SchemaSnapshot,
};
use migrater_schema::ObjectKind;
use sqlx::Row;
use sqlx::sqlite::SqliteConnection;

use crate::common::Classify;

pub(crate) fn schema<'c>(
    conn: &'c mut SqliteConnection,
    _project: &'c str,
) -> BoxFuture<'c, Result<SchemaSnapshot, DriverError>> {
    Box::pin(inspect(conn))
}

pub(crate) async fn inspect(conn: &mut SqliteConnection) -> Result<SchemaSnapshot, DriverError> {
    let objects = sqlx::query(
        "SELECT type, name FROM sqlite_schema
         WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )
    .fetch_all(&mut *conn)
    .await
    .classified()?;
    let mut snapshot = SchemaSnapshot::default();
    for row in objects {
        let kind: String = row.try_get("type")?;
        let name: String = row.try_get("name")?;
        let kind = if kind == "view" {
            ObjectKind::View
        } else {
            ObjectKind::Table
        };
        let columns = sqlx::query(r#"SELECT name, type, "notnull", dflt_value, pk FROM pragma_table_info(?) ORDER BY cid"#)
            .bind(&name)
            .fetch_all(&mut *conn)
            .await
            .classified()?
            .iter()
            .map(|c| {
                Ok(InspectedColumn {
                    name: c.try_get("name")?,
                    ty: c.try_get("type")?,
                    nullable: c.try_get::<i64, _>("notnull")? == 0,
                    primary: c.try_get::<i64, _>("pk")? > 0,
                    default: c.try_get("dflt_value")?,
                })
            })
            .collect::<Result<Vec<_>, DriverError>>()?;
        let mut indexes = Vec::new();
        let mut constraints = Vec::new();
        let list =
            sqlx::query(r#"SELECT name, "unique", origin FROM pragma_index_list(?) ORDER BY name"#)
                .bind(&name)
                .fetch_all(&mut *conn)
                .await
                .classified()?;
        for index in list {
            let index_name: String = index.try_get("name")?;
            let origin: String = index.try_get("origin")?;
            let columns: Vec<String> =
                sqlx::query_scalar("SELECT name FROM pragma_index_info(?) ORDER BY seqno")
                    .bind(&index_name)
                    .fetch_all(&mut *conn)
                    .await
                    .classified()?;
            if origin == "u" {
                constraints.push(format!("unique ({})", columns.join(", ")));
            }
            if origin == "c" {
                indexes.push(InspectedIndex {
                    name: index_name,
                    columns,
                    unique: index.try_get::<i64, _>("unique")? == 1,
                    valid: true,
                });
            }
        }
        let keys = sqlx::query(
            r#"SELECT DISTINCT id, "table" FROM pragma_foreign_key_list(?) ORDER BY id"#,
        )
        .bind(&name)
        .fetch_all(&mut *conn)
        .await
        .classified()?;
        for key in keys {
            let target: String = key.try_get("table")?;
            constraints.push(format!("foreign_key -> {target}"));
        }
        snapshot.objects.push(InspectedObject {
            kind,
            name,
            columns,
            indexes,
            constraints,
        });
    }
    Ok(snapshot)
}
