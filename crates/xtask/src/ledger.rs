//! The ledger is the build order (R2): `done` rows carry the gate and a
//! real commit, and a crate in the workspace is never `absent`.
use std::collections::BTreeSet;
use std::process::Command;

use serde_json::Value;

use crate::{Result, crate_name};

pub(crate) fn check(packages: &[Value], text: &str) -> Result {
    let mut required: BTreeSet<_> = (1..=32).map(|i| format!("{i:02}")).collect();
    required.extend(
        crate::boundaries::edges()?
            .keys()
            .filter(|&&name| name != "examples/*")
            .map(|name| format!("crate: {name}")),
    );
    let active = packages
        .iter()
        .map(crate_name)
        .collect::<Result<BTreeSet<_>>>()?;
    for line in text
        .lines()
        .filter(|l| l.starts_with("| ") && !l.starts_with("| Unit "))
    {
        let fields: Vec<_> = line.trim_matches('|').split('|').map(str::trim).collect();
        let [id, _, state, evidence, tests] = fields.as_slice() else {
            return Err(format!("invalid ledger row: {line}").into());
        };
        if !required.remove(*id) {
            return Err(format!("duplicate or unknown row {id}").into());
        }
        if !matches!(*state, "absent" | "in-progress" | "done") {
            return Err(format!("invalid status {id}").into());
        }
        if let Some(name) = id.strip_prefix("crate: ")
            && active.contains(name) == (*state == "absent")
        {
            return Err(format!("crate status disagrees with metadata: {name}").into());
        }
        if *state == "done" {
            let hash = commit(evidence);
            let Some(hash) = hash else {
                return Err(format!("missing commit for {id}").into());
            };
            if !evidence.contains("R11")
                || tests.is_empty()
                || *tests == "—"
                || !Command::new("git")
                    .args(["cat-file", "-e", &format!("{hash}^{{commit}}")])
                    .status()?
                    .success()
            {
                return Err(format!("missing evidence for {id}").into());
            }
        }
    }
    if !required.is_empty() {
        return Err(format!("missing ledger entries: {required:?}").into());
    }
    Ok(())
}

/// The commit a row names: 7 to 40 hexadecimal digits, with at least one
/// letter so a run number is not one, whatever punctuation is around it.
fn commit(evidence: &str) -> Option<&str> {
    evidence
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|v| {
            (7..=40).contains(&v.len())
                && v.bytes().all(|b| b.is_ascii_hexdigit())
                && v.bytes().any(|b| b.is_ascii_alphabetic())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn done_rows_need_evidence() {
        let packages = [serde_json::json!({"name":"migrater-schema","dependencies":[]})];
        assert!(check(&packages, "").is_err());
        assert!(check(&packages, "| 01 | fixtures | done | R11 | cases |").is_err());
    }

    #[test]
    fn a_commit_is_found_next_to_punctuation() {
        for evidence in [
            "R11 gate @ cdeb169",
            "R11 gate @ cdeb169; CI green",
            "R11 gate (cdeb169), on a clean checkout",
        ] {
            assert_eq!(commit(evidence), Some("cdeb169"), "{evidence}");
        }
        assert_eq!(commit("R11 gate; CI run 51753088546 green"), None);
        assert_eq!(commit("R11 gate, no commit named"), None);
    }
}
