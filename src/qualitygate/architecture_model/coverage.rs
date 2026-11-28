//! Compute element ownership from immutable changed paths and the selected policy.
use super::{inventory::Compiled, model::CHECK_ID};
use crate::{
    adapters::diagnostic_budget::Budget,
    domain::{CheckResult, ExecutionStatus, Severity},
    report_evidence::report::diagnostic,
    snapshot::Snapshot,
};
use serde_json::json;
use std::time::{Duration, Instant};

pub(crate) fn evaluate(model: &Compiled, snapshot: &Snapshot) -> CheckResult {
    evaluate_until(model, snapshot, Instant::now() + Duration::from_secs(30))
}

fn evaluate_until(model: &Compiled, snapshot: &Snapshot, deadline: Instant) -> CheckResult {
    let mut result = CheckResult::pending(CHECK_ID, true, Severity::Error);
    result.metadata.insert(
        "architecture".into(),
        json!({"elements": model.elements(), "interfaces": model.interfaces()}),
    );
    let mut budget = Budget::default();
    let mut ambiguous = false;
    // The change map is ordered by current path, or the old path for a deletion.
    for path in snapshot.changes.keys() {
        if Instant::now() >= deadline {
            break;
        }
        if !snapshot.feedback_includes(path) || !model.in_scope(path) {
            continue;
        }
        result.matched_entities += 1;
        let elements = model.matching(path);
        let (code, message, fix) = match elements.as_slice() {
            [_] => continue,
            [] if !model.require_mapping() => continue,
            [] => (
                "unmapped_element",
                "Changed source path has no architecture element",
                "Map the path to its element in the architecture inventory.",
            ),
            _ => {
                ambiguous = true;
                (
                    "ambiguous_element_mapping",
                    "Changed source path has an ambiguous element mapping",
                    "Adjust the element globs so this path has one owner.",
                )
            }
        };
        let finding = diagnostic(
            CHECK_ID,
            Some(path),
            None,
            message.into(),
            json!({"code": code, "path": path, "matched_elements": elements}),
            fix,
            code,
        );
        if let Err(error) = budget.push(&mut result, finding) {
            result.block(ExecutionStatus::Blocked, error.to_string());
            return result;
        }
    }
    if Instant::now() >= deadline {
        result.block(
            ExecutionStatus::TimedOut,
            "Architecture coverage exceeded its deadline",
        );
    } else if ambiguous {
        result.block(ExecutionStatus::Blocked, "ambiguous element mapping");
    } else {
        result.complete();
    }
    result
}

#[cfg(test)]
#[path = "coverage_tests.rs"]
mod tests;
