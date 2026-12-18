use std::fmt;

use migrater_schema::Encoder;
use sha2::{Digest, Sha256};

use crate::migration::{Compiled, TransactionMode};

/// Bump only together with a migration path for recorded checksums.
const FORMAT: &str = "migrater-checksum-v1";
/// Stored with every row, so a later format can be told apart.
const PREFIX: &str = "sha256:v1:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checksum(String);

impl Checksum {
    pub fn from_stored(value: String) -> Self {
        Self(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Hashes what a migration means. `draft` is left out: a draft never runs., never the SQL a driver renders from it.
    /// Priority is left out: it only breaks ties between pending migrations.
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
        out.list(&migration.up, Encoder::operation);
        out.list(&migration.down, Encoder::operation);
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
    use migrater_schema::Operation;

    use super::*;
    use crate::{MigrationMeta, Version};

    fn compiled(sql: &str, irreversible: Option<&str>) -> Compiled {
        Compiled {
            meta: MigrationMeta {
                version: Version::new(20_261_218_000_000).unwrap(),
                name: "m".into(),
                depends_on: Vec::new(),
                priority: 0,
                transaction: TransactionMode::Preferred,
                draft: false,
                irreversible: irreversible.map(str::to_owned),
            },
            up: vec![Operation::RawSql(sql.into())],
            down: Vec::new(),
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
    }
}
