//! Graphs, ties, cycles, drift and rollback selection (guide §6.4).
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

mod offline;

use migrater_core::{
    AppliedRow, Error, FileMigration, MigrationMeta, Migrator, OpenStep, Registry, Snapshot,
    StepResult, Version,
};
use migrater_schema::Operation;
use proptest::prelude::*;

fn migration(version: u64, name: &str, depends_on: &[&str], priority: i32) -> FileMigration {
    let mut meta = MigrationMeta::new(Version::new(version).unwrap(), name);
    meta.depends_on = depends_on.iter().map(|d| (*d).to_owned()).collect();
    meta.priority = priority;
    FileMigration {
        meta,
        up: vec![Operation::raw_sql(format!(
            "CREATE TABLE {name} (id INTEGER)"
        ))],
        down: vec![Operation::raw_sql(format!("DROP TABLE {name}"))],
    }
}

fn registry(migrations: &[FileMigration]) -> Registry {
    migrations
        .iter()
        .cloned()
        .fold(Registry::default(), Registry::with)
}

fn plan(migrations: &[FileMigration], snapshot: Snapshot) -> migrater_core::Result<Vec<String>> {
    let planned = Migrator::new(registry(migrations), offline::Offline, snapshot)
        .validate()?
        .plan()?;
    Ok(planned
        .preview()
        .steps
        .iter()
        .map(|s| s.name.clone())
        .collect())
}

/// History as if `names` were applied in that order, one batch each.
fn applied(migrations: &[FileMigration], names: &[(&str, i64)]) -> Snapshot {
    let compiled = registry(migrations).compile().unwrap();
    Snapshot {
        applied: names
            .iter()
            .enumerate()
            .map(|(ordinal, (name, batch))| {
                let m = compiled.iter().find(|m| m.meta.name == *name).unwrap();
                AppliedRow {
                    version: m.meta.version,
                    name: m.meta.name.clone(),
                    checksum: m.checksum(),
                    down_checksum: m.down_checksum(),
                    batch: *batch,
                    ordinal: i64::try_from(ordinal).unwrap() + 1,
                    applied_at: "2026-12-18 00:00:00".into(),
                }
            })
            .collect(),
        open: Vec::new(),
    }
}

fn graph() -> Vec<FileMigration> {
    vec![
        migration(20_260_101_000_001, "a", &[], 0),
        migration(20_260_101_000_002, "b", &["a"], 0),
        migration(20_260_101_000_003, "c", &["a"], 5),
        migration(20_260_101_000_004, "d", &["b", "20260101000003"], 0),
        migration(20_260_101_000_005, "e", &[], 0),
    ]
}

proptest! {
    #[test]
    fn discovery_order_never_matters(seed in any::<u64>()) {
        let mut shuffled = graph();
        let mut state = seed;
        for i in (1..shuffled.len()).rev() {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let j = usize::try_from(state >> 33).unwrap() % (i + 1);
            shuffled.swap(i, j);
        }
        let order = plan(&shuffled, Snapshot::default()).unwrap();
        prop_assert_eq!(order, ["a", "c", "b", "d", "e"]);
    }
}

#[test]
fn every_order_respects_dependencies() {
    let order = plan(&graph(), Snapshot::default()).unwrap();
    for m in graph() {
        let at = order.iter().position(|n| *n == m.meta.name).unwrap();
        for dependency in &m.meta.depends_on {
            let dep = graph()
                .into_iter()
                .find(|g| &g.meta.name == dependency || g.meta.version.to_string() == *dependency)
                .unwrap();
            assert!(order.iter().position(|n| *n == dep.meta.name).unwrap() < at);
        }
    }
}

#[test]
fn cycles_self_and_missing_dependencies_explain_themselves() {
    let cycle = [
        migration(20_260_101_000_001, "a", &["c"], 0),
        migration(20_260_101_000_002, "b", &["a"], 0),
        migration(20_260_101_000_003, "c", &["b"], 0),
    ];
    assert_eq!(
        plan(&cycle, Snapshot::default()).unwrap_err().to_string(),
        "dependency cycle: a -> c -> b -> a"
    );
    let itself = [migration(20_260_101_000_001, "a", &["a"], 0)];
    assert!(matches!(
        plan(&itself, Snapshot::default()),
        Err(Error::SelfDependency(_))
    ));
    let duplicate = [
        migration(20_260_101_000_001, "a", &[], 0),
        migration(20_260_101_000_001, "b", &[], 0),
    ];
    assert!(matches!(
        plan(&duplicate, Snapshot::default()),
        Err(Error::DuplicateVersion(..))
    ));
    let same_name = [
        migration(20_260_101_000_001, "a", &[], 0),
        migration(20_260_101_000_002, "a", &[], 0),
    ];
    assert!(matches!(
        plan(&same_name, Snapshot::default()),
        Err(Error::DuplicateName(_))
    ));
}

#[test]
fn drift_is_refused() {
    let all = graph();
    let history = applied(&all, &[("a", 1)]);
    let mut edited = all.clone();
    edited[0].up = vec![Operation::raw_sql("CREATE TABLE a (id BIGINT)")];
    assert!(matches!(
        plan(&edited, history.clone()),
        Err(Error::Edited(_))
    ));
    let newest = applied(&all, &[("e", 1)]);
    assert!(matches!(
        plan(&all[..4], newest),
        Err(Error::MissingDefinition(_))
    ));
    let mut interrupted = history;
    interrupted.open.push(OpenStep {
        run_id: "r".into(),
        version: 20_260_101_000_002,
        direction: migrater_core::Direction::Up,
        step: 2,
        result: None,
    });
    assert_eq!(
        plan(&all, interrupted.clone()).unwrap_err().kind(),
        migrater_core::FailureKind::RecoveryRequired
    );
    interrupted.open[0].step = 1;
    interrupted.open[0].result = Some(StepResult::Failed);
    assert_eq!(
        plan(&all, interrupted).unwrap(),
        ["c", "b", "d", "e"],
        "a clean first-statement failure does not block"
    );
}

#[test]
fn late_lower_versions_need_permission() {
    let all = graph();
    let history = applied(&all, &[("a", 1), ("e", 1)]);
    let error = plan(&all, history.clone()).unwrap_err();
    assert!(
        matches!(error, Error::OutOfOrder(ref names) if names.len() == 3),
        "{error}"
    );
    let mut context = migrater_core::RunContext::default();
    context.policy.allow_out_of_order = true;
    let planned = Migrator::new(registry(&all), offline::Offline, history)
        .with_context(context)
        .validate()
        .unwrap()
        .plan()
        .unwrap();
    assert_eq!(planned.preview().steps.len(), 3);
}

#[test]
fn rollback_uses_recorded_order_and_refuses_unsafe_plans() {
    let all = graph();
    let history = applied(&all, &[("a", 1), ("c", 2), ("b", 2), ("e", 3)]);
    let rollback = |history: &Snapshot, batches| {
        Migrator::new(registry(&all), offline::Offline, history.clone())
            .validate()
            .and_then(|m| m.plan_rollback(batches))
            .map(|p| {
                p.preview()
                    .steps
                    .iter()
                    .map(|s| s.name.clone())
                    .collect::<Vec<_>>()
            })
    };
    assert_eq!(rollback(&history, 2).unwrap(), ["e", "b", "c"]);
    assert!(matches!(
        rollback(&history, 4),
        Err(Error::TooManySteps {
            requested: 4,
            available: 3
        })
    ));
    // `b` and `c` stay applied but depend on `a`.
    let partial = applied(&all, &[("b", 2), ("a", 3), ("c", 3)]);
    assert!(matches!(
        rollback(&partial, 1),
        Err(Error::Dependents { .. })
    ));
    let mut irreversible = all.clone();
    irreversible[4].down.clear();
    irreversible[4].meta.irreversible = Some("drops data".into());
    let history = applied(&irreversible, &[("e", 1)]);
    let refused = Migrator::new(registry(&irreversible), offline::Offline, history)
        .validate()
        .unwrap()
        .plan_rollback(1);
    assert!(matches!(refused, Err(Error::Irreversible(..))));
    let mut down_edited = applied(&all, &[("a", 1)]);
    down_edited.applied[0].down_checksum =
        migrater_core::Checksum::from_stored(format!("sha256:v1:{}", "0".repeat(64)));
    assert!(matches!(
        rollback(&down_edited, 1),
        Err(Error::DownEdited(_))
    ));
}

#[test]
fn drafts_never_plan_and_cannot_be_depended_on() {
    let mut draft = migration(20_260_101_000_001, "a", &[], 0);
    draft.meta.draft = true;
    draft.up.clear();
    draft.down.clear();
    let error = plan(std::slice::from_ref(&draft), Snapshot::default()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "draft migrations cannot run: a; finish them and remove `draft = true`"
    );
    let dependent = migration(20_260_101_000_002, "b", &["a"], 0);
    let validation = futures_validate(&[draft, dependent]);
    assert!(matches!(validation, Err(Error::DraftDependency { .. })));
}

fn futures_validate(
    migrations: &[FileMigration],
) -> migrater_core::Result<migrater_core::Validation> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(migrater_core::validate(
        &registry(migrations),
        &offline::Offline,
        true,
    ))
}
