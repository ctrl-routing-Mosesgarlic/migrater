//! A backend that is not compiled in is a configuration error (exit 7)
//! naming the feature to enable; an enabled one builds a driver.
#![allow(
    clippy::unwrap_used,
    reason = "test helpers are outside #[test] functions"
)]

use migrater::{Backend, FailureKind, ResolvedConfig, Secret};

fn config(backend: Backend) -> ResolvedConfig {
    match backend {
        Backend::Sqlite => ResolvedConfig::sqlite("app", "unused.db").unwrap(),
        Backend::Mongodb => ResolvedConfig::url(
            "app",
            backend,
            Secret::new("mongodb://127.0.0.1:1/app".into()),
        )
        .unwrap(),
        Backend::Mysql => ResolvedConfig::url(
            "app",
            backend,
            Secret::new("mysql://u@127.0.0.1:1/app".into()),
        )
        .unwrap(),
        _ => ResolvedConfig::url(
            "app",
            backend,
            Secret::new("postgres://u@127.0.0.1:1/app".into()),
        )
        .unwrap(),
    }
}

#[test]
fn each_backend_is_there_exactly_when_its_feature_is() {
    let enabled = [
        (Backend::Sqlite, cfg!(feature = "sqlite")),
        (Backend::Postgres, cfg!(feature = "postgres")),
        (Backend::Mysql, cfg!(feature = "mysql")),
        (Backend::Mongodb, cfg!(feature = "mongodb")),
    ];
    for (backend, on) in enabled {
        match migrater::driver(&config(backend)) {
            Ok(driver) => {
                assert!(on, "{backend} built without its feature");
                assert_eq!(driver.backend(), backend);
            }
            Err(error) => {
                assert!(!on, "{backend} refused with its feature on: {error}");
                assert_eq!(error.kind(), FailureKind::Configuration);
                assert!(
                    error.to_string().contains(&format!("`{backend}` feature")),
                    "{error}"
                );
            }
        }
    }
}

/// Which database drivers Cargo would build for a package and features.
fn drivers(package: &str, arguments: &[&str]) -> Vec<&'static str> {
    let output = std::process::Command::new(env!("CARGO"))
        .args(["tree", "--locked", "--prefix", "none", "--edges", "normal"])
        .args(["--package", package])
        .args(arguments)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let tree = String::from_utf8(output.stdout).unwrap();
    ["mongodb", "sqlx-mysql", "sqlx-postgres", "sqlx-sqlite"]
        .into_iter()
        .filter(|driver| {
            tree.lines()
                .any(|line| line.starts_with(&format!("{driver} v")))
        })
        .collect()
}

// Item 22: each feature brings its own driver and no other.
#[test]
fn a_feature_builds_only_its_own_driver() {
    let none: [&str; 0] = [];
    assert_eq!(drivers("migrater", &["--no-default-features"]), none);
    for (feature, driver) in [
        ("macros", None),
        ("sqlite", Some("sqlx-sqlite")),
        ("postgres", Some("sqlx-postgres")),
        ("mysql", Some("sqlx-mysql")),
        ("mongodb", Some("mongodb")),
    ] {
        let found = drivers(
            "migrater",
            &["--no-default-features", "--features", feature],
        );
        assert_eq!(found, driver.into_iter().collect::<Vec<_>>(), "{feature}");
    }
    let all = ["mongodb", "sqlx-mysql", "sqlx-postgres", "sqlx-sqlite"];
    // M10: the command can be built for one database too.
    for (feature, driver) in [
        ("sqlite", "sqlx-sqlite"),
        ("postgres", "sqlx-postgres"),
        ("mysql", "sqlx-mysql"),
        ("mongodb", "mongodb"),
    ] {
        assert_eq!(
            drivers(
                "migrater-cli",
                &["--no-default-features", "--features", feature]
            ),
            [driver]
        );
    }
    assert_eq!(
        drivers("migrater-cli", &[]),
        all,
        "one install, four drivers"
    );
}

// M19: Cargo joins the features of a crate for the whole program, so the
// library must not switch on what changes the user's own JSON or TOML.
#[test]
fn the_library_does_not_change_the_order_of_anyones_json() {
    let output = std::process::Command::new(env!("CARGO"))
        .args([
            "tree",
            "--locked",
            "--prefix",
            "none",
            "--package",
            "migrater",
        ])
        .args(["--all-features", "--edges", "normal,features"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(output.status.success());
    let tree = String::from_utf8(output.stdout).unwrap();
    assert!(tree.contains("serde_json feature"), "{tree}");
    for feature in [
        "preserve_order",
        "arbitrary_precision",
        "float_roundtrip",
        "unbounded_depth",
    ] {
        let found: Vec<_> = tree.lines().filter(|line| line.contains(feature)).collect();
        assert!(found.is_empty(), "{found:?}");
    }
}
