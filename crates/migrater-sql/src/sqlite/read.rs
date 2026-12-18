//! Side-effect-free reads (D1). The state on disk decides the read; a read
//! that would create or change anything is refused, never attempted.
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use migrater_core::{BoxFuture, DriverError, ReadRefused};
use sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sqlx::{ConnectOptions, Connection};

use crate::common::Classify;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReadMode {
    /// Through SQLite's normal read path. Creates no file in this state.
    Shared,
    /// From the main file alone, without locks or sidecar files.
    Immutable,
}

/// Chooses a read that creates nothing, or refuses. `None` means there is
/// no database yet.
pub(crate) fn read_mode(path: &Path) -> Result<Option<ReadMode>, DriverError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut header = Vec::with_capacity(100);
    file.take(100).read_to_end(&mut header)?;
    if header.is_empty() {
        return Ok(None);
    }
    if header.len() < 100 || !header.starts_with(b"SQLite format 3\0") {
        return Err(format!("{} is not a SQLite database", path.display()).into());
    }
    let refuse = |why: &str| -> Result<Option<ReadMode>, DriverError> {
        Err(Box::new(ReadRefused(why.into())))
    };
    let wal = header[18] == 2;
    let exists = |suffix| sidecar(path, suffix).try_exists();
    match (wal, exists("-wal")?, exists("-shm")?, exists("-journal")?) {
        // Rollback-journal mode: a read-only open creates nothing. A journal
        // file means a writer is active or was interrupted; reading could
        // need to roll it back, which is a write.
        (false, _, _, true) => {
            refuse("a rollback journal is present; a writer is active or was interrupted")
        }
        (false, ..) => Ok(Some(ReadMode::Shared)),
        // WAL mode with both sidecars: SQLite reuses them and creates nothing.
        // Committed changes may still be in the -wal file, so read through it.
        (true, true, true, _) => Ok(Some(ReadMode::Shared)),
        // WAL mode with no sidecars: no connection is open and every change is
        // in the main file. A normal read would create both sidecars.
        (true, false, false, _) => Ok(Some(ReadMode::Immutable)),
        (true, ..) => refuse(
            "only one of the -wal and -shm files exists; open the database once with SQLite to repair it",
        ),
    }
}

pub(crate) fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn stamp(path: &Path) -> io::Result<(u64, SystemTime)> {
    let meta = std::fs::metadata(path)?;
    Ok((meta.len(), meta.modified()?))
}

/// A query run on a read-only connection.
pub(crate) type Query<T> =
    for<'c> fn(&'c mut SqliteConnection, &'c str) -> BoxFuture<'c, Result<T, DriverError>>;

/// Runs `query` without creating or changing any file. When there is no
/// database yet, returns `empty`.
pub(crate) async fn read<T>(
    options: SqliteConnectOptions,
    path: &Path,
    project: &str,
    query: Query<T>,
    empty: impl Fn() -> T,
) -> Result<T, DriverError> {
    // A read changes nothing, so one retry is safe if a writer interferes (D20).
    let mut attempts = 2;
    loop {
        let Some(mode) = read_mode(path)? else {
            return Ok(empty());
        };
        let before = stamp(path)?;
        let options = options
            .clone()
            .read_only(true)
            .immutable(mode == ReadMode::Immutable);
        let mut conn = options.connect().await.classified()?;
        let result = query(&mut conn, project).await;
        conn.close().await.classified()?;
        let result = result?;
        // Immutable reads skip locking, so prove no writer started meanwhile.
        let undisturbed = mode == ReadMode::Shared
            || (stamp(path)? == before && !sidecar(path, "-wal").try_exists()?);
        if undisturbed {
            return Ok(result);
        }
        attempts -= 1;
        if attempts == 0 {
            return Err(Box::new(ReadRefused(
                "the database kept changing while it was read; try again when it is idle".into(),
            )));
        }
    }
}
