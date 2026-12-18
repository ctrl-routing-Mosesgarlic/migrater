use std::fmt;

use migrater_schema::Encoder;
use sha2::{Digest, Sha256};

use crate::TransactionMode;
use crate::registry::Compiled;

/// Bump only together with a migration path for recorded checksums.
const FORMAT: &str = "migrater-checksum-v1";
/// Stored with every row, so a later format can be told apart.
const PREFIX: &str = "sha256:v1:";

/// `sha256:v1:<64 hex>` over the canonical bytes of what a migration means.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Checksum(String);

impl Checksum {
    pub fn from_stored(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Hashes what a migration means, never the SQL a driver renders from
    /// it. `draft` is left out: a draft never runs. Priority is left out: it
    /// only breaks ties between pending migrations.
    pub(crate) fn of(migration: &Compiled) -> Self {
        let meta = &migration.meta;
        let mut out = Encoder::default();
        out.text(FORMAT);
        out.text(&meta.version.to_string());
        out.text(&meta.name);
        out.list(&meta.depends_on, |out, reference| out.text(reference));
        out.text(match meta.transaction {
            TransactionMode::Required => "required",
            TransactionMode::Preferred => "preferred",
            TransactionMode::Disabled => "disabled",
        });
        match &meta.irreversible {
            None => out.text("reversible"),
            Some(reason) => out.text(&format!("irreversible:{reason}")),
        }
        out.option(meta.revision.as_ref(), |out, revision| out.text(revision));
        out.list(&meta.backends, |out, backend| out.text(backend.as_str()));
        out.list(&migration.up, Encoder::operation);
        out.list(&migration.down, Encoder::operation);
        Self::digest(out)
    }

    /// Hashes the down direction alone, stored as `down_checksum`, so a
    /// rollback can refuse an edited down side (D18).
    pub(crate) fn of_down(migration: &Compiled) -> Self {
        let mut out = Encoder::default();
        out.text(FORMAT);
        out.text("down");
        out.option(migration.meta.revision.as_ref(), |out, revision| {
            out.text(revision);
        });
        out.list(&migration.down, Encoder::operation);
        Self::digest(out)
    }

    /// Hashes arbitrary canonical bytes, for seeders.
    pub(crate) fn of_bytes(label: &str, bytes: &[u8]) -> Self {
        let mut out = Encoder::default();
        out.text(FORMAT);
        out.text(label);
        out.text(&String::from_utf8_lossy(bytes).replace("\r\n", "\n"));
        Self::digest(out)
    }

    fn digest(out: Encoder) -> Self {
        let digest = Sha256::digest(out.into_bytes());
        let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        Self(format!("{PREFIX}{hex}"))
    }
}

impl fmt::Display for Checksum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use migrater_schema::Operation;

    use super::*;
    use crate::registry::Source;
    use crate::{FileMigration, MigrationMeta, Version};

    fn compiled(sql: &str, irreversible: Option<&str>) -> Compiled {
        let mut meta = MigrationMeta::new(Version::new(20_261_218_000_000).unwrap(), "m");
        meta.irreversible = irreversible.map(str::to_owned);
        let file = FileMigration {
            meta: meta.clone(),
            up: Vec::new(),
            down: Vec::new(),
        };
        Compiled {
            meta,
            up: vec![Operation::raw_sql(sql)],
            down: Vec::new(),
            source: Source(Arc::new(file)),
        }
    }

    #[test]
    fn line_endings_do_not_change_identity_but_content_does() {
        let lf = Checksum::of(&compiled("SELECT 1;\nSELECT 'a';", None));
        assert_eq!(
            lf,
            Checksum::of(&compiled("SELECT 1;\r\nSELECT 'a';", None))
        );
        assert_ne!(lf, Checksum::of(&compiled("SELECT 1;\nSELECT 'b';", None)));
        assert_ne!(
            lf,
            Checksum::of(&compiled("SELECT 1;\nSELECT 'a';", Some("drops data")))
        );
        assert!(lf.as_str().starts_with("sha256:v1:"));
        assert_eq!(lf.as_str().len(), 74, "matches the bookkeeping CHECK");
    }

    #[test]
    fn hashed_fields_change_the_checksum_and_priority_does_not() {
        let base = compiled("SELECT 1;", None);
        let sum = Checksum::of(&base);
        let mut other = base.clone();
        other.meta.priority = 9;
        other.meta.draft = true;
        assert_eq!(sum, Checksum::of(&other));
        let edits: [fn(&mut MigrationMeta); 6] = [
            |m| m.name = "n".into(),
            |m| m.depends_on = vec!["a".into()],
            |m| m.transaction = TransactionMode::Required,
            |m| m.revision = Some("2".into()),
            |m| m.backends = vec![migrater_schema::Backend::Sqlite],
            |m| m.version = Version::new(20_261_218_000_001).unwrap(),
        ];
        for edit in edits {
            let mut changed = base.clone();
            edit(&mut changed.meta);
            assert_ne!(sum, Checksum::of(&changed));
        }
        let mut down = base.clone();
        down.down = vec![Operation::raw_sql("SELECT 2;")];
        assert_ne!(Checksum::of_down(&base), Checksum::of_down(&down));
    }
}
