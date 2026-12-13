use super::*;
use crate::domain::*;

fn report() -> Report {
    serde_json::from_value(json!({"schema_version":1,"run_id":"run-test","scope":"task","profile":"full",
        "snapshot":{"mode":"worktree","base":"base","head":"head","content_digest":"snapshot"},
        "policy":{"source":"policy","resolved_commit":"fixed-policy","trust":"caller_supplied_ref",
            "config_digest":"config","rules_digest":"rules","task_contract_digest":"task","changes":[]},
        "plan":{"task_id":"task","required_checks":[],"pending_delivery_checks":[],
            "acceptance":{"behavior":"tests"},"acceptance_descriptions":{"behavior":"Actual behavior"}},
        "gate":{"complete":true,"decision":"pass","blockers":[]},"checks":[],"summary":Summary::default(),
        "context":{"report_path":"/evidence/report.json","recheck":{"argv":["qualitygate","check","--policy-ref","fixed-policy"]},
            "delivery_recheck":{"argv":["qualitygate","check","--profile","full","--policy-ref","fixed-policy"]}}
    })).unwrap()
}

fn artifact() -> Artifact {
    Artifact {
        path: "/evidence/report.json".into(),
        digest: "digest".into(),
        bytes: 42,
    }
}

fn diagnostic(index: usize) -> Diagnostic {
    Diagnostic {
        severity: None,
        id: format!("issue-{index}"),
        fingerprint: "same-fingerprint".into(),
        file: Some("source.rs".into()),
        range: Some(Range {
            start_line: 1,
            end_line: 1,
        }),
        message: "behavior failed".into(),
        evidence: json!({"private_large_report":"do not inline"}),
        fix: "Repair implementation".into(),
        recheck: Recheck::default(),
    }
}

fn decode(report: &Report, bytes: usize, severity: Option<Severity>) -> Value {
    let output = render(report, artifact(), bytes, severity).unwrap();
    assert!(output.len() < bytes);
    serde_json::from_str(&output).unwrap()
}

#[test]
fn findings_gaps_and_pending_delivery_are_independent_and_gate_is_unchanged() {
    let mut report = report();
    let mut failed = CheckResult::pending("tests", true, Severity::Error);
    failed.diagnostics.push(diagnostic(1));
    failed.complete();
    let mut timeout = CheckResult::pending("slow", true, Severity::Warning);
    timeout.diagnostics.push(diagnostic(2));
    timeout.block(ExecutionStatus::TimedOut, "deadline");
    let mut skipped = CheckResult::pending("irrelevant", false, Severity::Info);
    skipped.skip("No matching input");
    skipped.diagnostics.push(diagnostic(3));
    report.checks = vec![failed, timeout, skipped];
    report.gate = evaluate(&report.checks, &[], &[]);
    report.profile = "quick".into();
    report.plan.pending_delivery_checks.push("delivery".into());
    let output = decode(&report, 32768, None);
    assert_eq!(output["gate"]["decision"], "incomplete");
    assert_eq!(output["findings"]["total"], 1);
    assert_eq!(output["execution_gaps"]["total"], 1);
    assert_eq!(
        output["execution_gaps"]["items"][0]["unverified_diagnostics"],
        1
    );
    assert_eq!(
        output["pending_delivery_checks"]["items"][0]["check_id"]["text"],
        "delivery"
    );
    assert_eq!(output["delivery_ready"], false);
    assert_eq!(
        output["findings"]["items"][0]["evidence_pointer"],
        "/checks/0/diagnostics/0/evidence"
    );
    assert_eq!(
        output["findings"]["items"][0]["acceptance_link_known"],
        true
    );
    assert!(!output.to_string().contains("do not inline"));
    assert_eq!(report.checks[1].diagnostics.len(), 1);
    let filtered = decode(&report, 32768, Some(Severity::Info));
    assert_eq!(filtered["gate"], output["gate"]);
    assert_eq!(filtered["findings"]["filtered"], 1);
    assert_eq!(filtered["execution_gaps"]["total"], 1);
}

#[test]
fn confirmed_partial_finding_and_uncovered_input_have_independent_feedback() {
    let mut report = report();
    let mut check = CheckResult::pending("partial", false, Severity::Error);
    check.diagnostics.push(diagnostic(1));
    check.block(ExecutionStatus::Blocked, "missing Java policy");
    check.independent_findings = true;
    report.checks.push(check);
    let output = decode(&report, MIN_BYTES, None);
    assert_eq!(output["findings"]["items"][0]["file"]["text"], "source.rs");
    assert_eq!(
        output["execution_gaps"]["items"][0]["reason"]["text"],
        "missing Java policy"
    );
    assert_eq!(
        output["execution_gaps"]["items"][0]["unverified_diagnostics"],
        0
    );
    let filtered = decode(&report, MIN_BYTES, Some(Severity::Warning));
    assert_eq!(filtered["findings"]["filtered"], 1);
    assert_eq!(filtered["execution_gaps"], output["execution_gaps"]);
}

fn dense_report() -> Report {
    let mut report = report();
    let mut failed = CheckResult::pending("unmapped", true, Severity::Error);
    failed.diagnostics = (0..400).map(diagnostic).collect();
    failed.diagnostics[0].message = "边界🚀".repeat(200);
    failed.complete();
    report.checks.push(failed);
    report.gate = evaluate(&report.checks, &[], &[]);
    report
}

#[test]
fn bounded_output_at_the_maximum_budget_preserves_the_full_inventory_count() {
    let output = decode(&dense_report(), MAX_BYTES, None);
    let findings = &output["findings"];
    assert_eq!(findings["total"], 400);
    assert_eq!(
        findings["items"].as_array().unwrap().len() as u64 + findings["omitted"].as_u64().unwrap(),
        400
    );
}

#[test]
fn bounded_output_retains_member_references_and_reports_utf8_and_inventory_truncation() {
    let mut report = dense_report();
    let output = decode(&report, 32768, None);
    let items = output["findings"]["items"].as_array().unwrap();
    assert!(items.len() > 1 && items.len() < 400);
    assert_eq!(output["findings"]["omitted"], 400 - items.len());
    assert_eq!(items[0]["message"]["truncated"], true);
    assert_eq!(items[0]["acceptance_link_known"], false);
    assert_ne!(items[0]["report_pointer"], items[1]["report_pointer"]);
    assert_eq!(items[0]["fingerprint"], items[1]["fingerprint"]);
    assert_eq!(output["truncated"], true);
    for bytes in [4096, 8192, 65536] {
        decode(&report, bytes, None);
    }
    report.context.as_mut().unwrap().recheck.argv = vec!["unsafe-partial-command".repeat(5000)];
    let output = decode(&report, 4096, None);
    assert!(output["recheck"]["argv"].is_null());
    assert_eq!(output["recheck"]["omitted"], true);
}

#[test]
fn unused_inventory_space_fits_an_exact_size_finding_and_preserves_the_byte_limit() {
    let mut report = report();
    let mut failed = CheckResult::pending("tests", true, Severity::Error);
    failed.diagnostics = vec![diagnostic(0)];
    failed.complete();
    report.checks.push(failed);
    report.gate = evaluate(&report.checks, &[], &[]);
    report.plan.acceptance.clear();
    let mut full_view = decode(&report, MAX_BYTES, None);
    full_view["max_bytes"] = json!(MIN_BYTES);
    let size = serde_json::to_vec(&full_view).unwrap().len() + 1;
    // Grow only the identity; the same finding now exactly fits the real limit.
    report.run_id.push_str(&"x".repeat(MIN_BYTES - size));
    let fits = render(&report, artifact(), MIN_BYTES, None).unwrap();
    assert_eq!(fits.len() + 1, MIN_BYTES);
    let fits: Value = serde_json::from_str(&fits).unwrap();
    assert_eq!(fits["findings"], full_view["findings"]);
    assert_eq!(
        fits["findings"]["items"][0]["fix"]["text"],
        "Repair implementation"
    );

    report.run_id.push('x');
    let over = decode(&report, MIN_BYTES, None);
    assert_eq!(over["findings"]["omitted"], 1);
    assert_eq!(over["findings"]["items"], json!([]));
    assert_eq!(over["gate"], full_view["gate"]);
}

#[test]
fn smaller_later_members_and_checks_survive_an_exhausted_inventory() {
    let mut report = report();
    let mut large = diagnostic(0);
    large.id = "large".repeat(100);
    large.fingerprint = "fingerprint".repeat(100);
    large.message = "边界🚀".repeat(100);
    large.fix = "repair".repeat(100);
    large.file = Some("source".repeat(100));
    let mut small = diagnostic(1);
    small.id = "small-long-check".into();
    small.fingerprint.clear();
    small.message.clear();
    small.fix.clear();
    small.file = None;
    small.range = None;
    let mut long = CheckResult::pending("long-check".repeat(100), true, Severity::Warning);
    long.diagnostics = vec![large, small.clone(), small.clone()];
    long.complete();
    let mut short = CheckResult::pending("tests", true, Severity::Error);
    small.id = "small-short-check".into();
    short.diagnostics.push(small);
    short.complete();
    let mut gap = CheckResult::pending("gap", true, Severity::Warning);
    gap.block(ExecutionStatus::TimedOut, "deadline");
    report.checks = vec![long, short, gap];
    report.gate = evaluate(&report.checks, &[], &[]);

    // Leave room for one long-check member and one shorter check, but not
    // two long-check members. Oversized earlier entries must not end the scan.
    let mut expected = decode(&report, MAX_BYTES, None);
    let members = expected["findings"]["items"].as_array_mut().unwrap();
    members.remove(2);
    members.remove(0);
    expected["findings"]["omitted"] = json!(2);
    expected["max_bytes"] = json!(MIN_BYTES);
    let size = serde_json::to_vec(&expected).unwrap().len() + 1;
    if size < MIN_BYTES {
        report.run_id.push_str(&"x".repeat(MIN_BYTES - size));
    }
    let output = decode(&report, size.max(MIN_BYTES), None);
    let items = output["findings"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{output}");
    assert_eq!(items[0]["id"]["text"], "small-long-check");
    assert_eq!(items[0]["report_pointer"], "/checks/0/diagnostics/1");
    assert_eq!(items[0]["acceptance_link_known"], false);
    assert_eq!(items[1]["id"]["text"], "small-short-check");
    assert_eq!(items[1]["report_pointer"], "/checks/1/diagnostics/0");
    assert_eq!(items[1]["acceptance_link_known"], true);
    assert_eq!(output["findings"]["total"], 4);
    assert_eq!(output["findings"]["omitted"], 2);
    assert_eq!(
        output["execution_gaps"]["items"][0]["check_id"]["text"],
        "gap"
    );
    assert_eq!(output["gate"]["decision"], "incomplete");
}

#[test]
fn unavailable_rechecks_remain_omitted_without_hiding_delivery_commands() {
    for argv in [vec![], vec![String::new()]] {
        let mut report = report();
        report.context.as_mut().unwrap().recheck.argv = argv;
        let output = decode(&report, 32768, None);
        assert!(output["recheck"]["argv"].is_null());
        assert_eq!(output["recheck"]["omitted"], true);
        assert_eq!(output["delivery_recheck"]["omitted"], false);
        assert_eq!(output["delivery_recheck"]["argv"][0], "qualitygate");
    }
}

#[test]
fn unused_bytes_keep_incomplete_reasons_acceptance_and_deferred_replays() {
    let mut report = report();
    report.plan.acceptance.clear();
    let mut gap = CheckResult::pending("orders", true, Severity::Error);
    gap.block(ExecutionStatus::Blocked, "缺少报表🚀".repeat(40));
    report.checks.push(gap);
    report.gate = evaluate(&report.checks, &[], &[]);
    let context = report.context.as_mut().unwrap();
    context.delivery_recheck.argv.push("z".repeat(540));
    let replay = json!(context.delivery_recheck.argv);
    let output = decode(&report, MIN_BYTES, None);
    let reason = &output["execution_gaps"]["items"][0]["reason"];
    assert_eq!(reason["truncated"], true);
    assert!(reason["text"].as_str().unwrap().starts_with("缺少报表🚀"));
    assert_eq!(output["execution_gaps"]["omitted"], 0);
    assert_eq!(output["delivery_recheck"]["argv"], replay);
    assert_eq!(output["truncated"], true);
    assert_eq!(output["gate"]["decision"], "incomplete");

    report.context = None;
    report.checks.clear();
    report.gate = Gate {
        complete: true,
        decision: Decision::Pass,
        blockers: vec![],
    };
    for index in 0..5 {
        let id = format!("criterion-{index}");
        report.plan.acceptance.insert(id.clone(), "tests".into());
        report
            .plan
            .acceptance_descriptions
            .insert(id, "业务".repeat(10));
    }
    let output = decode(&report, MIN_BYTES, None);
    assert_eq!(output["acceptance"]["items"].as_array().unwrap().len(), 5);
    assert_eq!(output["acceptance"]["omitted"], 0);
}

#[test]
fn delivery_replay_is_reinstated_only_when_escaped_bytes_fit() {
    let mut report = report();
    let mut failed = CheckResult::pending("tests", true, Severity::Error);
    failed.diagnostics.push(diagnostic(0));
    failed.complete();
    report.checks.push(failed);
    report.gate = evaluate(&report.checks, &[], &[]);
    let context = report.context.as_mut().unwrap();
    context.delivery_recheck.argv.push("单\"".repeat(130));

    // JSON quoting, multibyte characters, the complete finding and the CLI's
    // newline all count. Grow an argument without changing its escaping cost.
    let original = render(&report, artifact(), MIN_BYTES, None).unwrap();
    let context = report.context.as_mut().unwrap();
    context
        .delivery_recheck
        .argv
        .last_mut()
        .unwrap()
        .push_str(&"x".repeat(MIN_BYTES - original.len() - 1));
    let expected = json!(context.delivery_recheck.argv);
    let exact = render(&report, artifact(), MIN_BYTES, None).unwrap();
    assert_eq!(exact.len() + 1, MIN_BYTES);
    let full: Value = serde_json::from_str(&exact).unwrap();
    assert_eq!(full["delivery_recheck"]["argv"], expected);
    assert_eq!(full["truncated"], false);
    assert_eq!(full["findings"]["omitted"], 0);

    report
        .context
        .as_mut()
        .unwrap()
        .delivery_recheck
        .argv
        .last_mut()
        .unwrap()
        .push('x');
    let over = decode(&report, MIN_BYTES, None);
    assert_eq!(over["truncated"], true);
    assert_eq!(over["delivery_recheck"]["omitted"], true);
    assert!(over["delivery_recheck"]["argv"].is_null());
    assert_eq!(
        over["delivery_recheck"]["report_pointer"],
        "/context/delivery_recheck"
    );
    for key in ["gate", "findings", "recheck", "full_report"] {
        assert_eq!(over[key], full[key]);
    }
}

#[test]
fn exactly_fitting_identity_uses_the_shorter_truncated_flag() {
    let mut report = report();
    report.plan.acceptance.clear();
    report.context = None;
    let minimal = render(&report, artifact(), MIN_BYTES, None).unwrap();
    report
        .run_id
        .push_str(&"x".repeat(MIN_BYTES - minimal.len() - 1));
    let exact = render(&report, artifact(), MIN_BYTES, None).unwrap();
    assert_eq!(exact.len() + 1, MIN_BYTES);
    let value: Value = serde_json::from_str(&exact).unwrap();
    assert_eq!(value["truncated"], true);
    assert_eq!(value["run_id"], report.run_id);
    assert_eq!(value["full_report"]["path"], artifact().path);
    report.run_id.push('x');
    assert!(render(&report, artifact(), MIN_BYTES, None).is_err());
}

#[test]
fn legacy_reports_invalid_states_limits_and_delivery_boundaries_remain_explicit() {
    let mut report = report();
    let output = decode(&report, 32768, None);
    assert_eq!(output["delivery_ready"], true);
    assert_eq!(output["truncated"], false);
    assert_eq!(output["recheck"]["argv"][3], "fixed-policy");
    report.scope = "repository".into();
    report.plan.task_id = None;
    report.context = None;
    let output = decode(&report, 4096, None);
    assert_eq!(output["delivery_ready"], false);
    assert!(output["task"]["id"].is_null());
    assert!(output["recheck"]["argv"].is_null());
    let mut invalid = CheckResult::pending("invalid", true, Severity::Error);
    invalid.execution.status = ExecutionStatus::Completed;
    invalid.diagnostics.push(diagnostic(1));
    report.checks.push(invalid);
    report.gate = evaluate(&report.checks, &[], &[]);
    let output = decode(&report, 4096, None);
    assert_eq!(output["findings"]["total"], 0);
    assert_eq!(output["execution_gaps"]["total"], 1);
    assert!(render(&report, artifact(), 4095, None).is_err());
    assert!(render(&report, artifact(), MAX_BYTES + 1, None).is_err());
    report.run_id = "x".repeat(MAX_BYTES);
    assert!(render(&report, artifact(), 4096, None).is_err());
}
