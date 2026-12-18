//! MongoDB collections, validators and document indexes.
use crate::{
    Collection, Document, DocumentIndex, FieldPath, Identifier, Operation, Result, Schema,
    SchemaError, SortOrder,
};

impl Schema {
    /// Creates a collection, optionally with a validator such as
    /// `{"$jsonSchema": {...}}`.
    ///
    /// ```
    /// use migrater_schema::{Document, Schema, SortOrder};
    /// let mut schema = Schema::default();
    /// schema.create_collection("users", None)?;
    /// schema.create_document_index("users", "users_email", &[("email", SortOrder::Ascending)], true)?;
    /// assert_eq!(schema.into_operations().len(), 2);
    /// # Ok::<(), migrater_schema::SchemaError>(())
    /// ```
    pub fn create_collection(&mut self, name: &str, validator: Option<Document>) -> Result {
        self.push(Operation::CreateCollection(Collection {
            name: Identifier::new(name)?,
            validator,
        }));
        Ok(())
    }

    pub fn drop_collection(&mut self, name: &str) -> Result {
        self.push(Operation::DropCollection(Identifier::new(name)?));
        Ok(())
    }

    pub fn rename_collection(&mut self, from: &str, to: &str) -> Result {
        self.push(Operation::RenameCollection {
            from: Identifier::new(from)?,
            to: Identifier::new(to)?,
        });
        Ok(())
    }

    pub fn create_document_index(
        &mut self,
        collection: &str,
        name: &str,
        keys: &[(&str, SortOrder)],
        unique: bool,
    ) -> Result {
        if keys.is_empty() {
            return Err(SchemaError::NoColumns("a document index"));
        }
        self.push(Operation::CreateDocumentIndex(DocumentIndex {
            collection: Identifier::new(collection)?,
            name: Identifier::new(name)?,
            keys: keys
                .iter()
                .map(|(field, order)| Ok((FieldPath::new(field)?, *order)))
                .collect::<Result<_>>()?,
            unique,
        }));
        Ok(())
    }

    pub fn drop_document_index(&mut self, collection: &str, name: &str) -> Result {
        self.push(Operation::DropDocumentIndex {
            collection: Identifier::new(collection)?,
            name: Identifier::new(name)?,
        });
        Ok(())
    }

    /// Replaces the validator; `None` removes it.
    pub fn set_validator(&mut self, collection: &str, validator: Option<Document>) -> Result {
        self.push(Operation::SetValidator {
            collection: Identifier::new(collection)?,
            validator,
        });
        Ok(())
    }

    /// `updateMany(filter, update)`. `update` is an update document or an
    /// aggregation pipeline (an array).
    pub fn update_documents(
        &mut self,
        collection: &str,
        filter: Document,
        update: Document,
    ) -> Result {
        if !matches!(filter, Document::Object(_)) {
            return Err(SchemaError::Empty("an update filter object"));
        }
        if !matches!(update, Document::Object(_) | Document::Array(_)) {
            return Err(SchemaError::Empty("an update document or pipeline"));
        }
        self.push(Operation::UpdateDocuments {
            collection: Identifier::new(collection)?,
            filter,
            update,
        });
        Ok(())
    }
}
