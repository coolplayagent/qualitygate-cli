use super::*;
use crate::{
    domain::{Severity, Verdict},
    report_evidence::report::diagnostic,
};

fn finding(fix: &str) -> Diagnostic {
    diagnostic(
        "rule",
        Some("source.rs"),
        None,
        "Repair this finding".into(),
        serde_json::json!({"text":"\"quoted\"\n界\u{0}"}),
        fix,
        "finding",
    )
}
fn result() -> CheckResult {
    CheckResult::pending("rule", true, Severity::Error)
}

#[test]
fn literal_guidance_matches_compact_json_at_the_byte_boundary() {
    let text = rule_guidance::Diagnostic {
        message: "Check \"界\"\0\\".into(),
        fix: "Repair\n\t💡".into(),
    };
    let mut first = finding(&text.fix);
    first.message.clone_from(&text.message);
    let mut next = first.clone();
    next.file = Some("目录/\"changed\".rs".into());
    next.range = Some(crate::domain::Range {
        start_line: 10,
        end_line: 120,
    });
    next.severity = Some(Severity::Warning);
    next.evidence = serde_json::json!({"nested":[1, null, "a\nb"]});
    next.recheck.argv = vec!["check".into(), "--path".into(), "a\\b".into()];
    // Either field can change its escaped size while keeping its UTF-8 length.
    let mut other_message = next.clone();
    other_message.message = "x".repeat(text.message.len());
    let mut other_fix = next.clone();
    other_fix.fix = "\\".repeat(text.fix.len());
    for row in [next, other_message, other_fix] {
        let expected = serde_json::to_vec(&[&first, &row]).unwrap();
        for limit in [expected.len(), expected.len() - 1] {
            let mut output = BuiltinResult::new(result());
            output.prepare_literal(&text).unwrap();
            output.budget.get_mut().unwrap().max_bytes = limit;
            output.push(first.clone()).unwrap();
            let mut batch = Vec::new();
            let reserved = output.push_buffered(&mut batch, row.clone());
            output.diagnostics.extend(batch);
            let actual = serde_json::to_vec(&output.diagnostics).unwrap();
            let budget = output.budget.get_mut().unwrap();
            assert_eq!(budget.bytes, actual.len());
            if limit == expected.len() {
                reserved.unwrap();
                assert_eq!(budget.count, 2);
                assert_eq!(actual, expected);
                assert!(!output.finish().metadata.contains_key("diagnostic_output"));
            } else {
                assert!(
                    reserved
                        .unwrap_err()
                        .to_string()
                        .contains("serialized JSON bytes")
                );
                assert_eq!(budget.count, 1);
                assert_eq!(actual, serde_json::to_vec(&[&first]).unwrap());
                let summary = &output.finish().metadata["diagnostic_output"];
                assert_eq!(summary["complete"], false);
                assert_eq!(summary["retained"], 1);
            }
        }
    }
}

#[test]
fn parallel_literal_reservations_share_one_budget() {
    let mut output = BuiltinResult::new(result());
    let mut text = rule_guidance::Diagnostic {
        message: "x".repeat(rule_guidance::MAX_TEXT_BYTES + 1),
        fix: "\\".repeat(rule_guidance::MAX_TEXT_BYTES),
    };
    assert!(output.prepare_literal(&text).is_err());
    text.message.pop();
    output.prepare_literal(&text).unwrap();
    let mut row = finding(&text.fix);
    row.message = text.message;
    let expected = serde_json::to_vec(&[&row, &row, &row]).unwrap();
    output.budget.get_mut().unwrap().max_bytes = expected.len();
    let retained = std::thread::scope(|scope| {
        let workers = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    let mut batch = Vec::new();
                    let reserved = output.push_buffered(&mut batch, row.clone());
                    assert_eq!(batch.len(), usize::from(reserved.is_ok()));
                    batch
                })
            })
            .collect::<Vec<_>>();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    output.diagnostics.extend(retained);
    let result = output.finish();
    assert_eq!(serde_json::to_vec(&result.diagnostics).unwrap(), expected);
    assert_eq!(result.metadata["diagnostic_output"]["retained"], 3);
    assert_eq!(result.metadata["diagnostic_output"]["complete"], false);
}

#[test]
fn builtin_workers_reject_expired_deadlines_before_retaining_findings() {
    let mut output = BuiltinResult::new(result());
    output.expire_deadline();
    assert!(output.check_deadline().is_err());
    assert!(output.push(finding("repair")).is_err());
    let mut buffered = Vec::new();
    assert!(
        output
            .push_buffered(&mut buffered, finding("repair"))
            .is_err()
    );
    assert!(buffered.is_empty());
    assert!(output.finish().diagnostics.is_empty());
}

#[test]
fn diagnostic_bytes_include_json_escaping_and_failed_reservations_are_atomic() {
    let first = finding("repair\n\"界\"");
    let exact = serde_json::to_vec(&vec![&first, &first]).unwrap().len();
    let mut budget = Budget {
        max_bytes: exact,
        ..Budget::default()
    };
    let mut result = result();
    budget.push(&mut result, first.clone()).unwrap();
    budget.push(&mut result, first.clone()).unwrap();
    assert_eq!(budget.bytes, exact);
    assert!(
        budget
            .push(&mut result, first)
            .unwrap_err()
            .to_string()
            .contains("serialized JSON bytes")
    );
    assert_eq!((budget.count, budget.bytes), (2, exact));
    assert_eq!(result.diagnostics.len(), 2);
    assert_eq!(result.metadata["diagnostic_output"]["complete"], false);
    assert_eq!(
        serde_json::to_vec(&result.diagnostics).unwrap().len(),
        exact
    );
}

#[test]
fn report_batches_account_for_existing_rows_separators_and_cutoffs() {
    let record = finding("prior");
    let limit = serde_json::to_vec(&vec![&record, &record]).unwrap().len();
    let mut meter = ReportBudget(Budget {
        max_bytes: limit,
        ..Budget::default()
    });
    let mut original = result();
    original.diagnostics.push(record.clone());
    meter.charge_batch(&mut original).unwrap();
    let mut additions = result();
    additions.diagnostics.extend([record.clone(), record]);
    assert!(meter.charge_batch(&mut additions).is_err());
    assert_eq!(additions.diagnostics.len(), 1);
    assert!(meter.exhausted());
    original.diagnostics.extend(additions.diagnostics);
    meter.mark_incomplete(&mut original);
    assert_eq!(original.metadata["diagnostic_output"]["retained"], 2);
    assert_eq!(
        serde_json::to_vec(&original.diagnostics).unwrap().len(),
        limit
    );
}

#[test]
fn count_exhaustion_retains_findings_without_claiming_a_complete_omission_count() {
    let mut budget = Budget {
        max_count: 1,
        ..Budget::default()
    };
    let mut result = result();
    budget.push(&mut result, finding("repair")).unwrap();
    assert!(
        budget
            .push(&mut result, finding("repair"))
            .unwrap_err()
            .to_string()
            .contains("records")
    );
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(
        result.metadata["diagnostic_output"]["omitted_count_known"],
        false
    );
}

#[test]
fn recheck_expansion_is_bounded_and_preserves_prior_execution_failure() {
    let argv = vec!["qualitygate".into(), "--root".into(), "r".repeat(500)];
    let mut first = finding("repair");
    first.recheck.argv = argv.clone();
    let exact = serde_json::to_vec(&vec![first]).unwrap().len();
    for timed_out in [false, true] {
        let mut result = result();
        result.diagnostics = vec![finding("repair"), finding("repair")];
        result.complete();
        assert_eq!(result.verdict, Some(Verdict::Fail));
        if timed_out {
            result.block(ExecutionStatus::TimedOut, "original timeout");
        }
        attach(
            &mut result,
            &argv,
            Budget {
                max_bytes: exact,
                ..Budget::default()
            },
            false,
        );
        assert_eq!(result.diagnostics.len(), 1);
        assert_eq!(result.diagnostics[0].recheck.argv, argv);
        assert_eq!(
            serde_json::to_vec(&result.diagnostics).unwrap().len(),
            exact
        );
        assert!(result.verdict.is_none());
        assert_eq!(
            result.metadata["diagnostic_output"]["phase"],
            "recheck_binding"
        );
        assert_eq!(
            result.execution.status,
            if timed_out {
                ExecutionStatus::TimedOut
            } else {
                ExecutionStatus::Blocked
            }
        );
        if timed_out {
            assert!(
                result
                    .execution
                    .reason
                    .as_ref()
                    .unwrap()
                    .starts_with("original timeout;")
            );
        }
    }
    let mut result = result();
    result.diagnostics.push(finding("repair"));
    result.complete();
    attach_recheck(&mut result, &argv);
    assert_eq!(result.verdict, Some(Verdict::Fail));
    assert!(!result.metadata.contains_key("diagnostic_output"));
}

#[test]
fn a_single_oversized_finding_cannot_enter_the_report() {
    let mut result = result();
    let mut budget = Budget {
        max_bytes: 32,
        ..Budget::default()
    };
    assert!(budget.push(&mut result, finding("repair")).is_err());
    assert!(result.diagnostics.is_empty());
    assert_eq!((budget.count, budget.bytes), (0, 2));
}

#[test]
fn truncation_cannot_turn_an_invalid_skip_into_usable_evidence() {
    let mut result = result();
    result.skip("Original non-applicability explanation");
    result.diagnostics.push(finding("repair"));
    attach(
        &mut result,
        &[],
        Budget {
            max_bytes: 32,
            ..Budget::default()
        },
        false,
    );
    assert!(result.diagnostics.is_empty());
    assert_eq!(result.execution.status, ExecutionStatus::Blocked);
    assert!(result.verdict.is_none());
    assert!(
        result
            .execution
            .reason
            .as_ref()
            .unwrap()
            .starts_with("Original non-applicability explanation;")
    );
    let mut passed = CheckResult::pending("other", true, Severity::Error);
    passed.complete();
    let gate = crate::domain::evaluate(&[result, passed], &["rule".into()], &[]);
    assert_eq!(gate.decision, crate::domain::Decision::Incomplete);
}

#[test]
fn every_project_rule_version_bounds_its_actual_emitted_record_count() {
    use crate::{
        config::{CustomRule, RuleSetting},
        rule_engine::custom_rules,
        snapshot::{File, Identity, Snapshot},
    };
    let snapshot = Snapshot {
        scope_evidence: Default::default(),
        root: "/repo".into(),
        identity: Identity {
            verification_digest: None,
            mode: "worktree".into(),
            base: "base".into(),
            head: "head".into(),
            content_digest: "digest".into(),
            merge_request: None,
        },
        files: (0..=MAX_DIAGNOSTICS)
            .map(|index| {
                (
                    format!("{index}.txt"),
                    File {
                        bytes: b"bad".to_vec(),
                        executable: false,
                    },
                )
            })
            .collect(),
        base_files: Default::default(),
        changes: Default::default(),
        path_filter: None,
        commits: vec![],
    };
    for version in [1, 2, 3] {
        let mut value = serde_json::json!({
            "schema_version":version,"id":"bounded","version":1,
            "source":{"document":"AGENTS.md","section":"Files","content_hash":format!("sha256:{}", "0".repeat(64))},
            "requires_capabilities":["files"],"when":{"entity":"file","change":"all"},
            "then":{"forbid_pattern":"bad"},"fix":"Repair the matching files"
        });
        if version >= 2 {
            value["expression"] = serde_json::json!({"op":"bool","value":true});
        }
        let rule: CustomRule = serde_json::from_value(value).unwrap();
        let result = custom_rules::evaluate(&rule, &RuleSetting::default(), &snapshot);
        assert_eq!(result.execution.status, ExecutionStatus::Blocked);
        assert!(result.verdict.is_none());
        assert_eq!(result.diagnostics.len(), MAX_DIAGNOSTICS);
        assert!(result.execution.reason.unwrap().contains("10000 records"));
    }
}

#[test]
fn atomic_recheck_publishes_only_complete_finding_sets() {
    let mut output = result();
    output.diagnostics = vec![finding("a"), finding("b")];
    let argv = vec!["qualitygate".to_string(), "check".into()];
    attach_atomic_recheck(&mut output, &argv);
    assert!(output.diagnostics.iter().all(|d| d.recheck.argv == argv));
    assert_eq!(output.diagnostics.len(), 2);

    attach(
        &mut output,
        &argv,
        Budget {
            max_count: 1,
            ..Budget::default()
        },
        true,
    );
    assert_eq!(output.execution.status, ExecutionStatus::Blocked);
    assert!(output.diagnostics.is_empty());
    assert_eq!(output.metadata["diagnostic_output"]["retained"], 0);
}

#[test]
fn suppressed_findings_share_the_active_replay_budget() {
    for atomic in [false, true] {
        let mut result = result();
        result.diagnostics.push(finding("one"));
        result.suppressed_diagnostics = Some(vec![finding("two")]);
        result.complete();
        attach(
            &mut result,
            &["replay".into()],
            Budget {
                max_count: 1,
                ..Budget::default()
            },
            atomic,
        );
        assert_eq!(result.execution.status, ExecutionStatus::Blocked);
        assert_eq!(result.diagnostics.len(), usize::from(!atomic));
        assert!(result.suppressed_diagnostics.unwrap().is_empty());
    }
}
