//! Human renderings shared by several commands.
use migrater::{InspectedObject, SchemaSnapshot, StatusRow, Stopped};
use serde_json::{Value, json};

use super::Printer;

pub fn status(printer: &Printer, rows: &[(StatusRow, Option<Stopped>)]) {
    if rows.is_empty() {
        printer.say("No migrations found.");
        return;
    }
    printer.say(&format!(
        "{:<13} {:>5}  {:<14}  {}",
        "State", "Batch", "Version", "Name"
    ));
    for (row, stopped) in rows {
        let state = row.state.as_str();
        let padded = format!("{state:<13}");
        let shown = padded.replacen(state, &printer.state(state), 1);
        let batch = row.batch.map_or_else(String::new, |b| b.to_string());
        let applied = row
            .applied_at
            .as_deref()
            .map_or_else(String::new, |at| format!("  (applied {at})"));
        printer.say(&format!(
            "{shown} {batch:>5}  {}  {}{applied}{}",
            row.version,
            row.name,
            stopped.map_or_else(String::new, |at| format!("  ({at})"))
        ));
    }
}

pub fn schema(printer: &Printer, snapshot: &SchemaSnapshot) {
    if snapshot.objects.is_empty() {
        printer.say("The database has no tables or collections.");
        return;
    }
    for object in &snapshot.objects {
        printer.say(&format!("{} {}", object.kind.as_str(), object.name));
        for column in &object.columns {
            let mut flags = Vec::new();
            if column.primary {
                flags.push("primary key".to_owned());
            }
            if !column.nullable {
                flags.push("not null".to_owned());
            }
            if let Some(default) = &column.default {
                flags.push(format!("default {default}"));
            }
            printer.say(format!("  {} {} {}", column.name, column.ty, flags.join(", ")).trim_end());
        }
        for index in &object.indexes {
            printer.say(&format!(
                "  {}index {} ({}){}",
                if index.unique { "unique " } else { "" },
                index.name,
                index.columns.join(", "),
                if index.valid { "" } else { " INVALID" }
            ));
        }
        for constraint in &object.constraints {
            printer.say(&format!("  constraint {constraint}"));
        }
    }
}

pub fn objects(snapshot: &SchemaSnapshot) -> Value {
    Value::Array(snapshot.objects.iter().map(object).collect())
}

fn object(object: &InspectedObject) -> Value {
    json!({
        "kind": object.kind.as_str(),
        "name": object.name,
        "columns": object.columns.iter().map(|c| json!({
            "name": c.name, "type": c.ty, "nullable": c.nullable, "primary": c.primary, "default": c.default,
        })).collect::<Vec<_>>(),
        "indexes": object.indexes.iter().map(|i| json!({
            "name": i.name, "columns": i.columns, "unique": i.unique, "valid": i.valid,
        })).collect::<Vec<_>>(),
        "constraints": object.constraints,
    })
}
