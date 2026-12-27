//! `--output json`: one document matching `contracts/report.v1.schema.json`.
use serde_json::{Map, Value, json};

use super::Outcome;

pub fn document(command: &str, outcome: &Outcome) -> Value {
    let mut report = Map::new();
    report.insert("format".into(), json!(1));
    report.insert("command".into(), json!(command));
    report.insert("exit_code".into(), json!(outcome.code));
    report.insert("dry_run".into(), json!(outcome.dry_run));
    if let Some(batch) = outcome.batch.filter(|batch| *batch > 0) {
        report.insert("batch".into(), json!(batch));
    }
    if let Some(ms) = outcome.duration_ms {
        report.insert("duration_ms".into(), json!(ms));
    }
    if let Some(ms) = outcome.lock_wait_ms {
        report.insert("lock_wait_ms".into(), json!(ms));
    }
    let steps: Vec<Value> = outcome
        .steps
        .iter()
        .map(|line| {
            let mut step = Map::new();
            step.insert("name".into(), json!(line.name));
            step.insert("state".into(), json!(line.state));
            if let Some(ms) = line.duration_ms {
                step.insert("duration_ms".into(), json!(ms));
            }
            if let Some((statement, kept)) = line.stopped {
                step.insert("statement".into(), json!(statement));
                step.insert("kept".into(), json!(kept));
            }
            Value::Object(step)
        })
        .collect();
    report.insert("steps".into(), Value::Array(steps));
    if !outcome.notes.is_empty() {
        report.insert("notes".into(), json!(outcome.notes));
    }
    if let Some(error) = &outcome.error {
        report.insert("error".into(), error.clone());
    }
    if let Some(objects) = &outcome.objects {
        report.insert("objects".into(), objects.clone());
    }
    Value::Object(report)
}
