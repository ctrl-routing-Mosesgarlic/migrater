//! Crate edges from `cargo metadata`, checked against the R3 table.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::{RULES, Result, crate_name};

pub(crate) fn edges() -> Result<BTreeMap<&'static str, BTreeSet<&'static str>>> {
    let section = RULES
        .split_once("### R3.")
        .ok_or("missing R3")?
        .1
        .split_once("### R4.")
        .ok_or("missing R4")?
        .0;
    let mut map = BTreeMap::new();
    dev_only().clear();
    for line in section.lines().filter(|l| l.starts_with("| `")) {
        let mut fields = line.split('`').skip(1).step_by(2);
        let name = fields.next().ok_or("R3 row without name")?;
        if line.contains("dev-dependency only") {
            dev_only().insert(name);
        }
        map.insert(name, fields.filter(|s| s.starts_with("migrater")).collect());
    }
    if map.len() != 10 {
        return Err("incomplete R3 table".into());
    }
    Ok(map)
}

/// Crates whose R3 row allows workspace crates as dev-dependencies only.
fn dev_only() -> std::sync::MutexGuard<'static, BTreeSet<&'static str>> {
    static SET: std::sync::Mutex<BTreeSet<&'static str>> = std::sync::Mutex::new(BTreeSet::new());
    SET.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn check(packages: &[Value]) -> Result {
    let edges = edges()?;
    let names = packages
        .iter()
        .map(crate_name)
        .collect::<Result<BTreeSet<_>>>()?;
    for pkg in packages {
        let name = crate_name(pkg)?;
        let example = pkg["manifest_path"]
            .as_str()
            .is_some_and(|p| p.replace('\\', "/").contains("/examples/"));
        let rule = if example { "examples/*" } else { name };
        let allowed = edges
            .get(rule)
            .ok_or_else(|| format!("undeclared crate {name}"))?;
        for dep in pkg["dependencies"]
            .as_array()
            .ok_or("dependencies missing")?
        {
            let dest = crate_name(dep)?;
            if rule == "migrater-core" && ["sqlx", "mongodb", "clap"].contains(&dest) {
                return Err(format!("driver dependency in core: {dest}").into());
            }
            if dep["path"].is_null() && !names.contains(dest) && !edges.contains_key(dest) {
                continue;
            }
            if !names.contains(dest)
                || !allowed.contains(dest)
                || (dev_only().contains(rule) && dep["kind"] != "dev")
            {
                return Err(format!("forbidden dependency {name} -> {dest}").into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn forbidden_edges_fail() -> Result {
        let mut packages = vec![
            json!({"name":"migrater-core","dependencies":[{"name":"migrater-schema","path":"schema"}]}),
            json!({"name":"migrater-schema","dependencies":[]}),
        ];
        check(&packages)?;
        packages[0]["dependencies"] = json!([{"name":"sqlx"}]);
        assert!(check(&packages).is_err());
        packages[0]["dependencies"] = json!([{"name":"migrater-sql","path":"sql"}]);
        assert!(check(&packages).is_err());
        Ok(())
    }
}
