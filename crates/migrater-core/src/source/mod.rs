//! Where migrations come from: TOML files, SQL pairs and seeders on disk.
mod decode;
mod discover;
mod sql;
mod toml;

pub use decode::decode_source;
pub use discover::{DirectorySource, discover_seeders, file_stem};
pub use sql::parse_sql_pair;
pub use toml::{parse_seeder, parse_toml, parse_toml_named};

use crate::{Registry, Result};

/// Anything that yields migrations.
pub trait Source {
    fn load(&self) -> Result<Registry>;
}
