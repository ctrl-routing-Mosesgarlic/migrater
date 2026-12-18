use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use migrater_schema::Backend;

use crate::registry::Compiled;
use crate::{Error, Result, Version};

/// Keeps the migrations written for `backend`. Dependencies on migrations
/// written only for other backends are dropped with them, since those never
/// exist on this target.
pub(crate) fn select(migrations: Vec<Compiled>, backend: Option<Backend>) -> Vec<Compiled> {
    let Some(backend) = backend else {
        return migrations;
    };
    let (kept, dropped): (Vec<_>, Vec<_>) = migrations
        .into_iter()
        .partition(|migration| migration.targets(backend));
    let gone: BTreeSet<String> = dropped
        .iter()
        .flat_map(|m| [m.meta.name.clone(), m.meta.version.get().to_string()])
        .collect();
    kept.into_iter()
        .map(|mut migration| {
            migration
                .meta
                .depends_on
                .retain(|dependency| !gone.contains(dependency));
            migration
        })
        .collect()
}

/// Kahn's algorithm. The heap makes ties deterministic: higher priority
/// first, then lower version, whatever order the files were discovered in.
pub(crate) fn order(migrations: Vec<Compiled>) -> Result<Vec<Compiled>> {
    identities(&migrations)?;
    check_shape(&migrations)?;

    let mut waiting_on = vec![0_usize; migrations.len()];
    let mut dependents = vec![Vec::new(); migrations.len()];
    for (index, migration) in migrations.iter().enumerate() {
        for dependency in migration.meta.depends_on.iter().collect::<BTreeSet<_>>() {
            let source = find(&migrations, dependency).ok_or_else(|| Error::MissingDependency {
                migration: migration.meta.name.clone(),
                dependency: dependency.clone(),
            })?;
            if source == index {
                return Err(Error::SelfDependency(migration.meta.name.clone()));
            }
            waiting_on[index] += 1;
            dependents[source].push(index);
        }
    }

    let key = |i: usize| {
        (
            migrations[i].meta.priority,
            Reverse(migrations[i].meta.version),
            i,
        )
    };
    let mut ready: BinaryHeap<_> = (0..migrations.len())
        .filter(|&i| waiting_on[i] == 0)
        .map(key)
        .collect();
    let mut sorted = Vec::with_capacity(migrations.len());
    while let Some((_, _, index)) = ready.pop() {
        sorted.push(index);
        for &next in &dependents[index] {
            waiting_on[next] -= 1;
            if waiting_on[next] == 0 {
                ready.push(key(next));
            }
        }
    }
    if sorted.len() < migrations.len() {
        return Err(Error::Cycle(cycle_path(&migrations, &waiting_on)));
    }
    Ok(sorted
        .into_iter()
        .map(|index| migrations[index].clone())
        .collect())
}

/// Duplicate names and versions, across every source.
pub(crate) fn identities(migrations: &[Compiled]) -> Result<()> {
    let mut names = BTreeSet::new();
    let mut by_version: BTreeMap<Version, &str> = BTreeMap::new();
    for migration in migrations {
        let meta = &migration.meta;
        if !names.insert(meta.name.as_str()) {
            return Err(Error::DuplicateName(meta.name.clone()));
        }
        if let Some(other) = by_version.insert(meta.version, &meta.name) {
            return Err(Error::DuplicateVersion(
                meta.version,
                other.to_owned(),
                meta.name.clone(),
            ));
        }
    }
    Ok(())
}

/// A draft never runs. A finished migration has an up side, and a down side
/// unless it says why it has none.
fn check_shape(migrations: &[Compiled]) -> Result<()> {
    let drafts: Vec<String> = migrations
        .iter()
        .filter(|migration| migration.meta.draft)
        .map(|migration| migration.meta.name.clone())
        .collect();
    if !drafts.is_empty() {
        return Err(Error::Draft(drafts));
    }
    migrations.iter().try_for_each(finished)
}

/// The rules for a migration that is not a draft.
pub(crate) fn finished(migration: &Compiled) -> Result<()> {
    let name = || migration.meta.name.clone();
    if migration.up.is_empty() {
        return Err(Error::EmptyUp(name()));
    }
    match (&migration.meta.irreversible, migration.down.is_empty()) {
        (None, true) => Err(Error::MissingDown(name())),
        (Some(reason), _) if reason.trim().is_empty() => Err(Error::MissingDown(name())),
        (Some(_), false) => Err(Error::DownOnIrreversible(name())),
        _ => Ok(()),
    }
}

/// A reference is a name or a 14 digit version. Names start with a letter,
/// so the two never overlap.
pub(crate) fn find(migrations: &[Compiled], reference: &str) -> Option<usize> {
    let version = reference.parse().ok();
    migrations.iter().position(|migration| {
        migration.meta.name == reference || Some(migration.meta.version.get()) == version
    })
}

/// Every unsorted node has an unsorted dependency, so this walk must repeat.
fn cycle_path(migrations: &[Compiled], waiting_on: &[usize]) -> Vec<String> {
    let mut path: Vec<usize> = waiting_on.iter().position(|&n| n > 0).into_iter().collect();
    while let Some(&current) = path.last() {
        let next = migrations[current]
            .meta
            .depends_on
            .iter()
            .filter_map(|reference| find(migrations, reference))
            .find(|&index| waiting_on[index] > 0);
        let Some(next) = next else { break };
        if let Some(start) = path.iter().position(|&index| index == next) {
            path.drain(..start);
            path.push(next);
            break;
        }
        path.push(next);
    }
    path.into_iter()
        .map(|index| migrations[index].meta.name.clone())
        .collect()
}
