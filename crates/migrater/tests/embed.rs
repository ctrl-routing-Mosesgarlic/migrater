//! M8: an application that starts must not run without its migrations and
//! call it success.
#![cfg(feature = "sqlite")]
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use std::path::Path;

use migrater::{Database, FailureKind, Overrides, Registry, ResolvedConfig};

/// A project folder with this many SQL migrations.
fn project(files: u32) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("migrater.toml"),
        "format = 1\nproject = \"app\"\ndefault_connection = \"main\"\n[connections.main]\nbackend = \"sqlite\"\npath = \"app.db\"\n",
    )
    .unwrap();
    let folder = dir.path().join("database/migrations");
    std::fs::create_dir_all(&folder).unwrap();
    for n in 1..=files {
        let stem = format!("2026122600010{n}_t{n}");
        std::fs::write(
            folder.join(format!("{stem}.up.sql")),
            format!("CREATE TABLE t{n} (id INTEGER);"),
        )
        .unwrap();
        std::fs::write(
            folder.join(format!("{stem}.down.sql")),
            format!("DROP TABLE t{n};"),
        )
        .unwrap();
    }
    dir
}

fn config(dir: &Path) -> ResolvedConfig {
    ResolvedConfig::load(&Overrides {
        working_dir: Some(dir.to_owned()),
        variables: Some(Default::default()),
        ..Overrides::default()
    })
    .unwrap()
}

#[tokio::test]
async fn the_folder_of_the_project_is_applied() {
    let dir = project(3);
    let report = migrater::embedded_files(config(dir.path())).await.unwrap();
    assert_eq!(report.applied.len(), 3);
    let again = migrater::embedded_files(config(dir.path())).await.unwrap();
    assert!(again.applied.is_empty());
}

#[tokio::test]
async fn a_folder_without_migrations_is_an_error() {
    let empty = project(0);
    let missing = project(0);
    std::fs::remove_dir_all(missing.path().join("database")).unwrap();
    for dir in [&empty, &missing] {
        let error = migrater::embedded_files(config(dir.path()))
            .await
            .unwrap_err();
        assert_eq!(error.kind(), FailureKind::Configuration, "{error}");
        assert!(error.to_string().contains("migrations"), "{error}");
        assert!(!dir.path().join("app.db").exists());
    }
}

#[tokio::test]
async fn files_that_a_registry_leaves_out_are_named() {
    let dir = project(3);
    let database = Database::connect(config(dir.path())).await.unwrap();
    assert_eq!(
        database.files_not_in(&Registry::default()),
        ["t1", "t2", "t3"]
    );
    assert!(
        database
            .files_not_in(&database.registry().unwrap())
            .is_empty()
    );
    // The old call still works as before; it logs a warning.
    let report = migrater::embedded(config(dir.path()), Registry::default())
        .await
        .unwrap();
    assert!(report.applied.is_empty());
}
