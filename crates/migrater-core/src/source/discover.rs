use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{Source, decode_source, parse_seeder, parse_sql_pair, parse_toml_named};
use crate::seed::{FileSeeder, SeedAction, SeedMeta, SeedRegistry};
use crate::{Error, Name, Registry, Result, Version};

/// One migrations directory: TOML files and SQL pairs, read as bytes and
/// decoded before parsing. Other file kinds are ignored; a `.toml` or `.sql`
/// file with a malformed name is an error, so a typo cannot hide a file.
#[derive(Debug, Clone)]
pub struct DirectorySource {
    dir: PathBuf,
}

impl DirectorySource {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

/// `20261217000100_create_users` → (version, name), checked.
pub fn file_stem(stem: &str) -> Option<(u64, &str)> {
    let (digits, name) = stem.split_once('_')?;
    if digits.len() != 14 || !digits.bytes().all(|b| b.is_ascii_digit()) || !Name::is_valid(name) {
        return None;
    }
    let version = digits.parse().ok()?;
    Version::is_valid(version).then_some((version, name))
}

#[derive(Default)]
struct Pair {
    up: Option<PathBuf>,
    down: Option<PathBuf>,
}

fn read(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)
        .map_err(|error| Error::Discovery(format!("cannot read {}: {error}", path.display())))?;
    decode_source(&bytes)
        .map(str::to_owned)
        .map_err(|error| at(path, error))
}

fn at(path: &Path, error: Error) -> Error {
    Error::Source {
        path: path.to_owned(),
        source: Box::new(error),
    }
}

impl Source for DirectorySource {
    fn load(&self) -> Result<Registry> {
        let mut registry = Registry::default();
        if !self.dir.exists() {
            return Ok(registry);
        }
        let entries = std::fs::read_dir(&self.dir).map_err(|error| {
            Error::Discovery(format!("cannot list {}: {error}", self.dir.display()))
        })?;
        let mut tomls: Vec<(u64, String, PathBuf)> = Vec::new();
        let mut pairs: BTreeMap<(u64, String), Pair> = BTreeMap::new();
        let mut paths: Vec<PathBuf> = entries
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::io::Result<_>>()
            .map_err(|error| {
                Error::Discovery(format!("cannot list {}: {error}", self.dir.display()))
            })?;
        paths.sort();
        for path in paths {
            if !path.is_file() {
                continue;
            }
            let Some(file) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let (stem, kind) = if let Some(stem) = file.strip_suffix(".up.sql") {
                (stem, "up")
            } else if let Some(stem) = file.strip_suffix(".down.sql") {
                (stem, "down")
            } else if let Some(stem) = file.strip_suffix(".toml") {
                (stem, "toml")
            } else if file.ends_with(".sql") {
                return Err(Error::Discovery(format!(
                    "{}: SQL migrations are pairs named <version>_<name>.up.sql and .down.sql",
                    path.display()
                )));
            } else {
                continue;
            };
            let Some((version, name)) = file_stem(stem) else {
                return Err(Error::Discovery(format!(
                    "{}: expected <YYYYMMDDHHMMSS>_<name> with a real UTC time and a lowercase name",
                    path.display()
                )));
            };
            match kind {
                "toml" => tomls.push((version, name.to_owned(), path.clone())),
                "up" => {
                    pairs.entry((version, name.to_owned())).or_default().up = Some(path.clone())
                }
                _ => pairs.entry((version, name.to_owned())).or_default().down = Some(path.clone()),
            }
        }
        let mut seen: BTreeMap<u64, PathBuf> = BTreeMap::new();
        let mut claim = |version: u64, path: &Path| -> Result<()> {
            match seen.insert(version, path.to_owned()) {
                Some(other) => Err(Error::Discovery(format!(
                    "version {version} is used by both {} and {}",
                    other.display(),
                    path.display()
                ))),
                None => Ok(()),
            }
        };
        for (version, name, path) in tomls {
            claim(version, &path)?;
            let migration =
                parse_toml_named(&read(&path)?, Some(&name)).map_err(|e| at(&path, e))?;
            if migration.meta.version.get() != version || migration.meta.name != name {
                return Err(at(
                    &path,
                    Error::Discovery(format!(
                        "the file name says {version}_{name}, but the file declares {}_{}",
                        migration.meta.version, migration.meta.name
                    )),
                ));
            }
            registry = registry.with(migration);
        }
        for ((version, name), pair) in pairs {
            let Some(up) = pair.up else {
                let path = pair.down.unwrap_or_default();
                return Err(Error::Discovery(format!(
                    "{} has no matching .up.sql",
                    path.display()
                )));
            };
            claim(version, &up)?;
            let down = pair.down.as_deref().map(read).transpose()?;
            let migration = parse_sql_pair(version, &name, &read(&up)?, down.as_deref())
                .map_err(|e| at(&up, e))?;
            registry = registry.with(migration);
        }
        Ok(registry)
    }
}

/// Loads `<name>.toml` and `<name>.sql` seeders from a directory.
pub fn discover_seeders(dir: &Path) -> Result<SeedRegistry> {
    let mut registry = SeedRegistry::default();
    if !dir.exists() {
        return Ok(registry);
    }
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|error| Error::Discovery(format!("cannot list {}: {error}", dir.display())))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<_>>()
        .map_err(|error| Error::Discovery(format!("cannot list {}: {error}", dir.display())))?;
    paths.sort();
    for path in paths.into_iter().filter(|path| path.is_file()) {
        let Some(file) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if let Some(name) = file.strip_suffix(".toml") {
            let seeder = parse_seeder(&read(&path)?).map_err(|e| at(&path, e))?;
            if seeder.meta.name != name {
                return Err(at(
                    &path,
                    Error::Discovery(format!(
                        "the file name says {name}, but the seeder is named {}",
                        seeder.meta.name
                    )),
                ));
            }
            registry = registry.with(seeder);
        } else if let Some(name) = file.strip_suffix(".sql") {
            Name::new(name).map_err(|e| at(&path, e))?;
            let text = read(&path)?;
            let draft = text
                .lines()
                .take_while(|line| line.trim().starts_with("--") || line.trim().is_empty())
                .any(|line| line.replace(' ', "") == "--migrater:draft=true");
            let body: Vec<&str> = text
                .lines()
                .filter(|line| !line.trim().starts_with("--"))
                .collect();
            let actions = if body.iter().all(|line| line.trim().is_empty()) {
                Vec::new()
            } else {
                vec![SeedAction::Sql(text.clone())]
            };
            if actions.is_empty() && !draft {
                return Err(at(
                    &path,
                    Error::Seed("a finished SQL seeder needs a statement".into()),
                ));
            }
            let mut meta = SeedMeta::new(name);
            meta.draft = draft;
            registry = registry.with(FileSeeder { meta, actions });
        }
    }
    Ok(registry)
}
