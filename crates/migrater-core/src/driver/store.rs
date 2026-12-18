use std::future::Future;

use migrater_schema::ObjectKind;

use super::Outcome;
use crate::{HistoryChange, JournalEntry, SeedRecord, Snapshot};

/// Reads and writes `_migrater_history`, `_migrater_objects` and
/// `_migrater_seeds` through the run's session or its transaction.
pub trait HistoryStore: Send {
    fn snapshot(&mut self) -> impl Future<Output = Outcome<Snapshot>> + Send;
    fn record(&mut self, change: &HistoryChange) -> impl Future<Output = Outcome<()>> + Send;
    fn seeds(&mut self) -> impl Future<Output = Outcome<Vec<SeedRecord>>> + Send;
    fn record_seed(
        &mut self,
        name: &str,
        checksum: &crate::Checksum,
    ) -> impl Future<Output = Outcome<()>> + Send;
}

/// Appends to `_migrater_journal` through the run's session or transaction.
pub trait JournalStore: Send {
    fn journal(&mut self, entry: &JournalEntry) -> impl Future<Output = Outcome<()>> + Send;
}

/// Reads the actual schema through the run's session.
pub trait SchemaInspector: Send {
    fn inspect(&mut self) -> impl Future<Output = Outcome<SchemaSnapshot>> + Send;
}

/// The schema as the database reports it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SchemaSnapshot {
    pub objects: Vec<InspectedObject>,
}

impl SchemaSnapshot {
    pub fn find(&self, kind: ObjectKind, name: &str) -> Option<&InspectedObject> {
        self.objects
            .iter()
            .find(|object| object.kind == kind && object.name == name)
    }

    /// Whether an index exists, on any table or collection.
    pub fn index(&self, name: &str) -> Option<&InspectedIndex> {
        self.objects
            .iter()
            .flat_map(|object| &object.indexes)
            .find(|index| index.name == name)
    }
}

/// A table, view or collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectedObject {
    pub kind: ObjectKind,
    pub name: String,
    pub columns: Vec<InspectedColumn>,
    pub indexes: Vec<InspectedIndex>,
    /// Named constraints, as `kind name` (`unique users_email_key`).
    pub constraints: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectedColumn {
    pub name: String,
    /// The type as the database spells it.
    pub ty: String,
    pub nullable: bool,
    pub primary: bool,
    pub default: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectedIndex {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
    /// `false` for a PostgreSQL index left invalid by a failed concurrent build.
    pub valid: bool,
}
