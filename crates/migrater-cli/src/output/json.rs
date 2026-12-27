//! `--output json`: one document matching `contracts/report.v1.schema.json`.
use serde::{Serialize, Serializer};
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

/// The order in which a report lists its fields; others follow by name.
const ORDER: [&str; 25] = [
    "format",
    "command",
    "exit_code",
    "dry_run",
    "batch",
    "kind",
    "reason",
    "name",
    "state",
    "type",
    "nullable",
    "primary",
    "default",
    "unique",
    "valid",
    "migration",
    "line",
    "statement",
    "kept",
    "duration_ms",
    "lock_wait_ms",
    "columns",
    "indexes",
    "constraints",
    "steps",
];

/// A value whose fields are written in [`ORDER`]. `serde_json` sorts them by
/// name, and its `preserve_order` feature is not used here (M19).
struct Ordered<'a>(&'a Value);

impl Serialize for Ordered<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Value::Object(map) => {
                let mut fields: Vec<_> = map.iter().collect();
                fields.sort_by_key(|(name, _)| {
                    let place = ORDER.iter().position(|known| known == name);
                    (place.unwrap_or(ORDER.len()), name.as_str())
                });
                serializer.collect_map(fields.into_iter().map(|(name, value)| (name, Self(value))))
            }
            Value::Array(items) => serializer.collect_seq(items.iter().map(Self)),
            other => other.serialize(serializer),
        }
    }
}

/// The report as one line, in a fixed order.
pub fn text(value: &Value) -> String {
    serde_json::to_string(&Ordered(value)).unwrap_or_else(|_| value.to_string())
}
