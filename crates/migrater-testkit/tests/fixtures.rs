//! The declarative fixture projects load, plan and apply through the facade
//! exactly as `cargo db` would, and reads leave them untouched.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use migrater::{Database, MigrationState, Overrides, ResolvedConfig, SeedOptions};
use migrater_testkit::{fixtures, fsdiff};

async fn database(dir: &std::path::Path) -> Database {
    let config = ResolvedConfig::load(&Overrides {
        working_dir: Some(dir.to_owned()),
        variables: Some(Default::default()),
        ..Overrides::default()
    })
    .unwrap();
    assert_eq!(
        config.root, dir,
        "paths resolve against the configuration file"
    );
    Database::connect(config).await.unwrap()
}

async fn apply(project: &str) -> (tempfile::TempDir, Database) {
    let dir = fixtures::project(project).unwrap();
    let db = database(dir.path()).await;
    let before = fsdiff::Snapshot::of(dir.path()).unwrap();
    let registry = db.registry().unwrap();
    assert!(
        db.status(&registry)
            .await
            .unwrap()
            .iter()
            .all(|row| row.state == MigrationState::Pending)
    );
    assert!(
        before
            .changes(&fsdiff::Snapshot::of(dir.path()).unwrap())
            .is_empty(),
        "status wrote nothing"
    );
    let report = db
        .migrator(registry.clone())
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan()
        .unwrap()
        .execute()
        .await
        .unwrap();
    assert_eq!(report.batch, Some(1));
    assert!(
        db.status(&registry)
            .await
            .unwrap()
            .iter()
            .all(|row| row.state == MigrationState::Applied)
    );
    (dir, db)
}

#[tokio::test]
async fn toml_only_applies_and_seeds() {
    let (_dir, db) = apply("projects/toml-only").await;
    let report = db
        .seed(
            &db.registry().unwrap(),
            &db.seeders().unwrap(),
            &SeedOptions::default(),
        )
        .await
        .unwrap();
    assert_eq!(report.seeded, ["demo_users"]);
}

#[tokio::test]
async fn sql_only_applies_pairs_orphans_and_owned_objects() {
    let (_dir, db) = apply("projects/sql-only").await;
    let inspector = db.inspector().await.unwrap();
    assert!(inspector.table_exists("audit").await.unwrap());
    assert!(inspector.schema().index("users_email_idx").is_some());
    let refused = db
        .migrator(db.registry().unwrap())
        .await
        .unwrap()
        .validate()
        .unwrap()
        .plan_rollback(1);
    assert!(refused.is_err(), "the orphan up file is irreversible");
}

#[tokio::test]
async fn a_project_without_a_manifest_needs_only_its_config() {
    let (dir, _db) = apply("projects/no-manifest").await;
    assert!(!dir.path().join("Cargo.toml").exists());
    assert!(dir.path().join("var/dev.db").exists());
}
