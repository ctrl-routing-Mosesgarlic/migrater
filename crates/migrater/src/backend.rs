//! Chooses the driver from the resolved connection at run time.
use migrater_core::{DynDriver, Error, ResolvedConfig, Result};
use migrater_schema::Backend;

/// The driver for a resolved connection. A backend whose feature is not
/// compiled in is a configuration error naming the feature (exit 7).
pub fn driver(config: &ResolvedConfig) -> Result<Box<dyn DynDriver>> {
    match config.connection.backend {
        Backend::Sqlite => sqlite(config),
        Backend::Postgres => postgres(config),
        Backend::Mysql => mysql(config),
        Backend::Mongodb => mongodb(config),
        other => Err(Error::Configuration(format!(
            "{other} is not supported by this build"
        ))),
    }
}

#[cfg(not(all(
    feature = "sqlite",
    feature = "postgres",
    feature = "mysql",
    feature = "mongodb"
)))]
fn disabled(backend: &str) -> Error {
    Error::Configuration(format!(
        "this build of migrater has no {backend} support; enable the `{backend}` feature (cargo install migrater-cli includes every backend)"
    ))
}

#[cfg(feature = "sqlite")]
fn sqlite(config: &ResolvedConfig) -> Result<Box<dyn DynDriver>> {
    Ok(Box::new(
        migrater_sql::Sqlite::from_config(config).map_err(Error::Driver)?,
    ))
}

#[cfg(not(feature = "sqlite"))]
fn sqlite(_: &ResolvedConfig) -> Result<Box<dyn DynDriver>> {
    Err(disabled("sqlite"))
}

#[cfg(feature = "postgres")]
fn postgres(config: &ResolvedConfig) -> Result<Box<dyn DynDriver>> {
    Ok(Box::new(migrater_sql::Postgres::from_config(config)?))
}

#[cfg(not(feature = "postgres"))]
fn postgres(_: &ResolvedConfig) -> Result<Box<dyn DynDriver>> {
    Err(disabled("postgres"))
}

#[cfg(feature = "mysql")]
fn mysql(config: &ResolvedConfig) -> Result<Box<dyn DynDriver>> {
    Ok(Box::new(migrater_sql::Mysql::from_config(config)?))
}

#[cfg(not(feature = "mysql"))]
fn mysql(_: &ResolvedConfig) -> Result<Box<dyn DynDriver>> {
    Err(disabled("mysql"))
}

#[cfg(feature = "mongodb")]
fn mongodb(config: &ResolvedConfig) -> Result<Box<dyn DynDriver>> {
    Ok(Box::new(migrater_nosql::Mongodb::from_config(config)?))
}

#[cfg(not(feature = "mongodb"))]
fn mongodb(_: &ResolvedConfig) -> Result<Box<dyn DynDriver>> {
    Err(disabled("mongodb"))
}
