mod common;
#[path = "common/repository.rs"]
#[cfg(unix)]
mod repository;
use common::*;

#[test]
fn version_matches_the_flag_outside_a_repository() {
    let root = tempfile::tempdir().unwrap();
    let shown = cli(root.path(), &["version"]);
    let flag = cli(root.path(), &["--version"]);
    assert!(shown.status.success() && flag.status.success());
    assert_eq!(shown.stdout, flag.stdout);
    assert_eq!(
        String::from_utf8(shown.stdout).unwrap().trim_end(),
        concat!("qualitygate ", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(
        report(&cli(root.path(), &["version", "--format", "json"]), 0),
        serde_json::json!({ "version": env!("CARGO_PKG_VERSION") })
    );
}

#[cfg(unix)]
#[test]
fn fresh_coverage_rejects_missing_sources_and_branches_before_a_successful_recheck() {
    let root = fixture();
    let root = root.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.rs"), "fn a() {}\n").unwrap();
    std::fs::write(root.join("src/b.rs"), "fn b() {}\n").unwrap();
    std::fs::write(root.join("qualitygate.yaml"), "schema_version: 1\nchecks:\n  - id: coverage\n    argv: [sh, analyze.sh]\n    tools: [{id: coverage-fixture, argv: [sh, -c, 'printf fixture-v1'], inputs: [analyze.sh]}]\n    reports:\n      - path: coverage.info\n        format: lcov\n        coverage_paths: ['src/*.rs']\n        minimum_coverage: 90\n").unwrap();
    let a = "SF:src/a.rs\nDA:1,1\nBRDA:1,0,0,1\nBRDA:1,0,1,0\nLF:1\nLH:1\nBRF:2\nBRH:1\nend_of_record\n";
    let b = "SF:src/b.rs\nDA:1,1\nLF:1\nLH:1\nBRF:0\nBRH:0\nend_of_record\n";
    let run = |text: &str, code| {
        std::fs::write(
            root.join("analyze.sh"),
            format!("cat > coverage.info <<'COVERAGE'\n{text}COVERAGE\n"),
        )
        .unwrap();
        report(&cli(root, &["check", "--format", "json"]), code)
    };
    let omitted = run(a, 2);
    assert!(
        omitted["checks"][0]["execution"]["reason"]
            .as_str()
            .unwrap()
            .contains("omitted sources")
    );
    let uncovered = run(&format!("{a}{b}"), 1);
    assert_eq!(
        uncovered["checks"][0]["metadata"]["coverage.info:coverage"]["branch_percent"],
        50.0
    );
    let covered = a
        .replace("BRDA:1,0,1,0", "BRDA:1,0,1,1")
        .replace("BRH:1", "BRH:2");
    let passed = run(&format!("{covered}{b}"), 0);
    assert_eq!(
        passed["checks"][0]["metadata"]["coverage.info:coverage"]["branch_percent"],
        100.0
    );
    assert_eq!(
        passed["checks"][0]["execution"]["artifacts"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[cfg(unix)]
#[test]
fn command_preconditions_timeout_and_prerequisites_remain_incomplete_with_logs() {
    let root = fixture();
    let root = root.path();
    let run = |checks: &str, code| {
        std::fs::write(
            root.join("qualitygate.yaml"),
            format!("schema_version: 1\nchecks:\n{checks}\n"),
        )
        .unwrap();
        report(&cli(root, &["check", "--format", "json"]), code)
    };
    let missing = run(
        "  - {id: compile, argv: [sh, -c, 'exit 0'], required_args: [-s], severity: warning}",
        2,
    );
    assert_eq!(missing["checks"][0]["execution"]["status"], "blocked");
    assert_eq!(
        missing["checks"][0]["execution"]["exit_code"],
        serde_json::Value::Null
    );
    let blocked = run(
        "  - {id: compile, argv: [sh, -c, 'exit 4']}\n  - {id: tests, argv: [sh, -c, 'exit 0'], depends_on: [compile]}",
        2,
    );
    assert_eq!(blocked["checks"][0]["verdict"], "fail");
    assert_eq!(blocked["checks"][1]["execution"]["status"], "blocked");
    let expected = run(
        "  - {id: expected, argv: [sh, -c, 'exit 7'], expected_exit_code: 7}",
        0,
    );
    assert_eq!(expected["checks"][0]["execution"]["exit_code"], 7);
    let timeout = run(
        "  - {id: slow, argv: [sh, -c, 'printf partial; sleep 30'], timeout_seconds: 1}",
        2,
    );
    assert_eq!(timeout["checks"][0]["execution"]["status"], "timed_out");
    let path = timeout["checks"][0]["execution"]["artifacts"][0]["path"]
        .as_str()
        .unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "partial");
    let manual = run(
        "  - {id: review, kind: manual, evidence_file: review.json}",
        2,
    );
    assert_eq!(manual["checks"][0]["execution"]["status"], "blocked");
}

#[test]
fn init_check_repair_and_staged_bytes_form_a_real_cli_loop() {
    let root = fixture();
    report(&cli(root.path(), &["init", "--format", "json"]), 0);
    std::fs::write(root.path().join("hello.txt"), "bad\r\n").unwrap();
    let failed = report(&cli(root.path(), &["check", "--format", "json"]), 1);
    assert_eq!(failed["gate"]["decision"], "fail");
    assert!(failed["checks"][0]["diagnostics"][0]["recheck"]["argv"].is_array());
    git(root.path(), &["add", "."]);
    std::fs::write(root.path().join("hello.txt"), "fixed\n").unwrap();
    report(
        &cli(root.path(), &["check", "--staged", "--format", "json"]),
        1,
    );
    let passed = report(
        &cli(root.path(), &["check", "--worktree", "--format", "json"]),
        0,
    );
    assert_eq!(passed["gate"]["decision"], "pass");
    assert_ne!(
        failed["snapshot"]["content_digest"],
        passed["snapshot"]["content_digest"]
    );
}

#[test]
fn unfiltered_json_is_the_saved_report_while_display_filters_leave_the_original_intact() {
    let repo = fixture();
    let root = repo.path();
    std::fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrules: {line-ending: {}}\n",
    )
    .unwrap();
    for (content, code) in [("订单\n", 0), ("订单\r\n", 1)] {
        std::fs::write(root.join("hello.txt"), content).unwrap();
        let run = cli(root, &["check", "--worktree", "--format", "json"]);
        let full = report(&run, code);
        let bytes = std::fs::read(full["context"]["report_path"].as_str().unwrap()).unwrap();
        assert_eq!(run.stdout.strip_suffix(b"\n").unwrap(), bytes);
        assert!(
            full["evaluator_digest"]
                .as_str()
                .unwrap()
                .starts_with("sha256:")
        );
    }
    let filtered = cli(
        root,
        &[
            "check",
            "--worktree",
            "--format",
            "json",
            "--severity",
            "warning",
        ],
    );
    let view = report(&filtered, 1);
    let original: serde_json::Value = serde_json::from_slice(
        &std::fs::read(view["context"]["report_path"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(view["gate"], original["gate"]);
    assert_eq!(view["checks"][0]["diagnostics"], serde_json::json!([]));
    assert_eq!(view["summary"]["diagnostics_filtered"], 1);
    assert_eq!(original["summary"]["diagnostics_filtered"], 0);
    assert_eq!(original["checks"][0]["diagnostics"][0]["file"], "hello.txt");
}

#[test]
fn missing_configuration_and_invalid_selection_return_incomplete() {
    let root = fixture();
    report(&cli(root.path(), &["check", "--format", "json"]), 2);
    assert_eq!(
        cli(root.path(), &["check", "--staged", "--worktree"])
            .status
            .code(),
        Some(2)
    );
    assert!(cli(root.path(), &["--help"]).status.success());
}

#[test]
fn trusted_policy_detects_disabled_checks_and_formats_preserve_exit_codes() {
    let root = fixture();
    cli(root.path(), &["init"]);
    git(root.path(), &["add", "."]);
    git(root.path(), &["commit", "-qm", "policy"]);
    std::fs::write(
        root.path().join("qualitygate.yaml"),
        "schema_version: 1\nrules: {line-ending: {enabled: false}}\n",
    )
    .unwrap();
    let blocked = report(
        &cli(
            root.path(),
            &["check", "--policy-ref", "HEAD", "--format", "json"],
        ),
        2,
    );
    assert_eq!(blocked["policy"]["changes"][0], "qualitygate.yaml");
    assert_eq!(
        cli(
            root.path(),
            &["check", "--policy-ref", "HEAD", "--format", "markdown"]
        )
        .status
        .code(),
        Some(2)
    );
}

#[test]
fn trusted_policy_preserves_severity_task_items_and_verification_inputs() {
    let root = fixture();
    let policy = serde_json::json!({
        "schema_version": 1,
        "rules": {"line-ending": {"required": true, "severity": "error"}},
        "checks": [{"id": "verification-build", "argv": ["rustc", "verify.rs", "-o", "verify-output"]}],
        "verification_assets": ["verify.rs", "verification/**"]
    });
    let task = serde_json::json!({"schema_version": 1, "task_id": "preserve-contract", "acceptance": [
        {"id": "first", "description": "First required condition", "verification": {"check_id": "first", "argv": ["rustc", "--version"]}},
        {"id": "second", "description": "Second required condition", "verification": {"check_id": "second", "argv": ["rustc", "--version"]}}
    ]});
    let write_json = |name: &str, value: &serde_json::Value| {
        std::fs::write(
            root.path().join(name),
            serde_norway::to_string(value).unwrap(),
        )
        .unwrap();
    };
    write_json("qualitygate.yaml", &policy);
    write_json("task.yaml", &task);
    std::fs::write(
        root.path().join("verify.rs"),
        "fn main() { assert!(true); }\n",
    )
    .unwrap();
    git(root.path(), &["add", "."]);
    git(
        root.path(),
        &["commit", "-qm", "trusted complete verification contract"],
    );
    let run = |code| {
        report(
            &cli(
                root.path(),
                &[
                    "check",
                    "--policy-ref",
                    "HEAD",
                    "--task",
                    "task.yaml",
                    "--format",
                    "json",
                ],
            ),
            code,
        )
    };
    run(0);
    let expect_change = |path: &str| {
        let output = run(2);
        assert!(
            output["policy"]["changes"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!(path))
        );
        assert_eq!(output["gate"]["complete"], false);
    };
    let mut weakened = policy.clone();
    weakened["rules"]["line-ending"]["severity"] = serde_json::json!("warning");
    write_json("qualitygate.yaml", &weakened);
    expect_change("qualitygate.yaml");
    write_json("qualitygate.yaml", &policy);
    let mut shortened = task.clone();
    shortened["acceptance"].as_array_mut().unwrap().pop();
    write_json("task.yaml", &shortened);
    expect_change("task.yaml");
    write_json("task.yaml", &task);
    std::fs::write(root.path().join("verify.rs"), "fn main() {}\n").unwrap();
    expect_change("verify.rs");
    std::fs::remove_file(root.path().join("verify.rs")).unwrap();
    expect_change("verify.rs");
    git(root.path(), &["restore", "verify.rs"]);
    std::fs::create_dir(root.path().join("verification")).unwrap();
    std::fs::write(root.path().join("verification/new.rs"), "fn main() {}\n").unwrap();
    expect_change("verification/new.rs");
    std::fs::remove_file(root.path().join("verification/new.rs")).unwrap();
    run(0);
}

#[test]
fn required_tool_absence_blocks_even_when_violation_severity_is_warning() {
    let root = fixture();
    std::fs::write(root.path().join("qualitygate.yaml"), "schema_version: 1\nrules: {line-ending: {}}\nchecks: [{id: missing, argv: [qualitygate-no-such-executable], severity: warning}]\n").unwrap();
    let value = report(
        &cli(
            root.path(),
            &["check", "--format", "json", "--severity", "error"],
        ),
        2,
    );
    assert_eq!(value["checks"][1]["execution"]["status"], "tool_error");
}

#[cfg(unix)]
#[test]
fn zero_test_success_exit_and_stale_reports_cannot_pass() {
    let root = fixture();
    std::fs::write(root.path().join("qualitygate.yaml"), "schema_version: 1\nchecks:\n  - id: tests\n    argv: [sh, -c, 'printf \"<testsuite/>\" > junit.xml']\n    tools: [{id: junit-fixture, argv: [sh, -c, 'printf fixture-v1']}]\n    reports: [{path: junit.xml, format: junit}]\n").unwrap();
    let zero = report(&cli(root.path(), &["check", "--format", "json"]), 1);
    assert_eq!(zero["checks"][0]["metadata"]["tests"]["executed"], 0);
    std::fs::write(
        root.path().join("junit.xml"),
        "<testsuite tests=\"1\"><testcase name=\"old\"/></testsuite>",
    )
    .unwrap();
    std::fs::write(root.path().join("qualitygate.yaml"), "schema_version: 1\nchecks:\n  - id: tests\n    argv: [sh, -c, 'true']\n    tools: [{id: junit-fixture, argv: [sh, -c, 'printf fixture-v1']}]\n    reports: [{path: junit.xml, format: junit}]\n").unwrap();
    let missing = report(&cli(root.path(), &["check", "--format", "json"]), 2);
    assert!(
        missing["checks"][0]["execution"]["reason"]
            .as_str()
            .unwrap()
            .contains("would overwrite a checked input")
    );
    assert!(missing["checks"][0]["execution"]["started_at_ms"].is_null());
}

#[cfg(unix)]
#[test]
fn baseline_analysis_filters_old_diagnostics_even_when_their_line_moves() {
    let root = fixture();
    let config = "schema_version: 1\nchecks:\n  - id: static\n    argv: [sh, -c, 'cat findings.json > report.json']\n    tools: [{id: analyzer-fixture, argv: [sh, -c, 'printf fixture-v1']}]\n    reports: [{path: report.json, format: diagnostics, mode: new_diagnostics, baseline: report.json}]\n";
    std::fs::write(root.path().join("qualitygate.yaml"), config).unwrap();
    std::fs::write(
        root.path().join("findings.json"),
        r#"{"issues":[{"rule":"old","file":"hello.txt","line":1,"message":"old warning"}]}"#,
    )
    .unwrap();
    git(root.path(), &["add", "."]);
    git(root.path(), &["commit", "-qm", "baseline"]);
    std::fs::write(root.path().join("hello.txt"), "first\ninitial\nnew\n").unwrap();
    std::fs::write(root.path().join("findings.json"), r#"{"issues":[{"rule":"old","file":"hello.txt","line":2,"message":"old warning"},{"rule":"new","file":"hello.txt","line":3,"message":"new violation"}]}"#).unwrap();
    let result = report(&repository::check(root.path(), &[]), 1);
    assert_eq!(
        result["checks"][0]["diagnostics"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        result["checks"][0]["diagnostics"][0]["message"],
        "new violation"
    );
    assert_eq!(result["checks"][0]["metadata"]["report.json:filtered"], 1);
    assert!(result["checks"][0]["metadata"]["baseline_execution"]["argv"].is_array());
    let delivery = report(&cli(root.path(), &["check", "--format", "json"]), 1);
    let mut expected = result["checks"][0]["diagnostics"].clone();
    expected[0]["recheck"] = delivery["checks"][0]["diagnostics"][0]["recheck"].clone();
    assert_eq!(delivery["checks"][0]["diagnostics"], expected);
    assert_eq!(
        delivery["checks"][0]["metadata"]["report.json:delivery_filtered"],
        1
    );
    assert_eq!(delivery["checks"][0]["metadata"]["report.json:filtered"], 0);
}

#[cfg(unix)]
#[test]
fn task_acceptance_is_merged_and_quick_reports_pending_delivery() {
    let root = fixture();
    cli(root.path(), &["init"]);
    std::fs::write(root.path().join("task.yaml"), "schema_version: 1\ntask_id: example\nacceptance:\n  - id: behavior\n    description: The requested behavior works\n    verification:\n      check_id: behavior-test\n      kind: command\n      argv: [sh, -c, 'exit 4']\n").unwrap();
    let quick = report(
        &cli(
            root.path(),
            &[
                "check",
                "--task",
                "task.yaml",
                "--profile",
                "quick",
                "--format",
                "json",
            ],
        ),
        0,
    );
    assert_eq!(quick["plan"]["pending_delivery_checks"][0], "behavior-test");
    let full = report(
        &cli(
            root.path(),
            &["check", "--task", "task.yaml", "--format", "json"],
        ),
        1,
    );
    assert_eq!(full["scope"], "task");
    assert_eq!(full["plan"]["acceptance"]["behavior"], "behavior-test");
    assert_eq!(full["checks"][1]["execution"]["exit_code"], 4);
}

#[test]
fn sarif_preserves_gate_exits_locations_and_artifact_selection() {
    let root = fixture();
    let run = |code| report(&cli(root.path(), &["check", "--format", "sarif"]), code);
    let early = run(2);
    assert_eq!(
        early["runs"][0]["invocations"][0]["executionSuccessful"],
        false
    );
    report(&cli(root.path(), &["init", "--format", "json"]), 0);
    assert_eq!(run(0)["runs"][0]["results"], serde_json::json!([]));
    std::fs::write(root.path().join("a #.txt"), "bad\r\n").unwrap();
    let full = report(&cli(root.path(), &["check", "--format", "json"]), 1);
    let dir = tempfile::tempdir().unwrap();
    let log = report(
        &cli(
            root.path(),
            &[
                "check",
                "--format",
                "sarif",
                "--output-dir",
                dir.path().to_str().unwrap(),
            ],
        ),
        1,
    );
    assert_eq!(log["version"], "2.1.0");
    assert!(log["$schema"].is_string());
    let result = &log["runs"][0]["results"][0];
    assert_eq!(result["ruleId"], "line-ending");
    assert_eq!(
        result["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        "a%20%23.txt"
    );
    assert_eq!(
        result["partialFingerprints"]["qualitygate/v1"],
        full["checks"][0]["diagnostics"][0]["fingerprint"]
    );
    let path = std::fs::read_dir(dir.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
        .join("report.sarif");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(path).unwrap()).unwrap(),
        log
    );
    for args in [
        &["check", "--envelope", "--format", "sarif"][..],
        &["rules", "list", "--format", "sarif"],
    ] {
        let output = cli(root.path(), args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .to_lowercase()
                .contains("sarif")
        );
    }
    std::fs::write(
        root.path().join("qualitygate.yaml"),
        "schema_version: 1\nchecks: [{id: tool, argv: [missing-command-qg-sarif-fixture]}]\n",
    )
    .unwrap();
    let missing = run(2);
    let invocation = &missing["runs"][0]["invocations"][0];
    assert_eq!(invocation["executionSuccessful"], false);
    assert!(invocation["toolExecutionNotifications"][0]["message"]["text"].is_string());
}
