//! Objects Migrater created, so `migrate:fresh` drops only those (D17).
use migrater_schema::{ObjectKind, ObjectRef, Operation};

use crate::Version;

/// One change to `_migrater_objects`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InventoryChange {
    Add { object: ObjectRef, version: Version },
    Remove(ObjectRef),
    Rename { from: ObjectRef, to: ObjectRef },
}

/// A managed object, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedObject {
    pub object: ObjectRef,
    pub created_by: Version,
}

/// The inventory changes one direction of a migration implies.
pub fn changes(version: Version, operations: &[Operation]) -> Vec<InventoryChange> {
    let object = |kind, name: &migrater_schema::Identifier| ObjectRef {
        kind,
        name: name.clone(),
    };
    let mut out = Vec::new();
    for operation in operations {
        match operation {
            Operation::CreateTable(table) => out.push(InventoryChange::Add {
                object: object(ObjectKind::Table, &table.name),
                version,
            }),
            Operation::DropTable(name) => {
                out.push(InventoryChange::Remove(object(ObjectKind::Table, name)))
            }
            Operation::RenameTable { from, to } => out.push(InventoryChange::Rename {
                from: object(ObjectKind::Table, from),
                to: object(ObjectKind::Table, to),
            }),
            Operation::CreateIndex(index) => out.push(InventoryChange::Add {
                object: object(ObjectKind::Index, &index.name),
                version,
            }),
            Operation::DropIndex { name, .. } => {
                out.push(InventoryChange::Remove(object(ObjectKind::Index, name)))
            }
            Operation::RawSql(raw) => {
                out.extend(raw.owns.iter().map(|owned| InventoryChange::Add {
                    object: owned.clone(),
                    version,
                }))
            }
            Operation::CreateCollection(collection) => out.push(InventoryChange::Add {
                object: object(ObjectKind::Collection, &collection.name),
                version,
            }),
            Operation::DropCollection(name) => out.push(InventoryChange::Remove(object(
                ObjectKind::Collection,
                name,
            ))),
            Operation::RenameCollection { from, to } => out.push(InventoryChange::Rename {
                from: object(ObjectKind::Collection, from),
                to: object(ObjectKind::Collection, to),
            }),
            Operation::CreateDocumentIndex(index) => out.push(InventoryChange::Add {
                object: object(ObjectKind::Index, &index.name),
                version,
            }),
            Operation::DropDocumentIndex { name, .. } => {
                out.push(InventoryChange::Remove(object(ObjectKind::Index, name)))
            }
            Operation::AddColumn { .. }
            | Operation::RenameColumn { .. }
            | Operation::ChangeColumn { .. }
            | Operation::DropColumn { .. }
            | Operation::AddPrimaryKey { .. }
            | Operation::AddUnique { .. }
            | Operation::AddForeignKey { .. }
            | Operation::AddCheck { .. }
            | Operation::DropConstraint { .. }
            | Operation::Custom { .. }
            | Operation::SetValidator { .. }
            | Operation::UpdateDocuments { .. } => {}
            // `Operation` is non-exhaustive across crates; an unknown
            // variant creates no tracked object.
            _ => {}
        }
    }
    out
}
