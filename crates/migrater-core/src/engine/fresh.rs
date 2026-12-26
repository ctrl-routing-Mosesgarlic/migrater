//! `migrate:fresh` drops only what the inventory says Migrater created (D17).
use migrater_schema::{Identifier, ObjectKind, Operation};

use super::execute::Work;
use super::{Migrator, Planned, Validated, forward};
use crate::driver::{Capability, SchemaSnapshot};
use crate::plan;
use crate::{Error, ManagedObject, Result, Snapshot};

impl Migrator<Validated> {
    /// Drops the managed objects, clears history and replays everything
    /// (D17). Reads the inventory and schema without side effects (D1).
    pub async fn plan_fresh(self) -> Result<Migrator<Planned>> {
        plan::pending(&self.state.ordered, &self.snapshot, true)?;
        let inventory = self.driver.read_inventory().await.map_err(Error::Driver)?;
        let schema = self.driver.read_schema().await.map_err(Error::Driver)?;
        let reset = drops(&inventory, &schema)?;
        let up = plan::pending(&self.state.ordered, &Snapshot::default(), true)?;
        let replay: Vec<Operation> = up
            .steps
            .iter()
            .flat_map(|step| &step.operations)
            .filter(|operation| self.driver.capability(operation) != Capability::Skip)
            .cloned()
            .collect();
        let leftovers = self
            .driver
            .read_leftovers(&replay, &reset)
            .await
            .map_err(Error::Driver)?;
        if !leftovers.is_empty() {
            return Err(Error::Leftovers(leftovers));
        }
        let mut works = vec![Work::Reset {
            operations: reset.clone(),
        }];
        works.extend(forward(&up));
        Ok(self.planned(up, works, Some("migrate:fresh"), reset))
    }
}

/// Whether a managed table, view or collection is gone: a reset has begun.
pub(crate) fn begun(inventory: &[ManagedObject], schema: &SchemaSnapshot) -> bool {
    inventory.iter().any(|managed| {
        matches!(
            managed.object.kind,
            ObjectKind::Table | ObjectKind::View | ObjectKind::Collection
        ) && schema
            .find(managed.object.kind, managed.object.name.as_str())
            .is_none()
    })
}

/// The drop operations for a reset, newest objects first. Refuses when the
/// database holds a table or collection the inventory does not list.
pub(crate) fn drops(
    inventory: &[ManagedObject],
    schema: &SchemaSnapshot,
) -> Result<Vec<Operation>> {
    let managed = |kind: ObjectKind, name: &str| {
        inventory
            .iter()
            .any(|object| object.object.kind == kind && object.object.name.as_str() == name)
    };
    let unmanaged: Vec<String> = schema
        .objects
        .iter()
        .filter(|object| !object.name.starts_with("_migrater_"))
        .filter(|object| !managed(object.kind, &object.name))
        .map(|object| format!("{} {}", object.kind.as_str(), object.name))
        .collect();
    if !unmanaged.is_empty() {
        return Err(Error::Unmanaged(unmanaged));
    }
    Ok(managed_drops(inventory, schema))
}

/// The drop operations for the managed objects that are there.
pub(crate) fn managed_drops(
    inventory: &[ManagedObject],
    schema: &SchemaSnapshot,
) -> Vec<Operation> {
    let mut ordered: Vec<&ManagedObject> = inventory.iter().collect();
    // Stable sort keeps insertion order within one migration; reversing
    // drops the newest first, so dependents go before what they depend on.
    ordered.sort_by_key(|object| object.created_by);
    ordered.reverse();
    let mut operations = Vec::new();
    for object in ordered {
        let name: &Identifier = &object.object.name;
        // Indexes and triggers go with their tables.
        let present = schema.find(object.object.kind, name.as_str()).is_some();
        match object.object.kind {
            ObjectKind::Table if present => operations.push(Operation::DropTable(name.clone())),
            ObjectKind::Collection if present => {
                operations.push(Operation::DropCollection(name.clone()));
            }
            ObjectKind::View if present => {
                operations.push(Operation::raw_sql(format!("DROP VIEW {name}")))
            }
            ObjectKind::Sequence => operations.push(Operation::raw_sql(format!(
                "DROP SEQUENCE IF EXISTS {name}"
            ))),
            ObjectKind::Type => {
                operations.push(Operation::raw_sql(format!("DROP TYPE IF EXISTS {name}")))
            }
            ObjectKind::Function => operations.push(Operation::raw_sql(format!(
                "DROP FUNCTION IF EXISTS {name}"
            ))),
            _ => {}
        }
    }
    operations
}

#[cfg(test)]
mod tests {
    use migrater_schema::ObjectRef;

    use super::*;
    use crate::Version;
    use crate::driver::InspectedObject;

    fn table(name: &str) -> InspectedObject {
        InspectedObject {
            kind: ObjectKind::Table,
            name: name.into(),
            columns: Vec::new(),
            indexes: Vec::new(),
            constraints: Vec::new(),
        }
    }

    fn managed(name: &str, version: u64) -> ManagedObject {
        ManagedObject {
            object: ObjectRef {
                kind: ObjectKind::Table,
                name: Identifier::new(name).unwrap(),
            },
            created_by: Version::new(version).unwrap(),
        }
    }

    #[test]
    fn newest_first_and_unmanaged_refused() {
        let schema = SchemaSnapshot {
            objects: vec![table("users"), table("posts"), table("_migrater_history")],
        };
        let inventory = [
            managed("users", 20_260_101_000_000),
            managed("posts", 20_260_102_000_000),
        ];
        let ops = drops(&inventory, &schema).unwrap();
        assert_eq!(
            ops[0],
            Operation::DropTable(Identifier::new("posts").unwrap())
        );
        let mut extra = schema.clone();
        extra.objects.push(table("external_notes"));
        assert!(
            matches!(drops(&inventory, &extra), Err(Error::Unmanaged(names)) if names == ["table external_notes"])
        );
    }
}
