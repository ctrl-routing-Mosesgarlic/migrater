//! Document operations as MongoDB command documents. The statement text is
//! JSON with keys in order (index keys are ordered), so a dry run can show
//! it and the journaled path can run it.
use migrater_core::DriverError;
use migrater_schema::{Document, Operation, SortOrder};
use mongodb::bson::{Bson, Document as Bson_};
use serde_json::{Map, Value, json};

/// A schema document as JSON.
pub(crate) fn json(document: &Document) -> Value {
    match document {
        Document::Null => Value::Null,
        Document::Bool(value) => json!(value),
        Document::Int(value) => json!(value),
        Document::Double(value) => json!(value.0),
        Document::String(value) => json!(value),
        Document::Array(items) => Value::Array(items.iter().map(json).collect()),
        Document::Object(map) => {
            Value::Object(map.iter().map(|(k, v)| (k.clone(), json(v))).collect())
        }
    }
}

/// JSON to BSON, keeping key order. Integers stay 64-bit.
pub(crate) fn bson(value: &Value) -> Bson {
    match value {
        Value::Null => Bson::Null,
        Value::Bool(value) => Bson::Boolean(*value),
        Value::Number(number) => match number.as_i64() {
            Some(int) => Bson::Int64(int),
            None => Bson::Double(number.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(text) => Bson::String(text.clone()),
        Value::Array(items) => Bson::Array(items.iter().map(bson).collect()),
        Value::Object(map) => Bson::Document(document(map)),
    }
}

pub(crate) fn document(map: &Map<String, Value>) -> Bson_ {
    map.iter().map(|(k, v)| (k.clone(), bson(v))).collect()
}

/// The command for one operation.
pub(crate) fn command(operation: &Operation) -> Result<Value, DriverError> {
    Ok(match operation {
        Operation::CreateCollection(collection) => {
            let mut command = Map::new();
            command.insert("create".into(), json!(collection.name.as_str()));
            if let Some(validator) = &collection.validator {
                command.insert("validator".into(), json(validator));
            }
            Value::Object(command)
        }
        Operation::DropCollection(name) => json!({ "drop": name.as_str() }),
        Operation::RenameCollection { from, to } => {
            json!({ "renameCollection": from.as_str(), "to": to.as_str() })
        }
        Operation::CreateDocumentIndex(index) => {
            let mut keys = Map::new();
            for (field, order) in &index.keys {
                let direction = match order {
                    SortOrder::Ascending => 1,
                    SortOrder::Descending => -1,
                };
                keys.insert(field.as_str().to_owned(), json!(direction));
            }
            json!({
                "createIndexes": index.collection.as_str(),
                "indexes": [{ "key": keys, "name": index.name.as_str(), "unique": index.unique }],
            })
        }
        Operation::DropDocumentIndex { collection, name } => {
            json!({ "dropIndexes": collection.as_str(), "index": name.as_str() })
        }
        Operation::SetValidator {
            collection,
            validator,
        } => json!({
            "collMod": collection.as_str(),
            "validator": validator.as_ref().map_or_else(|| json!({}), json),
        }),
        Operation::UpdateDocuments {
            collection,
            filter,
            update,
        } => json!({
            "update": collection.as_str(),
            "updates": [{ "q": json(filter), "u": json(update), "multi": true }],
        }),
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
        let value = bson(&serde_json::from_str::<Value>(&text).unwrap());
        assert!(matches!(
            &value,
            Bson::Document(doc) if doc.keys().next().map(String::as_str) == Some("createIndexes")
        ));
    }
}
