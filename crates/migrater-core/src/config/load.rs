use std::path::{Path, PathBuf};

use super::Overrides;
use crate::{Error, Result};

/// The configuration file name.
pub const CONFIG_FILE: &str = "migrater.toml";
/// A second spelling that would make discovery ambiguous.
const HIDDEN_FILE: &str = ".migrater.toml";

/// A configuration file that has been found and read, not yet resolved.
#[derive(Debug, Clone)]
pub struct Discovered {
    pub(crate) path: PathBuf,
    pub(crate) text: String,
}

impl Discovered {
    /// `--config`, else `MIGRATER_CONFIG`, else the nearest `migrater.toml`
    /// walking up from the working directory to the filesystem root. Two
    /// candidates in one directory is an error.
    pub fn find(overrides: &Overrides) -> Result<Self> {
        let cwd = match &overrides.working_dir {
            Some(dir) => dir.clone(),
            None => std::env::current_dir().map_err(|error| {
                Error::Configuration(format!("cannot read the working directory: {error}"))
            })?,
        };
        let explicit = overrides
            .config
            .clone()
            .or_else(|| overrides.var("MIGRATER_CONFIG").map(PathBuf::from));
        let path = match explicit {
            Some(path) => {
                let path = if path.is_absolute() {
                    path
                } else {
                    cwd.join(path)
                };
                if !path.is_file() {
                    return Err(Error::Configuration(format!(
                        "configuration file {} does not exist",
                        path.display()
                    )));
                }
                path
            }
            None => walk(&cwd)?,
        };
        Self::read(path)
    }

    /// Reads a file at a known path. Bytes are decoded like migration files.
    pub fn read(path: PathBuf) -> Result<Self> {
        let bytes = std::fs::read(&path).map_err(|error| {
            Error::Configuration(format!("cannot read {}: {error}", path.display()))
        })?;
        let text = crate::decode_source(&bytes)
            .map_err(|error| Error::Configuration(format!("{}: {error}", path.display())))?
            .to_owned();
        Ok(Self { path, text })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn walk(start: &Path) -> Result<PathBuf> {
    let mut dir = Some(start);
    while let Some(current) = dir {
        let plain = current.join(CONFIG_FILE);
        let hidden = current.join(HIDDEN_FILE);
        match (plain.is_file(), hidden.is_file()) {
            (true, true) => {
                return Err(Error::Configuration(format!(
                    "both {CONFIG_FILE} and {HIDDEN_FILE} exist in {}; keep one",
                    current.display()
                )));
            }
            (true, false) => return Ok(plain),
            (false, true) => return Ok(hidden),
            (false, false) => dir = current.parent(),
        }
    }
    Err(Error::Configuration(format!(
        "no {CONFIG_FILE} found in {} or any parent directory; run `cargo db init` or pass --config",
        start.display()
    )))
}
