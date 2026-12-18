//! The actual schema, from `information_schema` and `pg_catalog`.
use migrater_core::{
    DriverError, InspectedColumn, InspectedIndex, InspectedObject, SchemaSnapshot,
};
use migrater_schema::ObjectKind;
use sqlx::Row;
use sqlx::postgres::PgConnection;

use crate::common::Classify;

pub(crate) async fn inspect(
    conn: &mut PgConnection,
    schema: &str,
) -> Result<SchemaSnapshot, DriverError> {
    let tables = sqlx::query(
        "SELECT table_name::text AS name, table_type::text AS kind FROM information_schema.tables
         WHERE table_schema = $1 ORDER BY table_name",
    )
    .bind(schema)
    .fetch_all(&mut *conn)
    .await
    .classified()?;
    let mut snapshot = SchemaSnapshot::default();
    for table in tables {
        let name: String = table.try_get("name")?;
        let kind: String = table.try_get("kind")?;
        let columns = sqlx::query(
            "SELECT c.column_name::text AS name, c.data_type::text AS ty, c.is_nullable = 'YES' AS nullable,
                    c.column_default::text AS dflt,
                    EXISTS (SELECT 1 FROM information_schema.key_column_usage k
                            JOIN information_schema.table_constraints t
                              ON t.constraint_name = k.constraint_name AND t.table_schema = k.table_schema
                            WHERE t.constraint_type = 'PRIMARY KEY' AND k.table_schema = c.table_schema
                              AND k.table_name = c.table_name AND k.column_name = c.column_name) AS pk
             FROM information_schema.columns c
             WHERE c.table_schema = $1 AND c.table_name = $2 ORDER BY c.ordinal_position",
        )
        .bind(schema)
        .bind(&name)
        .fetch_all(&mut *conn)
        .await
        .classified()?
        .iter()
        .map(|c| {
            Ok(InspectedColumn {
                name: c.try_get("name")?,
                ty: c.try_get("ty")?,
                nullable: c.try_get("nullable")?,
                primary: c.try_get("pk")?,
                default: c.try_get("dflt")?,
            })
        })
        .collect::<Result<Vec<_>, DriverError>>()?;
        let indexes = sqlx::query(
            "SELECT ic.relname::text AS name, i.indisunique AS uniq, i.indisvalid AS valid,
                    ARRAY(SELECT a.attname::text FROM unnest(i.indkey) WITH ORDINALITY k(n, o)
                          JOIN pg_attribute a ON a.attrelid = i.indrelid AND a.attnum = k.n ORDER BY k.o) AS cols
             FROM pg_index i
             JOIN pg_class ic ON ic.oid = i.indexrelid
             JOIN pg_class tc ON tc.oid = i.indrelid
             JOIN pg_namespace n ON n.oid = tc.relnamespace
             WHERE n.nspname = $1 AND tc.relname = $2 AND NOT i.indisprimary
               AND NOT EXISTS (SELECT 1 FROM pg_constraint pc WHERE pc.conindid = i.indexrelid)
             ORDER BY ic.relname",
        )
        .bind(schema)
        .bind(&name)
        .fetch_all(&mut *conn)
        .await
        .classified()?
        .iter()
        .map(|i| {
            Ok(InspectedIndex {
                name: i.try_get("name")?,
                columns: i.try_get("cols")?,
                unique: i.try_get("uniq")?,
                valid: i.try_get("valid")?,
            })
        })
        .collect::<Result<Vec<_>, DriverError>>()?;
        let constraints = sqlx::query(
            "SELECT lower(replace(constraint_type::text, ' ', '_')) || ' ' || constraint_name::text AS c
             FROM information_schema.table_constraints
             WHERE table_schema = $1 AND table_name = $2 AND constraint_type <> 'CHECK'
             ORDER BY constraint_name",
        )
        .bind(schema)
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
