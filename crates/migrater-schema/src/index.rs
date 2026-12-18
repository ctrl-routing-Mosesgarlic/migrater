use crate::ident::identifiers;
use crate::{Identifier, Index, Operation, Result, SchemaError, validate};

/// Options for `Schema::create_index`.
#[derive(Debug)]
pub struct IndexBuilder {
    index: Result<Index>,
}

impl IndexBuilder {
    pub(crate) fn new(name: &str, table: &str, columns: &[&str]) -> Self {
        let index = (|| {
            Ok(Index {
                name: Identifier::new(name)?,
                table: Identifier::new(table)?,
                columns: identifiers(columns)?,
                unique: false,
                concurrently: false,
            })
        })();
        Self { index }
    }

    pub fn unique(&mut self) -> &mut Self {
        if let Ok(index) = &mut self.index {
            index.unique = true;
        }
        self
    }

    /// Build without blocking writes where the backend supports it
    /// (PostgreSQL). The step then runs outside a transaction, journaled.
    pub fn concurrently(&mut self) -> &mut Self {
        if let Ok(index) = &mut self.index {
            index.concurrently = true;
        }
        self
    }

    pub(crate) fn finish(self) -> Result<Operation> {
        let operation = Operation::CreateIndex(self.index?);
        validate::operation(&operation)?;
        Ok(operation)
    }
}

impl From<SchemaError> for IndexBuilder {
    fn from(error: SchemaError) -> Self {
        Self { index: Err(error) }
    }
}
