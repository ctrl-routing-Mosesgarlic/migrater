//! Fails on any banned marker in a tracked or new file (R1). The patterns
//! and the exact exempt paths live in `.config/forbid.toml`, so this source
//! never spells them.
use std::fs;
use std::process::Command;

use serde::Deserialize;

use crate::Result;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    format: u32,
    patterns: Vec<String>,
    exempt: Vec<String>,
}

pub(crate) fn load() -> Result<(Vec<String>, Vec<String>)> {
    let config: Config = toml::from_str(&fs::read_to_string(".config/forbid.toml")?)?;
    if config.format != 1 || config.patterns.len() < 7 {
        return Err("incomplete .config/forbid.toml".into());
    }
    Ok((config.patterns, config.exempt))
}

pub(crate) fn check() -> Result {
    let (patterns, exempt) = load()?;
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
    let mut found = Vec::new();
    for path in std::str::from_utf8(&output.stdout)?
        .split('\0')
        .filter(|p| !p.is_empty())
    {
        if exempt.iter().any(|e| e == path) {
            continue;
        }
        let Ok(data) = fs::read(path) else { continue };
        if data.contains(&0) {
            continue;
        }
        let Ok(text) = std::str::from_utf8(&data) else {
            continue;
        };
        for (line, content) in text.lines().enumerate() {
            if let Some(pattern) = patterns.iter().find(|p| content.contains(p.as_str())) {
                found.push(format!("{path}:{}: banned marker `{pattern}`", line + 1));
            }
        }
    }
    if found.is_empty() {
        Ok(())
    } else {
        Err(found.join("\n").into())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_three_governing_documents_and_the_config_are_the_only_exemptions() -> crate::Result {
        std::env::set_current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))?;
        let (_, exempt) = super::load()?;
        assert_eq!(
            exempt,
            [
                "docs/migrater-build-rules.md",
                "docs/MIGRATER_IMPLEMENTATION_GUIDE.md",
                "docs/MIGRATER_MASTER_PROMPT.md",
                ".config/forbid.toml"
            ]
        );
        Ok(())
    }
}
