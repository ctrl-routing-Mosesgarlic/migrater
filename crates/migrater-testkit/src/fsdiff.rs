//! Directory snapshots, so a test can prove a read changed nothing on disk
//! (D1): names, sizes and full contents of every file, recursively.
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// Every file under a directory with its bytes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot(BTreeMap<PathBuf, Vec<u8>>);

impl Snapshot {
    pub fn of(dir: &Path) -> io::Result<Self> {
        let mut files = BTreeMap::new();
        walk(dir, dir, &mut files)?;
        Ok(Self(files))
    }

    /// The paths that differ between two snapshots.
    pub fn changes(&self, after: &Self) -> Vec<PathBuf> {
        let mut changed: Vec<PathBuf> = self
            .0
            .iter()
            .filter(|(path, bytes)| after.0.get(*path) != Some(bytes))
            .map(|(path, _)| path.clone())
            .collect();
        changed.extend(after.0.keys().filter(|p| !self.0.contains_key(*p)).cloned());
        changed.sort();
        changed
    }

    pub fn names(&self) -> Vec<String> {
        self.0.keys().map(|p| p.display().to_string()).collect()
    }
}

fn walk(root: &Path, dir: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) -> io::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            walk(root, &path, files)?;
        } else {
            let relative = path
                .strip_prefix(root)
                .map_or_else(|_| path.clone(), Path::to_owned);
            files.insert(relative, std::fs::read(&path)?);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_or_changed_file_is_reported() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join("a"), b"1")?;
        let before = Snapshot::of(dir.path())?;
        assert!(before.changes(&Snapshot::of(dir.path())?).is_empty());
        std::fs::write(dir.path().join("a"), b"2")?;
        std::fs::write(dir.path().join("b-wal"), b"")?;
        assert_eq!(before.changes(&Snapshot::of(dir.path())?).len(), 2);
        Ok(())
    }
}
