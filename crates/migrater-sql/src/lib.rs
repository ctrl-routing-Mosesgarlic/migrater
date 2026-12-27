//! SQL backends for Migrater: SQLite, PostgreSQL and MySQL. Each is compiled
//! only when its feature is enabled. Migrater uses SQLx for connections and
//! queries only; locking, history and the journal are its own (ADR-0002).
pub mod bookkeeping;
mod common;
#[cfg(any(feature = "postgres", feature = "mysql", feature = "sqlite"))]
mod leftovers;
#[cfg(any(feature = "postgres", feature = "mysql", feature = "sqlite"))]
mod outside;
mod render;
#[cfg(any(feature = "postgres", feature = "mysql", feature = "sqlite"))]
mod words;

#[cfg(feature = "mysql")]
mod mysql;
#[cfg(feature = "postgres")]
mod postgres;
#[cfg(feature = "sqlite")]
mod sqlite;

pub use render::split_statements;

#[cfg(feature = "mysql")]
pub use mysql::{Mysql, MysqlSession, MysqlTx};
#[cfg(feature = "postgres")]
pub use postgres::{Postgres, PostgresSession, PostgresTx};
#[cfg(feature = "sqlite")]
pub use sqlite::{Sqlite, SqliteSession, SqliteTx};
