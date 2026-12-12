use super::*;
use std::process::Command;

fn junit_producer(directory: &Path) -> std::path::PathBuf {
    let source = directory.join("producer.rs");
    let binary = directory.join("producer.exe");
    std::fs::write(
        &source,
        r#"
fn main() {
    if std::env::args().any(|arg| arg == "--version") {
        println!("junit fixture 1");
        return;
    }
    std::fs::create_dir_all("target").unwrap();
    std::fs::copy("report.input", "target/tests.xml").unwrap();
    if std::env::args().any(|arg| arg == "--also-stdout") {
        print!("{}", std::fs::read_to_string("report.stdout").unwrap());
    }
}
"#,
    )
    .unwrap();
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
    binary
}

#[test]
fn contradictory_junit_is_incomplete_with_retained_report_and_blocked_dependents() {
    let root = fixture();
    let root = root.path();
    let external = tempfile::tempdir().unwrap();
    let binary = junit_producer(external.path());
    std::fs::write(root.join(".gitignore"), "target/\n").unwrap();
    let checks = json!([
        {"id":"tests","argv":[binary],"tools":[{"id":"producer","argv":[binary,"--version"]}],
         "reports":[{"path":"target/tests.xml","format":"junit","mode":"full","minimum_tests":1}]},
        {"id":"dependent","argv":["git","--version"],"depends_on":["tests"]}
    ]);
    policy(root, checks.clone());
    let deep = format!(
        "{}<testcase/>{}",
        "<testsuite>".repeat(2_000),
        "</testsuite>".repeat(2_000)
    );
    let attributes = format!(
        "<testsuite {}><testcase/></testsuite>",
        (0..1_025).map(|i| format!("a{i}='v' ")).collect::<String>()
    );
    let document_attributes = format!(
        "<testsuite>{}</testsuite>",
        "<testcase a='1' b='2'/>".repeat(50_001)
    );
    let namespace_work = format!(
        "<testsuite {}>{}</testsuite>",
        (0..1_000)
            .map(|i| format!("xmlns:p{i}='urn:{i}' "))
            .collect::<String>(),
        "<testcase xmlns:q='urn:q'/>".repeat(10)
    );
    for (xml, reason) in [
        (deep.as_str(), "nesting exceeds"),
        (attributes.as_str(), "element exceeds 1024 attributes"),
        (namespace_work.as_str(), "namespace resolution exceeds"),
        (
            document_attributes.as_str(),
            "document exceeds 100000 attributes",
        ),
        (
            "<testsuite tests='1' failures='1'><testcase/></testsuite>",
            "failures counter",
        ),
        (
            "<testsuite tests='1' errors='1'><testcase/></testsuite>",
            "errors counter",
        ),
        (
            "<testsuite tests='1' skipped='1'><testcase/></testsuite>",
            "skipped counter",
        ),
        (
            "<testsuites tests='1'><testsuite tests='2'><testcase/></testsuite></testsuites>",
            "tests counter",
        ),
        (
            "<testsuite><testcase/><testcase><skipped/><failure/></testcase></testsuite>",
            "contradictory outcomes",
        ),
        (
            "<testsuite><testcase/><failure/></testsuite>",
            "outcome outside",
        ),
    ] {
        std::fs::write(root.join("report.input"), xml).unwrap();
        let value = report(&cli(root, &["check", "--format", "json"]), 2);
        assert_eq!(value["gate"]["complete"], false);
        let check = &value["checks"][0];
        assert_eq!(check["execution"]["status"], "tool_error");
        assert!(
            check["execution"]["reason"]
                .as_str()
                .unwrap()
                .contains(reason)
        );
        assert!(check["verdict"].is_null());
        assert!(check["metadata"]["tests"].is_null());
        assert!(check["diagnostics"].as_array().unwrap().is_empty());
        let artifact = check["execution"]["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|artifact| artifact["path"].as_str().unwrap().ends_with("report-0"))
            .unwrap();
        assert_eq!(
            std::fs::read(artifact["path"].as_str().unwrap()).unwrap(),
            xml.as_bytes()
        );
        assert_eq!(
            artifact["digest"],
            qualitygate::snapshot::digest(xml.as_bytes())
        );
        assert_eq!(artifact["bytes"], xml.len());
        assert_eq!(value["checks"][1]["execution"]["status"], "blocked");
        assert!(value["checks"][1]["execution"]["started_at_ms"].is_null());
    }
    let failed = "<testsuites tests='2' failures='1' errors='1' skipped='0'><testsuite><testcase><failure message='first'/><failure message='second'/></testcase><testcase><error/></testcase></testsuite></testsuites>";
    std::fs::write(root.join("report.input"), failed).unwrap();
    // A valid failing producer remains a violation while its required dependent
    // keeps the overall gate incomplete. With no blocked check, the gate exits 1.
    let value = report(&cli(root, &["check", "--format", "json"]), 2);
    assert_eq!(value["checks"][0]["verdict"], "fail");
    assert_eq!(value["checks"][0]["execution"]["status"], "completed");
    assert_eq!(value["checks"][1]["execution"]["status"], "blocked");
    assert_eq!(
        value["checks"][0]["metadata"]["tests"],
        json!({"executed":2,"failures":2,"skipped":0})
    );
    assert!(
        value["checks"][0]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| diagnostic["message"]
                .as_str()
                .unwrap()
                .contains("first; second"))
    );
    policy(root, json!([checks[0]]));
    let complete_failure = report(&cli(root, &["check", "--format", "json"]), 1);
    assert_eq!(complete_failure["gate"]["complete"], true);
    assert_eq!(complete_failure["checks"][0]["verdict"], "fail");

    policy(root, checks);
    std::fs::write(root.join("report.input"), "<testsuites tests='1' failures='0' errors='0' skipped='0'><testsuite><testcase/></testsuite></testsuites>").unwrap();
    let repaired = report(&cli(root, &["check", "--format", "json"]), 0);
    assert_eq!(repaired["gate"]["complete"], true);
    assert_eq!(repaired["checks"][0]["verdict"], "pass");
    assert_eq!(
        repaired["checks"][0]["metadata"]["tests"],
        json!({"executed":1,"failures":0,"skipped":0})
    );
    assert_eq!(repaired["checks"][1]["verdict"], "pass");
}

#[test]
fn named_junit_cases_bind_task_delivery_to_exact_report_identities() {
    let root = fixture();
    let root = root.path();
    let external = tempfile::tempdir().unwrap();
    let producer = junit_producer(external.path());
    std::fs::write(root.join(".gitignore"), "target/\n").unwrap();
    policy(root, json!([]));
    let selector = json!({"classname":"orders","name":"reject[duplicate]"});
    let verification = json!({
        "check_id":"orders-test","argv":[producer],
        "tools":[{"id":"producer","argv":[producer,"--version"]}],
        "reports":[{"path":"target/tests.xml","format":"junit","minimum_tests":1,
                    "expected_cases":[selector]}]
    });
    let task = json!({"schema_version":1,"task_id":"orders","acceptance":[
        {"id":"behavior","description":"Verify the requested behavior","verification":verification}
    ]});
    std::fs::write(root.join("task.yaml"), task.to_string()).unwrap();
    for (records, expected, code, diagnostic) in [
        (
            "<testcase/><testcase classname='orders' name='reject[duplicate]'/>",
            "passed",
            0,
            None,
        ),
        (
            "<testcase classname='other' name='reject[duplicate]'/><testcase classname='orders' name='reject'/>",
            "missing",
            2,
            None,
        ),
        (
            "<testcase/><testcase classname='orders' name='reject[duplicate]'><skipped/></testcase>",
            "skipped",
            2,
            None,
        ),
        (
            "<testcase classname='orders' name='reject[duplicate]'/></testsuite><testsuite><testcase classname='orders' name='reject[duplicate]'/>",
            "ambiguous",
            2,
            None,
        ),
        (
            "<testcase classname='orders' name='reject[duplicate]'><failure message='wrong result'/></testcase>",
            "failed",
            1,
            Some("wrong result"),
        ),
        (
            "<testcase classname='other' name='new'><error message='independent failure'/></testcase>",
            "missing",
            2,
            Some("independent failure"),
        ),
    ] {
        let xml = format!("<testsuites><testsuite>{records}</testsuite></testsuites>");
        std::fs::write(root.join("report.input"), &xml).unwrap();
        let destination = tempfile::tempdir().unwrap();
        let output = report(
            &cli(
                root,
                &[
                    "check",
                    "--task",
                    "task.yaml",
                    "--format",
                    "json",
                    "--export-delivery",
                    destination.path().to_str().unwrap(),
                ],
            ),
            code,
        );
        assert_eq!(output["delivery"].is_object(), code == 0);
        assert_eq!(
            std::fs::read_dir(destination.path()).unwrap().count() > 0,
            code == 0
        );
        let run = &output["report"];
        assert_eq!(run["scope"], "task");
        assert_eq!(run["gate"]["complete"], code != 2);
        let check = run["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == "orders-test")
            .unwrap();
        assert_eq!(
            check["metadata"]["target/tests.xml:expected_cases"],
            json!([
                {"classname":"orders","name":"reject[duplicate]","outcome":expected}
            ])
        );
        assert_artifact_contains(&check["execution"], "report-0", &xml);
        if code == 2 {
            assert!(check["verdict"].is_null());
            assert_eq!(check["execution"]["status"], "blocked");
            assert!(
                check["execution"]["reason"]
                    .as_str()
                    .unwrap()
                    .contains(expected)
            );
        }
        if let Some(message) = diagnostic {
            assert!(
                check["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|d| d["message"].as_str().unwrap().contains(message))
            );
            if code == 2 {
                assert_eq!(check["independent_findings"], true);
            }
        }
    }
    // The same selectors are valid directly on a repository-owned command.
    let mut repo_check = verification;
    repo_check.as_object_mut().unwrap().remove("check_id");
    repo_check["id"] = json!("orders-test");
    repo_check["argv"] = json!([producer, "--also-stdout"]);
    repo_check["reports"].as_array_mut().unwrap().push(json!({
        "format":"junit","path":"stdout.xml","from_stdout":true,"expected_cases":[selector]
    }));
    let stdout = "<testsuite><testcase classname='orders' name='reject[duplicate]'/></testsuite>";
    std::fs::write(root.join("report.stdout"), stdout).unwrap();
    policy(root, json!([repo_check]));
    std::fs::write(
        root.join("report.input"),
        "<testsuite><testcase name='other'/></testsuite>",
    )
    .unwrap();
    let output = report(&cli(root, &["check", "--format", "json"]), 2);
    assert_eq!(
        output["checks"][0]["metadata"]["stdout.xml:expected_cases"][0]["outcome"],
        "passed"
    );
    assert_artifact_contains(&output["checks"][0]["execution"], "report-1", stdout);
    assert_eq!(
        output["checks"][0]["metadata"]["target/tests.xml:expected_cases"][0]["outcome"],
        "missing"
    );
}
