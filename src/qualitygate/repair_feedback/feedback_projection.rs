//! A bounded, pure projection. The input report remains the sole gate authority.
use crate::domain::Artifact;
use crate::domain::CheckResult;
use crate::domain::Diagnostic;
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

pub(crate) fn task_reference(report: &Report) -> Value {
    json!({"id":report.plan.task_id.as_deref().map(text),"report_pointer":"/plan"})
}

/// Compare retained argv without copying the potentially much larger source
/// strings. Whether an omission was necessary is checked by exact replay.
pub(crate) fn matches_context(report: &Report, payload: &Value) -> bool {
    let context = report.context.as_ref();
    payload["task"] == task_reference(report)
        && payload["delivery_ready"] == report.task_delivery_ready()
        && [
            ("recheck", context.map(|c| &c.recheck)),
            ("delivery_recheck", context.map(|c| &c.delivery_recheck)),
        ]
        .into_iter()
        .all(|(key, command)| {
            let argv = &payload[key]["argv"];
            argv.is_null()
                || argv
                    .as_array()
                    .zip(command)
                    .is_some_and(|(provided, source)| {
                        provided.len() == source.argv.len()
                            && provided
                                .iter()
                                .zip(&source.argv)
                                .all(|(left, right)| left == right)
                    })
        })
}

fn section(total: usize, filtered: usize, reference: &str) -> Value {
    json!({"total":total,"filtered":filtered,"omitted":total-filtered,
        "report_pointer":reference,"items":[]})
}

// Reuse the encoding buffer while scanning a section. Count the exact escaped
// wire bytes before spending the budget or building a finding's JSON tree.
fn encoded_len(value: &impl Serialize, buffer: &mut Vec<u8>) -> Result<usize> {
    buffer.clear();
    serde_json::to_writer(&mut *buffer, value)?;
    Ok(buffer.len())
}

fn append(
    section: &mut Value,
    bytes: usize,
    remaining: &mut usize,
    item: impl FnOnce() -> serde_json::Result<Value>,
) -> Result<()> {
    let omitted = section["omitted"].as_u64().unwrap();
    let comma = usize::from(!section["items"].as_array().unwrap().is_empty());
    // Crossing 10 -> 9 (and other decimal boundaries) frees one visible byte.
    let shrinks = omitted > 1 && omitted.ilog10() > (omitted - 1).ilog10();
    let cost = bytes + comma - usize::from(shrinks);
    if cost <= *remaining {
        *remaining -= cost;
        section["items"].as_array_mut().unwrap().push(item()?);
        section["omitted"] = json!(omitted - 1);
    }
    Ok(())
}

fn inventory(
    section: &mut Value,
    mut rows: impl Iterator<Item = Value>,
    allowance: usize,
    remaining: &mut usize,
) -> Result<()> {
    // The shortest inventory row is a blocker. The pending-check pointer
    // is longer, and gaps and acceptance entries include additional fields.
    // Allow a byte for an omitted count crossing a decimal boundary.
    const MIN_ROW: usize =
        br#"{"message":{"text":"","truncated":true},"report_pointer":"/gate/blockers/0"}"#.len()
            - 1;
    let mut buffer = Vec::new();
    let mut available = allowance;
    while available >= MIN_ROW {
        let Some(row) = rows.next() else { break };
        let bytes = encoded_len(&row, &mut buffer)?;
        append(section, bytes, &mut available, || Ok(row))?;
    }
    *remaining -= allowance - available;
    Ok(())
}

fn is_gap(check: &CheckResult) -> bool {
    !check.is_completed() && check.verdict != Some(Verdict::Skipped)
}

fn gap(index: usize, check: &CheckResult) -> Value {
    let reference = format!("/checks/{index}");
    let unverified = if check.has_confirmed_findings() {
        0
    } else {
        check.diagnostics.len()
    };
    json!({"check_id":text(&check.id),
        "status":check.execution.status,"required":check.required,"severity":check.severity,
        "reason":check.execution.reason.as_deref().map(text),"report_pointer":reference,
        "unverified_diagnostics":unverified,
        "artifacts":{"count":check.execution.artifacts.len(),"report_pointer":format!("{reference}/execution/artifacts")}})
}

fn inventories(
    report: &Report,
    result: &mut Value,
    has_gaps: bool,
    has_findings: bool,
    remaining: &mut usize,
) -> Result<()> {
    let reserved = *remaining / 5;
    let share = |bytes: usize, other_sections: usize| {
        if has_gaps || has_findings {
            reserved
        } else {
            bytes / (1 + other_sections)
        }
    };
    let blockers = &report.gate.blockers;
    let acceptance = &report.plan.acceptance;
    let later = usize::from(!acceptance.is_empty());
    inventory(
        &mut result["pending_delivery_checks"],
        report
            .plan
            .pending_delivery_checks
            .iter()
            .enumerate()
            .map(|(index, value)| {
                json!({"check_id":text(value),
                "report_pointer":format!("/plan/pending_delivery_checks/{index}")})
            }),
        share(*remaining, later + usize::from(!blockers.is_empty())),
        remaining,
    )?;
    inventory(
        &mut result["blockers"],
        blockers.iter().enumerate().map(|(index, value)| {
            json!({"message":text(value),"report_pointer":format!("/gate/blockers/{index}")})
        }),
        share(*remaining, later),
        remaining,
    )?;
    inventory(
        &mut result["acceptance"],
        acceptance.iter().enumerate().map(|(index, (id, check))| {
            json!({"id":text(id),"check_id":text(check),
                "description":report.plan.acceptance_descriptions.get(id).map(|value|text(value)),
                "ordinal":index,"report_pointer":"/plan/acceptance"})
        }),
        share(*remaining, 0),
        remaining,
    )?;
    // Reclaim unused inventory space for execution reasons. When both are
    // present, keep at least half of the balance for confirmed diagnostics.
    if has_gaps {
        inventory(
            &mut result["execution_gaps"],
            report
                .checks
                .iter()
                .enumerate()
                .filter(|(_, check)| is_gap(check))
                .map(|(index, check)| gap(index, check)),
            if has_findings {
                *remaining / 2
            } else {
                *remaining
            },
            remaining,
        )?;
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
    check_id: &'a str,
    severity: Severity,
    reference: &str,
    index: usize,
    diagnostic: Option<&'a Diagnostic>,
    acceptance_link_known: bool,
) -> Finding<'a> {
    let pointer = format!("{reference}/diagnostics/{index}");
    Finding {
        check_id: text(check_id),
        severity,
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
    let (mut findings, mut filtered, mut gaps) = (0, 0, 0);
    for check in &report.checks {
        gaps += usize::from(is_gap(check));
        if check.has_confirmed_findings() {
            findings += check.diagnostics.len();
            if let Some(level) = severity {
                filtered += check.diagnostics.len() - check.finding_count(level);
            }
        }
    }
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
        "task":task_reference(report),
        "delivery_ready":report.task_delivery_ready(),
        "findings":section(findings,filtered,"/checks"),
        "execution_gaps":section(gaps,0,"/checks"),
        "blockers":section(report.gate.blockers.len(),0,"/gate/blockers"),
        "pending_delivery_checks":section(pending.len(),0,"/plan/pending_delivery_checks"),
        "acceptance":section(report.plan.acceptance.len(),0,"/plan/acceptance"),
        "recheck":{"argv":null,"report_pointer":"/context/recheck","omitted":true},
        "delivery_recheck":{"argv":null,"report_pointer":"/context/delivery_recheck","omitted":true},
        "verification":{"conclusion":text(&report.verification.conclusion),"report_pointer":"/verification"},
        "evidence_availability":"not_rechecked. Verify artifact digests.",
        "diagnostic_evidence":"See full_report"
    });
    let initial = serde_json::to_vec(&result)?.len();
    // The CLI appends a newline. The final truncated flag can only shrink.
    if initial == max_bytes {
        result["truncated"] = json!(true);
        return Ok(serde_json::to_string(&result)?);
    }
    let Some(mut remaining) = max_bytes.checked_sub(initial + 1) else {
        bail!(
            "Feedback identity and full report location exceed byte limit; full report: {}",
            result["full_report"]["path"]
        );
    };
    // Preserve small, executable commands in full. Missing context on imported
    // legacy reports is visible through null argv and explicit references.
    let mut deferred = Vec::new();
    if let Some(context) = &report.context {
        for (key, command) in [
            ("recheck", &context.recheck),
            ("delivery_recheck", &context.delivery_recheck),
        ] {
            if command
                .argv
                .first()
                .is_some_and(|executable| !executable.is_empty())
            {
                // Replace null with argv and true with false.
                let cost = serde_json::to_vec(&command.argv)?.len() - 3;
                if cost <= remaining / 4 {
                    result[key]["argv"] = json!(command.argv);
                    result[key]["omitted"] = json!(false);
                    remaining -= cost;
                } else {
                    deferred.push((key, &command.argv, cost));
                }
            }
        }
    }
    let eligible_findings = findings > filtered;
    inventories(
        report,
        &mut result,
        gaps != 0,
        eligible_findings,
        &mut remaining,
    )?;
    // "true" occupies one byte less than the initial "false". Allow that byte
    // while selecting findings; restore it below if every item is complete.
    if eligible_findings {
        remaining += 1;
        add_findings(report, severity, &mut result["findings"], &mut remaining)?;
    }
    for (key, argv, cost) in deferred {
        // Do not spend the byte borrowed for a potentially truncated finding.
        if cost + usize::from(eligible_findings) <= remaining {
            result[key]["argv"] = json!(argv);
            result[key]["omitted"] = json!(false);
            remaining -= cost;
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

fn add_findings(
    report: &Report,
    severity: Option<Severity>,
    section: &mut Value,
    remaining: &mut usize,
) -> Result<()> {
    // Global lower bound. An info finding with empty fields, a known link
    // and the shortest pointers is no larger than any actual item. Allow
    // for one byte reclaimed by a shrinking omitted count.
    let smallest = finding("", Severity::Info, "/checks/0", 0, None, true);
    let mut buffer = Vec::new();
    let lower_bound = encoded_len(&smallest, &mut buffer)? - 1;
    if *remaining < lower_bound {
        return Ok(());
    }
    let linked_checks: HashSet<&str> = report
        .plan
        .acceptance
        .values()
        .map(String::as_str)
        .collect();
    for (index, check) in report.checks.iter().enumerate() {
        if *remaining < lower_bound {
            break;
        }
        if !check.has_confirmed_findings() || check.diagnostics.is_empty() {
            continue;
        }
        let reference = format!("/checks/{index}");
        let linked = linked_checks.contains(check.id.as_str());
        // A per-check bound can skip a long tail, but computing one for
        // a single finding costs as much as measuring that finding directly.
        let minimum = if check.diagnostics.len() == 1 {
            lower_bound
        } else {
            let smallest = finding(&check.id, Severity::Info, &reference, 0, None, linked);
            encoded_len(&smallest, &mut buffer)? - 1
        };
        for (diagnostic_index, diagnostic) in check.diagnostics.iter().enumerate() {
            if *remaining < minimum {
                break;
            }
            let level = check.finding_severity(diagnostic);
            if severity.is_some_and(|s| s != level) {
                continue;
            }
            let item = finding(
                &check.id,
                level,
                &reference,
                diagnostic_index,
                Some(diagnostic),
                linked,
            );
            let bytes = encoded_len(&item, &mut buffer)?;
            append(section, bytes, remaining, || serde_json::to_value(item))?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "feedback_projection_tests.rs"]
mod tests;
