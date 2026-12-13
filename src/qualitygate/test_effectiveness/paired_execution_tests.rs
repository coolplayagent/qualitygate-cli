use super::*;

fn check(script: &str) -> CommandCheck {
    serde_json::from_value(json!({"id":"effectiveness","kind":"command","argv":["sh","-c",script],
        "timeout_seconds":2,"findings_exit_codes":[1],"tools":[{"id":"fixture","argv":["sh","-c","printf fixture-v1"]}],
        "reports":[{"path":"results.xml","format":"junit","mode":"full"}],
        "test_effectiveness":{"source_paths":["src/**"],"test_paths":["tests/**"],"assertion_failure_types":["AssertionError"]}})).unwrap()
}

fn snapshot(root: &Path, changed_source: bool, changed_test: bool) -> Arc<Snapshot> {
    let mut snapshot = crate::application::test_support::snapshot(root);
    for (path, old, current) in [
        (
            "src/version.txt",
            "old",
            if changed_source { "new" } else { "old" },
        ),
        (
            "tests/behavior.txt",
            "original test",
            if changed_test {
                "new scenario"
            } else {
                "original test"
            },
        ),
    ] {
        snapshot.base_files.insert(
            path.into(),
            snapshot::File {
                bytes: old.as_bytes().into(),
                executable: false,
            },
        );
        snapshot.files.insert(
            path.into(),
            snapshot::File {
                bytes: current.as_bytes().into(),
                executable: false,
            },
        );
        if old != current {
            snapshot.changes.insert(
                path.into(),
                snapshot::Change {
                    kind: "modified".into(),
                    old_path: None,
                    added_lines: [1].into(),
                    removed_lines: [1].into(),
                },
            );
        }
    }
    Arc::new(snapshot)
}

async fn observe(check: &CommandCheck, snapshot: &Arc<Snapshot>, artifacts: &Path) -> CheckResult {
    execute(check, artifacts, snapshot, &[], 1024 * 1024, 1024 * 1024).await
}

#[tokio::test]
async fn unchanged_source_skips_but_missing_changed_tests_is_a_violation() {
    let root = tempfile::tempdir().unwrap();
    let artifacts = tempfile::tempdir().unwrap();
    let command = check("exit 99");
    let skipped = observe(
        &command,
        &snapshot(root.path(), false, true),
        artifacts.path(),
    )
    .await;
    assert_eq!(skipped.verdict, Some(Verdict::Skipped));
    let missing = observe(
        &command,
        &snapshot(root.path(), true, false),
        artifacts.path(),
    )
    .await;
    assert_eq!(missing.execution.status, ExecutionStatus::Completed);
    assert_eq!(missing.verdict, Some(Verdict::Fail));
    assert!(
        missing.diagnostics[0]
            .message
            .contains("no added or content-modified")
    );
    assert!(missing.execution.artifacts.is_empty());
    let mut collision = (*snapshot(root.path(), true, true)).clone();
    collision.files.insert(
        "results.xml".into(),
        snapshot::File {
            bytes: b"input".to_vec(),
            executable: false,
        },
    );
    let blocked = observe(&command, &Arc::new(collision), artifacts.path()).await;
    assert_eq!(blocked.execution.status, ExecutionStatus::Blocked);
    assert!(blocked.execution.reason.unwrap().contains("overwrite"));
    let mut missing = command;
    missing.test_effectiveness = None;
    assert_eq!(
        observe(
            &missing,
            &snapshot(root.path(), true, true),
            artifacts.path()
        )
        .await
        .execution
        .status,
        ExecutionStatus::Blocked
    );
}

#[cfg(unix)]
#[tokio::test]
async fn old_code_counterexample_is_required_and_tool_failure_is_not_a_counterexample() {
    // A bounded fake test tool isolates orchestration from a particular language runner.
    let pass = "<testsuite tests=\"1\"><testcase name=\"changed_behavior\" file=\"tests/behavior.txt\"/></testsuite>";
    let fail = "<testsuite tests=\"1\" failures=\"1\"><testcase name=\"changed_behavior\" file=\"tests/behavior.txt\"><failure type=\"AssertionError\">behavior differs</failure></testcase></testsuite>";
    for case in 0..5 {
        let root = tempfile::tempdir().unwrap();
        let artifacts = tempfile::tempdir().unwrap();
        let script = match case {
            0 => format!(
                "if [ \"$(cat src/version.txt)\" = new ]; then printf '%s' '{pass}' > results.xml; else printf '%s' '{fail}' > results.xml; exit 1; fi"
            ),
            1 => format!("printf '%s' '{pass}' > results.xml"),
            2 => format!("printf '%s' '{fail}' > results.xml; exit 1"),
            3 => "exit 7".into(),
            4 => "sleep 4".into(),
            _ => unreachable!(),
        };
        let mut command = check(&script);
        command.timeout_seconds = 1;
        let result = observe(
            &command,
            &snapshot(root.path(), true, true),
            artifacts.path(),
        )
        .await;
        match case {
            0 => {
                assert_eq!(
                    result.verdict,
                    Some(Verdict::Pass),
                    "{:?}",
                    result.execution
                );
                assert_eq!(result.matched_entities, 1);
                assert_eq!(
                    result.metadata["test_effectiveness_files"][0]["counterexamples"],
                    1
                );
                assert!(result.metadata.contains_key("baseline_test_execution"));
            }
            1 | 2 => {
                assert_eq!(result.execution.status, ExecutionStatus::Completed);
                assert_eq!(result.verdict, Some(Verdict::Fail));
                let expected = if case == 1 {
                    "no assertion counterexample"
                } else {
                    "Tests fail on the current code"
                };
                assert!(
                    result
                        .diagnostics
                        .iter()
                        .any(|d| d.message.contains(expected))
                );
            }
            _ => assert_eq!(result.execution.status, ExecutionStatus::Blocked),
        }
        assert!(result.metadata.contains_key("current_test_execution"));
        assert!(!result.execution.artifacts.is_empty());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
    }
}

fn target(file: &str) -> decision::RequiredCounterexample {
    decision::RequiredCounterexample {
        file: file.into(),
        classname: "Orders".into(),
        name: "duplicate".into(),
    }
}

#[tokio::test]
async fn required_counterexamples_need_an_active_change_before_either_execution() {
    let root = tempfile::tempdir().unwrap();
    let artifacts = tempfile::tempdir().unwrap();
    for (source, test, file, reason, independent) in [
        (
            false,
            true,
            "tests/behavior.txt",
            "production change",
            false,
        ),
        (true, false, "tests/behavior.txt", "No changed tests", true),
        (
            true,
            true,
            "tests/unselected.txt",
            "tests/unselected.txt",
            false,
        ),
    ] {
        let mut command = check("exit 99");
        command
            .test_effectiveness
            .as_mut()
            .unwrap()
            .required_counterexamples = vec![target(file)];
        let result = observe(
            &command,
            &snapshot(root.path(), source, test),
            artifacts.path(),
        )
        .await;
        assert_eq!(result.execution.status, ExecutionStatus::Blocked);
        assert!(result.execution.reason.as_deref().unwrap().contains(reason));
        assert_eq!(result.verdict, None);
        assert_eq!(result.independent_findings, independent);
        assert_eq!(result.diagnostics.len(), usize::from(independent));
        assert_eq!(
            result.metadata["test_effectiveness"]["required_counterexamples"],
            json!([target(file)])
        );
        assert!(!result.metadata.contains_key("current_test_execution"));
        assert!(!result.metadata.contains_key("required_counterexamples"));
        assert!(result.execution.artifacts.is_empty());
    }
}

#[test]
fn per_file_and_per_case_diagnostics_share_one_output_budget() {
    let results = |count| {
        let files = (0..count)
            .map(|i| decision::FileProof {
                file: format!("tests/{i}"),
                executed: 2,
                counterexamples: 0,
            })
            .collect();
        let cases = ["duplicate", "cancel"]
            .map(|name| decision::CaseProof {
                target: decision::RequiredCounterexample {
                    name: name.into(),
                    ..target("tests/0")
                },
                counterexample: false,
            })
            .into();
        proof_details(
            CheckResult::pending("effectiveness", true, Severity::Error),
            decision::Comparison { files, cases },
            Default::default(),
        )
        .unwrap()
    };
    let two = results(1);
    assert_eq!(two.verdict, Some(Verdict::Fail));
    assert_eq!(two.matched_entities, 2);
    assert_eq!(two.diagnostics.len(), 3);
    assert_eq!(
        two.diagnostics
            .iter()
            .map(|d| &d.fingerprint)
            .collect::<BTreeSet<_>>()
            .len(),
        3
    );
    assert_eq!(two.diagnostics[1].evidence["case"]["name"], "duplicate");
    for files in [MAX_DIAGNOSTICS - 1, MAX_DIAGNOSTICS + 1] {
        let overflow = results(files);
        assert_eq!(overflow.execution.status, ExecutionStatus::Blocked);
        assert_eq!(overflow.diagnostics.len(), MAX_DIAGNOSTICS);
        assert_eq!(
            overflow.metadata["diagnostic_output"]["phase"],
            "report_collection"
        );
        assert_eq!(
            overflow.metadata["diagnostic_output"]["retained"],
            MAX_DIAGNOSTICS
        );
        assert_eq!(
            overflow.metadata["test_effectiveness_files"]
                .as_array()
                .unwrap()
                .len(),
            files
        );
        assert_eq!(
            overflow.metadata["required_counterexamples"][1]["name"],
            "cancel"
        );
        assert_eq!(overflow.verdict, None);
    }
}

#[tokio::test]
async fn retained_execution_accumulates_time_and_preserves_current_command_identity() {
    let mut result = CheckResult::pending("effectiveness", true, Severity::Error);
    let mut current = CheckResult::pending("current", true, Severity::Error);
    assert!(cases(&current).is_err());
    current.complete();
    assert!(cases(&current).is_err());
    current.metadata.insert("test_cases".into(), json!([]));
    assert!(cases(&current).unwrap().is_empty());
    current.execution.argv = vec!["current-command".into()];
    current.execution.duration_ms = Some(10);
    current.execution.started_at_ms = Some(100);
    retain(&mut result, "current", current.clone())
        .await
        .unwrap();
    current.execution.argv = vec!["baseline-command".into()];
    current.execution.duration_ms = Some(20);
    current.execution.ended_at_ms = Some(130);
    retain(&mut result, "baseline", current).await.unwrap();
    assert_eq!(result.execution.argv, ["current-command"]);
    assert_eq!(result.execution.duration_ms, Some(30));
    assert_eq!(result.execution.started_at_ms, Some(100));
    assert_eq!(result.execution.ended_at_ms, Some(130));
    let pending = CheckResult::pending("blocked", true, Severity::Error);
    assert!(retain(&mut result, "blocked", pending).await.is_err());
    assert_eq!(
        result.metadata["blocked_test_execution"]["execution"]["status"],
        "not_run"
    );
}
