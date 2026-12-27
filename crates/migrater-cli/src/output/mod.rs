//! Human output on stdout, diagnostics on stderr, and exactly one report v1
//! document on stdout with `--output json` (C3).
pub mod human;
pub mod json;

use std::io::{self, IsTerminal, Write};

/// One migration or seeder in the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub name: String,
    pub state: &'static str,
    pub duration_ms: Option<u64>,
    /// The statement it stopped at, and how many before it are kept.
    pub stopped: Option<(u32, u32)>,
}

/// What a command produced, for the exit code and the JSON report.
#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub code: u8,
    pub dry_run: bool,
    pub batch: Option<i64>,
    pub duration_ms: Option<u64>,
    pub lock_wait_ms: Option<u64>,
    pub steps: Vec<Line>,
    pub notes: Vec<String>,
    pub objects: Option<serde_json::Value>,
    /// The `error` object of report v1, when the command failed.
    pub error: Option<serde_json::Value>,
}

/// Where and how to print.
#[derive(Debug, Clone, Copy)]
pub struct Printer {
    pub json: bool,
    pub color: bool,
}

impl Printer {
    pub fn new(json: bool, no_color: bool) -> Self {
        let color = !no_color
            && std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty())
            && io::stdout().is_terminal()
            && !json;
        Self { json, color }
    }

    /// Human output. Silent with `--output json`. A closed stdout (a pipe
    /// into `head`) is not an error worth reporting.
    pub fn say(&self, text: &str) {
        if !self.json {
            let _ = writeln!(io::stdout().lock(), "{text}");
        }
    }

    /// A diagnostic, always on stderr.
    pub fn warn(&self, text: &str) {
        let _ = writeln!(io::stderr().lock(), "{text}");
    }

    /// Writes the JSON document.
    pub fn document(&self, value: &serde_json::Value) {
        let _ = writeln!(io::stdout().lock(), "{}", json::text(value));
    }

    /// A state word, coloured on a terminal.
    pub fn state(&self, state: &str) -> String {
        if !self.color {
            return state.to_owned();
        }
        let code = match state {
            "applied" | "reverted" | "seeded" => "32",
            "pending" | "draft" => "33",
            _ => "31",
        };
        format!("\x1b[{code}m{state}\x1b[0m")
    }
}
