//! Run the same discovery-style package script with and without mapped evidence.
mod common;

use common::*;
use serde_json::json;
use std::fs;

#[test]
#[ignore = "requires Node 24 and npm, mandatory Node producer CI job"]
fn node_and_package_tests_require_real_case_evidence() {
    let repository = fixture();
    let root = repository.path();
    fs::write(root.join(".gitignore"), "tests.xml\n").unwrap();
    let command = "node --test --test-reporter=junit --test-reporter-destination=tests.xml";
    for (argv, mode, code, producer_code) in [
        (vec!["node", "--test", "orders.test.js"], "unmapped", 2, 0),
        (vec!["npm", "run", "test"], "unmapped", 2, 0),
        (vec!["npm", "test"], "empty", 2, 0),
        (vec!["npm", "test"], "filtered", 2, 0),
        (vec!["npm", "run", "test"], "skip", 2, 0),
        (vec!["npm", "run", "test"], "fail", 1, 1),
        (vec!["npm", "run", "test"], "pass", 0, 0),
    ] {
        let mapped = mode != "unmapped";
        let filter = if mode == "filtered" {
            "--test-name-pattern=missing"
        } else {
            ""
        };
        let manifest = json!({"name":"orders","private":true,
            "scripts":{"test":format!("{command} {filter} orders.test.js")}});
        fs::write(root.join("package.json"), manifest.to_string()).unwrap();
        let case = match mode {
            "skip" | "unmapped" => "test.skip('duplicate', () => assert.equal(1, 2))",
            "fail" => "test('duplicate', () => assert.equal(1, 2))",
            _ => "test('duplicate', () => assert.equal(1, 1))",
        };
        let source = if mode == "empty" {
            String::new()
        } else {
            format!(
                r#"const {{suite,test}} = require('node:test');
const assert = require('node:assert/strict');
suite('Orders', () => {case});
"#
            )
        };
        fs::write(root.join("orders.test.js"), source).unwrap();
        let mut check = json!({"id":"orders","argv":argv,"tools":[
            {"id":"node","argv":["node","--version"]},
            {"id":"npm","argv":["npm","--version"]}
        ]});
        if mapped {
            check["reports"] = json!([{"format":"junit","path":"tests.xml","minimum_tests":1,
                "expected_cases":[{"classname":"Orders","name":"duplicate"}]}]);
            check["findings_exit_codes"] = json!([1]);
        }
        fs::write(
            root.join("qualitygate.yaml"),
            json!({"schema_version":1,"checks":[check]}).to_string(),
        )
        .unwrap();
        let value = report(
            &cli(root, &["check", "--worktree", "--format", "json"]),
            code,
        );
        let result = &value["checks"][0];
        let execution = &result["execution"];
        assert_eq!(execution["exit_code"], producer_code, "{mode}");
        assert_eq!(value["gate"]["complete"], code != 2);
        if mode == "unmapped" {
            assert!(
                execution["reason"]
                    .as_str()
                    .unwrap()
                    .contains("test-count report")
            );
            continue;
        }
        let metadata = &result["metadata"];
        if matches!(mode, "empty" | "filtered") {
            // Node can emit one passing file-level record when no test ran.
            // It is not the selected case, even though the process returned 0.
            assert!(metadata["tests"].is_null());
            assert!(result["verdict"].is_null());
            assert_artifact_contains(execution, "report-0", "orders.test.js");
            continue;
        }
        let outcome = match mode {
            "fail" => "failed",
            "skip" => "skipped",
            _ => "passed",
        };
        assert_eq!(metadata["tests.xml:expected_cases"][0]["outcome"], outcome);
        assert_eq!(metadata["tests"]["executed"], usize::from(mode != "skip"));
        assert_eq!(metadata["tests"]["failures"], usize::from(mode == "fail"));
        assert_artifact_contains(execution, "report-0", "name=\"duplicate\"");
    }
}
