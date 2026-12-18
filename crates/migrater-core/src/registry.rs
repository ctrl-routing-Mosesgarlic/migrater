use std::fmt;
use std::sync::Arc;

use migrater_schema::{Backend, Operation, Schema, validate};

use crate::{Checksum, Error, Migration, MigrationMeta, Name, Result};

/// Every migration a project knows, native and file-based alike.
/// Declaration order does not matter; the planner sorts.
#[derive(Default, Clone)]
pub struct Registry {
    migrations: Vec<Arc<dyn Migration>>,
}

impl Registry {
    #[must_use]
    pub fn with(mut self, migration: impl Migration + 'static) -> Self {
        self.migrations.push(Arc::new(migration));
        self
    }

    /// Adds a migration through a shared handle.
    pub fn push(&mut self, migration: Arc<dyn Migration>) {
        self.migrations.push(migration);
    }

    /// Adds every migration from another registry.
    #[must_use]
    pub fn merge(mut self, other: Registry) -> Self {
        self.migrations.extend(other.migrations);
        self
    }

    pub fn len(&self) -> usize {
        self.migrations.len()
    }

    pub fn is_empty(&self) -> bool {
        self.migrations.is_empty()
    }

    /// Evaluates every migration once, so planning only sees plain data.
    /// Each operation is checked by the shared rules of `migrater-schema`.
    pub fn compile(&self) -> Result<Vec<Compiled>> {
        self.migrations
            .iter()
            .map(|migration| {
                let meta = migration.meta()?;
                if !Name::is_valid(&meta.name) {
                    return Err(Error::InvalidName(meta.name));
                }
                let (mut up, mut down) = (Schema::default(), Schema::default());
                migration.up(&mut up)?;
                migration.down(&mut down)?;
                let compiled = Compiled {
                    meta,
                    up: up.into_operations(),
                    down: down.into_operations(),
                    source: Source(Arc::clone(migration)),
                };
                compiled
                    .up
                    .iter()
                    .chain(&compiled.down)
                    .try_for_each(validate::operation)?;
                let custom = compiled
                    .up
                    .iter()
                    .chain(&compiled.down)
                    .any(|op| matches!(op, Operation::Custom { .. }));
                if custom
                    && compiled
                        .meta
                        .revision
                        .as_deref()
                        .is_none_or(|r| r.trim().is_empty())
                {
                    return Err(Error::MissingRevision(compiled.meta.name));
                }
                Ok(compiled)
            })
            .collect()
    }
}

impl fmt::Debug for Registry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Registry")
            .field("migrations", &self.migrations.len())
            .finish()
    }
}

/// The migration object behind compiled data, kept for native custom steps.
#[derive(Clone)]
pub struct Source(pub(crate) Arc<dyn Migration>);

impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Source")
    }
}

/// A migration evaluated to plain operation lists.
#[derive(Debug, Clone)]
pub struct Compiled {
    pub meta: MigrationMeta,
    pub up: Vec<Operation>,
    pub down: Vec<Operation>,
    pub(crate) source: Source,
}

impl Compiled {
    pub fn checksum(&self) -> Checksum {
        Checksum::of(self)
    }

    pub fn down_checksum(&self) -> Checksum {
        Checksum::of_down(self)
    }

    /// Whether this migration exists for `backend`.
    pub fn targets(&self, backend: Backend) -> bool {
        self.meta.targets(backend)
    }
}
