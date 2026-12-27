//! Document operations as MongoDB command documents. The statement text is
//! JSON with keys in order (index keys are ordered), so a dry run can show
//! it and the journaled path can run it.
use migrater_core::DriverError;
use migrater_schema::{Document, Operation, SortOrder};
use mongodb::bson::{Bson, Document as Bson_};

use super::json::Json;

/// A schema document as JSON.
pub(crate) fn json(document: &Document) -> Json {
    match document {
        Document::Null => Json::Null,
        Document::Bool(value) => Json::Bool(*value),
        Document::Int(value) => Json::Int(*value),
        Document::Double(value) => Json::Double(value.0),
        Document::String(value) => Json::text(value),
        Document::Array(items) => Json::Array(items.iter().map(json).collect()),
        Document::Object(map) => {
            Json::Object(map.iter().map(|(k, v)| (k.clone(), json(v))).collect())
        }
    }
}

/// JSON to BSON, keeping key order. Integers stay 64-bit.
pub(crate) fn bson(value: &Json) -> Bson {
    match value {
        Json::Null => Bson::Null,
        Json::Bool(value) => Bson::Boolean(*value),
        Json::Int(value) => Bson::Int64(*value),
        Json::Double(value) => Bson::Double(*value),
        Json::String(text) => Bson::String(text.clone()),
        Json::Array(items) => Bson::Array(items.iter().map(bson).collect()),
        Json::Object(entries) => Bson::Document(document(entries)),
    }
}

pub(crate) fn document(entries: &[(String, Json)]) -> Bson_ {
    entries.iter().map(|(k, v)| (k.clone(), bson(v))).collect()
}

/// The command for one operation.
pub(crate) fn command(operation: &Operation) -> Result<Json, DriverError> {
    let text = |name: &migrater_schema::Identifier| Json::text(name.as_str());
    Ok(match operation {
        Operation::CreateCollection(collection) => {
            let mut command = vec![("create".to_owned(), text(&collection.name))];
            if let Some(validator) = &collection.validator {
                command.push(("validator".to_owned(), json(validator)));
            }
            Json::Object(command)
        }
        Operation::DropCollection(name) => Json::object([("drop", text(name))]),
        Operation::RenameCollection { from, to } => {
            Json::object([("renameCollection", text(from)), ("to", text(to))])
        }
        Operation::CreateDocumentIndex(index) => {
            let mut keys: Vec<(String, Json)> = Vec::new();
            for (field, order) in &index.keys {
                let direction = Json::Int(match order {
                    SortOrder::Ascending => 1,
                    SortOrder::Descending => -1,
                });
                match keys.iter_mut().find(|(key, _)| key == field.as_str()) {
                    Some((_, value)) => *value = direction,
                    None => keys.push((field.as_str().to_owned(), direction)),
                }
            }
            let index_spec = Json::object([
                ("key", Json::Object(keys)),
                ("name", text(&index.name)),
                ("unique", Json::Bool(index.unique)),
            ]);
            Json::object([
                ("createIndexes", text(&index.collection)),
                ("indexes", Json::Array(vec![index_spec])),
            ])
        }
        Operation::DropDocumentIndex { collection, name } => {
            Json::object([("dropIndexes", text(collection)), ("index", text(name))])
        }
        Operation::SetValidator {
            collection,
            validator,
        } => Json::object([
            ("collMod", text(collection)),
            (
                "validator",
                validator
                    .as_ref()
                    .map_or_else(|| Json::Object(Vec::new()), json),
            ),
        ]),
        Operation::UpdateDocuments {
            collection,
            filter,
            update,
        } => {
            let one = Json::object([
                ("q", json(filter)),
                ("u", json(update)),
                ("multi", Json::Bool(true)),
            ]);
            Json::object([
                ("update", text(collection)),
                ("updates", Json::Array(vec![one])),
            ])
        }
        other => return Err(format!("mongodb cannot run {}", other.kind()).into()),
    })
}

#[cfg(test)]
mod tests {
    use migrater_schema::Schema;

    use super::*;

    #[test]
    fn index_keys_keep_their_order() {
        let mut schema = Schema::default();
        schema
            .create_document_index(
                "users",
                "users_by_name",
                &[
                    ("last", SortOrder::Ascending),
                    ("first", SortOrder::Descending),
                ],
                false,
            )
            .unwrap();
        let text = command(&schema.into_operations()[0]).unwrap().to_string();
        assert!(text.contains(r#""key":{"last":1,"first":-1}"#), "{text}");
        let value = bson(&serde_json::from_str::<Json>(&text).unwrap());
        assert!(matches!(
            &value,
            Bson::Document(doc) if doc.keys().next().map(String::as_str) == Some("createIndexes")
        ));
    }

    #[test]
    fn a_command_survives_its_text() {
        let text = r#"{"update":"b","updates":[{"q":{"z":null,"a":[1,-2.5,true]},"u":{"é\n":9223372036854775807}}]}"#;
        let value: Json = serde_json::from_str(text).unwrap();
        assert_eq!(value.to_string(), text);
    }
}
