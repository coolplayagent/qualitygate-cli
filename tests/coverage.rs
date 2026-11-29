mod common;
#[path = "common/repository.rs"]
mod repository;
use common::*;
use serde_json::{Value, json};
use std::process::Command;

const DRIVER: &str = r#"
fn main() {
    let args: Vec<_> = std::env::args().collect();
    if args[1] == "--version" { println!("Coverage fixture 1"); return; }
    if args[1] == "timeout" { std::thread::sleep(std::time::Duration::from_secs(30)); }
    if args[1] == "skip" { return; }
    let root = std::env::current_dir().unwrap();
    let input = std::fs::read_to_string("input.report").unwrap().replace("$WORKSPACE", root.to_str().unwrap());
    std::fs::create_dir_all("target").unwrap();
    std::fs::write("target/coverage", input).unwrap();
    if args[1] == "mutate" { std::fs::write("src/a.py", "changed after measurement\n").unwrap(); }
    if args[1] == "mutate-attributes" {
        let mut permissions = std::fs::metadata("src/a.py").unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions("src/a.py", permissions).unwrap();
    }
}
"#;

fn python(covered: bool) -> Value {
    let count = usize::from(covered);
    let summary = json!({"covered_lines":1+count,"num_statements":2,"missing_lines":1-count,"excluded_lines":0,
        "num_branches":0,"num_partial_branches":0,"covered_branches":0,"missing_branches":0});
    json!({"meta":{"format":3,"version":"7.10.7","branch_coverage":true},"totals":summary,
        "files":{"src/a.py":{"executed_lines":if covered {vec![1,2]} else {vec![1]},"missing_lines":if covered {vec![]} else {vec![2]},"excluded_lines":[],
        "executed_branches":[],"missing_branches":[],"summary":summary}}})
}

struct Fixture {
    root: tempfile::TempDir,
    _external: tempfile::TempDir,
    policy: Value,
}
impl Fixture {
    fn new() -> Self {
        let root = fixture();
        let external = tempfile::tempdir().unwrap();
        let source = external.path().join("driver.rs");
        let binary = external.path().join(if cfg!(windows) {
            "driver.exe"
        } else {
            "driver"
        });
        std::fs::write(&source, DRIVER).unwrap();
        let built = Command::new("rustc")
            .arg(source)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        std::fs::create_dir(root.path().join("src")).unwrap();
        std::fs::write(root.path().join("src/a.py"), "def value():\n    return 1\n").unwrap();
        std::fs::write(root.path().join(".gitignore"), "target/\n").unwrap();
        let result = Self {
            root,
            _external: external,
            policy: json!({"schema_version":1,"checks":[{
                "id":"coverage","argv":[binary,"normal"],"timeout_seconds":1,
                "tools":[{"id":"producer","argv":[binary,"--version"]}],
                "reports":[{"path":"target/coverage","format":"coverage_py","mode":"full","coverage_paths":["src/*.py"],"minimum_coverage":100}]
            }]}),
        };
        result.configure();
        result.input(&serde_json::to_string(&python(false)).unwrap());
        git(result.root.path(), &["add", "."]);
        git(
            result.root.path(),
            &["commit", "-qm", "baseline incomplete coverage"],
        );
        result
    }
    fn configure(&self) {
        std::fs::write(
            self.root.path().join("qualitygate.yaml"),
            serde_norway::to_string(&self.policy).unwrap(),
        )
        .unwrap();
    }
    fn input(&self, text: &str) {
        std::fs::write(self.root.path().join("input.report"), text).unwrap();
    }
    fn run(&self, code: i32, args: &[&str]) -> Value {
        report(&repository::check(self.root.path(), args), code)
    }
}

#[test]
fn coverage_thresholds_use_exact_counts_before_rounding_percentages() {
    let mut fixture = Fixture::new();
    std::fs::write(
        fixture.root.path().join("src/a.py"),
        "def measured_value():\n    return 1\n",
    )
    .unwrap();
    fixture.policy["checks"][0]["reports"][0]["format"] = json!("diagnostics");
    let scale = usize::MAX / 10;
    for (total, first_pass, threshold) in [
        (usize::MAX, usize::MAX, 100.0),
        (scale * 10, scale * 9, 90.0),
        (1000, 999, 99.9),
    ] {
        fixture.policy["checks"][0]["reports"][0]["minimum_coverage"] = json!(threshold);
        for hit in [first_pass - 1, first_pass] {
            fixture.input(
                &json!({"issues":[],"branch_coverage":true,"coverage_files":["src/a.py"],
                    "coverage":[{"file":"src/a.py","line":1,"hits":1,
                        "branches_found":total,"branches_hit":hit}]})
                .to_string(),
            );
            for require_branches in [true, false] {
                fixture.policy["checks"][0]["reports"][0]["require_branch_coverage"] =
                    json!(require_branches);
                fixture.configure();
                let fails = require_branches && hit < first_pass;
                let code = i32::from(fails);
                for value in [
                    fixture.run(code, &[]),
                    report(
                        &cli(fixture.root.path(), &["check", "--format", "json"]),
                        code,
                    ),
                ] {
                    assert_eq!(value["gate"]["complete"], true);
                    let check = &value["checks"][0];
                    assert_eq!(check["verdict"], if fails { "fail" } else { "pass" });
                    let evidence = &check["metadata"]["target/coverage:coverage"];
                    assert_eq!(evidence["branches"], total);
                    assert_eq!(evidence["branches_hit"], hit);
                    assert_eq!(evidence["threshold"], threshold);
                    let diagnostics = check["diagnostics"].as_array().unwrap();
                    assert_eq!(diagnostics.len(), usize::from(fails));
                    if fails {
                        assert!(
                            diagnostics[0]["message"]
                                .as_str()
                                .unwrap()
                                .contains(&format!("branches {hit}/{total}"))
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn delivery_coverage_counts_only_changed_executable_lines_and_keeps_evidence_errors() {
    let fixture = Fixture::new();
    let delivery = |code| {
        report(
            &cli(fixture.root.path(), &["check", "--format", "json"]),
            code,
        )
    };
    let empty = delivery(0);
    assert_eq!(
        empty["checks"][0]["metadata"]["target/coverage:mode"],
        "changed_lines"
    );
    assert_eq!(
        empty["checks"][0]["metadata"]["target/coverage:configured_mode"],
        "full"
    );
    let counts = &empty["checks"][0]["metadata"]["target/coverage:coverage"];
    assert_eq!(counts["no_executable_lines_selected"], true);
    assert!(counts["line_percent"].is_null());
    std::fs::write(
        fixture.root.path().join("src/a.py"),
        "def renamed():\n    return 1\n",
    )
    .unwrap();
    let changed = delivery(0);
    assert_eq!(
        changed["checks"][0]["metadata"]["target/coverage:mode"],
        "changed_lines"
    );
    let counts = &changed["checks"][0]["metadata"]["target/coverage:coverage"];
    assert_eq!(counts["lines"], 1);
    assert_eq!(counts["line_percent"], 100.0);
    let repository = fixture.run(1, &[]);
    assert_eq!(
        repository["checks"][0]["metadata"]["target/coverage:mode"],
        "full"
    );
    assert_eq!(
        repository["checks"][0]["metadata"]["target/coverage:configured_mode"],
        "full"
    );
    assert_eq!(
        repository["checks"][0]["metadata"]["target/coverage:coverage"]["line_percent"],
        50.0
    );
    std::fs::write(
        fixture.root.path().join("src/a.py"),
        "def value():\n    return 2\n",
    )
    .unwrap();
    assert_eq!(
        delivery(1)["checks"][0]["metadata"]["target/coverage:coverage"]["line_percent"],
        0.0
    );
    fixture.input("{}");
    assert_eq!(delivery(2)["gate"]["complete"], false);
}

#[test]
fn native_coverage_repairs_preserve_raw_reports_and_reject_inconsistent_or_absent_evidence() {
    let mut fixture = Fixture::new();
    assert_eq!(
        fixture.run(1, &[])["checks"][0]["metadata"]["target/coverage:coverage"]["line_percent"],
        50.0
    );
    fixture.input(&serde_json::to_string(&python(true)).unwrap());
    fixture.run(0, &[]);
    let mut invalid = python(true);
    invalid["totals"]["num_statements"] = json!(0);
    let text = serde_json::to_string(&invalid).unwrap();
    fixture.input(&text);
    let incomplete = fixture.run(2, &[]);
    assert_eq!(incomplete["checks"][0]["verdict"], Value::Null);
    let artifact = incomplete["checks"][0]["execution"]["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|artifact| artifact["path"].as_str().unwrap().ends_with("report-0"))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(artifact["path"].as_str().unwrap()).unwrap(),
        text
    );
    assert_eq!(
        artifact["digest"],
        qualitygate::snapshot::digest(text.as_bytes())
    );
    fixture.input(&serde_json::to_string(&python(true)).unwrap());
    std::fs::write(fixture.root.path().join("src/missing.py"), "missing = 1\n").unwrap();
    fixture.run(2, &[]);
    std::fs::remove_file(fixture.root.path().join("src/missing.py")).unwrap();
    for (mode, expected) in [
        ("skip", "tool_error"),
        ("timeout", "timed_out"),
        (
            "mutate",
            if cfg!(windows) {
                "tool_error"
            } else {
                "blocked"
            },
        ),
        ("mutate-attributes", "blocked"),
    ] {
        fixture.policy["checks"][0]["argv"][1] = json!(mode);
        fixture.configure();
        let incomplete = fixture.run(2, &[]);
        assert!(incomplete["checks"][0]["verdict"].is_null());
        assert_eq!(
            incomplete["checks"][0]["execution"]["status"], expected,
            "{mode}: {}",
            incomplete["checks"][0]["execution"]["reason"]
        );
        if mode.starts_with("mutate") {
            let prevented = cfg!(windows) && mode == "mutate";
            assert_eq!(
                incomplete["checks"][0]["metadata"]["input_integrity"]["after"],
                if prevented { "verified" } else { "invalid" }
            );
            if prevented {
                assert!(
                    incomplete["checks"][0]["execution"]["exit_code"]
                        .as_i64()
                        .is_some_and(|code| code != 0)
                );
                assert_artifact_contains(
                    &incomplete["checks"][0]["execution"],
                    "stderr.log",
                    "code: 32",
                );
            }
            assert_eq!(
                std::fs::read_to_string(fixture.root.path().join("src/a.py")).unwrap(),
                "def value():\n    return 1\n"
            );
        }
    }
}

#[test]
fn cobertura_roots_and_staged_coverage_bind_to_the_selected_source_and_policy() {
    let mut fixture = Fixture::new();
    fixture.policy["checks"][0]["reports"][0]["format"] = json!("cobertura");
    fixture.policy["checks"][0]["reports"][0]["require_branch_coverage"] = json!(false);
    fixture.configure();
    let xml = "<coverage lines-valid='2' lines-covered='2' branches-valid='0' branches-covered='0'><sources><source>$WORKSPACE/src</source></sources><class filename='a.py'><lines><line number='1' hits='1'/><line number='2' hits='1'/></lines></class></coverage>";
    fixture.input(xml);
    std::fs::create_dir(fixture.root.path().join("tests")).unwrap();
    std::fs::write(fixture.root.path().join("tests/a.py"), "other = 1\n").unwrap();
    fixture.run(0, &[]);
    fixture.input(&xml.replace("</sources>", "<source>$WORKSPACE/tests</source></sources>"));
    fixture.run(2, &[]);
    fixture.input(xml);
    git(fixture.root.path(), &["add", "."]);
    git(
        fixture.root.path(),
        &["commit", "-qm", "measured source roots"],
    );
    fixture.policy["checks"][0]["reports"][0]["mode"] = json!("changed_lines");
    fixture.configure();
    std::fs::write(
        fixture.root.path().join("src/a.py"),
        "def value():\n    return 2\n",
    )
    .unwrap();
    git(
        fixture.root.path(),
        &["add", "src/a.py", "qualitygate.yaml"],
    );
    fixture.input(
        &xml.replace("number='2' hits='1'", "number='2' hits='0'")
            .replace("lines-covered='2'", "lines-covered='1'"),
    );
    let staged = fixture.run(0, &["--staged"]);
    assert_eq!(
        staged["checks"][0]["metadata"]["target/coverage:coverage"]["lines"],
        1
    );
    fixture.run(1, &[]);
    fixture.policy["checks"][0]["reports"][0]["minimum_coverage"] = json!(0);
    fixture.configure();
    fixture.run(0, &[]);
    fixture.run(2, &["--policy-ref", "HEAD"]);
}

#[test]
fn coverage_floor_target_and_explicit_severity_use_selected_counts() {
    let mut f = Fixture::new();
    let spec = &mut f.policy["checks"][0]["reports"][0];
    spec["format"] = json!("diagnostics");
    spec["minimum_coverage"] = json!(80);
    spec["target_coverage"] = json!(95);
    f.configure();
    std::fs::write(f.root.path().join("src/a.py"), "def new():\n    return 1\n").unwrap();
    for (hit, status, code) in [
        (75, "below_floor", 1),
        (85, "below_target", 0),
        (96, "meets_target", 0),
    ] {
        f.input(&json!({"issues":[],"branch_coverage":true,"coverage_files":["src/a.py"],
            "coverage":[{"file":"src/a.py","line":1,"hits":1,"branches_found":100,"branches_hit":hit}]}).to_string());
        for report in [
            f.run(code, &[]),
            report(&cli(f.root.path(), &["check", "--format", "json"]), code),
        ] {
            let check = &report["checks"][0];
            let evidence = &check["metadata"]["target/coverage:coverage"];
            assert_eq!(evidence["status"], status);
            assert_eq!(evidence["floor"], 80.0);
            assert_eq!(evidence["target"], 95.0);
            assert_eq!(evidence["branch_percent"], hit as f64);
            let findings = check["diagnostics"].as_array().unwrap();
            if status == "meets_target" {
                assert!(findings.is_empty());
            } else {
                assert_eq!(
                    findings[0]["severity"],
                    if code == 0 { "warning" } else { "error" }
                );
                assert_eq!(findings[0]["evidence"]["status"], status);
            }
        }
        if status == "below_target" {
            f.policy["checks"][0]["severity"] = json!("error");
            f.configure();
            f.run(1, &[]);
            f.policy["checks"][0]
                .as_object_mut()
                .unwrap()
                .remove("severity");
            f.configure();
        }
    }
    for floor in [json!(96), Value::Null] {
        f.policy["checks"][0]["reports"][0]["minimum_coverage"] = floor;
        f.configure();
        let output = cli(f.root.path(), &["check", "--format", "json"]);
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stdout).contains("target_coverage"));
    }
}

#[test]
fn coverage_target_advisories_permit_consumers_while_mixed_findings_block_them() {
    let mut f = Fixture::new();
    let spec = &mut f.policy["checks"][0]["reports"][0];
    spec["format"] = json!("diagnostics");
    spec["minimum_coverage"] = json!(50);
    spec["target_coverage"] = json!(95);
    f.policy["checks"].as_array_mut().unwrap().push(json!({
        "id":"consumer","argv":["git","--version"],"depends_on":["coverage"]
    }));
    f.configure();
    std::fs::write(f.root.path().join("src/a.py"), "def new():\n    return 2\n").unwrap();
    let mut data = json!({"issues":[],"branch_coverage":true,"coverage_files":["src/a.py"],
        "coverage":[{"file":"src/a.py","line":1,"hits":1,"branches_found":4,"branches_hit":3}]});
    f.input(&data.to_string());

    let report = f.run(0, &[]);
    assert_eq!(report["checks"][0]["verdict"], "fail");
    assert_eq!(report["checks"][1]["verdict"], "pass");
    assert_eq!(f.run(0, &["--envelope"])["gate"]["warning_count"], 1);
    let sarif = common::report(&cli(f.root.path(), &["check", "--format", "sarif"]), 0);
    assert_eq!(sarif["runs"][0]["results"][0]["level"], "warning");

    data["issues"] = json!([{"rule":"lint","file":"src/a.py","line":1,"message":"blocking issue"}]);
    f.input(&data.to_string());
    let report = f.run(2, &[]);
    let findings = report["checks"][0]["diagnostics"].as_array().unwrap();
    assert_eq!(findings.len(), 2);
    assert_eq!(report["checks"][1]["execution"]["status"], "blocked");
    let sarif = common::report(&cli(f.root.path(), &["check", "--format", "sarif"]), 2);
    let results = sarif["runs"][0]["results"].as_array().unwrap();
    assert!(results.iter().any(|finding| finding["level"] == "warning"));
    assert!(results.iter().any(|finding| finding["level"] == "error"));
    assert_eq!(
        sarif["runs"][0]["invocations"][0]["executionSuccessful"],
        false
    );
}
