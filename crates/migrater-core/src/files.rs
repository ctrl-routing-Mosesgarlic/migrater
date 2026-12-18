use migrater_schema::{Operation, Schema, SchemaError};
use serde::Deserialize;

use crate::{Error, FileMigration, MigrationMeta, Result, TransactionMode, Version};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    format: u32,
    version: u64,
    name: String,
    #[serde(default)]
    depends_on: Vec<String>,
    #[serde(default)]
    priority: i32,
    #[serde(default)]
    draft: bool,
    irreversible: Option<String>,
    #[serde(default)]
    up: Vec<Op>,
    #[serde(default)]
    down: Vec<Op>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Op {
    CreateTable {
        table: String,
        columns: Vec<ColumnDef>,
        #[serde(default)]
        timestamps: bool,
    },
    DropTable {
        table: String,
    },
    Sql {
        sql: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ColumnDef {
    name: String,
    #[serde(rename = "type")]
    ty: ColumnKind,
    len: Option<u32>,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    unique: bool,
    default: Option<bool>,
    references: Option<(String, String)>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum ColumnKind {
    Id,
    Integer,
    BigInteger,
    String,
    Text,
    Boolean,
    Timestamp,
}

/// Turns file bytes into text before anything is parsed or hashed. One
/// leading UTF-8 byte-order mark is removed; other encodings are refused,
/// never guessed.
pub fn decode_source(bytes: &[u8]) -> Result<&str> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    if bytes.starts_with(b"\xFF\xFE") || bytes.starts_with(b"\xFE\xFF") {
        return Err(Error::Encoding(
            "UTF-16 is not supported; save the file as UTF-8".into(),
        ));
    }
    std::str::from_utf8(bytes)
        .map_err(|error| Error::Encoding(format!("invalid byte at offset {}", error.valid_up_to())))
}

/// Parses format 1. An unknown key is an error, so a typo cannot be ignored.
pub fn parse_toml(source: &str) -> Result<FileMigration> {
    let document: Document = toml::from_str(source)?;
    if document.format != 1 {
        return Err(Error::File(serde::de::Error::custom(format!(
            "unsupported migration format {}",
            document.format
        ))));
    }
    let build = |ops: Vec<Op>| {
        ops.into_iter()
            .map(Op::build)
            .collect::<Result<Vec<_>, _>>()
    };
    Ok(FileMigration {
        meta: MigrationMeta {
            version: Version::new(document.version)?,
            name: document.name,
            depends_on: document.depends_on,
            priority: document.priority,
            transaction: TransactionMode::default(),
            draft: document.draft,
            irreversible: document.irreversible,
        },
        up: build(document.up)?,
        down: build(document.down)?,
    })
}

impl Op {
    /// Goes through the public builder, so files and Rust obey one rule set.
    fn build(self) -> Result<Operation, SchemaError> {
        match self {
            Self::CreateTable {
                table,
                columns,
                timestamps,
            } => Schema::table(&table, |t| {
                for column in &columns {
                    let name = column.name.as_str();
                    let mut built = match column.ty {
                        ColumnKind::Id => t.big_integer(name).primary().auto_increment(),
                        ColumnKind::Integer => t.integer(name),
                        ColumnKind::BigInteger => t.big_integer(name),
                        ColumnKind::String => t.string_len(name, column.len.unwrap_or(255)),
                        ColumnKind::Text => t.text(name),
                        ColumnKind::Boolean => t.boolean(name),
                        ColumnKind::Timestamp => t.timestamp(name),
                    };
                    if column.required {
                        built = built.not_null();
                    }
                    if column.unique {
                        built = built.unique();
                    }
                    if let Some(value) = column.default {
                        built = built.default(value);
                    }
                    if let Some((table, column)) = &column.references {
                        built.references(table, column);
                    }
                }
                if timestamps {
                    t.timestamps();
                }
            }),
            Self::DropTable { table } => Ok(Operation::DropTable(
                migrater_schema::Identifier::new(&table)?,
            )),
            Self::Sql { sql } => Ok(Operation::RawSql(sql)),
        }
    }
}
