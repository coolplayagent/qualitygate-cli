//! A bounded, pure projection. The input report remains the sole gate authority.
use crate::domain::Artifact;
use crate::domain::CheckResult;
use crate::domain::Diagnostic;
use crate::domain::ExecutionStatus;
use crate::domain::Range;
use crate::domain::Report;
use crate::domain::Severity;
use crate::domain::Verdict;
use anyhow::{Result, bail};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashSet;

pub const MIN_BYTES: usize = 4096;
pub const MAX_BYTES: usize = 256 * 1024;

#[derive(Serialize)]
struct Text<'a> {
    text: &'a str,
    truncated: bool,
}

fn text(value: &str) -> Text<'_> {
    let mut end = value.len().min(256);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    Text {
        text: &value[..end],
        truncated: end < value.len(),
    }
}

fn section(total: usize, filtered: usize, reference: &str) -> Value {
    json!({"total":total,"filtered":filtered,"omitted":total-filtered,
        "report_pointer":reference,"items":[]})
}

fn append(section: &mut Value, item: impl Serialize, remaining: &mut usize) -> Result<()> {
    let omitted = section["omitted"].as_u64().unwrap();
    let comma = usize::from(!section["items"].as_array().unwrap().is_empty());
    // Crossing 10 -> 9 (and other decimal boundaries) frees one visible byte.
    let shrinks = omitted > 1 && omitted.ilog10() > (omitted - 1).ilog10();
    let cost = serde_json::to_vec(&item)?.len() + comma - usize::from(shrinks);
    if cost <= *remaining {
        *remaining -= cost;
        section["items"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::to_value(item)?);
        section["omitted"] = json!(omitted - 1);
    }
    Ok(())
}

fn has_truncated_text(value: &Value) -> bool {
    match value {
        Value::Object(map) => {
            map.get("truncated") == Some(&Value::Bool(true)) || map.values().any(has_truncated_text)
        }
        Value::Array(values) => values.iter().any(has_truncated_text),
        _ => false,
    }
}

#[derive(Serialize)]
struct Finding<'a> {
    check_id: Text<'a>,
    severity: Severity,
    id: Text<'a>,
    fingerprint: Text<'a>,
    file: Option<Text<'a>>,
    range: Option<&'a Range>,
    message: Text<'a>,
    fix: Text<'a>,
    report_pointer: String,
    evidence_pointer: String,
    acceptance_mapping_pointer: &'static str,
    acceptance_link_known: bool,
}

// Missing diagnostic content gives the smallest member for this check. Real
// text, optional locations and larger indices can only increase its byte cost.
fn finding<'a>(
    check: &'a CheckResult,
    reference: &str,
    index: usize,
    diagnostic: Option<&'a Diagnostic>,
    acceptance_link_known: bool,
) -> Finding<'a> {
    let pointer = format!("{reference}/diagnostics/{index}");
    Finding {
        check_id: text(&check.id),
        severity: diagnostic.map_or(Severity::Info, |d| check.finding_severity(d)),
        id: text(diagnostic.map_or("", |value| value.id.as_str())),
        fingerprint: text(diagnostic.map_or("", |value| value.fingerprint.as_str())),
        file: diagnostic.and_then(|value| value.file.as_deref()).map(text),
        range: diagnostic.and_then(|value| value.range.as_ref()),
        message: text(diagnostic.map_or("", |value| value.message.as_str())),
        fix: text(diagnostic.map_or("", |value| value.fix.as_str())),
        evidence_pointer: format!("{pointer}/evidence"),
        report_pointer: pointer,
        acceptance_mapping_pointer: "/plan/acceptance",
        acceptance_link_known,
    }
}

/// `max_bytes` includes the CLI's final newline. Identity/locator overflow is an
/// explicit presentation error; it cannot produce a shortened executable argv.
pub fn render(
    report: &Report,
    artifact: Artifact,
    max_bytes: usize,
    severity: Option<Severity>,
) -> Result<String> {
    if !(MIN_BYTES..=MAX_BYTES).contains(&max_bytes) {
        bail!("Feedback byte limit must be 4096..=262144");
    }
    let completed = |check: &crate::domain::CheckResult| {
        check.execution.status == ExecutionStatus::Completed
            && check.applicability == crate::domain::Applicability::Applicable
            && matches!(check.verdict, Some(Verdict::Pass | Verdict::Fail))
    };
    let findings = report
        .checks
        .iter()
        .filter(|c| c.has_confirmed_findings())
        .map(|c| c.diagnostics.len())
        .sum();
    let filtered = report
        .checks
        .iter()
        .filter(|c| c.has_confirmed_findings())
        .map(|c| severity.map_or(0, |s| c.diagnostics.len() - c.finding_count(s)))
        .sum();
    let gaps = report
        .checks
        .iter()
        .filter(|c| !completed(c) && c.verdict != Some(Verdict::Skipped))
        .count();
    let pending = &report.plan.pending_delivery_checks;
    let mut result = json!({
        "schema_version":1,"kind":"agent_feedback","run_id":report.run_id,
        "full_report":artifact,"max_bytes":max_bytes,"truncated":false,
        "gate":{"complete":report.gate.complete,"decision":report.gate.decision},
        "scope":report.scope,"profile":report.profile,
        "snapshot":{"mode":report.snapshot.mode,"base":report.snapshot.base,"head":report.snapshot.head,
            "content_digest":report.snapshot.content_digest,"verification_digest":report.snapshot.verification_digest,"report_pointer":"/snapshot"},
        "policy":{"resolved_commit":report.policy.resolved_commit,"trust":report.policy.trust,
            "config_digest":report.policy.config_digest,"rules_digest":report.policy.rules_digest,
            "task_contract_digest":report.policy.task_contract_digest,"changes":report.policy.changes.len(),
            "report_pointer":"/policy"},
        "task":{"id":report.plan.task_id.as_deref().map(text),"report_pointer":"/plan"},
        "delivery_ready":report.gate.decision == crate::domain::Decision::Pass && report.gate.complete
            && report.profile == "full" && report.scope == "task" && pending.is_empty(),
        "findings":section(findings,filtered,"/checks"),
        "execution_gaps":section(gaps,0,"/checks"),
        "blockers":section(report.gate.blockers.len(),0,"/gate/blockers"),
        "pending_delivery_checks":section(pending.len(),0,"/plan/pending_delivery_checks"),
        "acceptance":section(report.plan.acceptance.len(),0,"/plan/acceptance"),
        "recheck":{"argv":null,"report_pointer":"/context/recheck","omitted":true},
        "delivery_recheck":{"argv":null,"report_pointer":"/context/delivery_recheck","omitted":true},
        "verification":{"conclusion":text(&report.verification.conclusion),"report_pointer":"/verification"},
        "evidence_availability":"not_rechecked; resolve original artifact paths and verify digests",
        "diagnostic_evidence":"referenced in the full report; not replaced by this view"
    });
    let initial = serde_json::to_vec(&result)?.len();
    // The CLI appends a newline. The final truncated flag can only shrink.
    let Some(mut remaining) = max_bytes.checked_sub(initial + 1) else {
        bail!(
            "Feedback identity and full report location exceed byte limit; full report: {}",
            result["full_report"]["path"]
        );
    };
    // Preserve small, executable commands in full. Missing context on imported
    // legacy reports is visible through null argv and explicit references.
    if let Some(context) = &report.context {
        for (key, command) in [
            ("recheck", &context.recheck),
            ("delivery_recheck", &context.delivery_recheck),
        ] {
            let bytes = serde_json::to_vec(&command.argv)?.len();
            if command
                .argv
                .first()
                .is_some_and(|executable| !executable.is_empty())
                && bytes <= remaining / 4
            {
                result[key]["argv"] = json!(command.argv);
                result[key]["omitted"] = json!(false);
                // Replace null with argv and true with false.
                remaining -= bytes - 3;
            }
        }
    }
    // Reserve space for each non-finding inventory before offering its unused
    // bytes to actionable diagnostics. No prefix of the view needs re-encoding.
    let reserved = remaining / 5;
    let mut share = reserved;
    for (index, value) in pending.iter().enumerate() {
        append(
            &mut result["pending_delivery_checks"],
            json!({"check_id":text(value),
            "report_pointer":format!("/plan/pending_delivery_checks/{index}")}),
            &mut share,
        )?;
    }
    remaining -= reserved - share;
    let mut share = reserved;
    for (index, value) in report.gate.blockers.iter().enumerate() {
        append(
            &mut result["blockers"],
            json!({"message":text(value),
            "report_pointer":format!("/gate/blockers/{index}")}),
            &mut share,
        )?;
    }
    remaining -= reserved - share;
    let mut share = reserved;
    for (index, (id, check)) in report.plan.acceptance.iter().enumerate() {
        append(
            &mut result["acceptance"],
            json!({"id":text(id),"check_id":text(check),
            "description":report.plan.acceptance_descriptions.get(id).map(|value|text(value)),
            "ordinal":index,"report_pointer":"/plan/acceptance"}),
            &mut share,
        )?;
    }
    remaining -= reserved - share;
    let mut gap_budget = reserved;
    for (index, check) in report.checks.iter().enumerate() {
        if !completed(check) && check.verdict != Some(Verdict::Skipped) {
            let reference = format!("/checks/{index}");
            let unverified = if check.has_confirmed_findings() {
                0
            } else {
                check.diagnostics.len()
            };
            append(
                &mut result["execution_gaps"],
                json!({"check_id":text(&check.id),
                "status":check.execution.status,"required":check.required,"severity":check.severity,
                "reason":check.execution.reason.as_deref().map(text),"report_pointer":reference,
                "unverified_diagnostics":unverified,
                "artifacts":{"count":check.execution.artifacts.len(),"report_pointer":format!("{reference}/execution/artifacts")}}),
                &mut gap_budget,
            )?;
        }
    }
    remaining -= reserved - gap_budget;
    // "true" occupies one byte less than the initial "false". Allow that byte
    // while selecting findings; restore it below if every item is complete.
    let eligible_findings = findings > filtered;
    remaining += usize::from(eligible_findings);
    let linked_checks: HashSet<&str> = report
        .plan
        .acceptance
        .values()
        .map(String::as_str)
        .collect();
    for (index, check) in report.checks.iter().enumerate() {
        if !check.has_confirmed_findings() || check.diagnostics.is_empty() {
            continue;
        }
        let reference = format!("/checks/{index}");
        let linked = linked_checks.contains(check.id.as_str());
        // append can reclaim one byte from the omitted count.
        let minimum = serde_json::to_vec(&finding(check, &reference, 0, None, linked))?.len() - 1;
        for (diagnostic_index, diagnostic) in check.diagnostics.iter().enumerate() {
            if remaining < minimum {
                break;
            }
            if severity.is_some_and(|s| check.finding_severity(diagnostic) != s) {
                continue;
            }
            append(
                &mut result["findings"],
                finding(
                    check,
                    &reference,
                    diagnostic_index,
                    Some(diagnostic),
                    linked,
                ),
                &mut remaining,
            )?;
        }
    }
    let mut truncated = has_truncated_text(&result)
        || [
            "findings",
            "execution_gaps",
            "blockers",
            "pending_delivery_checks",
            "acceptance",
        ]
        .iter()
        .any(|key| result[*key]["omitted"].as_u64().unwrap() > 0)
        || result["recheck"]["omitted"] == true
        || result["delivery_recheck"]["omitted"] == true;
    if eligible_findings && !truncated && remaining == 0 {
        result["findings"]["items"].as_array_mut().unwrap().pop();
        result["findings"]["omitted"] = json!(1);
        truncated = true;
    }
    result["truncated"] = json!(truncated);
    let output = serde_json::to_string(&result)?;
    if output.len() + 1 > max_bytes {
        bail!("Feedback exceeded its serialization budget");
    }
    Ok(output)
}

#[cfg(test)]
#[path = "feedback_projection_tests.rs"]
mod tests;
