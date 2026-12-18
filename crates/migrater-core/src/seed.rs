//! Seeders: data loaded after migrations, recorded in `_migrater_seeds`.
use std::sync::Arc;

use migrater_schema::{Encoder, F64, Identifier};

use crate::{Checksum, Error, Name, Result};

/// One value in a seed row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeedValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(F64),
    Text(String),
}

/// One row: column names and values, in order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SeedRow {
    pub columns: Vec<(Identifier, SeedValue)>,
}

impl SeedRow {
    /// Adds a column value.
    pub fn set(mut self, column: &str, value: SeedValue) -> Result<Self> {
        self.columns.push((Identifier::new(column)?, value));
        Ok(self)
    }
}

/// What a seeder does, collected before anything runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeedAction {
    /// Insert rows into a table, or documents into a collection.
    Rows {
        table: Identifier,
        rows: Vec<SeedRow>,
    },
    /// One SQL statement, as written.
    Sql(String),
}

/// Whether a seeder runs again once recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RerunPolicy {
    /// Once per database; `--rerun` runs it again on purpose.
    #[default]
    Once,
    /// Every time `seed` runs.
    Always,
}

/// Who a seeder is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedMeta {
    pub name: String,
    pub depends_on: Vec<String>,
    pub rerun: RerunPolicy,
    /// A draft seeder is never run (R1).
    pub draft: bool,
}

impl SeedMeta {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            depends_on: Vec::new(),
            rerun: RerunPolicy::Once,
            draft: false,
        }
    }
}

/// A seeder written in Rust, or loaded from a file.
pub trait Seeder: Send + Sync {
    fn meta(&self) -> Result<SeedMeta>;
    fn seed(&self, plan: &mut SeedPlan) -> Result<()>;
}

/// Collects a seeder's actions.
#[derive(Debug, Default)]
pub struct SeedPlan {
    actions: Vec<SeedAction>,
}

impl SeedPlan {
    pub fn rows(&mut self, table: &str, rows: Vec<SeedRow>) -> Result<()> {
        self.actions.push(SeedAction::Rows {
            table: Identifier::new(table)?,
            rows,
        });
        Ok(())
    }

    pub fn sql(&mut self, sql: impl Into<String>) {
        self.actions.push(SeedAction::Sql(sql.into()));
    }

    pub fn into_actions(self) -> Vec<SeedAction> {
        self.actions
    }
}

/// A seeder whose actions are fixed data.
#[derive(Debug, Clone)]
pub struct FileSeeder {
    pub meta: SeedMeta,
    pub actions: Vec<SeedAction>,
}

impl Seeder for FileSeeder {
    fn meta(&self) -> Result<SeedMeta> {
        Ok(self.meta.clone())
    }

    fn seed(&self, plan: &mut SeedPlan) -> Result<()> {
        plan.actions.extend(self.actions.iter().cloned());
        Ok(())
    }
}

/// A recorded seeder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedRecord {
    pub name: String,
    pub checksum: Checksum,
    pub run_count: i64,
}

/// Every seeder of a project.
#[derive(Default, Clone)]
pub struct SeedRegistry {
    seeders: Vec<Arc<dyn Seeder>>,
}

impl std::fmt::Debug for SeedRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SeedRegistry")
            .field("seeders", &self.seeders.len())
            .finish()
    }
}

/// A seeder evaluated to its actions.
#[derive(Debug, Clone)]
pub struct CompiledSeed {
    pub meta: SeedMeta,
    pub actions: Vec<SeedAction>,
    pub checksum: Checksum,
}

impl SeedRegistry {
    #[must_use]
    pub fn with(mut self, seeder: impl Seeder + 'static) -> Self {
        self.seeders.push(Arc::new(seeder));
        self
    }

    pub fn push(&mut self, seeder: Arc<dyn Seeder>) {
        self.seeders.push(seeder);
    }

    pub fn is_empty(&self) -> bool {
        self.seeders.is_empty()
    }

    /// Evaluates every seeder and orders them by dependency, names breaking
    /// ties. Drafts and unknown or cyclic dependencies are errors.
    pub fn compile(&self) -> Result<Vec<CompiledSeed>> {
        let mut compiled = Vec::new();
        for seeder in &self.seeders {
            let meta = seeder.meta()?;
            Name::new(&meta.name)?;
            let mut plan = SeedPlan::default();
            seeder.seed(&mut plan)?;
            let actions = plan.into_actions();
            let checksum = Checksum::of_bytes("seed", &encode(&meta, &actions));
            compiled.push(CompiledSeed {
                meta,
                actions,
                checksum,
            });
        }
        let drafts: Vec<String> = compiled
            .iter()
            .filter(|seed| seed.meta.draft)
            .map(|seed| seed.meta.name.clone())
            .collect();
        if !drafts.is_empty() {
            return Err(Error::Seed(format!(
                "draft seeders cannot run: {}; finish them and remove `draft = true`",
                drafts.join(", ")
            )));
        }
        compiled.sort_by(|a, b| a.meta.name.cmp(&b.meta.name));
        let mut ordered: Vec<CompiledSeed> = Vec::with_capacity(compiled.len());
        while !compiled.is_empty() {
            let ready = compiled.iter().position(|seed| {
                seed.meta
                    .depends_on
                    .iter()
                    .all(|dependency| ordered.iter().any(|done| &done.meta.name == dependency))
            });
            match ready {
                Some(index) => ordered.push(compiled.remove(index)),
                None => {
                    let names: Vec<String> =
                        compiled.iter().map(|seed| seed.meta.name.clone()).collect();
                    let missing = compiled.iter().find_map(|seed| {
                        seed.meta.depends_on.iter().find(|dependency| {
                            !names.contains(dependency)
                                && !ordered.iter().any(|done| &done.meta.name == *dependency)
                        })
                    });
                    return Err(Error::Seed(match missing {
                        Some(dependency) => {
                            format!("seeder depends on `{dependency}`, which is not registered")
                        }
                        None => format!(
                            "seeders depend on each other in a cycle: {}",
                            names.join(", ")
                        ),
                    }));
                }
            }
        }
        let mut names = std::collections::BTreeSet::new();
        for seed in &ordered {
            if !names.insert(seed.meta.name.clone()) {
                return Err(Error::Seed(format!(
                    "two seeders are named `{}`",
                    seed.meta.name
                )));
            }
        }
        Ok(ordered)
    }
}

fn encode(meta: &SeedMeta, actions: &[SeedAction]) -> Vec<u8> {
    let mut out = Encoder::default();
    out.text(&meta.name);
    out.list(&meta.depends_on, |out, dependency| out.text(dependency));
    out.list(actions, |out, action| match action {
        SeedAction::Sql(sql) => {
            out.text("sql");
            out.text(&sql.replace("\r\n", "\n"));
        }
        SeedAction::Rows { table, rows } => {
            out.text("rows");
            out.text(table.as_str());
            out.list(rows, |out, row| {
                out.list(&row.columns, |out, (column, value)| {
                    out.text(column.as_str());
                    out.text(&match value {
                        SeedValue::Null => "null".to_owned(),
                        SeedValue::Bool(value) => format!("bool:{value}"),
                        SeedValue::Int(value) => format!("int:{value}"),
                        SeedValue::Float(value) => format!("float:{:016x}", value.0.to_bits()),
                        SeedValue::Text(value) => format!("text:{value}"),
                    });
                });
            });
        }
    });
    out.into_bytes()
}
