//! Writes new project files. Every file is created exclusively and every
//! generated migration or seeder is a draft (R1, R8).
pub mod clock;
pub mod registry_file;
pub mod templates;

use std::io::Write;
use std::path::{Path, PathBuf};

use migrater::{Error, Name, Result};

/// Creates `dir/file` with `content`, refusing to overwrite and refusing
/// any path that would land outside `dir`.
pub fn create(dir: &Path, file: &str, content: &str) -> Result<PathBuf> {
    if file.contains(['/', '\\']) || file.starts_with('.') {
        return Err(Error::Refused(format!(
            "refusing to write `{file}` outside {}",
            dir.display()
        )));
    }
    std::fs::create_dir_all(dir).map_err(|error| {
        Error::Configuration(format!("cannot create {}: {error}", dir.display()))
    })?;
    let path = dir.join(file);
    let canonical_dir = dir.canonicalize().map_err(|error| {
        Error::Configuration(format!("cannot resolve {}: {error}", dir.display()))
    })?;
    if path.parent().and_then(|p| p.canonicalize().ok()).as_deref() != Some(canonical_dir.as_path())
    {
        return Err(Error::Refused(format!(
            "refusing to write {} outside {}",
            path.display(),
            dir.display()
        )));
    }
    let mut handle = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::AlreadyExists => Error::Refused(format!(
                "{} already exists; nothing was overwritten",
                path.display()
            )),
            _ => Error::Configuration(format!("cannot create {}: {error}", path.display())),
        })?;
    handle.write_all(content.as_bytes()).map_err(|error| {
        Error::Configuration(format!("cannot write {}: {error}", path.display()))
    })?;
    Ok(path)
}

/// Checks a name typed on the command line.
pub fn name(raw: &str) -> Result<Name> {
    Name::new(raw)
}
