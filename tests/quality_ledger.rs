mod common;
use common::{cli, fixture, git, report};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn policy() -> Value {
    json!({"schema_version":1, "rules":{"line-ending":{}},
        "checks":[{"id":"version","argv":["git","--version"]}]})
}
fn write(root: &Path, policy: &Value) {
    fs::write(
        root.join("qualitygate.yaml"),
        serde_norway::to_string(policy).unwrap(),
    )
    .unwrap();
}
fn check(root: &Path, code: i32) -> Value {
    report(&cli(root, &["check", "--format", "json"]), code)
}
fn line(report: &Value) -> &Value {
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "line-ending")
        .unwrap()
}

#[test]
fn suppression_partitions_fingerprints_and_preserves_the_machine_decision() {
    let repo = fixture();
    let root = repo.path();
    let mut policy = policy();
    write(root, &policy);
    fs::write(root.join("hello.txt"), "changed\r\n").unwrap();
    let before = check(root, 1);
    let fingerprint = &line(&before)["diagnostics"][0]["fingerprint"];
    policy["suppressions"] = json!([{"id":"reviewed","rule_id":"line-ending","fingerprint":fingerprint,
        "category":"false_positive","reason":"Protocol fixture requires CRLF","owner":"test-owner"}]);
    write(root, &policy);
    let envelope = report(&cli(root, &["check", "--envelope", "--format", "json"]), 0);
    assert_eq!(envelope["protocol_version"], "1.1.0");
    assert_eq!(envelope["summary"]["suppressed"], 1);
    let payload = &envelope["payload"];
    assert_eq!(payload["summary"]["suppressed"], 1);
    assert_eq!(line(payload)["diagnostics"], json!([]));
    let suppressed = &line(payload)["suppressed_diagnostics"];
    assert_eq!(suppressed.as_array().unwrap().len(), 1);
    assert_eq!(suppressed[0]["fingerprint"], *fingerprint);
    assert!(
        !suppressed[0]["recheck"]["argv"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        line(payload)["metadata"]["suppressions"][0]["id"],
        "reviewed"
    );
    let schema = report(&cli(root, &["schema", "decision", "--format", "json"]), 0);
    assert!(
        jsonschema::validator_for(&schema)
            .unwrap()
            .is_valid(&envelope)
    );
    fs::write(root.join("hello.txt"), "changed\n").unwrap();
    let clean = check(root, 0);
    assert_eq!(line(&clean)["metadata"]["unmatched_suppressions"], 1);
    fs::write(root.join("hello.txt"), "changed\r\n").unwrap();
    policy["suppressions"][0]["expires_on"] = json!("2000-02-29");
    policy["rules"]["line-ending"]["required"] = json!(false);
    write(root, &policy);
    let expired = check(root, 2);
    let reason = line(&expired)["execution"]["reason"].as_str().unwrap();
    for word in [
        "expired suppression",
        "reviewed",
        "test-owner",
        "2000-02-29",
    ] {
        assert!(reason.contains(word));
    }
    assert_eq!(
        line(&expired)["diagnostics"][0]["fingerprint"],
        *fingerprint
    );
    assert_eq!(expired["summary"]["suppressed"], 0);
    policy["rules"]["line-ending"]["enabled"] = json!(false);
    write(root, &policy);
    let inactive = check(root, 2);
    assert!(
        inactive["gate"]["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason
                .as_str()
                .is_some_and(|s| s.contains("expired suppression reviewed")))
    );
}

#[test]
fn scoped_exception_operates_on_the_changed_range_before_dispatch() {
    let repo = fixture();
    let root = repo.path();
    let mut policy = policy();
    policy["exceptions"] = json!([{"id":"legacy-eol","rule_id":"line-ending","scope":{"paths":["legacy/**"]},
        "owner":"migration-team","reason":"Existing export format","expires_on":"2099-12-31"}]);
    write(root, &policy);
    git(root, &["add", "qualitygate.yaml"]);
    git(root, &["commit", "-qm", "adopt policy"]);
    fs::create_dir(root.join("legacy")).unwrap();
    fs::write(root.join("legacy/export.txt"), "record\r\n").unwrap();
    let skipped = check(root, 0);
    assert_eq!(line(&skipped)["applicability"], "not_applicable");
    let reason = line(&skipped)["execution"]["reason"].as_str().unwrap();
    for word in ["legacy-eol", "migration-team", "2099-12-31"] {
        assert!(reason.contains(word));
    }
    fs::write(root.join("hello.txt"), "changed\n").unwrap();
    let partial = check(root, 1);
    assert_eq!(
        line(&partial)["metadata"]["exceptions"]["partial"],
        json!(["legacy-eol"])
    );
    assert_eq!(
        line(&partial)["diagnostics"][0]["file"],
        "legacy/export.txt"
    );
    fs::write(root.join("hello.txt"), "initial\n").unwrap();
    let args = ["policy", "exceptions", "list", "--format", "json"];
    assert_eq!(
        report(&cli(root, &args), 0)["exceptions"][0]["status"],
        "active"
    );
    policy["exceptions"][0]["expires_on"] = json!("2000-01-01");
    write(root, &policy);
    git(root, &["commit", "-qam", "expired policy"]);
    let expired = check(root, 2);
    let reason = line(&expired)["execution"]["reason"].as_str().unwrap();
    for word in [
        "expired exception",
        "legacy-eol",
        "migration-team",
        "2000-01-01",
    ] {
        assert!(reason.contains(word));
    }
    let row = &report(&cli(root, &args), 0)["exceptions"][0];
    assert_eq!(row["status"], "expired");
    assert_eq!(row["scope"], json!({"languages":[],"paths":["legacy/**"]}));
    let table = cli(root, &["policy", "exceptions", "list", "--format", "table"]);
    assert!(table.status.success());
    let table = String::from_utf8(table.stdout).unwrap();
    let header = table.lines().next().unwrap();
    for word in ["id", "owner", "expires_on", "status"] {
        assert!(header.contains(word));
    }
}
