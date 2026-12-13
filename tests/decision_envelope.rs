mod common;
#[path = "common/repository.rs"]
mod core_repository;

use common::{cli, fixture, report};
use qualitygate::domain::decision_envelope::{CommandKind, DecisionEnvelope};
#[cfg(unix)]
use qualitygate::domain::{ExecutionStatus, Report};
use serde_json::{Value, json};
#[cfg(unix)]
use sha2::{Digest, Sha256};
#[cfg(unix)]
use std::fs;

fn exported(root: &std::path::Path, name: &str) -> Value {
    report(&cli(root, &["schema", name, "--format", "json"]), 0)
}

#[test]
fn delivery_eligibility_is_opt_in_and_matches_the_exporter() {
    let repository = fixture();
    let root = repository.path();
    std::fs::write(root.join("qualitygate.yaml"), "schema_version: 1\nrules: {line-ending: {}}\nprofiles: {quick: {include: [line-ending]}, full: {include: [line-ending]}}\n").unwrap();
    std::fs::write(root.join("hello.txt"), "changed\n").unwrap();
    let validator = jsonschema::draft202012::options()
        .build(&exported(root, "decision"))
        .unwrap();
    let default = report(&cli(root, &["check", "--envelope", "--format", "json"]), 0);
    assert_eq!(default["protocol_version"], "1.1.0");
    assert!(default.get("delivery_eligibility").is_none());
    let packages = tempfile::tempdir().unwrap();
    let destination = packages.path().to_str().unwrap();
    for (selector, reason) in [
        (vec![], "eligible"),
        (vec!["--profile", "quick"], "full_profile_required"),
        (vec!["--path", "hello.txt"], "delivery_scope_required"),
        (
            vec!["--worktree", "--path", "hello.txt"],
            "delivery_scope_required",
        ),
    ] {
        for feedback in [false, true] {
            let mut args = vec![
                "check",
                "--envelope",
                "--delivery-eligibility",
                "--format",
                "json",
            ];
            args.extend(&selector);
            if feedback {
                args.push("--feedback");
            }
            let envelope = report(&cli(root, &args), 0);
            assert!(validator.is_valid(&envelope));
            DecisionEnvelope::parse(&serde_json::to_vec(&envelope).unwrap()).unwrap();
            assert_eq!(envelope["protocol_version"], "1.2.0");
            assert_eq!(envelope["gate"]["route"], "accept");
            assert_eq!(
                envelope["delivery_eligibility"],
                json!({
                    "eligible": reason == "eligible", "reason": reason, "selection_mode":"delivery"
                })
            );
            if reason == "eligible" {
                for (pointer, value) in [
                    ("/delivery_eligibility/selection_mode", json!("repository")),
                    ("/payload/profile", json!("quick")),
                    ("/payload/scope", json!("path")),
                    ("/payload/gate/decision", json!("fail")),
                    ("/gate/outcome", json!("fail")),
                    ("/gate/pending_check_count", json!(1)),
                ] {
                    let mut conflict = envelope.clone();
                    *conflict.pointer_mut(pointer).unwrap() = value;
                    assert!(!validator.is_valid(&conflict), "{pointer}");
                }
            }
            let mut downgraded = envelope;
            downgraded["protocol_version"] = json!("1.1.0");
            assert!(!validator.is_valid(&downgraded));
        }
        let mut args = vec![
            "check",
            "--format",
            "json",
            "--export-delivery",
            destination,
        ];
        args.extend(selector);
        let export = report(&cli(root, &args), if reason == "eligible" { 0 } else { 2 });
        assert_eq!(
            export["delivery"]["artifact"]["path"].is_string(),
            reason == "eligible"
        );
    }
    std::fs::write(root.join("task.yaml"), "schema_version: 1\ntask_id: delivery\nacceptance:\n  - id: behavior\n    description: Run configured check\n    verification: {kind: command, check_id: behavior, argv: [git, --version]}\n").unwrap();
    let task = report(
        &cli(
            root,
            &[
                "check",
                "--task",
                "task.yaml",
                "--envelope",
                "--delivery-eligibility",
                "--feedback",
                "--format",
                "json",
            ],
        ),
        0,
    );
    assert_eq!(task["payload"]["scope"], "task");
    assert_eq!(task["payload"]["delivery_ready"], true);
    assert_eq!(task["delivery_eligibility"]["eligible"], true);
    let task_export = report(
        &cli(
            root,
            &[
                "check",
                "--task",
                "task.yaml",
                "--export-delivery",
                destination,
                "--format",
                "json",
            ],
        ),
        0,
    );
    assert!(task_export["delivery"]["artifact"]["path"].is_string());
    std::fs::write(root.join("hello.txt"), "changed\r\n").unwrap();
    let args = [
        "check",
        "--envelope",
        "--delivery-eligibility",
        "--format",
        "json",
    ];
    let failed = report(&cli(root, &args), 1);
    assert_eq!(
        failed["delivery_eligibility"]["reason"],
        "blocking_findings"
    );
    let export = report(
        &cli(
            root,
            &[
                "check",
                "--format",
                "json",
                "--export-delivery",
                destination,
            ],
        ),
        1,
    );
    assert!(export["delivery"].is_null());
    let early = report(
        &cli(root, &[&args[..], &["--base", "no-such-revision"]].concat()),
        2,
    );
    assert!(early.get("delivery_eligibility").is_none());
    assert_eq!(early["gate"]["decision"], "incomplete");
    assert!(
        !cli(
            root,
            &["check", "--delivery-eligibility", "--format", "json"]
        )
        .status
        .success()
    );
}

#[test]
fn check_and_feedback_envelopes_bind_scope_on_every_platform() {
    let repository = fixture();
    let root = repository.path();
    std::fs::write(root.join("hello.txt"), "changed\r\n").unwrap();
    for exclude in [vec![], vec!["legacy/**"]] {
        std::fs::write(
            root.join("qualitygate.yaml"),
            json!({"schema_version":1,"exclude":exclude,"rules":{"line-ending":{}}}).to_string(),
        )
        .unwrap();
        for scope in ["delivery", "repository"] {
            for feedback in [false, true] {
                let mut args = vec!["--envelope"];
                if feedback {
                    args.push("--feedback");
                }
                let output = if scope == "repository" {
                    core_repository::check(root, &args)
                } else {
                    let mut command = vec!["check", "--format", "json"];
                    command.extend(args);
                    cli(root, &command)
                };
                let value = report(&output, 1);
                if feedback {
                    assert_eq!(
                        value["payload"]["recheck"]["omitted"],
                        scope == "repository"
                    );
                    if scope == "repository" {
                        assert!(value["payload"]["recheck"]["argv"].is_null());
                    }
                    assert_eq!(value["payload"]["delivery_recheck"]["omitted"], false);
                    assert!(
                        !value["payload"]["delivery_recheck"]["argv"]
                            .as_array()
                            .unwrap()
                            .is_empty()
                    );
                }
                let envelope =
                    DecisionEnvelope::parse(&serde_json::to_vec(&value).unwrap()).unwrap();
                let snapshot = &value["payload"]["snapshot"];
                let expected = snapshot["verification_digest"]
                    .as_str()
                    .or(snapshot["content_digest"].as_str())
                    .unwrap();
                assert_eq!(envelope.subject.snapshot_digest.as_deref(), Some(expected));
                if snapshot["verification_digest"].is_string() {
                    let mut rebound = envelope;
                    rebound.subject.snapshot_digest =
                        Some(snapshot["content_digest"].as_str().unwrap().into());
                    rebound.decision_id.clear();
                    rebound.decision_id =
                        qualitygate::snapshot::digest(&serde_json::to_vec(&rebound).unwrap());
                    assert!(
                        DecisionEnvelope::parse(&serde_json::to_vec(&rebound).unwrap()).is_err()
                    );
                }
            }
        }
    }
}

#[test]
fn repository_path_filters_bind_distinct_check_and_feedback_evidence() {
    let repository = fixture();
    let root = repository.path();
    std::fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrules:\n  line-ending: {}\n",
    )
    .unwrap();
    std::fs::write(root.join("hello.txt"), "changed\r\n").unwrap();
    std::fs::write(root.join("other.txt"), "clean\n").unwrap();
    for feedback in [false, true] {
        let mut digests = Vec::new();
        let mut contents = Vec::new();
        for (path, code) in [(None, 1), (Some("hello.txt"), 1), (Some("other.txt"), 0)] {
            let mut args = vec!["--envelope"];
            if let Some(path) = path {
                args.extend(["--path", path]);
            }
            if feedback {
                args.push("--feedback");
            }
            let value = report(&core_repository::check(root, &args), code);
            let envelope = DecisionEnvelope::parse(&serde_json::to_vec(&value).unwrap()).unwrap();
            let snapshot = &value["payload"]["snapshot"];
            // Even unfiltered repository checks bind the default resource policy.
            assert!(snapshot["verification_digest"].is_string());
            assert_eq!(
                value["subject"]["snapshot_digest"],
                snapshot["verification_digest"]
            );
            let mut rebound = envelope.clone();
            rebound.subject.snapshot_digest =
                Some(snapshot["content_digest"].as_str().unwrap().into());
            rebound.decision_id.clear();
            rebound.decision_id =
                qualitygate::snapshot::digest(&serde_json::to_vec(&rebound).unwrap());
            assert!(DecisionEnvelope::parse(&serde_json::to_vec(&rebound).unwrap()).is_err());
            digests.push(envelope.subject.snapshot_digest.unwrap());
            contents.push(snapshot["content_digest"].clone());
        }
        assert!(contents.windows(2).all(|pair| pair[0] == pair[1]));
        assert_eq!(
            digests
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            3
        );
    }
}

#[test]
fn metadata_envelopes_reject_malformed_evidence_and_identity_fields() {
    let transition = DecisionEnvelope::from_metadata(
        CommandKind::PolicyTransition,
        json!({"policy_digest":format!("sha256:{}", "1".repeat(64)),"status":"candidate"}),
        0,
    )
    .unwrap();
    assert_eq!(transition.gate.outcome, qualitygate::domain::Decision::Pass);
    DecisionEnvelope::parse(&serde_json::to_vec(&transition).unwrap()).unwrap();
    let incomplete =
        DecisionEnvelope::from_metadata(CommandKind::Pilot, json!({"issues":["missing"]}), 2)
            .unwrap();
    assert_eq!(
        incomplete.gate.outcome,
        qualitygate::domain::Decision::Incomplete
    );
    assert!(!incomplete.execution.complete);
    assert!(
        DecisionEnvelope::from_metadata(
            CommandKind::Pilot,
            json!({"artifacts":[{"path":"report.json","digest":"bad","bytes":2}]}),
            0,
        )
        .is_err()
    );
    assert!(
        DecisionEnvelope::from_metadata(
            CommandKind::PolicyTransition,
            json!({"policy_digest":17}),
            0,
        )
        .is_err()
    );
}

#[test]
fn decision_schema_and_discriminants_reject_unknown_versions_variants_and_partial_states() {
    let repository = fixture();
    let root = repository.path();
    let schema = exported(root, "decision");
    assert_eq!(schema["$id"], "urn:qualitygate:decision:1");
    let validator = jsonschema::draft202012::options().build(&schema).unwrap();
    let selected = report(
        &cli(
            root,
            &[
                "selfcheck",
                "--fixture",
                "minimal",
                "--rule",
                "no-emoji",
                "--envelope",
                "--format",
                "json",
            ],
        ),
        0,
    );
    assert_eq!(selected["command_kind"], "selfcheck");
    assert_eq!(selected["gate"]["outcome"], "pass");
    assert!(validator.is_valid(&selected));
    DecisionEnvelope::parse(&serde_json::to_vec(&selected).unwrap()).unwrap();
    for (pointer, replacement) in [
        ("/protocol_version", json!("2.0.0")),
        ("/command_kind", json!("unknown")),
        ("/gate/outcome", json!("incomplete")),
        ("/execution/complete", json!(false)),
        ("/subject/source_digest", json!("sha256:unbound")),
        ("/gate/warning_count", json!(1)),
        ("/payload/decision", json!("incomplete")),
        (
            "/decision_id",
            json!("sha256:0000000000000000000000000000000000000000000000000000000000000000"),
        ),
    ] {
        let mut corrupted = selected.clone();
        *corrupted.pointer_mut(pointer).unwrap() = replacement;
        assert!(
            DecisionEnvelope::parse(&serde_json::to_vec(&corrupted).unwrap()).is_err(),
            "{pointer}"
        );
    }
    let mut unknown = selected.clone();
    unknown["new_required_field"] = json!(true);
    assert!(!validator.is_valid(&unknown));
    assert!(DecisionEnvelope::parse(&serde_json::to_vec(&unknown).unwrap()).is_err());
}

#[test]
#[cfg(unix)]
fn check_and_rule_validation_envelopes_bind_outcomes_without_losing_warnings_or_gaps() {
    let repository = fixture();
    let root = repository.path();
    fs::write(root.join("qualitygate.yaml"), "schema_version: 1\nchecks:\n  - {id: first, argv: [sh, -c, 'exit 0'], severity: warning}\n  - {id: second, argv: [sh, -c, 'exit 1']}\n").unwrap();
    let check = report(
        &cli(
            root,
            &["check", "--worktree", "--envelope", "--format", "json"],
        ),
        1,
    );
    assert_eq!(check["command_kind"], "check");
    assert_eq!(check["gate"]["outcome"], "fail");
    assert_eq!(check["gate"]["route"], "block");
    assert_eq!(check["payload"]["gate"]["decision"], "fail");
    assert_eq!(
        check["subject"]["snapshot_digest"],
        check["payload"]["snapshot"]["verification_digest"]
    );
    DecisionEnvelope::parse(&serde_json::to_vec(&check).unwrap()).unwrap();
    let mut rebound: DecisionEnvelope = serde_json::from_value(check.clone()).unwrap();
    rebound.policy.evaluator_digest = Some(format!("sha256:{}", "0".repeat(64)));
    rebound.decision_id.clear();
    rebound.decision_id = format!(
        "sha256:{:x}",
        Sha256::digest(serde_json::to_vec(&rebound).unwrap())
    );
    assert!(DecisionEnvelope::parse(&serde_json::to_vec(&rebound).unwrap()).is_err());
    let validation = report(
        &cli(
            root,
            &["rules", "validate", "--envelope", "--format", "json"],
        ),
        2,
    );
    assert_eq!(validation["command_kind"], "rule_validation");
    assert_eq!(validation["gate"]["outcome"], "incomplete");
    assert_eq!(validation["gate"]["execution_gap_count"], 1);
    DecisionEnvelope::parse(&serde_json::to_vec(&validation).unwrap()).unwrap();
}

#[test]
#[cfg(unix)]
fn exported_feedback_schema_accepts_bounded_existing_feedback() {
    let repository = fixture();
    let root = repository.path();
    let schema = exported(root, "feedback");
    let validator = jsonschema::draft202012::options().build(&schema).unwrap();
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nchecks:\n  - {id: build, argv: [sh, -c, 'exit 0']}\n",
    )
    .unwrap();
    let feedback = report(&cli(root, &["check", "--feedback", "--format", "json"]), 0);
    assert!(validator.is_valid(&feedback));
    for (pointer, value) in [
        ("/delivery_ready", json!(true)),
        ("/task/report_pointer", json!("/other")),
        ("/recheck/omitted", json!(true)),
        ("/recheck/argv", json!([])),
        ("/recheck/argv", json!(["", "check"])),
        ("/recheck/argv", json!(["qualitygate", 5])),
        (
            "/delivery_recheck/report_pointer",
            json!("/context/recheck"),
        ),
    ] {
        let mut altered = feedback.clone();
        *altered.pointer_mut(pointer).unwrap() = value;
        assert!(!validator.is_valid(&altered), "{pointer}");
    }
    let mut omitted = feedback.clone();
    omitted["delivery_recheck"]["argv"] = Value::Null;
    omitted["delivery_recheck"]["omitted"] = json!(true);
    omitted["truncated"] = json!(false);
    assert!(!validator.is_valid(&omitted));
    omitted["truncated"] = json!(true);
    assert!(validator.is_valid(&omitted));
    let mut unknown = feedback.clone();
    unknown["unknown_required_feature"] = json!(true);
    assert!(!validator.is_valid(&unknown));
    let mut false_pass = feedback.clone();
    false_pass["gate"]["complete"] = json!(false);
    assert!(!validator.is_valid(&false_pass));
    let wrapped = cli(
        root,
        &[
            "check",
            "--feedback",
            "--feedback-max-bytes",
            "8192",
            "--envelope",
            "--format",
            "json",
        ],
    );
    assert_eq!(
        wrapped.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&wrapped.stdout)
    );
    assert!(wrapped.stdout.len() <= 8192);
    let envelope: Value = serde_json::from_slice(&wrapped.stdout).unwrap();
    assert_eq!(envelope["command_kind"], "feedback");
    assert_eq!(
        envelope["evidence_refs"][0]["digest"],
        envelope["payload"]["full_report"]["digest"]
    );
    DecisionEnvelope::parse(&wrapped.stdout).unwrap();
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nchecks:\n  - {id: missing, argv: [qualitygate-missing-producer]}\n",
    )
    .unwrap();
    let incomplete = report(
        &cli(
            root,
            &["check", "--feedback", "--envelope", "--format", "json"],
        ),
        2,
    );
    assert_eq!(incomplete["execution"]["complete"], false);
    assert_eq!(incomplete["gate"]["outcome"], "incomplete");
    assert_eq!(incomplete["gate"]["route"], "inspect_gap");
    assert!(validator.is_valid(&incomplete["payload"]));
}

#[test]
#[cfg(unix)]
fn optional_execution_gap_requires_review_even_when_gate_passes() {
    let repository = fixture();
    let root = repository.path();
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nchecks:\n  - {id: passing, argv: [sh, -c, 'exit 0']}\n",
    )
    .unwrap();
    let value = report(&cli(root, &["check", "--worktree", "--format", "json"]), 0);
    let mut checked: Report = serde_json::from_value(value).unwrap();
    checked.checks[0].required = false;
    checked.checks[0].execution.status = ExecutionStatus::ToolError;
    checked.checks[0].verdict = None;
    let envelope = DecisionEnvelope::from_check(&checked).unwrap();
    assert_eq!(envelope.gate.execution_gap_count, 1);
    assert_eq!(
        envelope.gate.route,
        qualitygate::domain::decision_envelope::Route::Review
    );
    DecisionEnvelope::parse(&serde_json::to_vec(&envelope).unwrap()).unwrap();
}
