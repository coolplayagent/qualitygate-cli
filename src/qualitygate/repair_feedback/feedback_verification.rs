//! Offline consistency of a saved CLI projection with one unfiltered report.
//! Paths and argv inside either document are inert data. The optional digest
//! must come from an independent record if the caller needs a specific run.
use crate::domain::{
    Artifact, Decision, Report, Severity,
    check_scope::CheckScope,
    decision_envelope::{DecisionEnvelope, ELIGIBILITY_VERSION, PROTOCOL_VERSION},
    digest, feedback,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::Serialize;
use serde_json::Value;

pub const MAX_REPORT_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Serialize)]
pub struct Receipt {
    schema_version: u32,
    kind: &'static str,
    matched: bool,
    pub gate: RecordedGate,
    run_id: String,
    profile: String,
    scope: String,
    selection_mode: CheckScope,
    report_digest_pinned: bool,
    report_digest: String,
    report_bytes: usize,
    feedback_digest: String,
    feedback_bytes: usize,
    snapshot_content_digest: String,
    snapshot_verification_digest: Option<String>,
    config_digest: String,
    rules_digest: String,
    task_contract_digest: Option<String>,
    decision_protocol: Option<&'static str>,
    severity: Option<Severity>,
    truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct RecordedGate {
    pub decision: Decision,
    pub complete: bool,
}

/// Check the report identity before reproducing a saved projection.
fn validate_report(report: &Report) -> Result<(&str, CheckScope)> {
    let path = &report
        .context
        .as_ref()
        .context("Missing persisted report context")?
        .report_path;
    let plan = &report.plan;
    let selection = report
        .selection
        .as_ref()
        .context("Missing persisted selection evidence")?;
    ensure!(
        report.schema_version == 1
            && !path.trim().is_empty()
            && !report.run_id.trim().is_empty()
            && report.run_id.len() <= 256
            && matches!(report.profile.as_str(), "quick" | "full")
            && matches!(
                report.scope.as_str(),
                "delivery" | "repository" | "task" | "path"
            )
            && plan.task_id.as_ref().is_none_or(|id| !id.trim().is_empty())
            && plan.task_id.is_some() == report.policy.task_contract_digest.is_some()
            && (report.scope == "path" || (report.scope == "task") == plan.task_id.is_some())
            && (matches!(report.scope.as_str(), "task" | "path")
                || selection.mode.as_str() == report.scope),
        "Invalid persisted report identity, selection or task binding"
    );
    ensure!(
        [
            &report.snapshot.content_digest,
            &report.policy.config_digest,
            &report.policy.rules_digest
        ]
        .into_iter()
        .chain(&report.snapshot.verification_digest)
        .chain(&report.policy.task_contract_digest)
        .all(|value| digest::is_sha256(value)),
        "Invalid report content or policy digest"
    );
    report.validate_recorded_results()?;
    Ok((path, selection.mode))
}

fn projection(value: &Value) -> Result<(&Value, Option<&'static str>)> {
    if value["kind"] == "agent_feedback" {
        return Ok((value, None));
    }
    ensure!(
        value["command_kind"] == "feedback",
        "Expected saved agent feedback or a feedback decision"
    );
    let version = match value["protocol_version"].as_str() {
        Some(PROTOCOL_VERSION) => PROTOCOL_VERSION,
        Some(ELIGIBILITY_VERSION) => ELIGIBILITY_VERSION,
        _ => bail!("Unsupported feedback decision protocol"),
    };
    Ok((&value["payload"], Some(version)))
}

/// The feedback wire image includes at most one CLI line ending. Reject
/// reformatting, duplicate fields, stale previews and independently resealed
/// envelopes by reproducing the full projection with the recorded budget.
pub fn verify(
    saved: &[u8],
    bytes: &[u8],
    expected_digest: Option<&str>,
    severity: Option<Severity>,
) -> Result<Receipt> {
    ensure!(
        saved.len() <= feedback::MAX_BYTES && bytes.len() <= MAX_REPORT_BYTES,
        "Feedback or report exceeds the offline verification byte limit"
    );
    let wire = saved.strip_suffix(b"\n").unwrap_or(saved);
    let value: Value =
        serde_json::from_slice(wire).map_err(|_| anyhow!("Invalid saved feedback JSON"))?;
    let (payload, protocol) = projection(&value)?;
    let budget = payload["max_bytes"]
        .as_u64()
        .and_then(|limit| usize::try_from(limit).ok())
        .filter(|limit| {
            (feedback::MIN_BYTES..=feedback::MAX_BYTES).contains(limit) && wire.len() < *limit
        })
        .context("Invalid or exceeded saved feedback byte budget")?;
    let reference = &payload["full_report"];
    ensure!(
        reference["bytes"] == bytes.len(),
        "Full report byte count mismatch"
    );
    let hash = digest::sha256(bytes);
    if let Some(pin) = expected_digest {
        ensure!(
            digest::is_sha256(pin) && hash == pin,
            "Expected report digest is invalid or does not match"
        );
    }
    ensure!(reference["digest"] == hash, "Full report digest mismatch");
    let report: Report = serde_json::from_slice(bytes).map_err(|error| {
        anyhow!(
            "Invalid full report at line {}, column {}",
            error.line(),
            error.column()
        )
    })?;
    let (path, selection_mode) = validate_report(&report)?;
    ensure!(
        reference["path"] == path,
        "Full report locator differs from persisted context"
    );
    let artifact = Artifact {
        path: path.to_owned(),
        digest: hash.clone(),
        bytes: bytes.len() as u64,
    };
    let mut expected = feedback::render(&report, artifact, budget, severity)
        .map_err(|_| anyhow!("Cannot reproduce the saved feedback within its byte budget"))?;
    if let Some(version) = protocol {
        let mut decision = DecisionEnvelope::from_feedback_with_eligibility(
            &report,
            serde_json::from_str(&expected)?,
            version == ELIGIBILITY_VERSION,
        )?;
        expected = decision.bounded_feedback_json(budget)?;
    }
    ensure!(
        wire == expected.as_bytes(),
        "Saved feedback differs from the report projection. Check the original --severity and CLI version"
    );
    Ok(Receipt {
        schema_version: 1,
        kind: "feedback_verification",
        matched: true,
        gate: RecordedGate {
            decision: report.gate.decision,
            complete: report.gate.complete,
        },
        run_id: report.run_id,
        profile: report.profile,
        scope: report.scope,
        selection_mode,
        report_digest_pinned: expected_digest.is_some(),
        report_digest: hash,
        report_bytes: bytes.len(),
        feedback_digest: digest::sha256(saved),
        feedback_bytes: saved.len(),
        snapshot_content_digest: report.snapshot.content_digest,
        snapshot_verification_digest: report.snapshot.verification_digest,
        config_digest: report.policy.config_digest,
        rules_digest: report.policy.rules_digest,
        task_contract_digest: report.policy.task_contract_digest,
        decision_protocol: protocol,
        severity,
        truncated: payload["truncated"] == true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{CheckResult, Summary, check_scope::ScopeEvidence, evaluate};
    use serde_json::json;

    fn baseline() -> Report {
        let mut check = CheckResult::pending("unit", true, Severity::Error);
        check.complete();
        let hash = digest::sha256(b"baseline");
        let mut report: Report = serde_json::from_value(json!({
            "schema_version":1, "run_id":"run-test", "profile":"full", "scope":"repository",
            "selection":ScopeEvidence {execution_context_digest:hash.clone(),empty_delivery:true,..Default::default()},
            "snapshot":{"mode":"worktree","base":"a","head":"b","content_digest":hash},
            "policy":{"source":"policy","trust":"local_candidate","changes":[],
                "rules_digest":hash,"config_digest":hash},
            "context":{"report_path":"report.json","recheck":{"argv":[]},"delivery_recheck":{"argv":[]}},
            "plan":{"execution_order":["unit"],"required_checks":["unit"],
                "pending_delivery_checks":[],"acceptance":{}},
            "gate":{"complete":true,"decision":"pass","blockers":[]},
            "summary":Summary::from_checks(std::slice::from_ref(&check)), "checks":[check]
        })).unwrap();
        record_boundary(&mut report);
        report
    }

    fn record_boundary(report: &mut Report) {
        report.verification = crate::domain::VerificationBoundary::for_check(
            &report.gate,
            &report.checks,
            &report.profile,
            report.scope == "path",
        );
        report
            .verification
            .record_selection(report.selection.as_ref().unwrap(), false);
    }

    #[test]
    fn persisted_gate_cannot_promote_a_gap_or_hide_a_recoverable_blocker() {
        let mut report = baseline();
        assert_eq!(
            validate_report(&report).unwrap(),
            ("report.json", CheckScope::Repository)
        );
        report.checks[0].block(crate::domain::ExecutionStatus::TimedOut, "deadline");
        report.summary = Summary::from_checks(&report.checks);
        assert!(validate_report(&report).is_err());
        report.gate = evaluate(
            &report.checks,
            &report.plan.required_checks,
            &["acquisition".into()],
        );
        record_boundary(&mut report);
        validate_report(&report).unwrap();
        report.gate.blockers.pop();
        assert!(validate_report(&report).is_err());
        report.gate = evaluate(&report.checks, &report.plan.required_checks, &[]);
        validate_report(&report).unwrap();
        report.gate.complete = true;
        assert!(validate_report(&report).is_err());
    }

    #[test]
    fn rejects_inconsistent_reports_even_before_reprojection() {
        let original = baseline();
        let edits: &[fn(&mut Report)] = &[
            |r| r.context = None,
            |r| r.context.as_mut().unwrap().report_path.clear(),
            |r| r.schema_version += 1,
            |r| r.run_id.clear(),
            |r| r.scope = "task".into(),
            |r| r.profile = "other".into(),
            |r| r.selection = None,
            |r| r.scope = "delivery".into(),
            |r| r.plan.task_id = Some("".into()),
            |r| r.plan.task_id = Some("stale".into()),
            |r| r.policy.rules_digest.clear(),
            |r| r.policy.changes.push("policy.yaml".into()),
            |r| r.plan.acceptance = [("absent".into(), "unit".into())].into(),
            |r| r.plan.execution_order.clear(),
            |r| r.plan.required_checks.push("unit".into()),
            |r| r.plan.required_checks.push("unseen".into()),
            |r| r.plan.pending_delivery_checks.push("unit".into()),
            |r| r.checks[0].required = false,
            |r| r.summary.diagnostics_filtered = 1,
            |r| r.gate.blockers.push("unrelated".into()),
            |r| r.verification = Default::default(),
            |r| r.verification.conclusion = "failed".into(),
            |r| r.verification.verified_shapes.clear(),
            |r| r.verification.known_limits.clear(),
            |r| r.verification.unverified_assumptions.clear(),
            |r| r.checks[0].matched_entities += 1,
            |r| r.profile = "quick".into(),
            |r| r.selection.as_mut().unwrap().changed_lines = 1,
            |r| {
                r.selection.as_mut().unwrap().execution_context_digest =
                    digest::sha256(b"elsewhere")
            },
            |r| r.selection.as_mut().unwrap().empty_delivery = false,
            |r| {
                r.selection
                    .as_mut()
                    .unwrap()
                    .excluded_paths
                    .push("extra.pdf".into())
            },
        ];
        for change in edits {
            let mut report = original.clone();
            change(&mut report);
            assert!(validate_report(&report).is_err(), "{report:?}");
        }
        let mut report = original;
        report.policy.changes.push("policy.yaml".into());
        report.gate = evaluate(
            &report.checks,
            &report.plan.required_checks,
            &["policy changed".into()],
        );
        record_boundary(&mut report);
        validate_report(&report).unwrap();
        report.gate.blockers[0].clear();
        assert!(validate_report(&report).is_err());
    }

    #[test]
    fn selection_limits_follow_empty_delivery_exclusions_and_observed_project_reports() {
        use crate::domain::resource_exclusions::Reason;
        let mut report = baseline();
        report.scope = "delivery".into();
        let scope = report.selection.as_mut().unwrap();
        scope.mode = CheckScope::Delivery;
        scope.exclude.push("*.tmp".into());
        scope.excluded_paths.push("cache.tmp".into());
        scope
            .resource_exclusions
            .record("cache.tmp", Reason::Explicit, 8);
        record_boundary(&mut report);
        report
            .verification
            .known_limits
            .push("Project context".into());
        validate_report(&report).unwrap();
        let limits = &report.verification.known_limits;
        assert!(
            limits
                .iter()
                .any(|note| note.contains("no unexcluded changed files"))
        );
        assert!(limits.iter().any(|note| note.contains("removed 1 paths")));

        report.checks[0]
            .metadata
            .insert("analysis.json:mode".into(), json!("project"));
        assert!(validate_report(&report).is_err());
        report.verification = crate::domain::VerificationBoundary::for_check(
            &report.gate,
            &report.checks,
            &report.profile,
            false,
        );
        report
            .verification
            .record_selection(report.selection.as_ref().unwrap(), true);
        validate_report(&report).unwrap();
        report.checks[0].metadata.clear();
        // Configured project checks can be pending, without a parsed report.
        validate_report(&report).unwrap();
        report
            .verification
            .known_limits
            .retain(|note| !note.contains("no unexcluded changed files"));
        assert!(validate_report(&report).is_err());
    }

    #[test]
    fn invalid_replay_inputs_stop_before_following_any_locator() {
        for invalid in [
            b"?".as_slice(),
            br#"{}"#,
            br#"{"command_kind":"feedback","protocol_version":"9"}"#,
            br#"{"kind":"agent_feedback","max_bytes":1}"#,
            br#"{"kind":"agent_feedback","max_bytes":4096}"#,
            br#"{"kind":"agent_feedback","max_bytes":4096,"full_report":{"bytes":1}}"#,
        ] {
            assert!(verify(invalid, b"X", None, None).is_err());
        }
        let reference = json!({"kind":"agent_feedback","max_bytes":4096,
            "full_report":{"bytes":1,"digest":digest::sha256(b"X")}});
        let saved = serde_json::to_vec(&reference).unwrap();
        assert!(
            verify(&saved, b"X", None, None)
                .unwrap_err()
                .to_string()
                .contains("Invalid full report")
        );
    }
}
