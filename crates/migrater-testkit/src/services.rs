//! Service URLs from the environment. In CI (`CI=true`) a missing URL is
//! an error, so a required suite fails instead of skipping (R9). Locally
//! the suite reports that it did not run and why.
use std::io::Write;

/// The variable holding a backend's test URL.
pub fn variable(backend: &str) -> String {
    format!("MIGRATER_TEST_{}_URL", backend.to_ascii_uppercase())
}

/// The URL to test against, `Ok(None)` when it is unset outside CI.
pub fn require(backend: &str) -> Result<Option<String>, String> {
    let name = variable(backend);
    match std::env::var(&name) {
        Ok(url) if !url.trim().is_empty() => Ok(Some(url)),
        _ if std::env::var("CI").is_ok_and(|v| v == "true") => Err(format!(
            "{name} is unset; the {backend} suite is required in CI"
        )),
        _ => {
            let _ = writeln!(
                std::io::stderr(),
                "{backend} suite NOT RUN: set {name} (cargo xtask services up writes it to target/services/env)"
            );
            Ok(None)
        }
    }
}
