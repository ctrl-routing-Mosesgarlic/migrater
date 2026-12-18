//! Copies a fixture project from `fixtures/` into a disposable directory.
use std::io;
use std::path::{Path, PathBuf};

/// The repository's `fixtures/` directory.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// A copy of `fixtures/<relative>` in a new directory, removed on drop.
pub fn project(relative: &str) -> io::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    copy(&root().join(relative), dir.path())?;
    Ok(dir)
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}
