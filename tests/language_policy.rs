mod common;

use common::{cli, fixture, git, report};
use serde_json::{Value, json};
use std::{fs, path::Path};

const CHECK: &str = "language-allow-list";

fn policy(root: &Path, languages: &str) {
    fs::write(
        root.join("qualitygate.yaml"),
        format!("schema_version: 1\nrules: {{line-ending: {{}}}}\nlanguages: {languages}\n"),
    )
    .unwrap();
}

fn check(root: &Path, extra: &[&str], code: i32) -> Value {
    let mut args = vec!["check", "--format", "json"];
    args.extend_from_slice(extra);
    report(&cli(root, &args), code)
}

fn result(value: &Value) -> &Value {
    assert!(
        value["plan"]["execution_order"]
            .as_array()
            .unwrap()
            .contains(&json!(CHECK))
    );
    value["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == CHECK)
        .unwrap()
}

#[test]
fn check_classifies_only_added_snapshot_paths_and_reports_unknowns() {
    let repo = fixture();
    let root = repo.path();
    policy(root, "[rust]");
    fs::write(root.join("existing.py"), "# baseline\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "policy"]);
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(root.join("README.md"), "Instructions\n").unwrap();
    fs::write(root.join("existing.py"), "# edited\n").unwrap();
    git(root, &["add", "."]);
    fs::write(root.join("src/A.java"), "class A {}\n").unwrap();

    let staged = check(root, &["--staged"], 0);
    let allowed = result(&staged);
    assert_eq!(allowed["metadata"]["check_id"], CHECK);
    assert_eq!(allowed["metadata"]["allowlist"], json!(["rust"]));
    assert_eq!(allowed["metadata"]["undetected_languages"], 1);
    assert_eq!(allowed["matched_entities"], 1);
    assert_eq!(allowed["diagnostics"], json!([]));
    let worktree = check(root, &[], 1);
    let findings = result(&worktree)["diagnostics"].as_array().unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["file"], "src/A.java");
    assert_eq!(
        findings[0]["evidence"],
        json!({"code":"language-not-allowed","language":"java","path":"src/A.java"})
    );
    assert_eq!(
        result(&check(root, &["--path", "src/main.rs"], 0))["diagnostics"],
        json!([])
    );

    policy(root, "[]");
    let disabled = check(root, &[], 0);
    assert!(
        !disabled["plan"]["execution_order"]
            .as_array()
            .unwrap()
            .contains(&json!(CHECK))
    );
    assert!(
        disabled["checks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["id"] != CHECK)
    );
}

#[test]
fn invalid_allowlist_names_fail_at_cli_and_init_preserves_discovery_gaps() {
    let repo = fixture();
    for (names, evidence) in [
        ("[kotlin]", "Supported languages"),
        ("[rust, rust]", "Duplicate language"),
    ] {
        policy(repo.path(), names);
        let output = cli(repo.path(), &["check", "--format", "json"]);
        assert_eq!(output.status.code(), Some(2));
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(text.contains(evidence), "{text}");
    }
    fs::remove_file(repo.path().join("qualitygate.yaml")).unwrap();
    fs::write(repo.path().join("hello.rb"), "puts 1\n").unwrap();
    let value = report(&cli(repo.path(), &["init", "--format", "json"]), 0);
    assert_eq!(value["config"]["languages"], json!([]));
    assert!(
        value["discovery"]["gaps"]
            .to_string()
            .contains("No syntax adapter for ruby")
    );
}

#[test]
fn matrix_is_schema_valid_and_stable_across_processes() {
    let repo = fixture();
    let first = cli(repo.path(), &["capabilities", "--format", "json"]);
    let second = cli(repo.path(), &["capabilities", "--format", "json"]);
    assert_eq!(first.stdout, second.stdout);
    let matrix = report(&first, 0);
    qualitygate::config::preflight_schema::validate_capabilities(&matrix).unwrap();
    let rows = matrix["languages"].as_array().unwrap();
    let facts = |name: &str| {
        rows.iter().find(|row| row["name"] == name).unwrap()["syntax_capabilities"]
            .as_array()
            .unwrap()
    };
    assert_eq!(facts("shell"), &vec![json!("comments")]);
    assert_eq!(facts("java").len(), 4);
}
