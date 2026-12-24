//! Discovery and anchoring (item 04): nested directories, two candidates,
//! spaces in paths and a missing file.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use migrater_core::config::Location;
use migrater_core::{FailureKind, Overrides, ResolvedConfig};

const CONFIG: &str = "format = 1\nproject = \"shop\"\ndefault_connection = \"local\"\n[connections.local]\nbackend = \"sqlite\"\npath = \"var/dev.db\"\nenvironment = \"test\"\n";

fn load(dir: &std::path::Path) -> migrater_core::Result<ResolvedConfig> {
    ResolvedConfig::load(&Overrides {
        working_dir: Some(dir.to_owned()),
        variables: Some(Default::default()),
        ..Overrides::default()
    })
}

#[test]
fn the_nearest_file_wins_and_paths_anchor_to_it() {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("my project with spaces");
    let nested = project.join("src/deep/er");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::write(project.join("migrater.toml"), CONFIG).unwrap();
    let config = load(&nested).unwrap();
    assert_eq!(
        config.file.as_deref(),
        Some(project.join("migrater.toml").as_path())
    );
    assert_eq!(
        config.connection.location,
        Location::Sqlite(project.join("var/dev.db"))
    );
    assert_eq!(config.migrations, project.join("database/migrations"));
}

#[test]
fn two_candidates_and_no_file_are_configuration_errors() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        load(dir.path()).unwrap_err().kind(),
        FailureKind::Configuration
    );
    std::fs::write(dir.path().join("migrater.toml"), CONFIG).unwrap();
    std::fs::write(dir.path().join(".migrater.toml"), CONFIG).unwrap();
    let error = load(dir.path()).unwrap_err();
    assert_eq!(error.kind(), FailureKind::Configuration);
    assert!(error.to_string().contains("keep one"), "{error}");
    let explicit = ResolvedConfig::load(&Overrides {
        config: Some(dir.path().join("missing.toml")),
        ..Overrides::default()
    });
    assert_eq!(explicit.unwrap_err().kind(), FailureKind::Configuration);
}
