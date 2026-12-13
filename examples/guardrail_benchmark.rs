//! Repeatable CPU workloads. Keep builds, Git, I/O and test producers out of the samples.
use qualitygate::{
    adapters::reports,
    config::ReportFormat,
    domain::{
        Artifact, CheckResult, Decision, Diagnostic, Recheck, Report, Severity, Summary,
        decision_envelope::DecisionEnvelope,
        digest::sha256,
        evaluate, feedback,
        test_effectiveness::{TestCase, TestOutcome, compare},
    },
};
use serde_json::json;
use std::{fmt::Write, hint::black_box, time::Instant};

fn measure(name: &str, mut work: impl FnMut()) {
    for _ in 0..3 {
        work();
    }
    let mut micros = [0; 31];
    for sample in &mut micros {
        let start = Instant::now();
        work();
        *sample = start.elapsed().as_micros();
    }
    micros.sort_unstable();
    println!("{name} median={}us p95={}us", micros[15], micros[29]);
}

fn junit(groups: usize, cases: usize) -> String {
    let mut xml = format!("<testsuites tests='{cases}'>");
    for i in 0..groups {
        xml.push_str("<testsuite>");
        for j in 0..cases / groups {
            write!(xml, "<testcase classname='Foo{i}' name='test_{j}'/>").unwrap();
        }
        xml.push_str("</testsuite>");
    }
    xml.push_str("</testsuites>");
    xml
}

fn failing_report(count: usize) -> Report {
    let mut report: Report = serde_json::from_value(json!({
        "schema_version":1, "run_id":"fixture", "scope":"delivery", "profile":"full",
        "evaluator_digest":sha256(b"evaluator"),
        "snapshot":{"mode":"worktree","base":"base","head":"head",
            "content_digest":sha256(b"content"),"verification_digest":sha256(b"scope")},
        "policy":{"source":"fixture","trust":"local_candidate","config_digest":sha256(b"policy"),
            "rules_digest":sha256(b"rules"), "task_contract_digest":null, "changes":[]},
        "plan":{"required_checks":[],"pending_delivery_checks":[],"acceptance":{}},
        "gate":{"complete":true,"decision":"pass","blockers":[]},
        "checks":[],"summary":Summary::default()
    }))
    .unwrap();
    for index in 0..count {
        let id = format!("check-{index}");
        report.plan.required_checks.push(id.clone());
        let mut check = CheckResult::pending(&id, true, Severity::Error);
        check.diagnostics.push(Diagnostic {
            severity: None,
            id: id.clone(),
            fingerprint: sha256(id.as_bytes()),
            message: "Expected one order".into(),
            file: Some("src/order.rs".into()),
            range: None,
            evidence: json!({"details":"x".repeat(512)}),
            fix: "Verify repeated requests".into(),
            recheck: Recheck::default(),
        });
        check.complete();
        report.checks.push(check);
    }
    report.summary = Summary::from_checks(&report.checks);
    report.gate = evaluate(&report.checks, &report.plan.required_checks, &[]);
    assert_eq!(report.gate.decision, Decision::Fail);
    report
}

fn check_envelopes(report: &Report) {
    let bytes = serde_json::to_vec_pretty(report).unwrap();
    let artifact = Artifact {
        path: "fixture/report.json".into(),
        digest: sha256(&bytes),
        bytes: bytes.len() as u64,
    };
    let preview = feedback::render(report, artifact.clone(), 32_768, None).unwrap();
    assert!(preview.len() < 32_768);
    let payload: serde_json::Value = serde_json::from_str(&preview).unwrap();
    assert_eq!(payload["findings"]["total"], report.checks.len());
    assert!(!payload["findings"]["items"].as_array().unwrap().is_empty());
    measure("feedback-projection-2k", || {
        let view = feedback::render(black_box(report), artifact.clone(), 32_768, None).unwrap();
        assert_eq!(view.len(), preview.len());
    });
    measure("check-envelope-2k", || {
        let envelope = DecisionEnvelope::from_check(black_box(report)).unwrap();
        assert_eq!(envelope.gate.outcome, Decision::Fail);
        assert_eq!(
            envelope.payload["summary"]["diagnostics_total"],
            report.checks.len()
        );
    });
    measure("feedback-envelope-2k", || {
        let envelope = DecisionEnvelope::from_feedback(black_box(report), payload.clone()).unwrap();
        assert_eq!(envelope.gate.outcome, Decision::Fail);
        assert_eq!(envelope.evidence_refs[0].bytes, bytes.len() as u64);
    });
}

fn main() {
    for (name, groups) in [("flat-30k", 1), ("wide-30k", 30_000)] {
        let xml = junit(groups, 30_000);
        measure(name, || {
            let result = reports::parse(ReportFormat::Junit, black_box(xml.as_bytes())).unwrap();
            let tests = result.tests.unwrap();
            assert_eq!(
                (tests.executed, tests.failures, tests.skipped),
                (30_000, 0, 0)
            );
        });
    }
    paired_cases();
    let mut results = Vec::new();
    let mut required = Vec::new();
    for i in 0..10_000 {
        let mut result = CheckResult::pending(format!("check-{i}"), false, Severity::Error);
        required.push(result.id.clone());
        result.complete();
        results.push(result);
    }
    for (name, plan) in [
        ("gate-10k-required", required.as_slice()),
        ("gate-10k", &[]),
    ] {
        measure(name, || {
            let gate = evaluate(black_box(&results), black_box(plan), &[]);
            assert_eq!(gate.decision, Decision::Pass);
            assert!(gate.complete && gate.blockers.is_empty());
        });
    }
    check_envelopes(&failing_report(2_000));
}

fn paired_cases() {
    let allowed = (0..256)
        .map(|i| format!("Assertion{i}"))
        .collect::<Vec<_>>();
    let current = (0..20_000)
        .map(|i| TestCase {
            file: format!("tests/file_{}.rs", i / 100),
            classname: "Orders".into(),
            name: format!("test_{}", i % 100),
            outcome: TestOutcome::Passed,
        })
        .collect::<Vec<_>>();
    let selected = current.iter().map(|case| case.file.clone()).collect();
    let mut base = current.clone();
    for case in base.iter_mut().step_by(10) {
        case.outcome = TestOutcome::Failure {
            types: vec![allowed[255].clone()],
        };
    }
    base.reverse();
    measure("paired-20k", || {
        let proof = compare(black_box(&current), black_box(&base), &selected, &allowed).unwrap();
        assert_eq!(proof.len(), 200);
        assert!(
            proof
                .iter()
                .all(|file| file.executed == 100 && file.counterexamples == 10)
        );
    });
}

#[test]
fn workloads_preserve_counts_and_decisions() {
    for groups in [1, 8] {
        let xml = junit(groups, 8);
        let result = reports::parse(ReportFormat::Junit, xml.as_bytes()).unwrap();
        assert_eq!(result.tests.unwrap().executed, 8);
    }
    let report = failing_report(3);
    assert_eq!(report.summary.fail, 3);
    assert_eq!(report.gate.blockers.len(), 3);
}
