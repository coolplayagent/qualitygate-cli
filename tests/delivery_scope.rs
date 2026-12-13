mod common;
#[path = "common/repository.rs"]
mod repository;
use common::*;
use serde_json::json;
use std::{path::Path, process::Command};

fn write(root: &Path, name: &str, bytes: impl AsRef<[u8]>) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn commit(root: &Path) {
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "fixture"]);
}

fn policy(root: &Path, exclude: &[&str]) {
    write(
        root,
        "qualitygate.yaml",
        json!({"schema_version":1,"exclude":exclude,"rules":{"line-ending":{}}}).to_string(),
    );
}

#[test]
fn cli_infers_delivery_from_selectors_and_rechecks_without_a_scope_option() {
    let temp = fixture();
    let root = temp.path();
    policy(root, &[]);
    commit(root);
    write(root, "hello.txt", "changed\n");
    git(root, &["add", "hello.txt"]);
    for selector in [
        vec![],
        vec!["--worktree"],
        vec!["--staged"],
        vec!["--path", "hello.txt"],
    ] {
        let mut args = vec!["check", "--format", "json"];
        args.extend(selector);
        let checked = report(&cli(root, &args), 0);
        assert_eq!(checked["selection"]["mode"], "delivery");
        assert_eq!(checked["selection"]["changed_files"], json!(["hello.txt"]));
        let argv = checked["context"]["recheck"]["argv"].as_array().unwrap();
        assert!(!argv.contains(&json!("--scope")));
        let replay: Vec<_> = argv[3..]
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
        let rechecked = report(&cli(root, &replay), 0);
        assert_eq!(
            checked["snapshot"]["verification_digest"],
            rechecked["snapshot"]["verification_digest"]
        );
    }
    commit(root);
    let diff = report(
        &cli(
            root,
            &["check", "--diff", "HEAD~1..HEAD", "--format", "json"],
        ),
        0,
    );
    assert_eq!(diff["selection"]["mode"], "delivery");
    assert_eq!(diff["selection"]["changed_files"], json!(["hello.txt"]));
    for removed in ["delivery", "repository"] {
        let rejected = cli(root, &["check", "--scope", removed]);
        assert_eq!(rejected.status.code(), Some(2));
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains("unexpected argument '--scope'")
        );
    }
    let help = cli(root, &["check", "--help"]);
    assert!(help.status.success());
    assert!(!String::from_utf8_lossy(&help.stdout).contains("--scope"));
}

fn replay_args<'a>(checked: &'a serde_json::Value, kind: &str) -> Vec<&'a str> {
    checked["context"][kind]["argv"].as_array().unwrap()[3..]
        .iter()
        .map(|arg| arg.as_str().unwrap())
        .collect()
}

#[test]
fn content_pinned_delivery_recheck_refuses_changed_bytes_while_default_follows_worktree() {
    const FLAG: &str = "--expect-content-digest";
    let repo = fixture();
    let root = repo.path();
    policy(root, &[]);
    write(root, "other.txt", "initial\n");
    commit(root);
    write(root, "hello.txt", "changed\n");
    write(root, "other.txt", "violation\r\n");

    let mut selection = vec![
        "check",
        "--worktree",
        "--path",
        "hello.txt",
        "--format",
        "json",
    ];
    let initial = report(&cli(root, &selection), 0);
    let expected = initial["snapshot"]["content_digest"].as_str().unwrap();
    let unpinned = replay_args(&initial, "delivery_recheck");
    assert!(!replay_args(&initial, "recheck").contains(&FLAG));
    assert!(!unpinned.contains(&FLAG));

    selection.extend([FLAG, expected]);
    let pinned = report(&cli(root, &selection), 0);
    for kind in ["recheck", "delivery_recheck"] {
        let args = replay_args(&pinned, kind);
        assert_eq!(args.iter().filter(|arg| **arg == FLAG).count(), 1);
        assert!(args.windows(2).any(|pair| pair == [FLAG, expected]));
    }
    let bound = replay_args(&pinned, "delivery_recheck");
    let unchanged = report(&cli(root, &bound), 1);
    assert_eq!(unchanged["scope"], "delivery");
    assert_eq!(unchanged["snapshot"]["content_digest"], expected);
    assert_eq!(unchanged["gate"]["decision"], "fail");

    // Only bytes outside the originally selected path change. The base remains fixed.
    write(root, "other.txt", "repaired\n");
    let followed = report(&cli(root, &unpinned), 0);
    let actual = followed["snapshot"]["content_digest"].as_str().unwrap();
    assert_ne!(actual, expected);
    assert_eq!(followed["snapshot"]["base"], initial["snapshot"]["base"]);
    assert_eq!(followed["snapshot"]["head"], initial["snapshot"]["head"]);
    assert_eq!(followed["gate"]["decision"], "pass");

    let audit = tempfile::tempdir().unwrap();
    let packages = tempfile::tempdir().unwrap();
    let mut args = bound;
    args.extend(["--output-dir", audit.path().to_str().unwrap()]);
    for export in [false, true] {
        if export {
            args.extend(["--export-delivery", packages.path().to_str().unwrap()]);
        }
        let refused = report(&cli(root, &args), 2);
        assert_eq!(refused["gate"]["decision"], "incomplete");
        assert_eq!(refused["gate"]["complete"], false);
        assert!(refused["run_id"].is_null());
        assert!(
            refused["gate"]["blockers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|reason| {
                    let message = reason.as_str().unwrap();
                    message.contains(expected) && message.contains(actual)
                })
        );
        assert_eq!(std::fs::read_dir(audit.path()).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(packages.path()).unwrap().count(), 0);
    }

    // An explicit new expectation can export the bytes that actually passed.
    let mut repinned = unpinned;
    repinned.extend([
        FLAG,
        actual,
        "--export-delivery",
        packages.path().to_str().unwrap(),
    ]);
    let exported = report(&cli(root, &repinned), 0);
    assert_eq!(exported["report"]["snapshot"]["content_digest"], actual);
    assert_eq!(
        exported["delivery"]["snapshot"],
        exported["report"]["snapshot"]
    );
    assert!(Path::new(exported["delivery"]["artifact"]["path"].as_str().unwrap()).is_file());
}

#[test]
fn pinned_feedback_and_envelopes_refuse_stale_inputs_before_producers_run() {
    let repo = fixture();
    let root = repo.path();
    let outside = tempfile::tempdir().unwrap();
    let marker = outside.path().join("producer-ran.git");
    let configuration = json!({
        "schema_version":1, "rules":{"line-ending":{}},
        "checks":[{"id":"producer","argv":["git","init","--quiet","--bare",marker],
            "tools":[{"id":"git","argv":["git","--version"]}]}],
        "profiles":{"quick":{"include":["line-ending"]},"full":{"include":["line-ending","producer"]}}
    });
    write(root, "qualitygate.yaml", configuration.to_string());
    commit(root);
    write(root, "hello.txt", "candidate A\n");
    let initial = report(
        &cli(root, &["check", "--profile", "quick", "--format", "json"]),
        0,
    );
    let expected = initial["snapshot"]["content_digest"].as_str().unwrap();
    assert!(!marker.exists());
    let args = [
        "check",
        "--worktree",
        "--format",
        "json",
        "--expect-content-digest",
        expected,
    ];
    write(root, "hello.txt", "candidate B\n");
    for extra in [
        vec!["--feedback"],
        vec!["--envelope", "--delivery-eligibility"],
        vec!["--feedback", "--envelope", "--delivery-eligibility"],
    ] {
        let refused = report(&cli(root, &[args.as_slice(), &extra].concat()), 2);
        assert_eq!(refused["gate"]["decision"], "incomplete");
        assert!(refused["gate"]["blockers"].to_string().contains(expected));
        assert!(refused["run_id"].is_null());
        assert!(!marker.exists());
    }
    // Restoring the actual bytes permits a new full run. Both suggested argv
    // arrays preserve the caller's explicit selection.
    write(root, "hello.txt", "candidate A\n");
    let complete = report(
        &cli(
            root,
            &[
                args.as_slice(),
                &["--feedback", "--envelope", "--delivery-eligibility"],
            ]
            .concat(),
        ),
        0,
    );
    assert!(marker.join("HEAD").is_file());
    assert_eq!(complete["delivery_eligibility"]["eligible"], true);
    for kind in ["recheck", "delivery_recheck"] {
        let replay = complete["payload"][kind]["argv"].as_array().unwrap();
        assert_eq!(
            replay
                .iter()
                .filter(|arg| **arg == "--expect-content-digest")
                .count(),
            1
        );
        assert!(
            replay
                .windows(2)
                .any(|pair| pair[0] == "--expect-content-digest" && pair[1] == expected)
        );
    }
}

#[test]
fn expected_content_digest_requires_the_canonical_sha256_spelling() {
    let repo = fixture();
    let root = repo.path();
    policy(root, &[]);
    let lower = "ab".repeat(32);
    for invalid in [
        lower.clone(),
        format!("sha256:{}", lower.to_uppercase()),
        "sha256:ab".into(),
    ] {
        let refused = report(
            &cli(
                root,
                &[
                    "check",
                    "--format",
                    "json",
                    "--expect-content-digest",
                    &invalid,
                ],
            ),
            2,
        );
        assert_eq!(refused["gate"]["decision"], "incomplete");
        assert!(
            refused["gate"]["blockers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|reason| {
                    let message = reason.as_str().unwrap();
                    message.contains("--expect-content-digest") && message.contains("sha256:")
                })
        );
    }
}

#[test]
fn exclusion_precedes_content_limits_and_binds_delivery_and_repository_inputs() {
    let temp = fixture();
    let root = temp.path();
    policy(root, &["legacy/**"]);
    write(root, "legacy/demo.bin", vec![0; 9 * 1024 * 1024]);
    commit(root);
    write(root, "hello.txt", "changed\n");
    let preflight = report(&cli(root, &["init", "--format", "json"]), 0);
    assert_eq!(preflight["snapshot_preflight"]["excluded_file_count"], 1);
    assert_eq!(preflight["snapshot_preflight"]["oversized_file_count"], 0);
    let delivered = report(&cli(root, &["check", "--format", "json"]), 0);
    assert_eq!(delivered["scope"], "delivery");
    assert_eq!(
        delivered["selection"]["excluded_paths"],
        json!(["legacy/demo.bin"])
    );
    assert_eq!(
        delivered["selection"]["changed_files"],
        json!(["hello.txt"])
    );
    assert_eq!(delivered["selection"]["changed_lines"], 1);
    let whole = report(&repository::check(root, &[]), 0);
    assert_ne!(
        delivered["snapshot"]["verification_digest"],
        whole["snapshot"]["verification_digest"]
    );
    assert_eq!(
        delivered["selection"]["execution_context_digest"],
        whole["selection"]["execution_context_digest"]
    );
    assert!(
        !delivered["context"]["recheck"]["argv"]
            .as_array()
            .unwrap()
            .contains(&json!("--scope"))
    );
    assert_eq!(whole["context"]["recheck"]["argv"], json!([]));
    assert!(
        !whole["context"]["delivery_recheck"]["argv"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    policy(root, &[]);
    report(&cli(root, &["check", "--format", "json"]), 2);
}

#[test]
fn staged_and_diff_use_selected_policy_not_dirty_exclusions() {
    let temp = fixture();
    let root = temp.path();
    policy(root, &[]);
    write(root, "legacy/demo.bin", vec![0; 3 * 1024 * 1024]);
    commit(root);
    policy(root, &["legacy/**"]);
    report(&cli(root, &["check", "--format", "json"]), 0);
    report(&cli(root, &["check", "--staged", "--format", "json"]), 2);
    report(
        &cli(
            root,
            &["check", "--diff", "HEAD~1..HEAD", "--format", "json"],
        ),
        2,
    );
    git(root, &["add", "qualitygate.yaml"]);
    report(&cli(root, &["check", "--staged", "--format", "json"]), 0);
    commit(root);
    policy(root, &[]);
    report(
        &cli(
            root,
            &["check", "--diff", "HEAD~1..HEAD", "--format", "json"],
        ),
        0,
    );
    report(
        &cli(
            root,
            &["check", "--policy-ref", "HEAD~1", "--format", "json"],
        ),
        2,
    );
}

#[test]
fn excluded_policy_and_verification_assets_are_rejected() {
    let temp = fixture();
    let root = temp.path();
    for pattern in [
        "qualitygate.yaml",
        "../legacy/**",
        "!legacy/**",
        "/legacy/**",
        "C:/legacy/**",
    ] {
        policy(root, &[pattern]);
        report(&cli(root, &["check", "--format", "json"]), 2);
    }
    write(root, "protected.txt", "retain me\n");
    write(
        root,
        "qualitygate.yaml",
        "schema_version: 1\nexclude: ['protected.txt']\nverification_assets: ['protected.txt']\n",
    );
    let rejected = report(&cli(root, &["check", "--format", "json"]), 2);
    assert!(
        rejected
            .to_string()
            .contains("protected verification input")
    );
    let preflight = report(&cli(root, &["init", "--format", "json"]), 0);
    assert_eq!(preflight["snapshot_preflight"]["complete"], false);
    assert!(
        preflight["snapshot_preflight"]["reason"]
            .to_string()
            .contains("protected verification input")
    );
}

#[test]
fn delivery_filters_historical_lines_but_retains_context_and_command_failures() {
    let temp = fixture();
    let root = temp.path();
    let external = tempfile::tempdir().unwrap();
    let source = external.path().join("driver.rs");
    let binary = external.path().join(if cfg!(windows) {
        "driver.exe"
    } else {
        "driver"
    });
    std::fs::write(
        &source,
        r#"fn main() {
        if std::env::args().any(|a| a == "--version") { println!("delivery-fixture 1"); return; }
        assert_eq!(std::fs::read_to_string("context.txt").unwrap(), "dependency\n");
        assert!(!std::path::Path::new("legacy/demo.bin").exists());
        println!("{}", std::fs::read_to_string("input.report").unwrap());
        if std::env::args().any(|a| a == "fail") { std::process::exit(9); }
    }"#,
    )
    .unwrap();
    let built = Command::new("rustc")
        .arg(&source)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let mut config = json!({"schema_version":1,"exclude":["legacy/**"],"checks":[{"id":"analyzer","argv":[binary],"tools":[{"id":"producer","argv":[binary,"--version"]}],"reports":[{"path":"stdout.json","format":"diagnostics","from_stdout":true}]}]});
    write(root, "qualitygate.yaml", config.to_string());
    write(root, "src.rs", "historical\nold\n");
    write(root, "context.txt", "dependency\n");
    write(root, "legacy/demo.bin", vec![0; 3 * 1024 * 1024]);
    let finding = |line| json!({"rule":"demo","file":"src.rs","line":line,"message":"finding"});
    write(
        root,
        "input.report",
        json!({"issues":[finding(1)]}).to_string(),
    );
    commit(root);
    write(root, "src.rs", "historical\nnew\n");
    let selected = report(&cli(root, &["check", "--format", "json"]), 0);
    assert_eq!(
        selected["checks"][0]["metadata"]["stdout.json:delivery_filtered"],
        1
    );
    report(&repository::check(root, &[]), 1);
    write(
        root,
        "input.report",
        json!({"issues":[finding(1),finding(2)]}).to_string(),
    );
    let failed = report(&cli(root, &["check", "--format", "json"]), 1);
    assert_eq!(
        failed["checks"][0]["diagnostics"].as_array().unwrap().len(),
        1
    );
    write(root, "input.report", json!({"issues":[]}).to_string());
    config["checks"][0]["argv"]
        .as_array_mut()
        .unwrap()
        .push(json!("fail"));
    write(root, "qualitygate.yaml", config.to_string());
    let incomplete = report(&cli(root, &["check", "--format", "json"]), 2);
    assert!(
        incomplete
            .to_string()
            .contains("unexpected analyzer exit code")
    );
    let reports = config["checks"][0]
        .as_object_mut()
        .unwrap()
        .remove("reports")
        .unwrap();
    write(root, "qualitygate.yaml", config.to_string());
    let failed = report(&cli(root, &["check", "--format", "json"]), 1);
    assert!(failed.to_string().contains("Command exited"));
    config["checks"][0]["reports"] = reports;
    config["exclude"]
        .as_array_mut()
        .unwrap()
        .push(json!("context.txt"));
    write(root, "qualitygate.yaml", config.to_string());
    let incomplete = report(&cli(root, &["check", "--format", "json"]), 2);
    assert_eq!(incomplete["gate"]["complete"], false);
}

#[test]
fn deleted_renamed_and_binary_changes_are_reported_without_invented_lines() {
    let temp = fixture();
    let root = temp.path();
    policy(root, &[]);
    write(root, "old.txt", "moved\n");
    write(root, "binary.bin", [0, 1]);
    commit(root);
    std::fs::rename(root.join("old.txt"), root.join("new.txt")).unwrap();
    std::fs::remove_file(root.join("hello.txt")).unwrap();
    write(root, "binary.bin", [0, 2]);
    let checked = report(&cli(root, &["check", "--format", "json"]), 0);
    assert_eq!(
        checked["selection"]["changed_files"],
        json!(["binary.bin", "hello.txt", "new.txt"])
    );
    assert_eq!(checked["selection"]["empty_delivery"], false);
    commit(root);
    let empty = report(&cli(root, &["check", "--format", "json"]), 0);
    assert_eq!(empty["selection"]["empty_delivery"], true);
    assert!(
        empty["verification"]["known_limits"]
            .to_string()
            .contains("no unexcluded changed files")
    );
}

#[test]
fn surplus_rename_copies_remain_added_and_subject_to_delivery_rules() {
    let temp = fixture();
    let root = temp.path();
    write(
        root,
        "qualitygate.yaml",
        json!({"schema_version":1,"rules":{
            "line-ending":{}, "todo-marker":{"severity":"error"}
        }})
        .to_string(),
    );
    let content = "// TODO: review\r\nfn example() {}\r\n";
    write(root, "old.rs", content);
    commit(root);
    std::fs::rename(root.join("old.rs"), root.join("a.rs")).unwrap();
    write(root, "b.rs", content);
    let mut binding = None;
    for selector in [
        vec!["--worktree"],
        vec!["--staged"],
        vec!["--path", "b.rs"],
        vec!["--diff", "HEAD~1..HEAD"],
    ] {
        if selector[0] == "--staged" {
            git(root, &["add", "."]);
        } else if selector[0] == "--diff" {
            commit(root);
        }
        let mut args = vec!["check", "--format", "json"];
        args.extend(selector);
        let checked = report(&cli(root, &args), 1);
        assert_eq!(checked["gate"]["complete"], true);
        assert_eq!(checked["selection"]["changed_lines"], 2);
        for id in ["line-ending", "todo-marker"] {
            let check = checked["checks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|check| check["id"] == id)
                .unwrap();
            let diagnostics = check["diagnostics"].as_array().unwrap();
            assert_eq!(diagnostics.len(), 1);
            assert_eq!(diagnostics[0]["file"], "b.rs");
            if id == "todo-marker" {
                assert_eq!(diagnostics[0]["range"]["start_line"], 1);
            }
        }
        binding = Some(checked["snapshot"]["content_digest"].clone());
    }
    write(root, "b.rs", "// reviewed\nfn example() {}\n");
    let repaired = report(
        &cli(root, &["check", "--base", "HEAD~1", "--format", "json"]),
        0,
    );
    assert_eq!(repaired["gate"]["complete"], true);
    assert_eq!(repaired["selection"]["changed_lines"], 2);
    assert_ne!(
        Some(repaired["snapshot"]["content_digest"].clone()),
        binding
    );
}

#[path = "delivery_scope/resources.rs"]
mod resources;
