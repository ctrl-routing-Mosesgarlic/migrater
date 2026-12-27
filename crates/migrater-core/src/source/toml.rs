//! TOML migration and seeder files, format 1
//! (`contracts/migration-file.v1.schema.json`, `seeder-file.v1.schema.json`).
use std::collections::BTreeMap;

use migrater_schema::{
    Backend, ColumnType, DefaultValue, Document, ForeignKeyAction, Identifier, ObjectRef,
    Operation, RawSql, Schema, SortOrder, TableBuilder,
};
use serde::Deserialize;

use crate::seed::{FileSeeder, RerunPolicy, SeedAction, SeedMeta, SeedRow, SeedValue};
use crate::{Error, FileMigration, MigrationMeta, Result, TransactionMode, Version};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Migration {
    format: u32,
    version: u64,
    name: Option<String>,
    #[serde(default)]
    depends_on: Vec<String>,
    #[serde(default)]
    priority: i32,
    transaction: Option<String>,
    #[serde(default)]
    draft: bool,
    irreversible: Option<String>,
    #[serde(default)]
    backends: Vec<String>,
    up: Option<Vec<Op>>,
    down: Option<Vec<Op>>,
    /// Shorthand: one table, created up and dropped down.
    table: Option<String>,
    columns: Option<Columns>,
}

/// The shorthand's columns, in file order. The order is part of the table
/// and of the checksum, and `toml` does not keep it by itself, so the places
/// of the keys tell it. Its `preserve_order` feature would change `toml` for
/// the user's whole program (M19).
struct Columns(Vec<(String, toml::Value)>);

impl<'de> Deserialize<'de> for Columns {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let map = BTreeMap::<toml::Spanned<String>, toml::Value>::deserialize(deserializer)?;
        let mut columns: Vec<_> = map.into_iter().collect();
        columns.sort_by_key(|(name, _)| name.span().start);
        Ok(Self(
            columns
                .into_iter()
                .map(|(name, value)| (name.into_inner(), value))
                .collect(),
        ))
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Op {
    CreateTable {
        table: String,
        columns: Vec<ColumnDef>,
        #[serde(default)]
        timestamps: bool,
        #[serde(default)]
        primary_key: Vec<String>,
        #[serde(default)]
        unique: Vec<KeyDef>,
        #[serde(default)]
        foreign_keys: Vec<ForeignKeyDef>,
        #[serde(default)]
        checks: Vec<CheckDef>,
    },
    DropTable {
        table: String,
    },
    RenameTable {
        from: String,
        to: String,
    },
    AddColumn {
        table: String,
        column: ColumnDef,
    },
    RenameColumn {
        table: String,
        from: String,
        to: String,
    },
    ChangeColumn {
        table: String,
        column: ColumnDef,
    },
    DropColumn {
        table: String,
        column: String,
    },
    AddPrimaryKey {
        table: String,
        name: String,
        columns: Vec<String>,
    },
    AddUnique {
        table: String,
        name: String,
        columns: Vec<String>,
    },
    AddForeignKey {
        table: String,
        #[serde(flatten)]
        key: ForeignKeyDef,
    },
    AddCheck {
        table: String,
        name: String,
        expression: String,
    },
    DropConstraint {
        table: String,
        name: String,
    },
    CreateIndex {
        name: String,
        table: String,
        columns: Vec<String>,
        #[serde(default)]
        unique: bool,
        #[serde(default)]
        concurrently: bool,
    },
    DropIndex {
        table: String,
        name: String,
        #[serde(default)]
        concurrently: bool,
    },
    Sql {
        sql: String,
        #[serde(default)]
        backends: Vec<String>,
        #[serde(default)]
        owns: Vec<String>,
    },
    CreateCollection {
        collection: String,
        validator: Option<toml::Value>,
    },
    DropCollection {
        collection: String,
    },
    RenameCollection {
        from: String,
        to: String,
    },
    CreateDocumentIndex {
        collection: String,
        name: String,
        keys: Vec<KeyField>,
        #[serde(default)]
        unique: bool,
    },
    DropDocumentIndex {
        collection: String,
        name: String,
    },
    SetValidator {
        collection: String,
        validator: Option<toml::Value>,
    },
    UpdateDocuments {
        collection: String,
        filter: toml::Value,
        update: toml::Value,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ColumnDef {
    name: String,
    #[serde(rename = "type")]
    ty: String,
    len: Option<u32>,
    precision: Option<u8>,
    scale: Option<u8>,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    unique: bool,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    auto_increment: bool,
    default: Option<toml::Value>,
    /// `table.column`.
    references: Option<String>,
    on_delete: Option<String>,
    on_update: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyDef {
    name: String,
    columns: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForeignKeyDef {
    name: String,
    columns: Vec<String>,
    references_table: String,
    references_columns: Vec<String>,
    on_delete: Option<String>,
    on_update: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckDef {
    name: String,
    expression: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyField {
    field: String,
    #[serde(default = "ascending")]
    order: String,
}

fn ascending() -> String {
    "asc".into()
}

fn invalid(message: impl std::fmt::Display) -> Error {
    Error::File(serde::de::Error::custom(message))
}

/// Parses format 1. An unknown key is an error, so a typo cannot be ignored.
///
/// ```
/// let file = migrater_core::parse_toml(
///     "format = 1\nversion = 20261218110000\nname = \"add_phone\"\ndraft = true\nup = []\ndown = []\n",
/// )?;
/// assert!(file.meta.draft);
/// # Ok::<(), migrater_core::Error>(())
/// ```
pub fn parse_toml(source: &str) -> Result<FileMigration> {
    parse_toml_named(source, None)
}

/// Like [`parse_toml`], with the name taken from the file name when the
/// shorthand form leaves it out.
pub fn parse_toml_named(source: &str, file_name: Option<&str>) -> Result<FileMigration> {
    let document: Migration = toml::from_str(source)?;
    if document.format != 1 {
        return Err(invalid(format!(
            "unsupported migration format {}",
            document.format
        )));
    }
    let version = Version::new(document.version)?;
    let transaction = match document.transaction.as_deref() {
        None => TransactionMode::default(),
        Some(raw) => TransactionMode::parse(raw).ok_or_else(|| {
            invalid(format!(
                "transaction = \"{raw}\"; expected required, preferred or disabled"
            ))
        })?,
    };
    if document
        .irreversible
        .as_deref()
        .is_some_and(|reason| reason.trim().is_empty())
    {
        return Err(invalid("irreversible needs a reason"));
    }
    let backends = backends(&document.backends)?;
    let (name, up, down) = match (document.table, document.columns) {
        (Some(table), Some(columns)) => {
            if document.up.is_some() || document.down.is_some() || document.irreversible.is_some() {
                return Err(invalid(
                    "the shorthand form (table and columns) cannot also have up, down or irreversible",
                ));
            }
            let up = shorthand(&table, &columns)?;
            let down = Operation::DropTable(Identifier::new(&table)?);
            let name = document
                .name
                .or_else(|| file_name.map(str::to_owned))
                .unwrap_or_else(|| format!("create_{table}"));
            (name, vec![up], vec![down])
        }
        (None, None) => {
            let name = document
                .name
                .or_else(|| file_name.map(str::to_owned))
                .ok_or_else(|| invalid("missing field `name`"))?;
            let build = |ops: Option<Vec<Op>>| {
                ops.unwrap_or_default()
                    .into_iter()
                    .map(Op::build)
                    .collect::<Result<Vec<_>>>()
            };
            (name, build(document.up)?, build(document.down)?)
        }
        _ => {
            return Err(invalid(
                "the shorthand form needs both `table` and `columns`",
            ));
        }
    };
    Ok(FileMigration {
        meta: MigrationMeta {
            version,
            name,
            depends_on: document.depends_on,
            priority: document.priority,
            transaction,
            draft: document.draft,
            irreversible: document.irreversible,
            revision: None,
            backends,
        },
        up,
        down,
    })
}

fn backends(raw: &[String]) -> Result<Vec<Backend>> {
    raw.iter()
        .map(|backend| backend.parse::<Backend>().map_err(Error::from))
        .collect()
}

fn action(raw: Option<&String>) -> Result<Option<ForeignKeyAction>> {
    raw.map(|value| value.parse().map_err(Error::from))
        .transpose()
}

/// `id`, `boolean=true`, `string!`, `string!unique`, ...
fn shorthand(table: &str, columns: &Columns) -> Result<Operation> {
    let mut timestamps = false;
    let mut specs = Vec::new();
    for (name, value) in &columns.0 {
        match (name.as_str(), value) {
            ("timestamps", toml::Value::Boolean(on)) => timestamps = *on,
            (_, toml::Value::String(spec)) => specs.push((name.as_str(), spec.as_str())),
            _ => return Err(invalid(format!("column `{name}` must be a type string"))),
        }
    }
    let mut error = None;
    let operation = Schema::table(table, |t| {
        for (name, spec) in &specs {
            if let Err(e) = shorthand_column(t, name, spec) {
                error.get_or_insert(e);
            }
        }
        if timestamps {
            t.timestamps();
        }
    });
    match error {
        Some(error) => Err(error),
        None => Ok(operation?),
    }
}

fn shorthand_column(t: &mut TableBuilder, name: &str, spec: &str) -> Result<()> {
    if spec == "id" {
        t.big_integer(name).primary().auto_increment();
        return Ok(());
    }
    if let Some(value) = spec.strip_prefix("boolean=") {
        let value = match value {
            "true" => true,
            "false" => false,
            _ => {
                return Err(invalid(format!(
                    "column `{name}`: `{spec}` is not a boolean default"
                )));
            }
        };
        t.boolean(name).default(value);
        return Ok(());
    }
    let (ty, modifiers) = spec
        .split_once('!')
        .map_or((spec, None), |(t, m)| (t, Some(m)));
    let ty = column_type(ty, None, None, None)
        .map_err(|_| invalid(format!("column `{name}`: `{spec}` is not a shorthand type")))?;
    let mut column = t.typed(name, ty);
    match modifiers {
        None => {}
        Some("") => column = column.not_null(),
        Some("unique") => column = column.not_null().unique(),
        Some(_) => {
            return Err(invalid(format!(
                "column `{name}`: `{spec}` has an unknown modifier"
            )));
        }
    }
    let _ = column;
    Ok(())
}

fn column_type(
    ty: &str,
    len: Option<u32>,
    precision: Option<u8>,
    scale: Option<u8>,
) -> Result<ColumnType> {
    let no_size = |ty: ColumnType| {
        if len.is_some() || precision.is_some() || scale.is_some() {
            Err(invalid(
                "only string takes `len`, and only decimal takes `precision` and `scale`",
            ))
        } else {
            Ok(ty)
        }
    };
    match ty {
        "integer" => no_size(ColumnType::Integer),
        "big_integer" => no_size(ColumnType::BigInteger),
        "string" if precision.is_none() && scale.is_none() => {
            Ok(ColumnType::String(len.unwrap_or(255)))
        }
        "text" => no_size(ColumnType::Text),
        "decimal" if len.is_none() => Ok(ColumnType::Decimal {
            precision: precision.ok_or_else(|| invalid("decimal needs `precision`"))?,
            scale: scale.unwrap_or(0),
        }),
        "boolean" => no_size(ColumnType::Boolean),
        "timestamp" => no_size(ColumnType::Timestamp),
        "date" => no_size(ColumnType::Date),
        "uuid" => no_size(ColumnType::Uuid),
        "json" => no_size(ColumnType::Json),
        "binary" => no_size(ColumnType::Binary),
        other => Err(invalid(format!(
            "`{other}` is not a column type; expected id, integer, big_integer, string, text, decimal, boolean, timestamp, date, uuid, json or binary"
        ))),
    }
}

impl ColumnDef {
    /// Declares the column through the public builder, so files and Rust
    /// obey one rule set.
    fn declare(&self, t: &mut TableBuilder) -> Result<()> {
        let name = self.name.as_str();
        let mut column = if self.ty == "id" {
            if self.len.is_some() || self.primary || self.auto_increment {
                return Err(invalid(format!(
                    "column `{name}`: `id` already means a primary auto-increment key"
                )));
            }
            t.big_integer(name).primary().auto_increment()
        } else {
            let ty = column_type(&self.ty, self.len, self.precision, self.scale)?;
            t.typed(name, ty)
        };
        if self.required {
            column = column.not_null();
        }
        if self.unique {
            column = column.unique();
        }
        if self.primary {
            column = column.primary();
        }
        if self.auto_increment {
            column = column.auto_increment();
        }
        if let Some(value) = &self.default {
            column = column.default(default_value(name, &self.ty, value)?);
        }
        if let Some(reference) = &self.references {
            let (table, target) = reference.split_once('.').ok_or_else(|| {
                invalid(format!(
                    "column `{name}`: references must be `table.column`"
                ))
            })?;
            column = column.references(table, target);
            if let Some(action) = action(self.on_delete.as_ref())? {
                column = column.on_delete(action);
            }
            if let Some(action) = action(self.on_update.as_ref())? {
                column = column.on_update(action);
            }
        } else if self.on_delete.is_some() || self.on_update.is_some() {
            return Err(invalid(format!(
                "column `{name}`: on_delete and on_update need `references`"
            )));
        }
        let _ = column;
        Ok(())
    }
}

fn default_value(column: &str, ty: &str, value: &toml::Value) -> Result<DefaultValue> {
    match value {
        toml::Value::Boolean(value) => Ok(DefaultValue::Boolean(*value)),
        toml::Value::Integer(value) => Ok(DefaultValue::Integer(*value)),
        toml::Value::String(value) if value == "now" && ty == "timestamp" => {
            Ok(DefaultValue::CurrentTimestamp)
        }
        toml::Value::String(value) => Ok(DefaultValue::Text(value.clone())),
        _ => Err(invalid(format!(
            "column `{column}`: a default must be a boolean, an integer or a string"
        ))),
    }
}

/// Builds `columns` into a table, collecting the first error.
fn table_with(
    table: &str,
    columns: &[ColumnDef],
    extra: impl FnOnce(&mut TableBuilder) -> Result<()>,
) -> Result<Operation> {
    let mut error = None;
    let operation = Schema::table(table, |t| {
        for column in columns {
            if let Err(e) = column.declare(t) {
                error.get_or_insert(e);
            }
        }
        if let Err(e) = extra(t) {
            error.get_or_insert(e);
        }
    });
    match error {
        Some(error) => Err(error),
        None => Ok(operation?),
    }
}

fn names(raw: &[String]) -> Vec<&str> {
    raw.iter().map(String::as_str).collect()
}

/// Columns for `add_column` and `change_column`, through the builder.
fn single_column(table: &str, column: &ColumnDef, change: bool) -> Result<Operation> {
    let mut operations = Schema::default();
    let mut error = None;
    operations.alter_table(table, |alter| {
        let declare = |t: &mut TableBuilder| {
            if let Err(e) = column.declare(t) {
                error.get_or_insert(e);
            }
        };
        if change {
            alter.change_columns(declare);
        } else {
            alter.add_columns(declare);
        }
    })?;
    if let Some(error) = error {
        return Err(error);
    }
    operations
        .into_operations()
        .into_iter()
        .next()
        .ok_or_else(|| invalid("column change produced nothing"))
}

impl Op {
    fn build(self) -> Result<Operation> {
        let id = |raw: &str| Identifier::new(raw).map_err(Error::from);
        let ids = |raw: &[String]| raw.iter().map(|name| id(name)).collect::<Result<Vec<_>>>();
        let operation = match self {
            Self::CreateTable {
                table,
                columns,
                timestamps,
                primary_key,
                unique,
                foreign_keys,
                checks,
            } => table_with(&table, &columns, |t| {
                if timestamps {
                    t.timestamps();
                }
                if !primary_key.is_empty() {
                    t.primary_key(&names(&primary_key));
                }
                for key in &unique {
                    t.unique(&key.name, &names(&key.columns));
                }
                for key in &foreign_keys {
                    let mut builder = t.foreign_key(
                        &key.name,
                        &names(&key.columns),
                        &key.references_table,
                        &names(&key.references_columns),
                    );
                    if let Some(action) = action(key.on_delete.as_ref())? {
                        builder = builder.on_delete(action);
                    }
                    if let Some(action) = action(key.on_update.as_ref())? {
                        builder = builder.on_update(action);
                    }
                    let _ = builder;
                }
                for check in &checks {
                    t.check(&check.name, &check.expression);
                }
                Ok(())
            })?,
            Self::DropTable { table } => Operation::DropTable(id(&table)?),
            Self::RenameTable { from, to } => Operation::RenameTable {
                from: id(&from)?,
                to: id(&to)?,
            },
            Self::AddColumn { table, column } => single_column(&table, &column, false)?,
            Self::ChangeColumn { table, column } => single_column(&table, &column, true)?,
            Self::RenameColumn { table, from, to } => Operation::RenameColumn {
                table: id(&table)?,
                from: id(&from)?,
                to: id(&to)?,
            },
            Self::DropColumn { table, column } => Operation::DropColumn {
                table: id(&table)?,
                column: id(&column)?,
            },
            Self::AddPrimaryKey {
                table,
                name,
                columns,
            } => Operation::AddPrimaryKey {
                table: id(&table)?,
                name: id(&name)?,
                columns: ids(&columns)?,
            },
            Self::AddUnique {
                table,
                name,
                columns,
            } => Operation::AddUnique {
                table: id(&table)?,
                name: id(&name)?,
                columns: ids(&columns)?,
            },
            Self::AddForeignKey { table, key } => Operation::AddForeignKey {
                table: id(&table)?,
                key: migrater_schema::TableForeignKey {
                    name: id(&key.name)?,
                    columns: ids(&key.columns)?,
                    references_table: id(&key.references_table)?,
                    references_columns: ids(&key.references_columns)?,
                    on_delete: action(key.on_delete.as_ref())?,
                    on_update: action(key.on_update.as_ref())?,
                },
            },
            Self::AddCheck {
                table,
                name,
                expression,
            } => Operation::AddCheck {
                table: id(&table)?,
                name: id(&name)?,
                expression,
            },
            Self::DropConstraint { table, name } => Operation::DropConstraint {
                table: id(&table)?,
                name: id(&name)?,
            },
            Self::CreateIndex {
                name,
                table,
                columns,
                unique,
                concurrently,
            } => Operation::CreateIndex(migrater_schema::Index {
                name: id(&name)?,
                table: id(&table)?,
                columns: ids(&columns)?,
                unique,
                concurrently,
            }),
            Self::DropIndex {
                table,
                name,
                concurrently,
            } => Operation::DropIndex {
                table: id(&table)?,
                name: id(&name)?,
                concurrently,
            },
            Self::Sql {
                sql,
                backends: on,
                owns,
            } => Operation::RawSql(RawSql {
                sql,
                backends: backends(&on)?,
                owns: owns
                    .iter()
                    .map(|raw| raw.parse::<ObjectRef>().map_err(Error::from))
                    .collect::<Result<_>>()?,
            }),
            Self::CreateCollection {
                collection,
                validator,
            } => Operation::CreateCollection(migrater_schema::Collection {
                name: id(&collection)?,
                validator: validator.as_ref().map(document).transpose()?,
            }),
            Self::DropCollection { collection } => Operation::DropCollection(id(&collection)?),
            Self::RenameCollection { from, to } => Operation::RenameCollection {
                from: id(&from)?,
                to: id(&to)?,
            },
            Self::CreateDocumentIndex {
                collection,
                name,
                keys,
                unique,
            } => Operation::CreateDocumentIndex(migrater_schema::DocumentIndex {
                collection: id(&collection)?,
                name: id(&name)?,
                keys: keys
                    .iter()
                    .map(|key| {
                        let order = match key.order.as_str() {
                            "asc" => SortOrder::Ascending,
                            "desc" => SortOrder::Descending,
                            other => {
                                return Err(invalid(format!(
                                    "order = \"{other}\"; expected asc or desc"
                                )));
                            }
                        };
                        Ok((migrater_schema::FieldPath::new(&key.field)?, order))
                    })
                    .collect::<Result<_>>()?,
                unique,
            }),
            Self::DropDocumentIndex { collection, name } => Operation::DropDocumentIndex {
                collection: id(&collection)?,
                name: id(&name)?,
            },
            Self::SetValidator {
                collection,
                validator,
            } => Operation::SetValidator {
                collection: id(&collection)?,
                validator: validator.as_ref().map(document).transpose()?,
            },
            Self::UpdateDocuments {
                collection,
                filter,
                update,
            } => {
                let mut schema = Schema::default();
                schema.update_documents(&collection, document(&filter)?, document(&update)?)?;
                schema
                    .into_operations()
                    .into_iter()
                    .next()
                    .ok_or_else(|| invalid("update_documents produced nothing"))?
            }
        };
        migrater_schema::validate::operation(&operation).map_err(Error::from)?;
        Ok(operation)
    }
}

/// TOML values to document values. Datetimes become strings.
fn document(value: &toml::Value) -> Result<Document> {
    Ok(match value {
        toml::Value::String(text) => Document::String(text.clone()),
        toml::Value::Integer(int) => Document::Int(*int),
        toml::Value::Float(float) => Document::from(*float),
        toml::Value::Boolean(flag) => Document::Bool(*flag),
        toml::Value::Datetime(when) => Document::String(when.to_string()),
        toml::Value::Array(items) => {
            Document::Array(items.iter().map(document).collect::<Result<_>>()?)
        }
        toml::Value::Table(map) => Document::Object(
            map.iter()
                .map(|(key, value)| Ok((key.clone(), document(value)?)))
                .collect::<Result<_>>()?,
        ),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SeederFile {
    format: u32,
    name: String,
    table: Option<String>,
    #[serde(default)]
    depends_on: Vec<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    rerun: bool,
    #[serde(default)]
    rows: Vec<BTreeMap<String, toml::Value>>,
}

/// Parses a declarative seeder (`contracts/seeder-file.v1.schema.json`).
pub fn parse_seeder(source: &str) -> Result<FileSeeder> {
    let file: SeederFile = toml::from_str(source)?;
    if file.format != 1 {
        return Err(invalid(format!(
            "unsupported seeder format {}",
            file.format
        )));
    }
    let mut rows = Vec::with_capacity(file.rows.len());
    for raw in &file.rows {
        if raw.is_empty() {
            return Err(invalid("a seed row needs at least one column"));
        }
        let mut row = SeedRow::default();
        for (column, value) in raw {
            let value = match value {
                toml::Value::String(text) => SeedValue::Text(text.clone()),
                toml::Value::Integer(int) => SeedValue::Int(*int),
                toml::Value::Float(float) => SeedValue::Float(migrater_schema::F64(*float)),
                toml::Value::Boolean(flag) => SeedValue::Bool(*flag),
                _ => {
                    return Err(invalid(format!(
                        "seed value for `{column}` must be a string, number or boolean"
                    )));
                }
            };
            row = row.set(column, value)?;
        }
        rows.push(row);
    }
    let actions = match (&file.table, rows.is_empty()) {
        (_, true) => Vec::new(),
        (Some(table), false) => vec![SeedAction::Rows {
            table: Identifier::new(table)?,
            rows,
        }],
        (None, false) => return Err(invalid("seed rows need a `table`")),
    };
    if actions.is_empty() && !file.draft {
        return Err(invalid("a finished seeder needs at least one row"));
    }
    Ok(FileSeeder {
        meta: SeedMeta {
            name: file.name,
            depends_on: file.depends_on,
            rerun: if file.rerun {
                RerunPolicy::Always
            } else {
                RerunPolicy::Once
            },
            draft: file.draft,
        },
        actions,
    })
}
