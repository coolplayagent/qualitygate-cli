mod common;
#[path = "common/repository.rs"]
mod core_repository;
use common::*;
use serde_json::Value;
use std::path::Path;

fn setup() -> tempfile::TempDir {
    let root = fixture();
    std::fs::write(root.path().join("qualitygate.yaml"), "schema_version: 1\nrules: {line-ending: {enabled: true}}\nprofiles:\n  quick: {include: [line-ending]}\n").unwrap();
    std::fs::write(root.path().join("task.yaml"), "schema_version: 1\ntask_id: behavior\nacceptance:\n  - id: behavior\n    description: The configured behavior producer succeeds.\n    verification: {kind: command, check_id: behavior, argv: [git, --version]}\n").unwrap();
    git(root.path(), &["add", "."]);
    git(root.path(), &["commit", "-qm", "task policy"]);
    git(root.path(), &["branch", "selected-policy"]);
    root
}

fn full(feedback: &Value) -> Value {
    let artifact = &feedback["full_report"];
    let bytes = std::fs::read(artifact["path"].as_str().unwrap()).unwrap();
    assert_eq!(bytes.len() as u64, artifact["bytes"]);
    assert_eq!(qualitygate::snapshot::digest(&bytes), artifact["digest"]);
    let report: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(report["gate"]["decision"], feedback["gate"]["decision"]);
    assert_eq!(report["gate"]["complete"], feedback["gate"]["complete"]);
    assert_eq!(
        report["snapshot"]["content_digest"],
        feedback["snapshot"]["content_digest"]
    );
    report
}

fn recheck(root: &Path, argv: &Value, code: i32) -> Value {
    let argv: Vec<String> = serde_json::from_value(argv.clone()).unwrap();
    assert_eq!(argv[1], "--root");
    assert_eq!(Path::new(&argv[2]), root.canonicalize().unwrap());
    report(
        &cli(
            root,
            &argv[3..].iter().map(String::as_str).collect::<Vec<_>>(),
        ),
        code,
    )
}

/// The archive has no .git, never occupies the original report path and has
/// no access to a Git executable or a project rules directory.
struct Archive(tempfile::TempDir);

impl Archive {
    fn from_output(run: &std::process::Output, payload: &Value) -> Self {
        let arch = Self(tempfile::tempdir().unwrap());
        std::fs::write(arch.0.path().join("saved.json"), &run.stdout).unwrap();
        std::fs::copy(
            payload["full_report"]["path"].as_str().unwrap(),
            arch.0.path().join("copy.json"),
        )
        .unwrap();
        arch
    }

    fn replay(&self, args: &[&str], code: i32) -> Value {
        let run = std::process::Command::new(env!("CARGO_BIN_EXE_qualitygate"))
            .current_dir(self.0.path())
            .env("PATH", self.0.path())
            .env("QUALITYGATE_HOME", self.0.path().join("no-output"))
            .env(
                "QUALITYGATE_BUILTIN_RULES_DIR",
                self.0.path().join("absent"),
            )
            .args([
                "--root",
                "absent",
                "--format",
                "json",
                "verify-feedback",
                "--feedback",
                "saved.json",
                "--report",
                "copy.json",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(!self.0.path().join("no-output").exists());
        report(&run, code)
    }

    fn reject(&self, args: &[&str]) {
        let result = self.replay(args, 2);
        assert_eq!(result["gate"]["decision"], "incomplete");
        assert!(result["matched"].is_null(), "{result}");
    }

    fn reject_rebound(&self, payload: &Value, altered: qualitygate::domain::Report, reason: &str) {
        let bytes = serde_json::to_vec_pretty(&altered).unwrap();
        let digest = qualitygate::snapshot::digest(&bytes);
        let mut rebound = payload.clone();
        rebound["full_report"]["digest"] = digest.clone().into();
        rebound["full_report"]["bytes"] = bytes.len().into();
        rebound["scope"] = altered.scope.into();
        rebound["verification"]["conclusion"]["text"] = altered.verification.conclusion.into();
        std::fs::write(self.0.path().join("copy.json"), bytes).unwrap();
        std::fs::write(
            self.0.path().join("saved.json"),
            serde_json::to_vec(&rebound).unwrap(),
        )
        .unwrap();
        let rejected = self.replay(&["--expect-report-digest", &digest], 2);
        assert!(rejected["matched"].is_null());
        assert_eq!(rejected["gate"]["decision"], "incomplete");
        assert!(
            rejected["gate"]["blockers"][0]
                .as_str()
                .unwrap()
                .contains(reason),
            "{rejected}"
        );
    }
}

#[test]
fn offline_receipt_preserves_exit_codes_after_the_repo_and_original_report_are_gone() {
    let schema = qualitygate::config::decision_schema::feedback_verification_document().unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    for (expected, flags, protocol) in [
        (0, vec![], None),
        (0, vec!["--path", "hello.txt"], None),
        (1, vec!["--envelope"], Some("1.1.0")),
        (
            2,
            vec!["--envelope", "--delivery-eligibility"],
            Some("1.2.0"),
        ),
    ] {
        let root = setup();
        if expected == 1 {
            std::fs::write(root.path().join("hello.txt"), "wrong\r\n").unwrap();
        } else if expected == 2 {
            std::fs::write(root.path().join("task.yaml"), "changed task").unwrap();
        }
        let mut args = vec![
            "check",
            "--task",
            "task.yaml",
            "--policy-ref",
            "selected-policy",
            "--feedback",
            "--format",
            "json",
        ];
        args.extend(flags);
        let run = cli(root.path(), &args);
        let output = report(&run, expected);
        let payload = output.get("payload").unwrap_or(&output);
        let original = full(payload);
        let arch = Archive::from_output(&run, payload);
        root.close().unwrap();
        assert!(!Path::new(payload["full_report"]["path"].as_str().unwrap()).exists());
        let hash = payload["full_report"]["digest"].as_str().unwrap();
        let receipt = arch.replay(&["--expect-report-digest", hash], expected);
        assert_eq!(receipt["matched"], true);
        assert_eq!(receipt["kind"], "feedback_verification");
        assert_eq!(receipt["report_digest_pinned"], true);
        assert_eq!(receipt["report_digest"], hash);
        assert_eq!(receipt["feedback_bytes"], run.stdout.len());
        assert_eq!(
            receipt["feedback_digest"],
            qualitygate::snapshot::digest(&run.stdout)
        );
        assert_eq!(
            receipt["snapshot_verification_digest"],
            original["snapshot"]["verification_digest"]
        );
        assert_eq!(
            receipt["task_contract_digest"],
            original["policy"]["task_contract_digest"]
        );
        assert_eq!(receipt["gate"], payload["gate"]);
        assert_eq!(receipt["scope"], original["scope"]);
        assert_eq!(receipt["selection_mode"], original["selection"]["mode"]);
        assert!(validator.is_valid(&receipt));
        for (pointer, wrong) in [
            ("/matched", Value::Bool(false)),
            ("/gate/complete", Value::Bool(expected == 2)),
            ("/report_digest", Value::String("sha256:invalid".into())),
            ("/feedback_bytes", Value::from(262145)),
            ("/decision_protocol", Value::String("2.0.0".into())),
        ] {
            let mut changed = receipt.clone();
            *changed.pointer_mut(pointer).unwrap() = wrong;
            assert!(!validator.is_valid(&changed), "{pointer}");
        }
        assert_eq!(receipt["decision_protocol"].as_str(), protocol);
        assert!(receipt.get("delivery_ready").is_none());
        assert!(receipt.get("delivery_eligibility").is_none());
        arch.reject(&[
            "--expect-report-digest",
            &qualitygate::snapshot::digest(b"other run"),
        ]);
    }
}

#[test]
fn offline_replay_rejects_rebound_verification_claims_even_with_a_matching_digest() {
    let root = setup();
    let run = cli(
        root.path(),
        &[
            "check",
            "--worktree",
            "--task",
            "task.yaml",
            "--policy-ref",
            "selected-policy",
            "--feedback",
            "--format",
            "json",
        ],
    );
    let payload = report(&run, 0);
    let original: qualitygate::domain::Report = serde_json::from_value(full(&payload)).unwrap();
    let archive = Archive::from_output(&run, &payload);
    assert_eq!(archive.replay(&[], 0)["matched"], true);
    assert!(!original.verification.verified_shapes.is_empty());
    for edit in [
        "replacement",
        "dropped",
        "assumption",
        "limit",
        "conclusion",
        "entities",
    ] {
        let mut altered = original.clone();
        match edit {
            "replacement" => {
                altered.verification.verified_shapes[0] =
                    "invented: 200 matched entities; verdict Some(Pass)".into()
            }
            "dropped" => altered.verification.verified_shapes.clear(),
            "assumption" => altered.verification.unverified_assumptions.clear(),
            "limit" => altered.verification.known_limits.clear(),
            "conclusion" => altered.verification.conclusion = "all platforms accepted".into(),
            "entities" => {
                altered
                    .checks
                    .iter_mut()
                    .find(|check| check.is_completed())
                    .unwrap()
                    .matched_entities += 1
            }
            _ => unreachable!(),
        }
        let reason = if edit == "limit" {
            "selection or limits"
        } else {
            "verification claims"
        };
        archive.reject_rebound(&payload, altered, reason);
    }
}

#[test]
fn offline_replay_binds_the_actual_delivery_and_both_exclusion_inventories() {
    let root = setup();
    let policy = root.path().join("qualitygate.yaml");
    let current = std::fs::read_to_string(&policy).unwrap();
    std::fs::write(&policy, format!("{current}exclude: ['*.tmp']\n")).unwrap();
    git(root.path(), &["commit", "-qam", "exclude temporary files"]);
    std::fs::write(root.path().join("a.pdf"), [0xff]).unwrap();
    std::fs::write(root.path().join("cache.tmp"), [0xff]).unwrap();
    std::fs::write(root.path().join("hello.txt"), "changed\n").unwrap();
    let run = cli(
        root.path(),
        &["check", "--worktree", "--feedback", "--format", "json"],
    );
    let payload = report(&run, 0);
    let original: qualitygate::domain::Report = serde_json::from_value(full(&payload)).unwrap();
    let selection = original.selection.as_ref().unwrap();
    assert_eq!(selection.changed_files, ["hello.txt"]);
    assert_eq!(
        selection.resource_exclusions.default_excluded_paths,
        ["a.pdf"]
    );
    assert_eq!(
        selection.resource_exclusions.explicit_excluded_paths,
        ["cache.tmp"]
    );
    let archive = Archive::from_output(&run, &payload);
    assert_eq!(archive.replay(&[], 0)["matched"], true);
    for edit in ["scope", "empty", "excluded", "default", "context", "limit"] {
        let mut altered = original.clone();
        let selection = altered.selection.as_mut().unwrap();
        match edit {
            "scope" => {
                selection.mode = qualitygate::domain::check_scope::CheckScope::Repository;
                altered.scope = "repository".into();
            }
            "empty" => selection.empty_delivery = true,
            "excluded" => selection.excluded_paths.push("extra.tmp".into()),
            "default" => selection.resource_exclusions.default_excluded_count = 0,
            "context" => {
                selection.execution_context_digest = qualitygate::snapshot::digest(b"other")
            }
            "limit" => {
                altered.verification.known_limits.pop();
            }
            _ => unreachable!(),
        }
        archive.reject_rebound(&payload, altered, "selection or limits");
    }
}

#[test]
fn offline_feedback_rejects_same_count_substitution_stale_commands_and_reformatted_previews() {
    let root = setup();
    let source = root.path().join("hello.txt");
    std::fs::write(&source, "wrong\r\n").unwrap();
    let args = [
        "check",
        "--feedback",
        "--task",
        "task.yaml",
        "--profile",
        "quick",
    ];
    let run = cli(root.path(), &args);
    let payload = report(&run, 1);
    assert_eq!(payload["pending_delivery_checks"]["total"], 1);
    let arch = Archive::from_output(&run, &payload);
    let saved = arch.0.path().join("saved.json");
    let copy = arch.0.path().join("copy.json");
    let no_lf = run.stdout.strip_suffix(b"\n").unwrap();
    std::fs::write(&saved, no_lf).unwrap();
    let receipt = arch.replay(&[], 1);
    assert_eq!(receipt["matched"], true);
    assert_eq!(receipt["report_digest_pinned"], false);
    assert_eq!(receipt["feedback_bytes"], no_lf.len());
    arch.reject(&["--severity", "warning"]);
    arch.reject(&["--envelope"]);
    for pointer in [
        "/findings/items/0/fix/text",
        "/findings/items/0/evidence_pointer",
        "/pending_delivery_checks/items/0/check_id/text",
        "/recheck/argv/0",
        "/delivery_recheck/argv/1",
        "/task/id/text",
        "/full_report/path",
        "/gate/decision",
        "/policy/trust",
    ] {
        let mut altered = payload.clone();
        *altered.pointer_mut(pointer).unwrap() = "changed".into();
        std::fs::write(&saved, serde_json::to_vec(&altered).unwrap()).unwrap();
        arch.reject(&[]);
    }
    let original = String::from_utf8(run.stdout.clone()).unwrap();
    for altered in [
        serde_json::to_string_pretty(&payload).unwrap(),
        original.replacen('{', "{\"kind\":\"other\",", 1),
        format!("{original}\n"),
    ] {
        std::fs::write(&saved, altered).unwrap();
        arch.reject(&[]);
    }
    std::fs::write(&saved, &run.stdout).unwrap();
    std::fs::write(&source, "other\r\n").unwrap();
    let different = report(&cli(root.path(), &args), 1);
    assert_eq!(different["findings"]["total"], payload["findings"]["total"]);
    assert_ne!(
        different["snapshot"]["content_digest"],
        payload["snapshot"]["content_digest"]
    );
    std::fs::copy(different["full_report"]["path"].as_str().unwrap(), &copy).unwrap();
    arch.reject(&[]);
    let mut bytes = std::fs::read(payload["full_report"]["path"].as_str().unwrap()).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&copy, bytes).unwrap();
    arch.reject(&[]);
    std::fs::File::create(&copy)
        .unwrap()
        .set_len(32 * 1024 * 1024 + 1)
        .unwrap();
    arch.reject(&[]);
    #[cfg(unix)]
    {
        std::fs::remove_file(&copy).unwrap();
        std::os::unix::fs::symlink(payload["full_report"]["path"].as_str().unwrap(), &copy)
            .unwrap();
        arch.reject(&[]);
    }
}

#[test]
fn compact_feedback_retains_full_unfiltered_evidence_and_pinned_delivery_commands() {
    let root = setup();
    let path = root.path();
    std::fs::write(path.join("hello.txt"), "wrong\r\n").unwrap();
    let args = [
        "check",
        "--task",
        "task.yaml",
        "--policy-ref",
        "selected-policy",
        "--profile",
        "quick",
        "--feedback",
    ];
    let initial = report(&cli(path, &args), 1);
    let original = full(&initial);
    assert_eq!(initial["pending_delivery_checks"]["total"], 1);
    assert_eq!(initial["delivery_ready"], false);
    assert_eq!(initial["findings"]["total"], 1);
    let mut filtered = args.to_vec();
    filtered.extend(["--severity", "warning"]);
    let warning = report(&cli(path, &filtered), 1);
    assert_eq!(warning["findings"]["filtered"], 1);
    assert_eq!(full(&warning)["summary"]["diagnostics_total"], 1);
    git(path, &["add", "hello.txt"]);
    git(path, &["commit", "-qm", "bad input"]);
    git(path, &["branch", "-f", "selected-policy", "HEAD"]);
    assert_eq!(
        recheck(path, &initial["recheck"]["argv"], 1)["policy"]["resolved_commit"],
        original["policy"]["resolved_commit"]
    );
    std::fs::write(path.join("hello.txt"), "repaired\n").unwrap();
    let repaired = recheck(path, &initial["delivery_recheck"]["argv"], 0);
    assert_eq!(repaired["profile"], "full");
    assert_eq!(repaired["plan"]["task_id"], "behavior");
    assert!(
        repaired["plan"]["pending_delivery_checks"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_ne!(
        repaired["snapshot"]["content_digest"],
        original["snapshot"]["content_digest"]
    );
    std::fs::write(path.join("hello.txt"), "regression\r\n").unwrap();
    recheck(path, &initial["delivery_recheck"]["argv"], 1);
    // Deleting old evidence never changes the archived snapshot or grants acceptance.
    std::fs::remove_file(initial["full_report"]["path"].as_str().unwrap()).unwrap();
    assert!(
        initial["evidence_availability"]
            .as_str()
            .unwrap()
            .starts_with("not_rechecked")
    );
}

#[test]
fn full_task_feedback_distinguishes_repository_checks_from_delivery_selection() {
    let root = setup();
    let args = ["--task", "task.yaml", "--feedback"];
    let core = report(&core_repository::check(root.path(), &args), 0);
    let delivery = report(
        &cli(root.path(), &["check", "--task", "task.yaml", "--feedback"]),
        0,
    );
    for (result, scope, ready) in [(&core, "repository", false), (&delivery, "delivery", true)] {
        assert_eq!(result["scope"], "task");
        assert_eq!(result["task"]["id"]["text"], "behavior");
        assert_eq!(full(result)["selection"]["mode"], scope);
        assert_eq!(result["delivery_ready"], ready);
    }
}

#[test]
fn feedback_envelopes_keep_repair_pointers_under_partial_budget_pressure() {
    let root = fixture();
    let path = root.path();
    std::fs::write(
        path.join("qualitygate.yaml"),
        "schema_version: 1\nrules: {line-ending: {}}\n",
    )
    .unwrap();
    for index in 0..15 {
        std::fs::write(path.join(format!("test-{index}.txt")), "example\r\n").unwrap();
    }
    let run = cli(
        path,
        &[
            "check",
            "--worktree",
            "--feedback",
            "--envelope",
            "--delivery-eligibility",
            "--feedback-max-bytes",
            "6144",
            "--format",
            "json",
        ],
    );
    assert!(run.stdout.len() <= 6144);
    let envelope = report(&run, 1);
    qualitygate::domain::decision_envelope::DecisionEnvelope::parse(&run.stdout).unwrap();
    assert_eq!(envelope["delivery_eligibility"]["eligible"], false);
    let feedback = &envelope["payload"];
    let original = full(feedback);
    let receipt = Archive::from_output(&run, feedback).replay(&[], 1);
    assert_eq!(receipt["truncated"], true);
    assert_eq!(receipt["decision_protocol"], "1.2.0");
    let findings = &feedback["findings"];
    let items = findings["items"].as_array().unwrap();
    assert!(!items.is_empty());
    assert!(findings["omitted"].as_u64().unwrap() > 0);
    assert_eq!(
        findings["total"],
        findings["omitted"].as_u64().unwrap() + items.len() as u64
    );
    assert_eq!(feedback["truncated"], true);
    for item in items {
        let source = original
            .pointer(item["report_pointer"].as_str().unwrap())
            .unwrap();
        assert_eq!(source["fingerprint"], item["fingerprint"]["text"]);
    }
}

#[test]
fn minimum_feedback_budget_shows_the_single_repair_and_its_source() {
    let root = fixture();
    let path = root.path();
    std::fs::write(
        path.join("qualitygate.yaml"),
        "schema_version: 1\nrules: {line-ending: {enabled: true}}\n",
    )
    .unwrap();
    std::fs::write(path.join("hello.txt"), "wrong\r\n").unwrap();
    let run = cli(
        path,
        &[
            "check",
            "--worktree",
            "--profile",
            "full",
            "--feedback",
            "--feedback-max-bytes",
            "4096",
        ],
    );
    assert!(run.stdout.len() <= 4096);
    let output = report(&run, 1);
    let original = full(&output);
    let finding = &output["findings"]["items"][0];
    assert_eq!(output["findings"]["omitted"], 0);
    assert_eq!(finding["file"]["text"], "hello.txt");
    let source = original
        .pointer(finding["report_pointer"].as_str().unwrap())
        .unwrap();
    assert_eq!(finding["fix"]["text"], source["fix"]);
    assert!(!finding["fix"]["text"].as_str().unwrap().is_empty());
}

#[test]
fn path_and_policy_changes_preserve_scope_and_cannot_remove_acceptance() {
    let root = setup();
    let path = root.path();
    for selection in [
        vec!["--path", "hello.txt"],
        vec!["--worktree", "--path", "hello.txt"],
    ] {
        let mut args = vec![
            "check",
            "--task",
            "task.yaml",
            "--policy-ref",
            "selected-policy",
            "--feedback",
        ];
        args.extend(selection);
        let output = report(&cli(path, &args), 0);
        full(&output);
        assert_eq!(output["scope"], "path");
        assert_eq!(output["delivery_ready"], false);
        let complete = recheck(path, &output["delivery_recheck"]["argv"], 0);
        assert_eq!(complete["scope"], "task");
        assert_eq!(
            complete["context"]["delivery_recheck"],
            complete["context"]["recheck"]
        );
    }
    std::fs::write(path.join("task.yaml"), "invalid task").unwrap();
    let output = report(
        &cli(
            path,
            &[
                "check",
                "--task",
                "task.yaml",
                "--policy-ref",
                "selected-policy",
                "--feedback",
            ],
        ),
        2,
    );
    assert_eq!(output["policy"]["changes"], 1);
    assert_eq!(output["execution_gaps"]["total"], 1);
    assert_eq!(full(&output)["plan"]["acceptance"]["behavior"], "behavior");
    assert_eq!(output["gate"]["decision"], "incomplete");
}

#[cfg(unix)]
#[test]
fn simultaneous_findings_and_timeout_remain_visible_with_a_bounded_response() {
    let root = fixture();
    let path = root.path();
    std::fs::write(path.join("qualitygate.yaml"),"schema_version: 1\nrules: {line-ending: {enabled: true}}\nchecks:\n  - id: slow\n    argv: [git, -c, 'alias.slow=!sleep 5', slow]\n    timeout_seconds: 1\n").unwrap();
    std::fs::write(path.join("hello.txt"), "wrong\r\n").unwrap();
    let result = cli(
        path,
        &["check", "--feedback", "--feedback-max-bytes", "8192"],
    );
    assert!(result.stdout.len() <= 8192);
    let output = report(&result, 2);
    full(&output);
    assert_eq!(output["findings"]["total"], 1);
    assert_eq!(output["execution_gaps"]["items"][0]["status"], "timed_out");
    assert_eq!(
        output["execution_gaps"]["items"][0]["artifacts"]["count"],
        2
    );
}

#[test]
fn malformed_inputs_and_budget_errors_never_synthesize_feedback_success() {
    let root = fixture();
    let missing = report(&cli(root.path(), &["check", "--feedback"]), 2);
    assert_eq!(missing["gate"]["decision"], "incomplete");
    assert!(missing["run_id"].is_null());
    for args in [
        vec!["check", "--feedback-max-bytes", "4096"],
        vec!["check", "--feedback", "--feedback-max-bytes", "1"],
    ] {
        assert_eq!(cli(root.path(), &args).status.code(), Some(2));
    }
}

#[test]
fn staged_replays_reject_a_changed_implicit_base_before_running_checks() {
    let root = setup();
    let path = root.path();
    let original = report(
        &cli(
            path,
            &[
                "check",
                "--staged",
                "--task",
                "task.yaml",
                "--policy-ref",
                "selected-policy",
                "--feedback",
            ],
        ),
        0,
    );
    let replay = recheck(path, &original["delivery_recheck"]["argv"], 0);
    assert_eq!(replay["snapshot"]["base"], original["snapshot"]["base"]);
    git(path, &["commit", "--allow-empty", "-qm", "base moved"]);
    let refused = recheck(path, &original["delivery_recheck"]["argv"], 2);
    assert_eq!(refused["gate"]["decision"], "incomplete");
    assert!(refused.to_string().contains("expected base"));
    assert!(refused["run_id"].is_null());
}
