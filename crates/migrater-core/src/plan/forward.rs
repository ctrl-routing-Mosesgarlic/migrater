use std::collections::{BTreeMap, BTreeSet};

use super::{Plan, Step};
use crate::registry::Compiled;
use crate::{Batch, Checksum, Direction, Error, Result, Snapshot, Version};

/// Compares the ordered registry with history and keeps what is pending.
/// Refuses drift, unfinished journaled steps and, unless allowed, pending
/// migrations older than the newest applied one.
pub(crate) fn pending(
    ordered: &[Compiled],
    snapshot: &Snapshot,
    allow_out_of_order: bool,
) -> Result<Plan> {
    check_history(ordered, snapshot)?;
    let applied: BTreeSet<Version> = snapshot.applied.iter().map(|row| row.version).collect();
    let newest = applied.iter().max().copied();
    let waiting: Vec<&Compiled> = ordered
        .iter()
        .filter(|migration| !applied.contains(&migration.meta.version))
        .collect();
    let late: Vec<String> = waiting
        .iter()
        .filter(|migration| newest.is_some_and(|newest| migration.meta.version < newest))
        .map(|migration| migration.meta.name.clone())
        .collect();
    if !late.is_empty() && !allow_out_of_order {
        return Err(Error::OutOfOrder(late));
    }
    let steps = waiting
        .into_iter()
        .map(|migration| Step {
            version: migration.meta.version,
            name: migration.meta.name.clone(),
            checksum: Checksum::of(migration),
            down_checksum: Checksum::of_down(migration),
            transaction: migration.meta.transaction,
            operations: migration.up.clone(),
            source: migration.source.clone(),
        })
        .collect();
    Ok(Plan {
        batch: Batch::next_after(snapshot.highest_batch()).get(),
        direction: Direction::Up,
        steps,
    })
}

/// Refuses while a step of an earlier run may have left partial work.
pub(crate) fn check_open(ordered: &[Compiled], snapshot: &Snapshot) -> Result<()> {
    let blocking: Vec<String> = snapshot
        .blocking()
        .map(|open| {
            let name = ordered
                .iter()
                .find(|m| m.meta.version.get() == open.version)
                .map_or_else(
                    || match open.version {
                        0 => "migrate:fresh".to_owned(),
                        version => version.to_string(),
                    },
                    |m| m.meta.name.clone(),
                );
            format!(
                "{name} ({} statement {})",
                open.direction.as_str(),
                open.step
            )
        })
        .collect();
    if !blocking.is_empty() {
        return Err(Error::RecoveryRequired(blocking));
    }
    Ok(())
}

/// Every applied row must match a definition, unedited, and no earlier run
/// may have stopped part-way.
pub(crate) fn check_history(ordered: &[Compiled], snapshot: &Snapshot) -> Result<()> {
    check_open(ordered, snapshot)?;
    let known: BTreeMap<Version, &Compiled> = ordered
        .iter()
        .map(|migration| (migration.meta.version, migration))
        .collect();
    for row in &snapshot.applied {
        let migration = known
            .get(&row.version)
            .ok_or_else(|| Error::MissingDefinition(row.name.clone()))?;
        if Checksum::of(migration) != row.checksum {
            return Err(Error::Edited(row.name.clone()));
        }
    }
    Ok(())
}
