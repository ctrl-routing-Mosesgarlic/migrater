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
    names: Vec<String>,
}

fn load() -> Result<Config> {
    let config: Config = toml::from_str(&fs::read_to_string(".config/forbid.toml")?)?;
    if config.format != 1 || config.patterns.len() < 7 {
        return Err("incomplete .config/forbid.toml".into());
    }
    Ok(config)
}

impl Config {
    /// The first banned marker on a line, ignoring the allowed file names.
    fn banned(&self, line: &str) -> Option<&str> {
        let line = self
            .names
            .iter()
            .fold(line.to_owned(), |line, name| line.replace(name, ""));
        self.patterns
            .iter()
            .find(|pattern| line.contains(pattern.as_str()))
            .map(String::as_str)
    }
}

pub(crate) fn check() -> Result {
    let config = load()?;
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
        if config.exempt.iter().any(|e| e == path) {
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
            if let Some(pattern) = config.banned(content) {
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
        let config = super::load()?;
        assert_eq!(
            config.exempt,
            [
                "docs/migrater-build-rules.md",
                "docs/MIGRATER_IMPLEMENTATION_GUIDE.md",
                "docs/MIGRATER_MASTER_PROMPT.md",
                ".config/forbid.toml"
            ]
        );
        // One file name may contain a marker; the marker itself may not
        // appear next to it.
        assert_eq!(config.names.len(), 1);
        let (name, marker) = (&config.names[0], &config.patterns[0]);
        assert!(name.contains(marker.as_str()));
        assert_eq!(config.banned(&format!("see {name}")), None);
        assert!(config.banned(&format!("{marker}: see {name}")).is_some());
        Ok(())
    }
}
