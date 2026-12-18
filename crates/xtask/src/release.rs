//! Release preflight: package every publishable crate, install `cargo-db`
//! into a clean root, and run the developer contract with it (step 32).
use std::path::Path;
use std::process::Command;

use crate::{Result, cargo, say};

fn check(command: &mut Command) -> Result {
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{command:?} failed").into())
    }
}

pub(crate) fn run(action: &str) -> Result {
    if action != "preflight" {
        return Err(format!("release {action}: expected preflight").into());
    }
    check(cargo().args([
        "package",
        "--workspace",
        "--locked",
        "--allow-dirty",
        "--no-verify",
    ]))?;
    let root = std::env::temp_dir().join(format!("migrater-release-{}", std::process::id()));
    check(
        cargo()
            .args([
                "install",
                "--locked",
                "--path",
                "crates/migrater-cli",
                "--root",
            ])
            .arg(&root),
    )?;
    let binary = root.join("bin").join(if cfg!(windows) {
        "cargo-db.exe"
    } else {
        "cargo-db"
    });
    let project = root.join("project");
    std::fs::create_dir_all(&project)?;
    for args in [
        vec!["db", "init", "--backend", "sqlite"],
        vec!["db", "migrate:validate"],
        vec!["db", "migrate"],
        vec!["db", "migrate:status", "--output", "json"],
    ] {
        check(Command::new(&binary).args(&args).current_dir(&project))?;
    }
    let installed: Vec<String> = std::fs::read_dir(root.join("bin"))?
        .filter_map(|e| e.ok().and_then(|e| e.file_name().into_string().ok()))
        .collect();
    if installed.len() != 1 {
        return Err(format!("expected exactly one binary, cargo-db; found {installed:?}").into());
    }
    std::fs::remove_dir_all(Path::new(&root))?;
    say("packaged every crate and ran the installed cargo-db");
    Ok(())
}
