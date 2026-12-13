//! Completeness and violation decisions are independent of display filtering.

use crate::domain::Applicability;
use crate::domain::CheckResult;
use crate::domain::ExecutionStatus;
use crate::domain::Severity;
use crate::domain::Verdict;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Pass,
    Fail,
    Incomplete,
}

impl Decision {
    pub fn exit_code(self) -> u8 {
        match self {
            Self::Pass => 0,
            Self::Fail => 1,
            Self::Incomplete => 2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Gate {
    pub complete: bool,
    pub decision: Decision,
    pub blockers: Vec<String>,
}

/// Evaluates actual results against the independent required-check plan.
pub fn evaluate(checks: &[CheckResult], required: &[String], invalid: &[String]) -> Gate {
    let mut gaps = invalid.to_vec();
    let mut failures = Vec::new();
    // Sets serve membership only. Blockers retain input and plan order.
    let mut seen = HashSet::with_capacity(checks.len());
    let planned = std::cell::OnceCell::new();
    let mut completed = 0;
    for check in checks {
        if !seen.insert(check.id.as_str()) {
            gaps.push(format!("Duplicate check result: {}", check.id));
        }
        let valid_completed = check.is_completed();
        let valid_skip = check.applicability == Applicability::NotApplicable
            && check.execution.status == ExecutionStatus::NotRun
            && check.verdict == Some(Verdict::Skipped)
            && check
                .execution
                .reason
                .as_ref()
                .is_some_and(|reason| !reason.trim().is_empty())
            && check.diagnostics.is_empty();
        let inconsistent = check.verdict.is_some() && !valid_completed && !valid_skip
            || check.verdict == Some(Verdict::Pass) && !check.diagnostics.is_empty()
            || check.independent_findings && (valid_completed || !check.has_confirmed_findings());
        if inconsistent {
            gaps.push(format!("Invalid check state: {}", check.id));
        }
        if valid_completed {
            completed += 1;
        }
        // Index the plan only for incomplete checks not marked required by the producer.
        if !valid_completed
            && !valid_skip
            && (check.required
                || planned
                    .get_or_init(|| required.iter().map(String::as_str).collect::<HashSet<_>>())
                    .contains(check.id.as_str()))
        {
            gaps.push(required_check_gap(check));
        }
        let failed_check = valid_completed
            && check.verdict == Some(Verdict::Fail)
            && (check.finding_count(Severity::Error) > 0
                || check.diagnostics.is_empty() && check.severity == Severity::Error);
        if failed_check
            || check.independent_findings
                && check.has_confirmed_findings()
                && check.finding_count(Severity::Error) > 0
        {
            failures.push(check.id.clone());
        }
    }
    for id in required {
        if !seen.contains(id.as_str()) {
            gaps.push(format!("Required check missing: {id}"));
        }
    }
    if completed == 0 {
        gaps.push("No check produced a usable result".into());
    }
    let decision = if !gaps.is_empty() {
        Decision::Incomplete
    } else if !failures.is_empty() {
        Decision::Fail
    } else {
        Decision::Pass
    };
    gaps.extend(failures);
    Gate {
        complete: decision != Decision::Incomplete,
        decision,
        blockers: gaps,
    }
}

fn required_check_gap(check: &CheckResult) -> String {
    let mut gap = format!("Required check incomplete: {}", check.id);
    if check.execution.status == ExecutionStatus::Blocked
        && let Some(reason) = check.execution.reason.as_deref().map(str::trim)
        && !reason.is_empty()
    {
        gap.push_str(": ");
        let mut chars = reason.chars();
        gap.extend(chars.by_ref().take(512).map(|character| {
            if character.is_control() || matches!(character, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                character
            }
        }));
        if chars.next().is_some() {
            gap.push('…');
        }
    }
    gap
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
