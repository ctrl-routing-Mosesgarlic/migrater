use std::future::Future;
use std::pin::Pin;

use migrater_schema::{Backend, Operation, Schema};

use crate::{DriverError, Result, Version};

/// How a migration treats transactions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransactionMode {
    /// Refuse to run where an operation cannot be rolled back with the rest.
    Required,
    /// Use a transaction where every operation allows one; journal otherwise.
    #[default]
    Preferred,
    /// Always run one journaled statement at a time.
    Disabled,
}

impl TransactionMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Required => "required",
            Self::Preferred => "preferred",
            Self::Disabled => "disabled",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Required, Self::Preferred, Self::Disabled]
            .into_iter()
            .find(|mode| mode.as_str() == value)
    }
}

/// Whether a migration can be rolled back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reversibility<'a> {
    Reversible,
    /// Declared with a reason; any rollback that reaches it is refused.
    Irreversible(&'a str),
}

/// Who a migration is, and how it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationMeta {
    pub version: Version,
    pub name: String,
    /// Names or 14-digit versions of migrations that must run first.
    pub depends_on: Vec<String>,
    /// Breaks ties between ready migrations; higher first. Not hashed.
    pub priority: i32,
    pub transaction: TransactionMode,
    /// Generated and not yet written. Never planned or applied. Not hashed.
    pub draft: bool,
    /// `Some(reason)` when the migration has no down operations on purpose.
    pub irreversible: Option<String>,
    /// Required when the migration runs native code (`Operation::Custom`);
    /// bump it whenever that code changes.
    pub revision: Option<String>,
    /// Backends this migration is written for; empty means all.
    pub backends: Vec<Backend>,
}

impl MigrationMeta {
    /// Metadata with every optional field at its default.
    pub fn new(version: Version, name: impl Into<String>) -> Self {
        Self {
            version,
            name: name.into(),
            depends_on: Vec::new(),
            priority: 0,
            transaction: TransactionMode::Preferred,
            draft: false,
            irreversible: None,
            revision: None,
            backends: Vec::new(),
        }
    }

    pub fn reversibility(&self) -> Reversibility<'_> {
        match &self.irreversible {
            None => Reversibility::Reversible,
            Some(reason) => Reversibility::Irreversible(reason),
        }
    }

    /// Whether this migration applies to `backend`.
    pub fn targets(&self, backend: Backend) -> bool {
        self.backends.is_empty() || self.backends.contains(&backend)
    }
}

/// A boxed future, used where a trait must stay object-safe.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Lets native code run statements on the run's own connection, inside the
/// step's transaction when it has one.
pub trait CustomContext: Send {
    /// The backend the run targets.
    fn backend(&self) -> Backend;
    /// Runs one statement: SQL, or a MongoDB command document as JSON.
    fn execute<'a>(&'a mut self, statement: &'a str) -> BoxFuture<'a, Result<(), DriverError>>;
}

/// What a migration does. The author always writes this by hand.
pub trait Change {
    fn up(&self, schema: &mut Schema) -> migrater_schema::Result;
    fn down(&self, schema: &mut Schema) -> migrater_schema::Result;

    /// Runs the native step recorded with `schema.custom(label)`. A migration
    /// that records none never has this called.
    fn custom<'a>(
        &'a self,
        label: &'a str,
        context: &'a mut dyn CustomContext,
    ) -> BoxFuture<'a, Result<(), DriverError>> {
        let _ = context;
        Box::pin(async move {
            Err(format!(
                "this migration records custom step `{label}` but does not implement Change::custom"
            )
            .into())
        })
    }
}

/// Who a migration is. The derive or the attribute macro may write this.
pub trait Migration: Change + Send + Sync {
    fn meta(&self) -> Result<MigrationMeta>;
}

/// A migration loaded from a file. It takes the same path as a native one.
#[derive(Debug, Clone)]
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
