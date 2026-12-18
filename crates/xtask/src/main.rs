//! Workspace checks. Run from the workspace with cargo xtask followed by one or more checks.
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{self, Write},
    path::Path,
    process::Command,
};
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
const RULES: &str = include_str!("../../../docs/migrater-build-rules.md");
const EXEMPT: [&str; 3] = [
    "docs/migrater-build-rules.md",
    "docs/MIGRATER_IMPLEMENTATION_GUIDE.md",
    "docs/MIGRATER_MASTER_PROMPT.md",
];
fn cargo() -> Command {
    Command::new(env!("CARGO"))
}
fn main() -> Result {
    env::set_current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))?;
    let mut count = 0;
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "forbid" => forbid()?,
            "boundaries" => boundaries(&metadata()?)?,
            "ledger" => ledger(
                &metadata()?,
                &fs::read_to_string("docs/implementation/ledger.md")?,
            )?,
            "contracts" => {
                let status = cargo()
                    .args([
                        "test",
                        "--locked",
                        "-p",
                        "migrater-testkit",
                        "--test",
                        "contracts",
                    ])
                    .status()?;
                if !status.success() {
                    return Err("contract tests failed".into());
                }
            }
            _ => return Err(format!("unknown workspace check {arg}").into()),
        }
        writeln!(io::stdout(), "{arg} passed")?;
        count += 1;
    }
    if count == 0 {
        return Err("choose forbid, boundaries, ledger or contracts".into());
    }
    Ok(())
}

fn markers() -> Result<Vec<&'static str>> {
    let law = RULES
        .lines()
        .find(|l| l.starts_with("1. **Complete or absent."))
        .ok_or("missing Law 1")?;
    let terms: Vec<_> = law.split('`').skip(1).step_by(2).collect();
    if terms.len() < 7 {
        return Err("incomplete marker list".into());
    }
    Ok(terms)
}
fn forbid() -> Result {
    let output = Command::new("git")
        .args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            ".",
        ])
        .output()?;
    if !output.status.success() {
        return Err("git ls-files failed".into());
    }
    let terms = markers()?;
    for path in std::str::from_utf8(&output.stdout)?
        .split('\0')
        .filter(|p| !p.is_empty())
    {
        if EXEMPT.contains(&path) {
            continue;
        }
        let data = fs::read(path)?;
        if data.contains(&0) {
            continue;
        }
        for (line, text) in std::str::from_utf8(&data)?.lines().enumerate() {
            if let Some(term) = terms.iter().find(|m| text.contains(**m)) {
                return Err(format!("{path}:{}: forbidden marker {term}", line + 1).into());
            }
        }
    }
    Ok(())
}

fn metadata() -> Result<Vec<Value>> {
    let output = cargo()
        .args(["metadata", "--format-version", "1", "--no-deps", "--locked"])
        .output()?;
    if !output.status.success() {
        return Err("cannot inspect workspace metadata".into());
    }
    let mut data: Value = serde_json::from_slice(&output.stdout)?;
    Ok(serde_json::from_value(data["packages"].take())?)
}
fn edges() -> Result<BTreeMap<&'static str, BTreeSet<&'static str>>> {
    let section = RULES
        .split_once("### R3.")
        .ok_or("missing R3")?
        .1
        .split_once("### R4.")
        .ok_or("missing R4")?
        .0;
    let mut map = BTreeMap::new();
    for line in section.lines().filter(|l| l.starts_with("| `")) {
        let mut fields = line.split('`').skip(1).step_by(2);
        let name = fields.next().ok_or("R3 row without name")?;
        map.insert(name, fields.filter(|s| s.starts_with("migrater")).collect());
    }
    if map.len() != 10 {
        return Err("incomplete R3 table".into());
    }
    Ok(map)
}
fn crate_name(pkg: &Value) -> Result<&str> {
    pkg["name"].as_str().ok_or_else(|| "unnamed package".into())
}
fn boundaries(packages: &[Value]) -> Result {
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
                || (rule == "migrater-testkit" && dep["kind"] != "dev")
            {
                return Err(format!("forbidden dependency {name} -> {dest}").into());
            }
        }
    }
    Ok(())
}

fn ledger(packages: &[Value], text: &str) -> Result {
    let mut required: BTreeSet<_> = (1..=32).map(|i| format!("{i:02}")).collect();
    required.extend(
        edges()?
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
            return Err("invalid ledger row".into());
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
            let hash = evidence
                .split_whitespace()
                .find(|v| (7..=40).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_hexdigit()));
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn forbidden_edges_and_invalid_metadata_fail() -> Result {
        let mut packages = vec![
            json!({"name":"migrater-core","dependencies":[{"name":"migrater-schema","path":"schema"}]}),
            json!({"name":"migrater-schema","dependencies":[]}),
        ];
        boundaries(&packages)?;
        packages[0]["dependencies"] = json!([{"name":"sqlx"}]);
        assert!(boundaries(&packages).is_err());
        assert!(ledger(&packages, "").is_err());
        assert!(ledger(&packages, "| 01 | fixtures | done | R11 | cases |").is_err());
        assert_eq!(EXEMPT.len(), 3);
        assert!(!markers()?.is_empty());
        Ok(())
    }
}
