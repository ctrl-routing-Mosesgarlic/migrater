use std::fmt;
use std::str::FromStr;

use crate::{
    Backend, ColumnType, DefaultValue, Document, FieldPath, ForeignKeyAction, Identifier,
    SchemaError, SortOrder,
};

/// One schema change. Every backend either runs a variant or rejects it at
/// validation, naming itself; nothing is skipped silently.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Operation {
    CreateTable(Table),
    DropTable(Identifier),
    RenameTable {
        from: Identifier,
        to: Identifier,
    },
    AddColumn {
        table: Identifier,
        column: Column,
    },
    RenameColumn {
        table: Identifier,
        from: Identifier,
        to: Identifier,
    },
    /// Replaces the column's type, nullability and default.
    ChangeColumn {
        table: Identifier,
        column: Column,
    },
    DropColumn {
        table: Identifier,
        column: Identifier,
    },
    AddPrimaryKey {
        table: Identifier,
        name: Identifier,
        columns: Vec<Identifier>,
    },
    AddUnique {
        table: Identifier,
        name: Identifier,
        columns: Vec<Identifier>,
    },
    AddForeignKey {
        table: Identifier,
        key: TableForeignKey,
    },
    AddCheck {
        table: Identifier,
        name: Identifier,
        expression: String,
    },
    DropConstraint {
        table: Identifier,
        name: Identifier,
    },
    CreateIndex(Index),
    DropIndex {
        table: Identifier,
        name: Identifier,
        concurrently: bool,
    },
    /// Hand-written SQL. `backends` limits where it runs; `owns` declares
    /// the objects it creates, so `migrate:fresh` can manage them.
    RawSql(RawSql),
    /// Native Rust code, run by label. Its behaviour cannot be hashed, so the
    /// migration must carry a revision that the author bumps on change.
    Custom {
        label: String,
    },
    CreateCollection(Collection),
    DropCollection(Identifier),
    RenameCollection {
        from: Identifier,
        to: Identifier,
    },
    CreateDocumentIndex(DocumentIndex),
    DropDocumentIndex {
        collection: Identifier,
        name: Identifier,
    },
    SetValidator {
        collection: Identifier,
        validator: Option<Document>,
    },
    UpdateDocuments {
        collection: Identifier,
        filter: Document,
        update: Document,
    },
}

impl Operation {
    /// Raw SQL that runs on every SQL backend and owns nothing.
    pub fn raw_sql(sql: impl Into<String>) -> Self {
        Self::RawSql(RawSql::new(sql))
    }

    /// A short, stable name for messages: `create_table`, `add_column`, ...
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::CreateTable(_) => "create_table",
            Self::DropTable(_) => "drop_table",
            Self::RenameTable { .. } => "rename_table",
            Self::AddColumn { .. } => "add_column",
            Self::RenameColumn { .. } => "rename_column",
            Self::ChangeColumn { .. } => "change_column",
            Self::DropColumn { .. } => "drop_column",
            Self::AddPrimaryKey { .. } => "add_primary_key",
            Self::AddUnique { .. } => "add_unique",
            Self::AddForeignKey { .. } => "add_foreign_key",
            Self::AddCheck { .. } => "add_check",
            Self::DropConstraint { .. } => "drop_constraint",
            Self::CreateIndex(_) => "create_index",
            Self::DropIndex { .. } => "drop_index",
            Self::RawSql(_) => "sql",
            Self::Custom { .. } => "custom",
            Self::CreateCollection(_) => "create_collection",
            Self::DropCollection(_) => "drop_collection",
            Self::RenameCollection { .. } => "rename_collection",
            Self::CreateDocumentIndex(_) => "create_document_index",
            Self::DropDocumentIndex { .. } => "drop_document_index",
            Self::SetValidator { .. } => "set_validator",
            Self::UpdateDocuments { .. } => "update_documents",
        }
    }

    /// Whether a backend family can run this operation at all.
    pub fn runs_on(&self, backend: Backend) -> bool {
        match self {
            Self::RawSql(raw) => {
                backend.is_sql() && (raw.backends.is_empty() || raw.backends.contains(&backend))
            }
            Self::Custom { .. } => true,
            Self::CreateCollection(_)
            | Self::DropCollection(_)
            | Self::RenameCollection { .. }
            | Self::CreateDocumentIndex(_)
            | Self::DropDocumentIndex { .. }
            | Self::SetValidator { .. }
            | Self::UpdateDocuments { .. } => !backend.is_sql(),
            Self::CreateTable(_)
            | Self::DropTable(_)
            | Self::RenameTable { .. }
            | Self::AddColumn { .. }
            | Self::RenameColumn { .. }
            | Self::ChangeColumn { .. }
            | Self::DropColumn { .. }
            | Self::AddPrimaryKey { .. }
            | Self::AddUnique { .. }
            | Self::AddForeignKey { .. }
            | Self::AddCheck { .. }
            | Self::DropConstraint { .. }
            | Self::CreateIndex(_)
            | Self::DropIndex { .. } => backend.is_sql(),
        }
    }
}

/// A table as created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub name: Identifier,
    pub columns: Vec<Column>,
    /// Table-level keys and checks, in declaration order.
    pub constraints: Vec<Constraint>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub name: Identifier,
    pub ty: ColumnType,
    pub nullable: bool,
    pub unique: bool,
    pub primary: bool,
    pub auto_increment: bool,
    pub default: Option<DefaultValue>,
    pub references: Option<ForeignKey>,
}

impl Column {
    /// A nullable column with no modifiers.
    pub fn new(name: Identifier, ty: ColumnType) -> Self {
        Self {
            name,
            ty,
            nullable: true,
            unique: false,
            primary: false,
            auto_increment: false,
            default: None,
            references: None,
        }
    }
}

/// A single-column reference declared on the column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignKey {
    pub table: Identifier,
    pub column: Identifier,
    pub on_delete: Option<ForeignKeyAction>,
    pub on_update: Option<ForeignKeyAction>,
}

/// A table-level constraint.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Constraint {
    PrimaryKey {
        columns: Vec<Identifier>,
    },
    Unique {
        name: Identifier,
        columns: Vec<Identifier>,
    },
    ForeignKey(TableForeignKey),
    Check {
        name: Identifier,
        expression: String,
    },
}

/// A named, possibly composite, foreign key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableForeignKey {
    pub name: Identifier,
    pub columns: Vec<Identifier>,
    pub references_table: Identifier,
    pub references_columns: Vec<Identifier>,
    pub on_delete: Option<ForeignKeyAction>,
    pub on_update: Option<ForeignKeyAction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    pub name: Identifier,
    pub table: Identifier,
    pub columns: Vec<Identifier>,
    pub unique: bool,
    /// PostgreSQL builds it without blocking writes, outside a transaction.
    /// Other SQL backends ignore the hint.
    pub concurrently: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawSql {
    pub sql: String,
    pub backends: Vec<Backend>,
    pub owns: Vec<ObjectRef>,
}

impl RawSql {
    pub fn new(sql: impl Into<String>) -> Self {
        Self {
            sql: sql.into(),
            backends: Vec::new(),
            owns: Vec::new(),
        }
    }
}

/// What kind of object a migration creates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum ObjectKind {
    Table,
    Index,
    View,
    Trigger,
    Function,
    Sequence,
    Type,
    Collection,
}

impl ObjectKind {
    const ALL: [Self; 8] = [
        Self::Table,
        Self::Index,
        Self::View,
        Self::Trigger,
        Self::Function,
        Self::Sequence,
        Self::Type,
        Self::Collection,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::Index => "index",
            Self::View => "view",
            Self::Trigger => "trigger",
            Self::Function => "function",
            Self::Sequence => "sequence",
            Self::Type => "type",
            Self::Collection => "collection",
        }
    }
}

impl FromStr for ObjectKind {
    type Err = SchemaError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == value)
            .ok_or_else(|| SchemaError::InvalidObjectRef(value.to_owned()))
    }
}

/// `kind:name`, as written in `owns = ["index:users_phone_idx"]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjectRef {
    pub kind: ObjectKind,
    pub name: Identifier,
}

impl FromStr for ObjectRef {
    type Err = SchemaError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let invalid = || SchemaError::InvalidObjectRef(value.to_owned());
        let (kind, name) = value.split_once(':').ok_or_else(invalid)?;
        Ok(Self {
            kind: kind.parse().map_err(|_| invalid())?,
            name: Identifier::new(name).map_err(|_| invalid())?,
        })
    }
}

impl fmt::Display for ObjectRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.kind.as_str(), self.name)
    }
}

/// A MongoDB collection, optionally with a `$jsonSchema` or query validator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub name: Identifier,
    pub validator: Option<Document>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentIndex {
    pub collection: Identifier,
    pub name: Identifier,
    pub keys: Vec<(FieldPath, SortOrder)>,
    pub unique: bool,
}
