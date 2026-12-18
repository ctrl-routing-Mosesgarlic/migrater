//! Collections and their indexes, as the server lists them.
use migrater_core::{DriverError, InspectedIndex, InspectedObject, SchemaSnapshot};
use migrater_schema::ObjectKind;
use mongodb::Database;
use mongodb::bson::Document;

use crate::mongodb::classify;

pub(crate) async fn inspect(db: &Database) -> Result<SchemaSnapshot, DriverError> {
    let mut names = db.list_collection_names().await.map_err(classify)?;
    names.retain(|name| !name.starts_with("system."));
    names.sort();
    let mut snapshot = SchemaSnapshot::default();
    for name in names {
        let mut cursor = db
            .collection::<Document>(&name)
            .list_indexes()
            .await
            .map_err(classify)?;
        let mut indexes = Vec::new();
        while cursor.advance().await.map_err(classify)? {
            let model = cursor.deserialize_current().map_err(classify)?;
            let Some(options) = model.options else {
                continue;
            };
            let Some(index) = options.name else { continue };
            if index == "_id_" {
                continue;
            }
            indexes.push(InspectedIndex {
                name: index,
                columns: model.keys.keys().cloned().collect(),
                unique: options.unique.unwrap_or(false),
                valid: true,
            });
        }
        snapshot.objects.push(InspectedObject {
            kind: ObjectKind::Collection,
            name,
            columns: Vec::new(),
            indexes,
            constraints: Vec::new(),
        });
    }
    Ok(snapshot)
}
