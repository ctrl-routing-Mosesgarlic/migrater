use std::collections::BTreeSet;

use super::forward::check_history;
use super::graph::find;
use super::{Plan, Step};
use crate::registry::Compiled;
use crate::{Checksum, Direction, Error, Result, Reversibility, Snapshot, Version};

/// The last `batches` batches, undone in recorded order (`ordinal`
/// descending). Refused whole, before any write, when a step is
/// irreversible, its down side was edited, or an applied migration outside
/// the selection depends on one inside it (D18).
pub(crate) fn rollback(ordered: &[Compiled], snapshot: &Snapshot, batches: u32) -> Result<Plan> {
    check_history(ordered, snapshot)?;
    let mut recorded: Vec<i64> = snapshot.applied.iter().map(|row| row.batch).collect();
    recorded.sort_unstable();
    recorded.dedup();
    let count = usize::try_from(batches).unwrap_or(usize::MAX);
    if count > recorded.len() {
        return Err(Error::TooManySteps {
            requested: batches,
            available: recorded.len(),
        });
    }
    let chosen: BTreeSet<i64> = recorded.iter().rev().take(count).copied().collect();
    let mut rows: Vec<_> = snapshot
        .applied
        .iter()
        .filter(|row| chosen.contains(&row.batch))
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.ordinal));
    let leaving: BTreeSet<Version> = rows.iter().map(|row| row.version).collect();

    let mut steps = Vec::with_capacity(rows.len());
    for row in &rows {
        let Some(migration) = ordered.iter().find(|m| m.meta.version == row.version) else {
            return Err(Error::MissingDefinition(row.name.clone()));
        };
        if let Reversibility::Irreversible(reason) = migration.meta.reversibility() {
            return Err(Error::Irreversible(
                migration.meta.name.clone(),
                reason.to_owned(),
            ));
        }
        if Checksum::of_down(migration) != row.down_checksum {
            return Err(Error::DownEdited(migration.meta.name.clone()));
        }
        steps.push(Step {
            version: migration.meta.version,
            name: migration.meta.name.clone(),
            checksum: Checksum::of(migration),
            down_checksum: row.down_checksum.clone(),
            transaction: migration.meta.transaction,
            operations: migration.down.clone(),
            source: migration.source.clone(),
        });
    }

    // An applied migration that stays must not depend on one that leaves.
    for row in snapshot
        .applied
        .iter()
        .filter(|row| !leaving.contains(&row.version))
    {
        let Some(staying) = ordered.iter().find(|m| m.meta.version == row.version) else {
            continue;
        };
        for dependency in &staying.meta.depends_on {
            let Some(index) = find(ordered, dependency) else {
                continue;
            };
            if leaving.contains(&ordered[index].meta.version) {
                return Err(Error::Dependents {
                    migration: ordered[index].meta.name.clone(),
                    dependent: staying.meta.name.clone(),
                });
            }
        }
    }

    Ok(Plan {
        batch: chosen.iter().max().copied().unwrap_or(0),
        direction: Direction::Down,
        steps,
    })
}
