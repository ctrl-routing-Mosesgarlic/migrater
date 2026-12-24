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
