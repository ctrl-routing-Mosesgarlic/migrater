//! Newline-delimited JSON frames of runner protocol 1, and the report v1
//! document they end with.
use std::io::Write;

use serde_json::{Map, Value, json};

/// One migration in a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub name: String,
    pub state: &'static str,
    pub duration_ms: Option<u64>,
}

/// A report v1 document (`contracts/report.v1.schema.json`).
pub fn report(
    command: &str,
    exit_code: u8,
    dry_run: bool,
    batch: Option<i64>,
    steps: &[Line],
    notes: &[String],
) -> Value {
    let mut report = Map::new();
    report.insert("format".into(), json!(1));
    report.insert("command".into(), json!(command));
    report.insert("exit_code".into(), json!(exit_code));
    report.insert("dry_run".into(), json!(dry_run));
    if let Some(batch) = batch.filter(|b| *b > 0) {
        report.insert("batch".into(), json!(batch));
    }
    report.insert(
        "steps".into(),
        Value::Array(
            steps
                .iter()
                .map(|step| {
                    let mut line = Map::new();
                    line.insert("name".into(), json!(step.name));
                    line.insert("state".into(), json!(step.state));
                    if let Some(ms) = step.duration_ms {
                        line.insert("duration_ms".into(), json!(ms));
                    }
                    Value::Object(line)
                })
                .collect(),
        ),
    );
    if !notes.is_empty() {
        report.insert("notes".into(), json!(notes));
    }
    Value::Object(report)
}

/// Writes one frame. A launcher that went away is not worth a second error.
pub fn emit(frame: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{frame}");
    let _ = out.flush();
}
