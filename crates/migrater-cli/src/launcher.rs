//! Starts the project's native runner (runner protocol 1, R8): an argument
//! array from `migrater.toml`, never a shell string; the connection passed
//! by name; frames checked in order; the exit status checked against the
//! terminal report.
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use migrater::{Error, ResolvedConfig, Result};
use serde_json::Value;

use crate::output::{Line, Outcome};

const DEPTH: &str = "MIGRATER_RUNNER_DEPTH";

/// Refuses to launch from inside a runner: a migration that calls
/// `cargo db` meets this check and stops (exit 7).
pub fn guard() -> Result<()> {
    if std::env::var_os(DEPTH).is_some() {
        return Err(Error::Configuration(
            "cargo db is running inside a migration runner (MIGRATER_RUNNER_DEPTH is set); nested launches are refused".into(),
        ));
    }
    Ok(())
}

fn number(value: &Value) -> Option<u32> {
    u32::try_from(value.as_u64()?).ok()
}

fn state(name: &str) -> &'static str {
    [
        "pending",
        "applied",
        "reverted",
        "changed",
        "missing",
        "interrupted",
        "out_of_order",
        "failed",
        "ambiguous",
        "draft",
    ]
    .into_iter()
    .find(|s| *s == name)
    .unwrap_or("failed")
}

/// Checks a frame stream: hello first, at most one plan before any step,
/// exactly one terminal frame, nothing after it.
pub fn terminal(frames: &[Value]) -> Result<Value> {
    let invalid = |why: &str| Error::Configuration(format!("the runner broke protocol 1: {why}"));
    let mut frames = frames.iter();
    match frames.next() {
        Some(hello) if hello["type"] == "hello" && hello["protocol"] == 1 => {}
        Some(hello) if hello["type"] == "hello" => {
            return Err(Error::Configuration(format!(
                "the runner speaks protocol {}; this cargo db speaks 1. Update the runner's migrater dependency to match cargo db",
                hello["protocol"]
            )));
        }
        _ => return Err(invalid("the first frame is not hello")),
    }
    let (mut planned, mut end) = (false, None);
    for frame in frames {
        if end.is_some() {
            return Err(invalid("a frame followed the terminal report"));
        }
        match frame["type"].as_str() {
            Some("plan") if !planned => planned = true,
            Some("plan") => return Err(invalid("a second plan")),
            Some("step") if planned => {}
            Some("step") => return Err(invalid("a step before the plan")),
            Some("report" | "error") => end = Some(frame["report"].clone()),
            _ => return Err(invalid("an unknown frame")),
        }
    }
    end.ok_or_else(|| invalid("the stream ended without a report"))
}

pub fn launch(config: &ResolvedConfig, command: &str, arguments: &[String]) -> Result<Outcome> {
    guard()?;
    let argv = config
        .runner
        .as_ref()
        .ok_or_else(|| Error::Configuration("no [runner] command in migrater.toml".into()))?;
    let (program, rest) = argv
        .split_first()
        .ok_or_else(|| Error::Configuration("[runner] command is empty".into()))?;
    let mut child = Command::new(program)
        .args(rest)
        .current_dir(&config.root)
        .env(DEPTH, "1")
        .env("MIGRATER_RUNNER_PROTOCOL", "1")
        .envs(
            config
                .file
                .as_ref()
                .map(|file| ("MIGRATER_CONFIG", file.clone())),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|error| {
            Error::Configuration(format!("cannot start the runner `{program}`: {error}"))
        })?;
    let request = serde_json::json!({
        "protocol": 1,
        "command": command,
        "connection": config.connection.name,
        "arguments": arguments,
    });
    if let Some(mut stdin) = child.stdin.take() {
        writeln!(stdin, "{request}").map_err(|error| {
            Error::Configuration(format!("cannot send the request to the runner: {error}"))
        })?;
    }
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Error::Configuration("the runner has no stdout".into()))?;
    let mut frames = Vec::new();
    for line in BufReader::new(stdout).lines() {
        let line =
            line.map_err(|error| Error::Configuration(format!("cannot read the runner: {error}")))?;
        if line.trim().is_empty() {
            continue;
        }
        frames.push(serde_json::from_str::<Value>(&line).map_err(|_| {
            Error::Configuration("the runner broke protocol 1: a frame is not JSON".into())
        })?);
    }
    let status = child
        .wait()
        .map_err(|error| Error::Configuration(format!("the runner did not finish: {error}")))?;
    let report = terminal(&frames)?;
    let code = u8::try_from(report["exit_code"].as_u64().unwrap_or(1)).unwrap_or(1);
    if status.code() != Some(i32::from(code)) {
        return Err(Error::Configuration(format!(
            "the runner exited with {status} but reported exit code {code}"
        )));
    }
    Ok(Outcome {
        code,
        dry_run: report["dry_run"].as_bool().unwrap_or(false),
        batch: report["batch"].as_i64(),
        duration_ms: report["duration_ms"].as_u64(),
        lock_wait_ms: report["lock_wait_ms"].as_u64(),
        steps: report["steps"]
            .as_array()
            .map(|steps| {
                steps
                    .iter()
                    .map(|step| Line {
                        name: step["name"].as_str().unwrap_or_default().to_owned(),
                        state: state(step["state"].as_str().unwrap_or_default()),
                        duration_ms: step["duration_ms"].as_u64(),
                        stopped: number(&step["statement"]).zip(number(&step["kept"])),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        notes: report["notes"]
            .as_array()
            .map(|notes| {
                notes
                    .iter()
                    .filter_map(|n| n.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
        objects: None,
        error: report.get("error").cloned(),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn frames_must_come_in_order() {
        let hello = json!({"type": "hello", "protocol": 1});
        let plan = json!({"type": "plan", "count": 1});
        let step = json!({"type": "step", "index": 1});
        let end = json!({"type": "report", "report": {"exit_code": 0}});
        assert!(terminal(&[hello.clone(), plan.clone(), step.clone(), end.clone()]).is_ok());
        assert!(terminal(&[hello.clone(), step, end.clone()]).is_err());
        assert!(terminal(std::slice::from_ref(&hello)).is_err());
        assert!(terminal(&[hello.clone(), end.clone(), end.clone()]).is_err());
        assert!(terminal(&[hello, plan.clone(), plan, end]).is_err());
        let newer = terminal(&[json!({"type": "hello", "protocol": 2})])
            .unwrap_err()
            .to_string();
        assert!(newer.contains("Update the runner"), "{newer}");
    }
}
