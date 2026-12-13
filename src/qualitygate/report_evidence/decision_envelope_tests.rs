use super::*;
use crate::domain::{CheckResult, Diagnostic, Recheck, Severity, Summary, evaluate};
use serde_json::json;

fn report() -> Report {
    serde_json::from_value(json!({
        "schema_version": 1, "run_id": "run", "scope": "delivery", "profile": "full",
        "evaluator_digest": digest(b"evaluator"),
        "snapshot": {"mode": "worktree", "base": "base", "head": "head",
            "content_digest": digest(b"content"), "verification_digest": digest(b"scope")},
        "policy": {"source": "trusted-ref", "trust": "caller_supplied_ref",
            "config_digest": digest(b"policy"), "rules_digest": digest(b"rules"),
            "task_contract_digest": digest(b"task"), "changes": []},
        "plan": {"required_checks": [], "pending_delivery_checks": [], "acceptance": {}},
        "gate": {"complete": true, "decision": "pass", "blockers": []},
        "checks": [], "summary": Summary::default()
    }))
    .unwrap()
}

fn artifact() -> Artifact {
    Artifact {
        path: "evidence/report.json".into(),
        digest: digest(b"report"),
        bytes: 17,
    }
}

fn diagnostic() -> Diagnostic {
    Diagnostic {
        severity: None,
        id: "review".into(),
        fingerprint: "review-1".into(),
        file: None,
        range: None,
        message: "Review this finding".into(),
        evidence: json!({"count": 1}),
        fix: "Inspect the source".into(),
        recheck: Recheck::default(),
    }
}

fn rebound(envelope: &mut DecisionEnvelope) {
    envelope.decision_id = identity(envelope).unwrap();
}

fn rejects_rebound(mut envelope: DecisionEnvelope, message: &str) {
    rebound(&mut envelope);
    assert!(
        envelope
            .validate()
            .unwrap_err()
            .to_string()
            .contains(message)
    );
}

#[test]
fn check_routes_distinguish_review_violation_timeout_and_pending_delivery() {
    let clean = report();
    let accepted = DecisionEnvelope::from_check(&clean).unwrap();
    assert_eq!(accepted.gate.route, Route::Accept);
    assert_eq!(
        accepted.subject.snapshot_digest,
        clean.snapshot.verification_digest
    );
    assert_eq!(
        accepted.subject.task_digest,
        clean.policy.task_contract_digest
    );
    assert_eq!(accepted.policy.reference.as_deref(), Some("trusted-ref"));
    let parsed = DecisionEnvelope::parse(&serde_json::to_vec(&accepted).unwrap()).unwrap();
    assert_eq!(parsed.decision_id, accepted.decision_id);

    for (severity, status, expected) in [
        (Severity::Warning, ExecutionStatus::Completed, Route::Review),
        (Severity::Error, ExecutionStatus::Completed, Route::Block),
        (
            Severity::Error,
            ExecutionStatus::TimedOut,
            Route::InspectGap,
        ),
    ] {
        let mut source = clean.clone();
        let mut check = CheckResult::pending("analysis", true, severity);
        check.diagnostics.push(diagnostic());
        check.execution.artifacts.push(artifact());
        if status == ExecutionStatus::Completed {
            check.complete();
        } else {
            check.block(status, "deadline reached");
        }
        source.checks.push(check);
        source.gate = evaluate(&source.checks, &[], &[]);
        let envelope = DecisionEnvelope::from_check(&source).unwrap();
        assert_eq!(envelope.gate.route, expected);
        assert_eq!(envelope.evidence_refs[0].digest, artifact().digest);
        assert_eq!(
            envelope.gate.warning_count,
            usize::from(severity == Severity::Warning)
        );
        assert_eq!(
            envelope.gate.execution_gap_count,
            usize::from(status != ExecutionStatus::Completed)
        );
    }
    let mut pending = clean;
    pending
        .plan
        .pending_delivery_checks
        .push("slow-tests".into());
    let mut skipped = CheckResult::pending("not-applicable", false, Severity::Info);
    skipped.skip("No matching sources");
    pending.checks.push(skipped);
    pending.snapshot.verification_digest = None;
    let envelope = DecisionEnvelope::from_check(&pending).unwrap();
    assert_eq!(envelope.gate.route, Route::Review);
    assert_eq!(envelope.gate.execution_gap_count, 0);
    assert_eq!(envelope.gate.pending_check_count, 1);
    assert_eq!(
        envelope.subject.snapshot_digest,
        Some(pending.snapshot.content_digest)
    );
}

#[test]
fn rebinding_an_envelope_cannot_hide_changed_check_evidence() {
    let envelope = DecisionEnvelope::from_check(&report()).unwrap();
    for (pointer, value) in [
        ("/payload/gate/decision", json!("fail")),
        ("/payload/gate/complete", json!(false)),
        (
            "/payload/snapshot/verification_digest",
            json!(digest(b"another scope")),
        ),
        (
            "/payload/policy/task_contract_digest",
            json!(digest(b"another task")),
        ),
        ("/payload/policy/source", json!("other-ref")),
        (
            "/payload/policy/config_digest",
            json!(digest(b"other policy")),
        ),
        ("/payload/policy/trust", json!("local")),
        (
            "/payload/evaluator_digest",
            json!(digest(b"other evaluator")),
        ),
        ("/execution/omissions", json!(["hidden"])),
        ("/gate/warning_count", json!(1)),
        ("/summary/suppressed", json!(1)),
        ("/gate/execution_gap_count", json!(1)),
        ("/gate/pending_check_count", json!(1)),
        ("/evidence_refs", json!([artifact()])),
        ("/verification/conclusion", json!("unearned claim")),
    ] {
        let mut serialized = serde_json::to_value(&envelope).unwrap();
        *serialized.pointer_mut(pointer).unwrap() = value;
        let mut changed: DecisionEnvelope = serde_json::from_value(serialized).unwrap();
        changed.gate.route = route(
            changed.gate.outcome,
            changed.gate.warning_count,
            changed.gate.pending_check_count,
            changed.gate.execution_gap_count,
        );
        rejects_rebound(changed, "Check payload conflicts");
    }
}

#[test]
fn metadata_outcomes_preserve_bindings_artifacts_and_omissions() {
    for kind in [CommandKind::Pilot, CommandKind::PolicyTransition] {
        for (code, outcome, expected_route) in [
            (0, Decision::Pass, Route::Accept),
            (1, Decision::Fail, Route::Block),
            (2, Decision::Incomplete, Route::InspectGap),
        ] {
            let payload = json!({"snapshot_digest": digest(b"snapshot"),
                "task_digest": digest(b"task"), "policy_ref": "reviewed",
                "policy_digest": digest(b"policy"), "evaluator_digest": digest(b"runtime"),
                "review_trust": "signed", "artifacts": [artifact()], "omissions": ["unavailable"]});
            let envelope = DecisionEnvelope::from_metadata(kind, payload.clone(), code).unwrap();
            assert_eq!(envelope.gate.outcome, outcome);
            assert_eq!(envelope.gate.route, expected_route);
            assert_eq!(envelope.execution.complete, code != 2);
            assert_eq!(envelope.execution.omissions, ["unavailable"]);
            assert_eq!(envelope.policy.trust, "signed");
            assert_eq!(envelope.payload, payload);
            assert_eq!(envelope.evidence_refs.len(), 1);
            let mut changed = envelope.clone();
            changed.payload["new_evidence"] = json!(true);
            rejects_rebound(changed, "Metadata source digest");
        }
    }
    let minimal = DecisionEnvelope::from_metadata(CommandKind::Pilot, json!({}), 0).unwrap();
    assert_eq!(minimal.policy.trust, "local_candidate");
    assert!(minimal.evidence_refs.is_empty());
    assert!(minimal.execution.omissions.is_empty());
    for key in [
        "snapshot_digest",
        "task_digest",
        "policy_ref",
        "policy_digest",
        "evaluator_digest",
        "review_trust",
    ] {
        let mut payload = json!({});
        payload[key] = json!(42);
        assert!(
            DecisionEnvelope::from_metadata(CommandKind::Pilot, payload, 0)
                .unwrap_err()
                .to_string()
                .contains("must be a string")
        );
    }
    for (kind, payload, code) in [
        (CommandKind::Check, json!({}), 0),
        (CommandKind::Pilot, json!([]), 0),
        (CommandKind::Pilot, json!({}), 3),
        (CommandKind::Pilot, json!({"artifacts": false}), 0),
        (CommandKind::Pilot, json!({"omissions": 1}), 0),
    ] {
        assert!(DecisionEnvelope::from_metadata(kind, payload, code).is_err());
    }
}

#[test]
fn validation_rejects_corruption_before_trusting_any_payload() {
    let envelope = DecisionEnvelope::from_metadata(CommandKind::Pilot, json!({}), 0).unwrap();
    let mut changed = envelope.clone();
    changed.schema_uri = "unknown".into();
    rejects_rebound(changed, "Unknown decision schema");
    let mut changed = envelope.clone();
    changed.protocol_version = "2".into();
    rejects_rebound(changed, "Unknown decision schema");
    for bad in [
        "",
        "sha256:abc",
        &format!("sha256:{}", "A".repeat(64)),
        &format!("sha256:{}", "z".repeat(64)),
    ] {
        let mut changed = envelope.clone();
        changed.subject.snapshot_digest = Some(bad.into());
        rejects_rebound(changed, "digest or evidence");
    }
    let mut changed = envelope.clone();
    changed.evidence_refs.push(Artifact {
        path: String::new(),
        ..artifact()
    });
    rejects_rebound(changed, "digest or evidence");
    let mut changed = envelope.clone();
    changed.policy.trust = "forged".into();
    assert!(
        changed
            .validate()
            .unwrap_err()
            .to_string()
            .contains("identity")
    );
    let mut changed = envelope.clone();
    changed.execution.complete = false;
    rejects_rebound(changed, "Incomplete execution");
    let mut changed = envelope;
    changed.gate.route = Route::Block;
    rejects_rebound(changed, "route conflicts");
    assert!(DecisionEnvelope::parse(b"not json").is_err());
}

#[test]
fn validation_and_selfcheck_outcomes_bind_their_own_sources() {
    for decision in [Decision::Pass, Decision::Fail, Decision::Incomplete] {
        let complete = decision != Decision::Incomplete;
        let validation = RuleValidationReport {
            schema_version: 1,
            schema_id: "rule-schema".into(),
            schema_digest: digest(b"schema"),
            complete,
            decision,
            files: vec![],
            issues: vec![],
            review_trust: "unreviewed".into(),
        };
        let envelope = DecisionEnvelope::from_rule_validation(&validation).unwrap();
        assert_eq!(envelope.command_kind, CommandKind::RuleValidation);
        assert_eq!(envelope.gate.execution_gap_count, usize::from(!complete));
        assert_eq!(envelope.policy.reference.as_deref(), Some("rule-schema"));
        let mut changed = envelope;
        changed.payload["review_trust"] = json!("signed");
        rejects_rebound(changed, "Rule validation payload conflicts");

        let source = SelfcheckReport {
            schema_version: 1,
            tool_version: "test".into(),
            corpus_digest: digest(b"corpus"),
            rules_digest: digest(b"rules"),
            fixture_filter: None,
            rule_filter: None,
            decision,
            complete,
            fixtures: vec![],
            errors: if complete {
                vec![]
            } else {
                vec!["missing fixture".into()]
            },
            verification: VerificationBoundary::default(),
        };
        let envelope = DecisionEnvelope::from_selfcheck(&source).unwrap();
        assert_eq!(envelope.subject.source_digest, Some(source.corpus_digest));
        assert_eq!(envelope.policy.trust, "bundled");
        assert_eq!(envelope.gate.execution_gap_count, usize::from(!complete));
        let mut changed = envelope;
        changed.payload["rules_digest"] = json!(digest(b"changed rules"));
        rejects_rebound(changed, "Selfcheck payload conflicts");
    }
}

fn feedback(report: &Report) -> Value {
    let mut payload = json!({"kind": "agent_feedback", "run_id": report.run_id,
        "gate": report.gate, "snapshot": report.snapshot, "full_report": artifact(),
        "profile":report.profile, "scope":report.scope, "policy":report.policy,
        "task":crate::domain::feedback::task_reference(report),
        "delivery_ready":report.task_delivery_ready(),
        "recheck":{"argv":null,"report_pointer":"/context/recheck","omitted":true},
        "delivery_recheck":{"argv":null,"report_pointer":"/context/delivery_recheck","omitted":true},
        "truncated":true});
    payload["policy"]["changes"] = json!(report.policy.changes.len());
    for key in FEEDBACK_SECTIONS {
        payload[key] = json!({"items": [], "omitted": 0, "total": 0, "filtered": 0});
    }
    payload
}

fn report_with_findings(count: usize) -> Report {
    let mut source = report();
    let mut check = CheckResult::pending("tests", true, Severity::Warning);
    check.diagnostics = vec![diagnostic(); count];
    check.complete();
    source.checks.push(check);
    source.gate = evaluate(&source.checks, &[], &[]);
    source
}

#[test]
fn bounded_feedback_discloses_the_first_omission_and_keeps_the_timeout_visible() {
    use crate::domain::check_scope::{CheckScope, ScopeEvidence};
    let mut source = report_with_findings(3);
    source.policy.task_contract_digest = None;
    source.selection = Some(ScopeEvidence {
        mode: CheckScope::Delivery,
        ..ScopeEvidence::default()
    });
    source.context = Some(crate::domain::ReportContext {
        report_path: artifact().path,
        recheck: Recheck {
            argv: vec!["qualitygate".into(), "check".into()],
        },
        delivery_recheck: Recheck {
            argv: vec!["qualitygate".into(), "check".into(), "--worktree".into()],
        },
    });
    let mut timeout = CheckResult::pending("slow", true, Severity::Error);
    timeout.block(ExecutionStatus::TimedOut, "deadline reached");
    source.checks.push(timeout);
    source.plan.required_checks = vec!["tests".into(), "slow".into()];
    source.plan.execution_order = source.plan.required_checks.clone();
    source.summary = Summary::from_checks(&source.checks);
    source.gate = evaluate(&source.checks, &source.plan.required_checks, &[]);
    source.verification.conclusion = VerificationBoundary::conclusion(source.gate.decision).into();
    let payload: Value = serde_json::from_str(
        &crate::domain::feedback::render(&source, artifact(), 32768, None).unwrap(),
    )
    .unwrap();
    assert_eq!(payload["truncated"], false);
    let full =
        DecisionEnvelope::from_feedback_with_eligibility(&source, payload.clone(), true).unwrap();

    // One byte short including LF. Changing "false" to "true" alone must not
    // claim truncation while leaving every row, shape and command untouched.
    let limit = serde_json::to_vec(&full).unwrap().len();
    let mut preview = full.clone();
    let output = preview.bounded_feedback_json(limit).unwrap();
    assert!(output.len() < limit);
    assert_eq!(preview.execution.omissions, ["findings"]);
    assert_eq!(preview.payload["findings"]["omitted"], 1);
    assert_eq!(
        preview.payload["findings"]["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(preview.payload["execution_gaps"], payload["execution_gaps"]);
    assert_eq!(preview.bounded_feedback_json(limit).unwrap(), output);
    DecisionEnvelope::parse(output.as_bytes()).unwrap();

    source.verification.verified_shapes =
        vec!["tests: checked".repeat(12), "slow: timed out".into()];
    let mut with_shapes =
        DecisionEnvelope::from_feedback_with_eligibility(&source, payload.clone(), true).unwrap();
    let output = with_shapes.bounded_feedback_json(limit + 64).unwrap();
    let parsed = DecisionEnvelope::parse(output.as_bytes()).unwrap();
    assert_eq!(parsed.execution.omissions, ["verification_shapes"]);
    assert!(parsed.verification.verified_shapes.is_empty());
    assert_eq!(parsed.payload["findings"], payload["findings"]);

    // Set the tight limit independently, keeping exactly one gap and no other
    // preview rows or argv. All evidence pointers and the gate must survive.
    let mut minimal = full.clone();
    minimal.compact_feedback().unwrap();
    minimal
        .execution
        .omissions
        .retain(|key| key != "execution_gaps");
    minimal.payload["execution_gaps"] = payload["execution_gaps"].clone();
    for key in ["recheck", "delivery_recheck"] {
        minimal.payload[key]["argv"] = Value::Null;
        minimal.payload[key]["omitted"] = json!(true);
    }
    let bytes = serde_json::to_vec(&minimal).unwrap().len() + 1;
    let mut reduced = full.clone();
    let output = reduced.bounded_feedback_json(bytes).unwrap();
    assert_eq!(output.len() + 1, bytes);
    let parsed = DecisionEnvelope::parse(output.as_bytes()).unwrap();
    assert_eq!(parsed.payload, minimal.payload);
    assert_eq!(parsed.gate.route, Route::InspectGap);
    assert_eq!(
        parsed.payload["execution_gaps"]["items"][0]["report_pointer"],
        "/checks/1"
    );
}

#[test]
fn bounded_feedback_removes_only_the_rows_needed_and_never_splits_argv() {
    let mut source = report_with_findings(21);
    source
        .verification
        .known_limits
        .push("Scope still applies".into());
    source
        .verification
        .unverified_assumptions
        .push("Desktop only".into());
    let mut payload = feedback(&source);
    payload["findings"]["items"] = Value::Array(
        (0..12)
            .map(|i| json!({"message":"错\n\"".repeat(80),"index":i}))
            .collect(),
    );
    payload["findings"]["omitted"] = json!(9);
    payload["findings"]["total"] = json!(21);
    payload["truncated"] = json!(true);
    let argv = json!(["qualitygate", "check", "x".repeat(2000)]);
    let command = Recheck {
        argv: serde_json::from_value(argv.clone()).unwrap(),
    };
    source.context = Some(crate::domain::ReportContext {
        report_path: artifact().path,
        recheck: command.clone(),
        delivery_recheck: command,
    });
    for key in ["recheck", "delivery_recheck"] {
        payload[key] =
            json!({"argv":argv, "omitted":false, "report_pointer":format!("/context/{key}")});
    }
    let full = DecisionEnvelope::from_feedback(&source, payload).unwrap();
    let bytes = serde_json::to_vec(&full).unwrap().len() + 1;
    let mut exact = full.clone();
    assert_eq!(exact.bounded_feedback_json(bytes).unwrap().len() + 1, bytes);
    assert_eq!(exact.decision_id, full.decision_id);
    let mut small = full.clone();
    let output = small.bounded_feedback_json(bytes - 1).unwrap();
    assert!(output.len() + 1 < bytes);
    assert_eq!(
        small.payload["findings"]["items"].as_array().unwrap().len(),
        11
    );
    assert_eq!(small.payload["findings"]["omitted"], 10);
    assert_eq!(small.payload["recheck"]["argv"], argv);
    assert_eq!(small.payload["delivery_recheck"]["argv"], argv);
    assert_eq!(small.bounded_feedback_json(bytes - 1).unwrap(), output);
    let output = small.bounded_feedback_json(4096).unwrap();
    let small = DecisionEnvelope::parse(output.as_bytes()).unwrap();
    assert!(output.len() < 4096);
    assert_eq!(small.payload["findings"]["items"][0]["index"], 0);
    for key in ["recheck", "delivery_recheck"] {
        assert_eq!(small.payload[key]["argv"], Value::Null);
        assert_eq!(small.payload[key]["omitted"], true);
        assert_eq!(
            small.payload[key]["report_pointer"],
            format!("/context/{key}")
        );
    }
    assert_eq!(
        small.verification.known_limits,
        source.verification.known_limits
    );
    assert_eq!(
        small.verification.unverified_assumptions,
        source.verification.unverified_assumptions
    );
    assert!(small.clone().bounded_feedback_json(8).is_err());
    assert!(
        DecisionEnvelope::from_check(&source)
            .unwrap()
            .bounded_feedback_json(8192)
            .is_err()
    );
}

#[test]
fn compact_feedback_preserves_full_evidence_and_counts_removed_previews_once() {
    let mut source = report_with_findings(3);
    source
        .plan
        .acceptance
        .insert("behavior".into(), "tests".into());
    source
        .verification
        .verified_shapes
        .push("checked source".into());
    let mut payload = feedback(&source);
    payload["findings"]["items"] = json!([{"report_pointer":"/checks/0/diagnostics/0"}]);
    payload["findings"]["total"] = json!(3);
    payload["acceptance"]["items"] = json!([{"report_pointer":"/plan/acceptance"}]);
    payload["acceptance"]["total"] = json!(1);
    payload["findings"]["omitted"] = json!(2);
    payload["truncated"] = json!(true);
    let mut envelope = DecisionEnvelope::from_feedback(&source, payload).unwrap();
    let original_id = envelope.decision_id.clone();
    envelope.compact_feedback().unwrap();
    assert_ne!(envelope.decision_id, original_id);
    assert_eq!(envelope.payload["findings"]["omitted"], 3);
    assert_eq!(envelope.payload["acceptance"]["omitted"], 1);
    assert_eq!(envelope.payload["truncated"], true);
    assert_eq!(envelope.evidence_refs[0].digest, artifact().digest);
    assert_eq!(
        envelope
            .execution
            .omissions
            .iter()
            .filter(|s| *s == "findings")
            .count(),
        1
    );
    assert!(
        envelope
            .execution
            .omissions
            .iter()
            .any(|s| s == "verification_shapes")
    );
    let compact_id = envelope.decision_id.clone();
    envelope.compact_feedback().unwrap();
    assert_eq!(envelope.decision_id, compact_id);
    assert!(
        DecisionEnvelope::from_check(&source)
            .unwrap()
            .compact_feedback()
            .is_err()
    );
}

#[test]
fn feedback_cannot_claim_a_different_run_snapshot_gate_or_omission_inventory() {
    let source = report();
    for (key, value) in [
        ("kind", json!("check")),
        ("run_id", json!("other")),
        ("gate", json!({"decision": "fail", "complete": true})),
        ("full_report", json!(null)),
    ] {
        let mut payload = feedback(&source);
        payload[key] = value;
        assert!(DecisionEnvelope::from_feedback(&source, payload).is_err());
    }
    let envelope = DecisionEnvelope::from_feedback(&source, feedback(&source)).unwrap();
    let mut changed = envelope.clone();
    changed.payload["snapshot"]["verification_digest"] = json!(digest(b"other snapshot"));
    rejects_rebound(changed, "Feedback payload conflicts");
    let mut changed = envelope.clone();
    changed.payload["findings"]["omitted"] = json!(1);
    rejects_rebound(changed, "omission count conflicts");
    let mut changed = envelope;
    changed.payload["acceptance"]["omitted"] = json!(null);
    rejects_rebound(changed, "omission count conflicts");
}

#[test]
fn retained_v1_envelope_keeps_its_original_identity_without_a_summary_field() {
    let mut envelope = DecisionEnvelope::from_check(&report()).unwrap();
    envelope.protocol_version = "1.0.0".into();
    envelope.summary = None;
    envelope.payload["summary"]
        .as_object_mut()
        .unwrap()
        .remove("suppressed");
    rebound(&mut envelope);
    let historical = serde_json::to_vec(&envelope).unwrap();
    assert!(DecisionEnvelope::parse(&historical).is_ok());
    let mut altered = serde_json::to_value(&envelope).unwrap();
    altered["summary"] = Value::Null;
    assert!(DecisionEnvelope::parse(&serde_json::to_vec(&altered).unwrap()).is_err());
    envelope.protocol_version = PROTOCOL_VERSION.into();
    rejects_rebound(envelope, "Decision summary conflicts");
}

#[test]
fn feedback_task_identity_ready_flag_and_retained_commands_must_match_the_source() {
    use crate::domain::check_scope::{CheckScope, ScopeEvidence};
    let mut source = report();
    source.scope = "task".into();
    source.selection = Some(ScopeEvidence {
        mode: CheckScope::Delivery,
        ..ScopeEvidence::default()
    });
    source.plan.task_id = Some("功能".repeat(64));
    source.context = Some(crate::domain::ReportContext {
        report_path: artifact().path,
        recheck: Recheck {
            argv: vec!["qualitygate".into(), "check".into()],
        },
        delivery_recheck: Recheck {
            argv: vec!["qualitygate".into(), "check".into(), "--worktree".into()],
        },
    });
    let payload: Value = serde_json::from_str(
        &crate::domain::feedback::render(&source, artifact(), 32768, None).unwrap(),
    )
    .unwrap();
    assert_eq!(payload["delivery_ready"], true);
    assert_eq!(payload["task"]["id"]["truncated"], true);
    let sealed = DecisionEnvelope::from_feedback(&source, payload.clone()).unwrap();
    for (pointer, value) in [
        ("/task/id/text", json!("other")),
        ("/delivery_ready", json!(false)),
        ("/recheck/argv/1", json!("different")),
        ("/delivery_recheck/argv", json!(["qualitygate", "check"])),
    ] {
        let mut changed = payload.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        assert!(
            DecisionEnvelope::from_feedback(&source, changed).is_err(),
            "{pointer}"
        );
    }
    for (pointer, value) in [
        ("/scope", json!("path")),
        ("/profile", json!("quick")),
        ("/task/id", Value::Null),
        ("/delivery_ready", json!("yes")),
    ] {
        let mut changed = sealed.clone();
        *changed.payload.pointer_mut(pointer).unwrap() = value;
        rejects_rebound(changed, "Feedback task readiness");
    }
    for (pointer, value) in [
        (
            "/recheck/report_pointer",
            json!("/context/delivery_recheck"),
        ),
        ("/recheck/omitted", json!(true)),
        ("/recheck/argv", json!(["", "check"])),
        ("/delivery_recheck/argv/1", json!(2)),
        ("/delivery_recheck/omitted", Value::Null),
    ] {
        let mut changed = sealed.clone();
        *changed.payload.pointer_mut(pointer).unwrap() = value;
        rejects_rebound(changed, "Feedback replay");
    }
    let mut changed = sealed;
    changed.payload["truncated"] = json!(false);
    changed.payload["recheck"]["omitted"] = json!(true);
    changed.payload["recheck"]["argv"] = Value::Null;
    rejects_rebound(changed, "Feedback replay");
    source.selection = Some(ScopeEvidence::default());
    let mut blocked =
        DecisionEnvelope::from_feedback_with_eligibility(&source, feedback(&source), true).unwrap();
    assert_eq!(blocked.payload["delivery_ready"], false);
    blocked.payload["delivery_ready"] = json!(true);
    rejects_rebound(blocked, "Feedback task readiness");
}

#[test]
fn feedback_rejects_inconsistent_sources_invalid_artifacts_and_rebound_counts() {
    let mut source = report_with_findings(1);
    source.context = Some(crate::domain::ReportContext {
        report_path: artifact().path,
        recheck: Recheck::default(),
        delivery_recheck: Recheck::default(),
    });
    let mut payload = feedback(&source);
    payload["findings"] = json!({"items":[],"omitted":1,"total":1,"filtered":0});
    payload["truncated"] = json!(true);
    let original = DecisionEnvelope::from_feedback(&source, payload.clone()).unwrap();
    for (pointer, replacement) in [
        ("/scope", json!("path")),
        ("/profile", json!("quick")),
        ("/full_report/path", json!("another-report.json")),
        (
            "/snapshot/content_digest",
            json!(digest(b"another content")),
        ),
        ("/policy/changes", json!(1)),
        ("/policy/rules_digest", json!(digest(b"another rule set"))),
        ("/findings/total", json!(0)),
        ("/acceptance/total", json!(1)),
        ("/blockers/total", json!(1)),
    ] {
        let mut changed = payload.clone();
        *changed.pointer_mut(pointer).unwrap() = replacement;
        assert!(
            DecisionEnvelope::from_feedback(&source, changed).is_err(),
            "{pointer}"
        );
    }
    for key in ["config_digest", "task_contract_digest", "trust"] {
        let mut changed = original.clone();
        changed.payload["policy"][key] = json!(digest(b"another policy"));
        rejects_rebound(changed, "Feedback payload conflicts");
    }
    for (key, value) in [
        ("total", json!(2)),
        ("items", json!(null)),
        ("filtered", json!(u64::MAX)),
        ("filtered", json!(null)),
    ] {
        let mut changed = original.clone();
        changed.payload["findings"][key] = value;
        rejects_rebound(changed, "Feedback inventory total");
    }
    for item in ["unknown", "findings", "verification_shapes"] {
        let mut changed = original.clone();
        changed.execution.omissions.push(item.into());
        changed
            .verification
            .verified_shapes
            .push("still here".into());
        rejects_rebound(changed, "Feedback omission inventory");
    }
    let mut changed = original;
    changed.payload["truncated"] = json!(false);
    rejects_rebound(changed, "Feedback truncation conflicts");
    let mut invalid = artifact();
    invalid.digest = "bad".into();
    source.checks[0].execution.artifacts.push(invalid);
    assert!(
        DecisionEnvelope::from_feedback(&source, payload)
            .unwrap_err()
            .to_string()
            .contains("evidence reference")
    );
}

#[test]
fn sealed_identity_keeps_the_original_empty_id_wire_format() {
    let source = report_with_findings(2);
    for include_eligibility in [false, true] {
        let envelope =
            DecisionEnvelope::from_check_with_eligibility(&source, include_eligibility).unwrap();
        let mut empty_id = envelope.clone();
        empty_id.decision_id.clear();
        let expected = digest(&serde_json::to_vec(&empty_id).unwrap());
        assert_eq!(envelope.decision_id, expected);
        let parsed =
            DecisionEnvelope::parse(&serde_json::to_vec_pretty(&envelope).unwrap()).unwrap();
        assert_eq!(parsed.decision_id, expected);
        parsed.validate().unwrap();
    }
}

#[test]
fn eligible_task_checks_require_a_bound_delivery_selection_and_no_pending_checks() {
    use crate::domain::{
        DeliveryReason,
        check_scope::{CheckScope, ScopeEvidence},
    };
    let mut source = report();
    source.scope = "task".into();
    assert_eq!(
        source.delivery_eligibility().reason,
        DeliveryReason::DeliveryScopeRequired
    );
    source.selection = Some(ScopeEvidence::default());
    assert_eq!(
        source.delivery_eligibility().reason,
        DeliveryReason::DeliveryScopeRequired
    );
    source.selection.as_mut().unwrap().mode = CheckScope::Delivery;
    assert!(source.delivery_eligibility().eligible);
    source.plan.pending_delivery_checks.push("test".into());
    let mut envelope = DecisionEnvelope::from_check_with_eligibility(&source, true).unwrap();
    assert_eq!(
        envelope.delivery_eligibility.unwrap().reason,
        DeliveryReason::PendingChecks
    );
    envelope.delivery_eligibility.as_mut().unwrap().eligible = true;
    rejects_rebound(envelope, "Delivery eligibility conflicts");
    source.gate.complete = false;
    source.gate.decision = Decision::Incomplete;
    assert_eq!(
        source.delivery_eligibility().reason,
        DeliveryReason::Incomplete
    );
    let mut envelope = DecisionEnvelope::from_check_with_eligibility(&source, true).unwrap();
    envelope.delivery_eligibility = None;
    rejects_rebound(envelope, "Delivery eligibility conflicts");
}

#[test]
fn feedback_eligibility_rejects_rebound_scope_and_pending_conflicts() {
    use crate::domain::check_scope::{CheckScope, ScopeEvidence};
    let mut source = report();
    source.selection = Some(ScopeEvidence {
        mode: CheckScope::Delivery,
        ..ScopeEvidence::default()
    });
    let mut payload = feedback(&source);
    payload["profile"] = json!("full");
    payload["scope"] = json!("delivery");
    payload["pending_delivery_checks"]["total"] = json!(0);
    let envelope =
        DecisionEnvelope::from_feedback_with_eligibility(&source, payload, true).unwrap();
    for (key, value) in [
        ("scope", json!("path")),
        ("profile", json!("quick")),
        ("pending_delivery_checks", json!({"total": 1})),
    ] {
        let mut altered = envelope.clone();
        altered.payload[key] = value;
        rejects_rebound(altered, "Delivery eligibility conflicts");
    }
    let mut missing = serde_json::to_value(&envelope).unwrap();
    missing["delivery_eligibility"]
        .as_object_mut()
        .unwrap()
        .remove("selection_mode");
    assert!(serde_json::from_value::<DecisionEnvelope>(missing).is_err());
}
