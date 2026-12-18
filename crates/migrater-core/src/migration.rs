use migrater_schema::{Operation, Schema};

use crate::{Error, Result, Version};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransactionMode {
    /// Refuse to run where DDL cannot be rolled back.
    Required,
    #[default]
    Preferred,
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationMeta {
    pub version: Version,
    pub name: String,
    pub depends_on: Vec<String>,
    pub priority: i32,
    pub transaction: TransactionMode,
    /// Generated and not yet written. Never planned or applied.
    pub draft: bool,
    /// `Some(reason)` when the migration has no down operations on purpose.
    pub irreversible: Option<String>,
}

/// What a migration does. The author always writes this by hand.
pub trait Change {
    fn up(&self, schema: &mut Schema) -> migrater_schema::Result;
    fn down(&self, schema: &mut Schema) -> migrater_schema::Result;
}

/// Who a migration is. The derive or the attribute macro may write this.
pub trait Migration: Change + Send + Sync {
    fn meta(&self) -> Result<MigrationMeta>;
}

/// A migration loaded from a file. It takes the same path as a native one.
#[derive(Debug)]
pub struct FileMigration {
    pub meta: MigrationMeta,
    pub up: Vec<Operation>,
    pub down: Vec<Operation>,
}

impl Change for FileMigration {
    fn up(&self, schema: &mut Schema) -> migrater_schema::Result {
        self.up.iter().cloned().for_each(|op| schema.push(op));
        Ok(())
    }

    fn down(&self, schema: &mut Schema) -> migrater_schema::Result {
        self.down.iter().cloned().for_each(|op| schema.push(op));
        Ok(())
    }
}

impl Migration for FileMigration {
    fn meta(&self) -> Result<MigrationMeta> {
        Ok(self.meta.clone())
    }
}

#[derive(Default)]
pub struct Registry {
    migrations: Vec<Box<dyn Migration>>,
}

impl Registry {
    #[must_use]
    pub fn with(mut self, migration: impl Migration + 'static) -> Self {
        self.migrations.push(Box::new(migration));
        self
    }

    /// Evaluates every migration once, so planning only sees plain data.
    pub(crate) fn compile(&self) -> Result<Vec<Compiled>> {
        self.migrations
            .iter()
            .map(|migration| {
                let (mut up, mut down) = (Schema::default(), Schema::default());
                migration.up(&mut up)?;
                migration.down(&mut down)?;
                Ok(Compiled {
                    meta: migration.meta()?,
                    up: up.into_operations(),
                    down: down.into_operations(),
                })
            })
            .collect::<Result<_, Error>>()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Compiled {
    pub meta: MigrationMeta,
    pub up: Vec<Operation>,
    pub down: Vec<Operation>,
}
