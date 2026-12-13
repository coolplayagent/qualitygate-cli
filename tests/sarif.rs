mod common;
#[path = "common/repository.rs"]
mod repository;
use common::*;
use serde_json::{Value, json};
use std::{path::Path, process::Command};

const DRIVER: &str = r#"
fn main() {
    if std::env::args().any(|arg| arg == "--version") { println!("SARIF fixture 1"); return; }
    let path = std::env::current_dir().unwrap().to_str().unwrap().replace('\\',"/");
    let mut uri = if path.starts_with('/') { "file://".to_owned() } else { "file:///".to_owned() };
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/:-._~".contains(&byte) { uri.push(byte as char); }
        else { uri.push_str(&format!("%{byte:02X}")); }
    }
    let input = std::fs::read_to_string("input.json").unwrap();
    std::fs::write("report.sarif", input.replace("$WORKSPACE", &uri)).unwrap();
}
"#;

fn location(index: usize, start: usize, end: usize) -> Value {
    json!({"physicalLocation":{"artifactLocation":{"index":index},"region":{"startLine":start,"endLine":end}},
        "logicalLocations":[{"fullyQualifiedName":"module::symbol"}]})
}

fn finding(message: &str, locations: Vec<Value>) -> Value {
    json!({"ruleId":"R","message":{"text":message},"locations":locations})
}

fn document(results: Vec<Value>) -> Value {
    json!({"version":"2.1.0","runs":[{
        "tool":{"driver":{"name":"scan","version":"1.0","rules":[{"id":"R"}]}},
        "invocations":[{"executionSuccessful":true}],
        "artifacts":[{"location":{"uri":"src/a%20one.rs","uriBaseId":"ROOT"}},{"location":{"uri":"src/b.rs","uriBaseId":"ROOT"}}],
        "originalUriBaseIds":{"ROOT":{"uri":"$WORKSPACE/"}},
        "results":results
    }]})
}

struct Fixture {
    root: tempfile::TempDir,
    _external: tempfile::TempDir,
    driver: std::path::PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = fixture();
        let external = tempfile::tempdir().unwrap();
        let source = external.path().join("driver.rs");
        let driver = external.path().join(if cfg!(windows) {
            "driver.exe"
        } else {
            "driver"
        });
        std::fs::write(&source, DRIVER).unwrap();
        let built = Command::new("rustc")
            .arg(&source)
            .arg("-o")
            .arg(&driver)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        std::fs::create_dir(root.path().join("src")).unwrap();
        for name in ["a one.rs", "b.rs"] {
            std::fs::write(root.path().join("src").join(name), "old\nchanged\nstable\n").unwrap();
        }
        let fixture = Self {
            root,
            _external: external,
            driver,
        };
        fixture.config("full");
        fixture.input(&document(vec![finding(
            "Historical issue",
            vec![location(0, 1, 1)],
        )]));
        git(fixture.root.path(), &["add", "."]);
        git(
            fixture.root.path(),
            &["commit", "-qm", "baseline SARIF analysis"],
        );
        fixture
    }
    fn config(&self, mode: &str) {
        let mut spec = json!({"path":"report.sarif","format":"sarif","mode":mode});
        if mode == "new_diagnostics" {
            spec["baseline"] = json!("report.sarif");
        }
        let policy = json!({"schema_version":1,"checks":[{
            "id":"static","argv":[self.driver],
            "tools":[{"id":"scan","argv":[self.driver,"--version"]}],
            "reports":[spec]
        }]});
        std::fs::write(
            self.root.path().join("qualitygate.yaml"),
            serde_norway::to_string(&policy).unwrap(),
        )
        .unwrap();
    }
    fn input(&self, value: &Value) {
        std::fs::write(
            self.root.path().join("input.json"),
            serde_json::to_vec(value).unwrap(),
        )
        .unwrap();
    }
    fn run(&self, code: i32) -> Value {
        // Producer identity and baseline comparisons deliberately include history.
        report(&repository::check(self.root.path(), &[]), code)
    }
}

#[test]
fn exported_sarif_round_trips_literal_messages_and_rejects_filtered_clean_views() {
    use qualitygate::{adapters::reports, config::ReportFormat};
    let fixture = Fixture::new();
    let root = fixture.root.path();
    std::fs::write(root.join("src/a one.rs"), "old\nintroduced\nstable\n").unwrap();
    let literal = "use {{key}} with {{0}} or }}";
    fixture.input(&document(vec![finding(literal, vec![location(0, 2, 2)])]));
    let full = cli(root, &["check", "--format", "sarif"]);
    let log = report(&full, 1);
    let run = &log["runs"][0];
    assert_eq!(run["results"][0]["message"]["text"], literal);
    assert_eq!(run["properties"]["qualitygate"]["diagnostics_total"], 1);
    assert_eq!(
        run["results"][0]["locations"][0]["physicalLocation"]["artifactLocation"],
        json!({"uri":"src/a%20one.rs","uriBaseId":"%SRCROOT%"})
    );
    let parsed = reports::parse(ReportFormat::Sarif, &full.stdout).unwrap();
    assert_eq!(parsed.issues.len(), 1);
    assert_eq!(parsed.issues[0].message, "use {key} with {0} or }");
    assert_eq!(parsed.issues[0].file.as_deref(), Some("src/a one.rs"));
    assert_eq!(parsed.issues[0].line, Some(2));
    let mut missing = log.clone();
    missing["runs"][0]["results"] = json!([]);
    assert!(reports::parse(ReportFormat::Sarif, &serde_json::to_vec(&missing).unwrap()).is_err());
    let filtered = cli(
        root,
        &["check", "--format", "sarif", "--severity", "warning"],
    );
    let display = report(&filtered, 1);
    assert_eq!(display["runs"][0]["results"], json!([]));
    assert_eq!(
        display["runs"][0]["properties"]["qualitygate"]["diagnostics_filtered"],
        1
    );
    let error = reports::parse(ReportFormat::Sarif, &filtered.stdout).unwrap_err();
    assert!(error.to_string().contains("unfiltered"), "{error}");
    // Older exports have no filter/gate metadata. Their successful invocation
    // and empty display are indistinguishable from a genuinely clean run.
    let mut legacy = display;
    legacy["runs"][0]
        .as_object_mut()
        .unwrap()
        .remove("properties");
    let error =
        reports::parse(ReportFormat::Sarif, &serde_json::to_vec(&legacy).unwrap()).unwrap_err();
    assert!(
        error.to_string().contains("reports.sarif-reimport.v1"),
        "{error}"
    );
}

#[test]
fn delivery_new_diagnostics_reports_a_duplicate_added_beside_retained_history() {
    let fixture = Fixture::new();
    fixture.config("new_diagnostics");
    std::fs::write(
        fixture.root.path().join("src/a one.rs"),
        "old\nintroduced\nstable\n",
    )
    .unwrap();
    for lines in [[1, 2], [2, 1]] {
        fixture.input(&document(
            lines
                .into_iter()
                .map(|line| finding("Historical issue", vec![location(0, line, line)]))
                .collect(),
        ));
        let checked = report(&cli(fixture.root.path(), &["check", "--format", "json"]), 1);
        let check = &checked["checks"][0];
        assert_eq!(check["diagnostics"].as_array().unwrap().len(), 1);
        assert_eq!(check["diagnostics"][0]["range"]["start_line"], 2);
        assert_eq!(check["metadata"]["report.sarif:delivery_filtered"], 1);
    }
}

#[test]
fn indexed_absolute_paths_compare_fresh_baselines_and_multi_location_ranges() {
    let fixture = Fixture::new();
    fixture.config("new_diagnostics");
    fixture.run(0);
    std::fs::write(
        fixture.root.path().join("src/a one.rs"),
        "prefix\nold\nchanged\nstable\n",
    )
    .unwrap();
    let new = finding("New violation", vec![location(1, 1, 1), location(0, 1, 2)]);
    fixture.input(&document(vec![
        finding("Historical issue", vec![location(0, 2, 2)]),
        new.clone(),
    ]));
    let report = fixture.run(1);
    let check = &report["checks"][0];
    assert_eq!(check["metadata"]["report.sarif:filtered"], 1);
    assert_eq!(check["diagnostics"].as_array().unwrap().len(), 1);
    let identity = check["diagnostics"][0]["fingerprint"].clone();
    let delivery = common::report(&cli(fixture.root.path(), &["check", "--format", "json"]), 1);
    assert_eq!(
        delivery["checks"][0]["metadata"]["report.sarif:delivery_filtered"],
        1
    );
    assert_eq!(
        delivery["checks"][0]["metadata"]["report.sarif:filtered"],
        0
    );
    assert_eq!(
        delivery["checks"][0]["diagnostics"][0]["fingerprint"],
        identity
    );
    assert_eq!(
        delivery["checks"][0]["diagnostics"][0]["file"],
        "src/a one.rs"
    );
    assert_eq!(
        check["diagnostics"][0]["evidence"]["locations"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        check["metadata"]["report.sarif:sarif_runs"][0]["tool"],
        "scan"
    );
    for artifact in check["execution"]["artifacts"].as_array().unwrap() {
        assert!(Path::new(artifact["path"].as_str().unwrap()).is_file());
    }
    fixture.config("changed_lines");
    fixture.input(&document(vec![new.clone()]));
    let report = fixture.run(1);
    let diagnostic = &report["checks"][0]["diagnostics"][0];
    assert_eq!(diagnostic["file"], "src/a one.rs");
    assert_eq!(diagnostic["range"], json!({"start_line":1,"end_line":2}));
    assert_eq!(diagnostic["fingerprint"], identity);
    let mut reversed = new.clone();
    reversed["locations"].as_array_mut().unwrap().reverse();
    fixture.input(&document(vec![reversed]));
    assert_eq!(
        fixture.run(1)["checks"][0]["diagnostics"][0]["fingerprint"],
        identity
    );
    fixture.config("new_diagnostics");
    fixture.input(&document(vec![finding(
        "Historical issue",
        vec![location(0, 2, 2)],
    )]));
    fixture.run(0);
}

#[test]
fn malformed_partial_or_out_of_snapshot_reports_never_pass_and_keep_raw_evidence() {
    let fixture = Fixture::new();
    for (key, value) in [
        ("invocations", json!([{"executionSuccessful":"true"}])),
        (
            "invocations",
            json!([{"executionSuccessful":true,"toolExecutionNotifications":[{"level":"error"}]}]),
        ),
        (
            "externalPropertyFileReferences",
            json!({"results":[{"location":{"uri":"missing.sarif"}}]}),
        ),
        (
            "results",
            json!([{"ruleId":"R","message":{"text":"Unresolved"},"kind":"open"}]),
        ),
        (
            "results",
            json!([{"ruleId":"R","message":{"text":"Old result"},"baselineState":"absent"}]),
        ),
    ] {
        let mut data = document(vec![]);
        data["runs"][0][key] = value;
        fixture.input(&data);
        let output = fixture.run(2);
        assert_eq!(output["checks"][0]["verdict"], Value::Null);
        assert!(
            output["checks"][0]["execution"]["artifacts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|artifact| artifact["path"].as_str().unwrap().ends_with("report-0"))
        );
    }
    fixture.config("changed_lines");
    fixture.input(&document(vec![finding(
        "Outside source",
        vec![location(0, 100, 100)],
    )]));
    fixture.run(2);
    fixture.config("new_diagnostics");
    fixture.input(&document(vec![]));
    fixture.run(0);
    let mut invalid = document(vec![]);
    invalid["runs"][0]["invocations"] = json!([{"executionSuccessful":false}]);
    fixture.input(&invalid);
    git(fixture.root.path(), &["add", "."]);
    git(
        fixture.root.path(),
        &["commit", "-qm", "invalid baseline execution evidence"],
    );
    fixture.input(&document(vec![]));
    let output = fixture.run(2);
    assert_eq!(
        output["checks"][0]["metadata"]["baseline_execution"]["exit_code"],
        0
    );
}

#[test]
fn result_kinds_and_producer_identity_do_not_hide_or_invent_violations() {
    let fixture = Fixture::new();
    let mut passed = finding("Evaluated successfully", vec![]);
    passed["kind"] = json!("pass");
    fixture.input(&document(vec![passed]));
    let output = fixture.run(0);
    assert_eq!(
        output["checks"][0]["metadata"]["report.sarif:sarif_runs"][0]["non_violations"],
        1
    );
    let mut suppressed = finding("Needs repair", vec![location(0, 1, 1)]);
    suppressed["suppressions"] = json!([{"kind":"inSource","status":"accepted"}]);
    fixture.input(&document(vec![suppressed]));
    fixture.run(1);
    fixture.config("new_diagnostics");
    let mut changed_tool = document(vec![finding("Historical issue", vec![location(0, 1, 1)])]);
    changed_tool["runs"][0]["tool"]["driver"]["name"] = json!("different-scan");
    fixture.input(&changed_tool);
    fixture.run(1);
}

#[test]
fn excessive_location_expansion_is_incomplete_preserves_inputs_and_recovers() {
    let fixture = Fixture::new();
    std::fs::write(fixture.root.path().join("src/b.rs"), "changed\n").unwrap();
    let config = std::fs::read(fixture.root.path().join("qualitygate.yaml")).unwrap();
    for (primary, references, symbol) in [
        (1, 1_000, "x".repeat(1_000_000)),
        (256, 1, "x".repeat(1_000_000)),
        (128, 1, "\u{0001}".repeat(65_536)),
    ] {
        let locations = (0..primary)
            .map(|line| {
                json!({
                    "logicalLocations": vec![json!({"index": 0}); references],
                    "physicalLocation": {"region": {"startLine": line + 1}}
                })
            })
            .collect();
        let mut result = finding("Completed analysis", locations);
        result["kind"] = json!("pass");
        let mut data = document(vec![result]);
        data["runs"][0]["logicalLocations"] = json!([{"fullyQualifiedName": symbol}]);
        fixture.input(&data);
        let input = std::fs::read(fixture.root.path().join("input.json")).unwrap();
        let output = report(
            &cli(
                fixture.root.path(),
                &["check", "--worktree", "--format", "json"],
            ),
            2,
        );
        assert_eq!(output["gate"]["complete"], false);
        assert_eq!(output["checks"][0]["verdict"], Value::Null);
        assert!(
            output["checks"][0]["execution"]["reason"]
                .as_str()
                .unwrap()
                .contains("16 MiB")
        );
        assert!(
            output["checks"][0]["execution"]["artifacts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|artifact| artifact["path"].as_str().unwrap().ends_with("report-0"))
        );
        assert_eq!(
            std::fs::read(fixture.root.path().join("input.json")).unwrap(),
            input
        );
        assert_eq!(
            std::fs::read(fixture.root.path().join("qualitygate.yaml")).unwrap(),
            config
        );
    }
    fixture.input(&document(vec![]));
    let repaired = report(
        &cli(
            fixture.root.path(),
            &["check", "--worktree", "--format", "json"],
        ),
        0,
    );
    assert_eq!(repaired["gate"]["complete"], true);
}
