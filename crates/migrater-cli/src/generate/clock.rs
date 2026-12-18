//! Unique UTC versions: now, bumped a second at a time past any collision.
use std::collections::BTreeSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use migrater::{Error, Result, Version};

/// Versions already used by files in `dir`.
fn taken(dir: &Path) -> BTreeSet<u64> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return BTreeSet::new();
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .filter_map(|file| {
            let stem = file.trim_start_matches('m');
            stem.get(..14).and_then(|digits| digits.parse().ok())
        })
        .collect()
}

/// The current UTC second, or the next free one after every version used
/// in any of `dirs`.
pub fn next_in(dirs: &[&Path]) -> Result<Version> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Configuration("the system clock is before 1970".into()))?;
    let seconds = i64::try_from(now.as_secs())
        .map_err(|_| Error::Configuration("the system clock is out of range".into()))?;
    let mut version = Version::from_unix(seconds)?;
    let used: BTreeSet<u64> = dirs.iter().flat_map(|dir| taken(dir)).collect();
    while used.contains(&version.get()) {
        version = version.next_second()?;
    }
    Ok(version)
}
