//! Bound retained diagnostic JSON before appending records or repeating replay argv.
use crate::domain::{
    CheckResult, Diagnostic, ExecutionStatus, MAX_DIAGNOSTIC_BYTES, MAX_DIAGNOSTICS, rule_guidance,
};
use anyhow::{Result, ensure};
use std::io::{self, Write};
use std::{
    ops::{Deref, DerefMut},
    sync::Mutex,
    time::Instant,
};

/// Capacity shared by producers of bounded check diagnostics.
pub struct Budget {
    count: usize,
    bytes: usize,
    max_count: usize,
    max_bytes: usize,
    exhausted: bool,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            count: 0,
            bytes: 2,
            max_count: MAX_DIAGNOSTICS,
            max_bytes: MAX_DIAGNOSTIC_BYTES,
            exhausted: false,
        }
    }
}
impl Budget {
    fn charge(&mut self, diagnostic: &Diagnostic) -> Result<()> {
        self.charge_with_text(diagnostic, 0)
    }

    fn charge_with_text(&mut self, diagnostic: &Diagnostic, text_bytes: usize) -> Result<()> {
        let result = self.charge_inner(diagnostic, text_bytes);
        self.exhausted |= result.is_err();
        result
    }

    fn charge_inner(&mut self, diagnostic: &Diagnostic, text_bytes: usize) -> Result<()> {
        ensure!(
            self.count < self.max_count,
            "Diagnostic output exceeds {} records",
            self.max_count
        );
        let separator = usize::from(self.count != 0);
        let mut meter = Meter {
            bytes: self
                .bytes
                .saturating_add(separator)
                .saturating_add(text_bytes),
            limit: self.max_bytes,
        };
        serde_json::to_writer(&mut meter, diagnostic)?;
        self.bytes = meter.bytes;
        self.count += 1;
        Ok(())
    }

    pub fn push(&mut self, result: &mut CheckResult, diagnostic: Diagnostic) -> Result<()> {
        if let Err(error) = self.charge(&diagnostic) {
            self.incomplete(result, "rule_evaluation");
            return Err(error);
        }
        result.diagnostics.push(diagnostic);
        Ok(())
    }

    fn incomplete(&self, result: &mut CheckResult, phase: &str) {
        result.metadata.insert(
            "diagnostic_output".into(),
            serde_json::json!({
                "complete":false,"retained":result.diagnostics.len(),"phase":phase,"encoding":"compact_json_utf8",
                "max_records":self.max_count,"max_serialized_bytes":self.max_bytes,
                "omitted_count_known":false
            }),
        );
    }
}

/// One meter per command, shared across the reports it produces. Charge only
/// fresh diagnostics here. Replay arguments are checked again at binding time.
#[derive(Default)]
pub struct ReportBudget(Budget);

impl ReportBudget {
    /// Account for a small batch of command or threshold diagnostics once.
    pub fn charge_batch(&mut self, batch: &mut CheckResult) -> Result<()> {
        for index in 0..batch.diagnostics.len() {
            if let Err(error) = self.0.charge(&batch.diagnostics[index]) {
                batch.diagnostics.truncate(index);
                return Err(error);
            }
        }
        Ok(())
    }

    pub fn push(&mut self, batch: &mut CheckResult, diagnostic: Diagnostic) -> Result<()> {
        self.0.charge(&diagnostic)?;
        batch.diagnostics.push(diagnostic);
        Ok(())
    }

    pub fn exhausted(&self) -> bool {
        self.0.exhausted
    }

    pub fn mark_incomplete(&self, result: &mut CheckResult) {
        self.0.incomplete(result, "report_collection");
    }
}

/// All built-ins share one output budget and analysis deadline. Workers reserve
/// before retaining a finding, so parallel batches cannot each consume the cap.
pub(crate) struct BuiltinResult {
    result: CheckResult,
    budget: Mutex<Budget>,
    literal: Option<LiteralSize>,
    deadline: Instant,
}

/// One bounded pair of literal strings per evaluation, shared across workers.
struct LiteralSize {
    text: rule_guidance::Diagnostic,
    payload_bytes: usize,
}

impl LiteralSize {
    fn measure(text: &rule_guidance::Diagnostic) -> Result<Self> {
        text.validate()?;
        let mut meter = Meter {
            bytes: 0,
            limit: MAX_DIAGNOSTIC_BYTES,
        };
        serde_json::to_writer(&mut meter, &text.message)?;
        serde_json::to_writer(&mut meter, &text.fix)?;
        Ok(Self {
            text: text.clone(),
            // The row serializer still writes four quotes for the two empty strings.
            payload_bytes: meter.bytes - 4,
        })
    }

    fn matches(&self, diagnostic: &Diagnostic) -> bool {
        self.text.message == diagnostic.message && self.text.fix == diagnostic.fix
    }

    fn charge(&self, budget: &mut Budget, diagnostic: Diagnostic) -> Result<Diagnostic> {
        // Keep the normal serializer authoritative for every other field.
        let mut row = Diagnostic {
            message: String::new(),
            fix: String::new(),
            ..diagnostic
        };
        budget.charge_with_text(&row, self.payload_bytes)?;
        row.message = diagnostic.message;
        row.fix = diagnostic.fix;
        Ok(row)
    }
}

impl BuiltinResult {
    pub(crate) fn new(result: CheckResult) -> Self {
        Self {
            result,
            budget: Mutex::new(Budget::default()),
            literal: None,
            deadline: crate::adapters::parallel::deadline(),
        }
    }

    pub(crate) fn deadline(&self) -> Instant {
        self.deadline
    }

    pub(crate) fn check_deadline(&self) -> Result<()> {
        crate::adapters::parallel::check_deadline(self.deadline)
    }

    #[cfg(test)]
    pub(crate) fn expire_deadline(&mut self) {
        self.deadline = Instant::now();
    }

    pub(crate) fn prepare_literal(&mut self, text: &rule_guidance::Diagnostic) -> Result<()> {
        self.literal = Some(LiteralSize::measure(text)?);
        Ok(())
    }

    fn reserve(&self, diagnostic: Diagnostic) -> Result<Diagnostic> {
        self.check_deadline()?;
        let literal = self
            .literal
            .as_ref()
            .filter(|text| text.matches(&diagnostic));
        let mut budget = self
            .budget
            .lock()
            .map_err(|_| anyhow::anyhow!("Diagnostic budget state unavailable"))?;
        match literal {
            Some(text) => text.charge(&mut budget, diagnostic),
            None => budget.charge(&diagnostic).map(|()| diagnostic),
        }
        .map_err(|error| {
            anyhow::anyhow!("Built-in diagnostics exceed 10000 records or 8 MiB: {error}")
        })
    }

    pub(crate) fn push(&mut self, diagnostic: Diagnostic) -> Result<()> {
        let diagnostic = self.reserve(diagnostic)?;
        self.result.diagnostics.push(diagnostic);
        Ok(())
    }

    pub(crate) fn push_buffered(
        &self,
        output: &mut Vec<Diagnostic>,
        diagnostic: Diagnostic,
    ) -> Result<()> {
        output.push(self.reserve(diagnostic)?);
        Ok(())
    }

    pub(crate) fn finish(mut self) -> CheckResult {
        if let Ok(budget) = self.budget.lock()
            && budget.exhausted
        {
            budget.incomplete(&mut self.result, "rule_evaluation");
        }
        self.result
    }
}

impl Deref for BuiltinResult {
    type Target = CheckResult;
    fn deref(&self) -> &Self::Target {
        &self.result
    }
}
impl DerefMut for BuiltinResult {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.result
    }
}

struct Meter {
    bytes: usize,
    limit: usize,
}
impl Write for Meter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes) {
            return Err(io::Error::other(format!(
                "Diagnostic output exceeds {} serialized JSON bytes",
                self.limit
            )));
        }
        self.bytes += bytes.len();
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Replay arguments are also charged; an incomplete result keeps its original failure reason.
pub fn attach_recheck(result: &mut CheckResult, argv: &[String]) {
    attach(result, argv, Budget::default(), false);
}
fn attach(result: &mut CheckResult, argv: &[String], mut budget: Budget, atomic: bool) {
    let mut charge = |items: &mut Vec<Diagnostic>| -> Result<()> {
        for (index, diagnostic) in items.iter_mut().enumerate() {
            diagnostic.recheck.argv = argv.to_vec();
            if let Err(error) = budget.charge(diagnostic) {
                items.truncate(index);
                return Err(error);
            }
        }
        Ok(())
    };
    let active = charge(&mut result.diagnostics);
    if active.is_err()
        && let Some(suppressed) = &mut result.suppressed_diagnostics
    {
        suppressed.clear();
    }
    let charged = active.and_then(|()| {
        if let Some(suppressed) = &mut result.suppressed_diagnostics {
            charge(suppressed)?;
        }
        Ok(())
    });
    if let Err(error) = charged {
        if atomic {
            result.diagnostics.clear();
            if let Some(suppressed) = &mut result.suppressed_diagnostics {
                suppressed.clear();
            }
        }
        budget.incomplete(result, "recheck_binding");
        let reason = match &result.execution.reason {
            Some(previous) => format!("{previous}; {error:#}"),
            None => format!("{error:#}"),
        };
        let status = match result.execution.status {
            ExecutionStatus::Completed | ExecutionStatus::NotRun => ExecutionStatus::Blocked,
            status => status,
        };
        result.block(status, reason);
    }
}

/// Keep an indivisible set of observations unpublished if their final recheck
/// arguments cannot fit the bounded diagnostic output.
pub fn attach_atomic_recheck(result: &mut CheckResult, argv: &[String]) {
    attach(result, argv, Budget::default(), true);
}

#[cfg(test)]
#[path = "diagnostic_budget_tests.rs"]
mod tests;
