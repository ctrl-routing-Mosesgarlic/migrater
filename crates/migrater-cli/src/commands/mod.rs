//! One module per command. Each goes through the facade (C5).
pub mod baseline;
pub mod debug;
pub mod fresh;
pub mod init;
pub mod inspect;
pub mod make;
pub mod migrate;
pub mod recover;
pub mod rollback;
pub mod seed;
pub mod status;
pub mod validate;

use std::sync::Arc;

use migrater::{
    CancelToken, Database, ExecutionReport, MigrationObserver, ResolvedConfig, Result, StepReport,
};

use crate::args::Global;
use crate::output::{Line, Outcome, Printer};

/// What every command receives.
pub struct Context<'a> {
    pub global: &'a Global,
    pub printer: Printer,
    pub cancel: CancelToken,
    pub observer: Option<Arc<dyn MigrationObserver>>,
}

impl Context<'_> {
    pub fn config(&self, allow_out_of_order: bool) -> Result<ResolvedConfig> {
        ResolvedConfig::load(&crate::overrides::from(self.global, allow_out_of_order))
    }

    /// The project's database, with `--confirm`, the cancel token and the
    /// observer in its run context.
    pub async fn database(&self, confirm: bool, allow_out_of_order: bool) -> Result<Database> {
        let config = self.config(allow_out_of_order)?;
        if config.connection.tls == migrater::Tls::Disabled {
            self.printer.warn(&format!(
                "warning: TLS is disabled for connection `{}`; credentials and data cross the network in clear text",
                config.connection.name
            ));
        }
        let cancel = self.cancel.clone();
        let observer = self.observer.clone();
        Ok(Database::connect(config)
            .await?
            .with_context(move |mut context| {
                context.policy = context.policy.confirmed(confirm);
                context.cancel = cancel;
                if let Some(observer) = observer {
                    context.observer = observer;
                }
                context
            }))
    }
}

/// Report lines for executed or previewed steps.
pub fn lines(steps: &[StepReport]) -> Vec<Line> {
    steps
        .iter()
        .map(|step| Line {
            name: step.name.clone(),
            state: step.state.as_str(),
            duration_ms: step.duration_ms,
            stopped: None,
        })
        .collect()
}

/// Prints a dry run's plan with its statements.
pub fn print_plan(printer: &Printer, verb: &str, report: &ExecutionReport) {
    let named: Vec<&StepReport> = report.steps.iter().collect();
    if named.is_empty() {
        printer.say("Nothing to do.");
        return;
    }
    let batch = report
        .batch
        .map_or_else(String::new, |b| format!(" as batch {b}"));
    printer.say(&format!("Would {verb} {} step(s){batch}:", named.len()));
    for step in named {
        printer.say(&format!("  {} {}", step.version, step.name));
        for statement in &step.statements {
            for line in statement.lines() {
                printer.say(&format!("      {line}"));
            }
        }
    }
    printer.say("Nothing was written (dry run).");
}

/// Prints what an execution did.
pub fn print_done(printer: &Printer, verb: &str, report: &ExecutionReport) -> Outcome {
    if report.steps.is_empty() {
        printer.say("Nothing to do.");
    } else {
        let batch = report
            .batch
            .map_or_else(String::new, |b| format!(" in batch {b}"));
        printer.say(&format!(
            "{verb} {} step(s){batch} ({} ms):",
            report.steps.len(),
            report.duration_ms
        ));
        for step in &report.steps {
            printer.say(&format!(
                "  {} {} ({} ms)",
                printer.state(step.state.as_str()),
                step.name,
                step.duration_ms.unwrap_or(0)
            ));
        }
    }
    Outcome {
        batch: report.batch,
        duration_ms: Some(report.duration_ms),
        lock_wait_ms: Some(report.lock_wait_ms),
        steps: lines(&report.steps),
        ..Outcome::default()
    }
}
