mod common;

use common::{cli, fixture, git, report};
use serde_json::{Value, json};
use std::{fs, path::Path};

const CHECK: &str = "architecture-coverage";
const SOURCE: &str = "src/foo/Bar.java";

fn settings(required: bool) -> Value {
    json!({"schema_version":1, "rulesets":[],
        "architecture":{"path":"architecture.yaml","source_paths":["src/**"],"require_mapping":required}})
}

fn write(root: &Path, path: &str, content: &[u8]) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn yaml(root: &Path, path: &str, value: &Value) {
    write(
        root,
        path,
        serde_norway::to_string(value).unwrap().as_bytes(),
    );
}

fn inventory(root: &Path, paths: &[(&str, &[&str])]) {
    let elements: Vec<_> = paths
        .iter()
        .map(|(id, globs)| {
            json!({
                "id":id, "kind":"module", "paths":globs
            })
        })
        .collect();
    yaml(
        root,
        "architecture.yaml",
        &json!({"schema_version":1, "elements":elements,
        "interfaces":[{"id":"api","direction":"provided","element":paths[0].0}],"edges":[]}),
    );
}

fn check(root: &Path, extra: &[&str], code: i32) -> Value {
    let mut args = vec!["check", "--format", "json"];
    args.extend_from_slice(extra);
    report(&cli(root, &args), code)
}

fn result(report: &Value) -> &Value {
    let order = report["plan"]["execution_order"].as_array().unwrap();
    let checks = report["checks"].as_array().unwrap();
    assert_eq!(
        order,
        &checks.iter().map(|c| c["id"].clone()).collect::<Vec<_>>()
    );
    checks.iter().find(|c| c["id"] == CHECK).unwrap()
}

#[test]
fn changed_files_have_stable_ownership_evidence_and_unambiguous_verdicts() {
    let repo = fixture();
    let root = repo.path();
    yaml(root, "qualitygate.yaml", &settings(true));
    inventory(root, &[("core", &["src/core/**"])]);
    write(root, SOURCE, b"class Bar {}\n");
    let failed = check(root, &[], 1);
    let check_result = result(&failed);
    assert_eq!(check_result["metadata"]["architecture"]["elements"], 1);
    assert_eq!(check_result["metadata"]["architecture"]["interfaces"], 1);
    let diagnostic = &check_result["diagnostics"][0];
    assert_eq!(diagnostic["file"], SOURCE);
    assert_eq!(diagnostic["evidence"]["code"], "unmapped_element");
    assert_eq!(diagnostic["evidence"]["path"], SOURCE);
    assert_eq!(diagnostic["evidence"]["matched_elements"], json!([]));
    let repeated = check(root, &["--profile", "quick"], 1);
    assert_eq!(
        result(&repeated)["diagnostics"][0]["fingerprint"],
        diagnostic["fingerprint"]
    );
    yaml(root, "qualitygate.yaml", &settings(false));
    check(root, &[], 0);
    inventory(root, &[("core", &["src/**", "src/foo/**"])]);
    check(root, &[], 0);
    inventory(root, &[("z", &["src/**"]), ("a", &["src/foo/**"])]);
    for required in [false, true] {
        yaml(root, "qualitygate.yaml", &settings(required));
        let blocked = check(root, &[], 2);
        assert_eq!(blocked["gate"]["complete"], false);
        assert!(
            result(&blocked)["execution"]["reason"]
                .as_str()
                .unwrap()
                .contains("ambiguous element mapping")
        );
    }
    write(root, "docs/guide.md", b"Documentation\n");
    let scoped = check(root, &["--path", "docs/guide.md"], 0);
    assert_eq!(result(&scoped)["diagnostics"], json!([]));
}

#[test]
fn rename_deletion_and_docs_only_follow_snapshot_paths() {
    let repo = fixture();
    let root = repo.path();
    yaml(root, "qualitygate.yaml", &settings(true));
    inventory(root, &[("java", &["src/foo/**"])]);
    write(root, SOURCE, b"class Bar {}\n");
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "reviewed model"]);
    write(root, "tests/case.txt", b"case\n");
    assert_eq!(result(&check(root, &[], 0))["diagnostics"], json!([]));
    fs::create_dir(root.join("src/moved")).unwrap();
    fs::rename(root.join(SOURCE), root.join("src/moved/Bar.java")).unwrap();
    assert_eq!(
        result(&check(root, &[], 1))["diagnostics"][0]["file"],
        "src/moved/Bar.java"
    );
    fs::remove_file(root.join("src/moved/Bar.java")).unwrap();
    inventory(root, &[("java", &["src/moved/**"])]);
    assert_eq!(
        result(&check(root, &[], 1))["diagnostics"][0]["file"],
        SOURCE
    );
}

#[test]
fn moving_and_editing_a_file_checks_both_snapshot_paths() {
    let repo = fixture();
    let root = repo.path();
    const DESTINATION: &str = "src/moved/Bar.java";
    let mut source = "class Bar {\n".to_owned();
    for index in 0..50 {
        source.push_str(&format!("    int field{index};\n"));
    }
    source.push_str("}\n");
    yaml(root, "qualitygate.yaml", &settings(true));
    inventory(root, &[("java", &["src/foo/**"])]);
    write(root, SOURCE, source.as_bytes());
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "baseline element"]);

    fs::create_dir(root.join("src/moved")).unwrap();
    git(root, &["mv", SOURCE, DESTINATION]);
    inventory(root, &[("java", &["src/moved/**"])]);
    git(root, &["add", "architecture.yaml"]);
    let unchanged_move = check(root, &["--staged"], 0);
    assert_eq!(result(&unchanged_move)["matched_entities"], 1);

    source.push_str("// Reviewed.\n");
    write(root, DESTINATION, source.as_bytes());
    git(root, &["add", DESTINATION]);
    let edited_move = check(root, &["--staged"], 1);
    let coverage = result(&edited_move);
    assert_eq!(coverage["matched_entities"], 2);
    assert_eq!(coverage["diagnostics"].as_array().unwrap().len(), 1);
    assert_eq!(coverage["diagnostics"][0]["file"], SOURCE);
    assert_eq!(
        coverage["diagnostics"][0]["evidence"]["code"],
        "unmapped_element"
    );
}

#[test]
fn doctor_returns_independent_model_errors_and_invalid_inputs_prevent_execution() {
    let repo = fixture();
    let root = repo.path();
    let marker = root.join("unexpected.git");
    let mut config = settings(true);
    config["checks"] = json!([{"id":"marker","argv":["git","init","--bare", marker]}]);
    yaml(root, "qualitygate.yaml", &config);
    yaml(
        root,
        "architecture.yaml",
        &json!({"schema_version":1,"elements":[
        {"id":"core","kind":"module","paths":["src/**"]},
        {"id":"core","kind":"module","paths":["../escape"]}],
        "interfaces":[{"id":"api","element":"missing"}],"edges":[]}),
    );
    let full = report(&cli(root, &["doctor", "--format", "json"]), 2);
    qualitygate::config::preflight_schema::validate_doctor(&full).unwrap();
    let summary = report(&cli(root, &["doctor", "--summary", "--format", "json"]), 2);
    qualitygate::config::preflight_schema::validate_doctor_summary(&summary).unwrap();
    for response in [&full, &summary] {
        assert_eq!(response["schema_version"], 2);
        assert_eq!(response["complete"], false);
        let diagnostics = response["diagnostics"].as_array().unwrap();
        for (code, id) in [
            ("architecture.duplicate_element", "core"),
            ("architecture.path_escape", "core"),
            ("architecture.unknown_element", "api"),
            ("architecture.interface_direction", "api"),
        ] {
            assert!(
                diagnostics.iter().any(|d| d["code"] == code
                    && d["field"].as_str().is_some_and(|field| field.contains(id))),
                "{diagnostics:?}"
            );
        }
    }
    for contents in [
        None,
        Some("schema_version: 1\nelements: []\n"),
        Some("bad: ["),
    ] {
        if let Some(contents) = contents {
            write(root, "architecture.yaml", contents.as_bytes());
        }
        let failed = check(root, &[], 2);
        assert_eq!(failed["gate"]["complete"], false);
        assert!(failed.get("checks").is_none());
        assert!(!marker.exists());
    }
}

#[test]
fn optional_model_advisory_keeps_doctor_probes_and_legacy_checks_active() {
    let repo = fixture();
    let root = repo.path();
    yaml(
        root,
        "qualitygate.yaml",
        &json!({"schema_version":1,"rulesets":[],
        "checks":[{"id":"git-version","argv":["git","--version"],"tools":[{"id":"git","argv":["git","--version"]}]}]}),
    );
    let output = report(
        &cli(root, &["doctor", "--probe-tools", "--format", "json"]),
        0,
    );
    qualitygate::config::preflight_schema::validate_doctor(&output).unwrap();
    assert_eq!(output["complete"], true);
    assert_eq!(output["checks"][0]["probes"][0]["complete"], true);
    assert_eq!(output["schema_version"], 1);
    assert_eq!(output["diagnostics"], json!([]));
    assert!(
        output["next_steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|step| step["action"] == "architecture.model_missing")
    );
    let checked = check(root, &[], 0);
    assert_eq!(checked["plan"]["execution_order"], json!(["git-version"]));
}
