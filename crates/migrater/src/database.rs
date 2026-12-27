//! `Database`: the one path the CLI and an embedded application share (C5).
use std::sync::Arc;

use migrater_core::seed::SeedRegistry;
use migrater_core::{
    DirectorySource, DynDriver, Error, Migrator, RecoverAction, Registry, ResolvedConfig, Result,
    RunContext, SchemaSnapshot, SeedOptions, SeedReport, Source, StatusRow, Unvalidated, Version,
    discover_seeders,
};

use crate::backend;

/// A resolved project and its target. Opening it connects to nothing: each
/// operation opens what it needs and closes it before returning.
#[derive(Debug, Clone)]
pub struct Database {
    config: Arc<ResolvedConfig>,
    context: RunContext,
}

impl Database {
    /// Checks the backend is compiled in, and builds the run context.
    pub async fn connect(config: ResolvedConfig) -> Result<Self> {
        backend::driver(&config)?;
        let config = Arc::new(config);
        Ok(Self {
            context: RunContext::new(Arc::clone(&config)),
            config,
        })
    }

    pub fn config(&self) -> &ResolvedConfig {
        &self.config
    }

    pub fn context(&self) -> &RunContext {
        &self.context
    }

    /// Replaces the run context, for an observer, `--confirm` or a cancel
    /// token.
    #[must_use]
    pub fn with_context(mut self, change: impl FnOnce(RunContext) -> RunContext) -> Self {
        self.context = change(self.context);
        self
    }

    /// A fresh driver for the configured target.
    pub fn driver(&self) -> Result<Box<dyn DynDriver>> {
        backend::driver(&self.config)
    }

    /// The migrations directory of the project.
    pub fn registry(&self) -> Result<Registry> {
        DirectorySource::new(&self.config.migrations).load()
    }

    /// The migrations in the project's folder that `registry` does not hold,
    /// by name. A folder that cannot be read holds none.
    pub fn files_not_in(&self, registry: &Registry) -> Vec<String> {
        let (Ok(files), Ok(known)) = (
            self.registry().and_then(|files| files.compile()),
            registry.compile(),
        ) else {
            return Vec::new();
        };
        files
            .iter()
            .filter(|file| !known.iter().any(|m| m.meta.version == file.meta.version))
            .map(|file| file.meta.name.clone())
            .collect()
    }

    /// The seeders directory of the project.
    pub fn seeders(&self) -> Result<SeedRegistry> {
        discover_seeders(&self.config.seeders)
    }

    /// The actual schema, read without side effects (D1).
    pub async fn inspector(&self) -> Result<Inspector> {
        let schema = self.driver()?.read_schema().await.map_err(Error::Driver)?;
        Ok(Inspector { schema })
    }

    /// For commands about to write: makes history readable again after a
    /// SQLite run was killed. Its rollback journal stays behind, and undoing
    /// it is a write, so reads refuse (D1). SQLite does it when a writer
    /// starts; a run that is still writing is waited for (exit 4).
    pub async fn prepare_to_write(&self) -> Result<()> {
        let driver = self.driver()?;
        match driver.read_snapshot().await {
            Err(error) if error.is::<migrater_core::ReadRefused>() => {}
            Err(error) => return Err(Error::Driver(error)),
            Ok(_) => return Ok(()),
        }
        let mut session = driver.session().await.map_err(Error::Driver)?;
        let begun = match session.begin().await {
            Ok(mut tx) => {
                // SQLite ignores a journal it cannot use, and removes it only
                // when a page is written. Rolled back, this changes nothing.
                let written = tx.run("PRAGMA user_version = 1").await;
                let undone = tx.rollback().await;
                written.and(undone)
            }
            Err(error) => Err(error),
        };
        let closed = session.close().await;
        begun.map_err(Error::Driver)?;
        closed.map_err(Error::Driver)
    }

    /// A migrator over `registry`, planned against history read now.
    pub async fn migrator(&self, registry: Registry) -> Result<Migrator<Unvalidated>> {
        let driver = self.driver()?;
        let snapshot = driver.read_snapshot().await.map_err(Error::Driver)?;
        Ok(Migrator::boxed(registry, driver, snapshot).with_context(self.context.next_run()))
    }

    /// Applies what is pending. When another run got there first, it plans
    /// again from the new history, so of several runs at once every one
    /// succeeds and one applies.
    pub async fn migrate(&self, registry: &Registry) -> Result<migrater_core::ExecutionReport> {
        // Every new look means that another run made progress.
        const LOOKS: u32 = 50;
        for _ in 1..LOOKS {
            match self.migrate_once(registry).await {
                Err(Error::StalePlan) => {}
                Err(Error::Driver(error)) if error.is::<migrater_core::ReadRefused>() => {}
                done => return done,
            }
        }
        self.migrate_once(registry).await
    }

    async fn migrate_once(&self, registry: &Registry) -> Result<migrater_core::ExecutionReport> {
        self.prepare_to_write().await?;
        self.migrator(registry.clone())
            .await?
            .validate()?
            .plan()?
            .execute()
            .await
    }

    /// Every migration with its state; all drift at once. Writes nothing.
    pub async fn status(&self, registry: &Registry) -> Result<Vec<StatusRow>> {
        migrater_core::status(registry, self.driver()?.as_ref()).await
    }

    /// Like [`Database::status`], and for a migration that stopped part-way,
    /// at which statement and how many before it are kept.
    pub async fn status_with_steps(
        &self,
        registry: &Registry,
    ) -> Result<Vec<(StatusRow, Option<migrater_core::Stopped>)>> {
        migrater_core::status_with_steps(registry, self.driver()?.as_ref()).await
    }

    /// Whether a `migrate:fresh` stopped part-way and must be finished with
    /// [`RecoverAction::Resume`].
    pub async fn interrupted_fresh(&self) -> Result<bool> {
        let snapshot = self
            .driver()?
            .read_snapshot()
            .await
            .map_err(Error::Driver)?;
        Ok(snapshot
            .blocking()
            .any(|step| step.direction == migrater_core::Direction::Fresh))
    }

    /// Statements that are valid but would fail when they run, such as
    /// `CREATE INDEX CONCURRENTLY` inside a transaction. Opens no connection.
    pub fn warnings(&self, registry: &Registry) -> Result<Vec<String>> {
        migrater_core::warnings(registry, self.driver()?.as_ref())
    }

    /// Resolves steps an earlier run left unfinished.
    pub async fn recover(&self, registry: &Registry, action: RecoverAction) -> Result<Vec<String>> {
        let resolved = migrater_core::recover(
            registry,
            self.driver()?.as_ref(),
            &self.context.next_run(),
            action,
        )
        .await?;
        Ok(described(resolved))
    }

    /// Resolves the interrupted step of one named migration. A mark needs
    /// only `--confirm`, also in production (ADR 0025).
    pub async fn recover_named(
        &self,
        registry: &Registry,
        action: RecoverAction,
        migration: &str,
    ) -> Result<Vec<String>> {
        let resolved = migrater_core::recover_named(
            registry,
            self.driver()?.as_ref(),
            &self.context.next_run(),
            action,
            migration,
        )
        .await?;
        Ok(described(resolved))
    }

    /// Adopts an existing database up to `version`.
    pub async fn baseline(&self, registry: &Registry, version: Version) -> Result<Vec<String>> {
        migrater_core::baseline(
            registry,
            self.driver()?.as_ref(),
            &self.context.next_run(),
            version,
        )
        .await
    }

    /// Like [`Database::baseline`]; with `accept_unverified`, on a person's
    /// word for what the schema cannot show.
    pub async fn adopt(
        &self,
        registry: &Registry,
        version: Version,
        accept_unverified: bool,
    ) -> Result<migrater_core::Adopted> {
        migrater_core::adopt(
            registry,
            self.driver()?.as_ref(),
            &self.context.next_run(),
            version,
            accept_unverified,
        )
        .await
    }

    /// Like [`Database::adopt`], for the database that `database` names. The
    /// name and `--confirm` are its guard, also in production (ADR 0026).
    pub async fn adopt_database(
        &self,
        registry: &Registry,
        version: Version,
        accept_unverified: bool,
        database: Option<&str>,
    ) -> Result<migrater_core::Adopted> {
        migrater_core::adopt_database(
            registry,
            self.driver()?.as_ref(),
            &self.context.next_run(),
            version,
            accept_unverified,
            database,
        )
        .await
    }

    /// Runs seeders. Refuses while migrations are pending.
    pub async fn seed(
        &self,
        registry: &Registry,
        seeds: &SeedRegistry,
        options: &SeedOptions,
    ) -> Result<SeedReport> {
        let pending: Vec<String> = self
            .status(registry)
            .await?
            .into_iter()
            .filter(|row| row.state != migrater_core::MigrationState::Applied)
            .map(|row| row.name)
            .collect();
        if !pending.is_empty() {
            return Err(Error::Seed(format!(
                "migrations are not all applied ({}); run `cargo db migrate` first",
                pending.join(", ")
            )));
        }
        migrater_core::run_seeders(
            seeds,
            self.driver()?.as_ref(),
            &self.context.next_run(),
            options,
        )
        .await
    }
}

fn described(resolved: Vec<migrater_core::Resolved>) -> Vec<String> {
    resolved
        .into_iter()
        .map(|r| {
            format!(
                "{} ({} statement {}): {}",
                r.name,
                r.direction.as_str(),
                r.step,
                r.note
            )
        })
        .collect()
}

/// The schema as read once, without side effects.
#[derive(Debug, Clone)]
pub struct Inspector {
    schema: SchemaSnapshot,
}

impl Inspector {
    pub async fn table_exists(&self, name: &str) -> Result<bool> {
        Ok(self
            .schema
            .objects
            .iter()
            .any(|object| object.kind == migrater_schema::ObjectKind::Table && object.name == name))
    }

    pub fn schema(&self) -> &SchemaSnapshot {
        &self.schema
    }
}
