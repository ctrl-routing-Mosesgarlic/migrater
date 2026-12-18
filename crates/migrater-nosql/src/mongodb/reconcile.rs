//! Every MongoDB step is idempotent (D15, D16): before creating, check
//! `listCollections` and `listIndexes`; after a takeover, a step whose
//! effect already exists is skipped rather than failed.
use migrater_core::DriverError;
use mongodb::Database;
use mongodb::bson::{Document, doc};

use crate::mongodb::classify;

pub(crate) async fn collection_exists(db: &Database, name: &str) -> Result<bool, DriverError> {
    let names = db
        .list_collection_names()
        .filter(doc! { "name": name })
        .await
        .map_err(classify)?;
    Ok(!names.is_empty())
}

pub(crate) async fn index_exists(
    db: &Database,
    collection: &str,
    index: &str,
) -> Result<bool, DriverError> {
    if !collection_exists(db, collection).await? {
        return Ok(false);
    }
    let names = db
        .collection::<Document>(collection)
        .list_index_names()
        .await
        .map_err(classify)?;
    Ok(names.iter().any(|name| name == index))
}

/// Whether a command's effect is already present, so running it again
/// would be redundant or fail.
pub(crate) async fn already_done(db: &Database, command: &Document) -> Result<bool, DriverError> {
    let Some((verb, _)) = command.iter().next() else {
        return Ok(false);
    };
    let text = |key: &str| command.get_str(key).unwrap_or_default().to_owned();
    match verb.as_str() {
        "create" => collection_exists(db, &text("create")).await,
        "drop" => Ok(!collection_exists(db, &text("drop")).await?),
        "renameCollection" => Ok(!collection_exists(db, &text("renameCollection")).await?
            && collection_exists(db, &text("to")).await?),
        "dropIndexes" => Ok(!index_exists(db, &text("dropIndexes"), &text("index")).await?),
        "createIndexes" => {
            let collection = text("createIndexes");
            let indexes = command
                .get_array("indexes")
                .map_err(|e| Box::new(e) as DriverError)?;
            for index in indexes {
                let name = index
                    .as_document()
                    .and_then(|i| i.get_str("name").ok())
                    .unwrap_or_default();
                if !index_exists(db, &collection, name).await? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}
