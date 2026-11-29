mod common;
use common::{cli, fixture, report};
use serde_json::json;
use std::{fs, path::Path};

#[test]
fn rule_health_cli_aggregates_real_report_shapes_and_exports_their_schema() {
    let directory = fixture();
    let root = directory.path();
    let retained = root.join("reports");
    fs::create_dir(&retained).unwrap();
    for entry in fs::read_dir(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rule_health/three_runs"),
    )
    .unwrap()
    {
        let entry = entry.unwrap();
        fs::copy(entry.path(), retained.join(entry.file_name())).unwrap();
    }
    let args = |format| {
        [
            "rules",
            "health",
            "--reports",
            "reports",
            "--format",
            format,
        ]
    };
    let value = report(&cli(root, &args("json")), 0);
    assert_eq!(
        value["rules"],
        json!([{
            "rule":"X","runs":3,"pass":2,"fail":1,"incomplete":0,"diagnostics":1,"suppressed":1,
            "unmatched_suppressions":0,"matched_entities":6,"first_seen":1000,"last_seen":3001
        }])
    );
    let schema = report(
        &cli(root, &["schema", "rule-health", "--format", "json"]),
        0,
    );
    assert!(
        jsonschema::draft202012::new(&schema)
            .unwrap()
            .is_valid(&value)
    );
    for format in ["table", "markdown"] {
        let output = cli(root, &args(format));
        assert!(output.status.success());
        let text = String::from_utf8(output.stdout).unwrap();
        for field in ["rule", "runs", "pass", "fail", "suppressed"] {
            assert!(text.lines().next().unwrap().contains(field), "{text}");
        }
    }
    fs::write(retained.join("invalid.json"), "truncated{").unwrap();
    let incomplete = report(&cli(root, &args("json")), 2);
    assert_eq!(incomplete["gate"]["complete"], false);
    assert!(
        incomplete["gate"]["blockers"]
            .to_string()
            .contains("invalid.json")
    );
    assert!(incomplete.get("rules").is_none());
    fs::remove_dir_all(&retained).unwrap();
    assert_eq!(
        report(&cli(root, &args("json")), 2)["gate"]["complete"],
        false
    );
    fs::create_dir(&retained).unwrap();
    assert_eq!(
        report(&cli(root, &args("json")), 2)["gate"]["complete"],
        false
    );
}
