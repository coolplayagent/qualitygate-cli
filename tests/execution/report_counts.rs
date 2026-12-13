use super::*;
use std::process::Command;

const PRODUCER: &str = r#"
fn main() {
    if std::env::args().any(|arg| arg == "--version") {
        println!("counter fixture 1");
        return;
    }
    std::fs::create_dir_all("target").unwrap();
    for name in ["first", "second"] {
        std::fs::copy(format!("{name}.input"), format!("target/{name}.json")).unwrap();
    }
}
"#;

fn tests(executed: usize, failures: usize) -> Value {
    json!({"issues":[],"tests":{"executed":executed,"failures":failures,"skipped":0}})
}

#[test]
fn cargo_alias_requires_execution_while_program_arguments_stay_opaque() {
    let root = fixture();
    let root = root.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname='orders'\nversion='0.1.0'\nedition='2024'\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/main.rs"),
        r#"
fn main() { assert_eq!(std::env::args().nth(1).unwrap(), "test"); }
#[test] #[ignore] fn ignored() { panic!("not scheduled"); }
"#,
    )
    .unwrap();
    policy(
        root,
        json!([
            {"id":"alias","argv":["cargo","--offline","t"],"tools":[{"id":"cargo","argv":["cargo","--version"]}]},
            {"id":"program","argv":["cargo","run","--offline","--","test"],"tools":[{"id":"cargo","argv":["cargo","--version"]}]}
        ]),
    );
    let value = report(&cli(root, &["check", "--format", "json"]), 1);
    let by_id = |id: &str| {
        value["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|check| check["id"] == id)
            .unwrap()
    };
    assert_eq!(by_id("alias")["execution"]["exit_code"], 0);
    assert_eq!(by_id("alias")["metadata"]["tests"]["executed"], 0);
    assert_eq!(by_id("alias")["metadata"]["tests"]["skipped"], 1);
    assert_eq!(by_id("alias")["verdict"], "fail");
    assert_eq!(by_id("program")["verdict"], "pass");
    assert!(by_id("program")["metadata"]["tests"].is_null());
}

#[test]
fn cargo_stdout_must_support_a_successful_process_exit() {
    let root = fixture();
    let root = root.path();
    let external = tempfile::tempdir().unwrap();
    let source = external.path().join("producer.rs");
    let binary = external
        .path()
        .join(format!("cargo{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(
        &source,
        r#"
fn main() {
    if std::env::args().any(|arg| arg == "--version") {
        println!("fixture 1");
    } else {
        if std::path::Path::new("counts.input").exists() {
            std::fs::copy("counts.input", "counts.json").unwrap();
        }
        print!("{}", std::fs::read_to_string("test.input").unwrap());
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
    policy(
        root,
        json!([{"id":"tests","argv":[binary,"test"],"tools":[{"id":"fixture","argv":[binary,"--version"]}]}]),
    );
    let success = "test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 4 filtered out; finished in 0.02s\n";
    let failed = "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
    for (input, code) in [
        (format!("{failed}{success}"), 1),
        (failed.replace("FAILED.", "ok."), 2),
        (format!("{success}test result: FAILED. 1 passed;"), 2),
        (success.replace("2 passed", "0 passed"), 1),
        (success.to_owned(), 0),
    ] {
        std::fs::write(root.join("test.input"), &input).unwrap();
        let value = report(&cli(root, &["check", "--format", "json"]), code);
        let check = &value["checks"][0];
        let execution = &check["execution"];
        assert_eq!(execution["exit_code"], 0);
        let log = execution["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"].as_str().unwrap().ends_with("-stdout.log"))
            .unwrap();
        assert_eq!(
            std::fs::read(log["path"].as_str().unwrap()).unwrap(),
            input.as_bytes()
        );
        assert_eq!(
            log["digest"],
            qualitygate::snapshot::digest(input.as_bytes())
        );
        assert_eq!(value["gate"]["complete"], code != 2);
        if code == 2 {
            assert_eq!(execution["status"], "tool_error");
            assert!(check["metadata"]["tests"].is_null());
            assert!(check["verdict"].is_null());
        } else {
            assert_eq!(check["metadata"]["tests"]["filtered_out"], 4);
            if input.starts_with(failed) {
                assert_eq!(check["metadata"]["tests"]["executed"], 4);
                assert_eq!(check["metadata"]["tests"]["failures"], 1);
                assert_eq!(check["metadata"]["tests"]["suites"], 2);
                assert!(
                    check["diagnostics"][0]["message"]
                        .as_str()
                        .unwrap()
                        .contains("failed")
                );
            }
        }
    }
    // Independent counts must not mask a failing libtest suite. They may
    // describe the same population, so summing them would also be wrong.
    std::fs::write(root.join("test.input"), failed).unwrap();
    std::fs::write(root.join("counts.input"), tests(5, 0).to_string()).unwrap();
    policy(
        root,
        json!([{
            "id":"tests", "argv":[binary, "test"],
            "tools":[{"id":"fixture","argv":[binary, "--version"]}],
            "reports":[{"path":"counts.json", "format":"diagnostics"}]
        }]),
    );
    let value = report(&cli(root, &["check", "--format", "json"]), 1);
    let check = &value["checks"][0];
    assert_eq!(check["metadata"]["cargo_tests"]["executed"], 2);
    assert_eq!(check["metadata"]["cargo_tests"]["failures"], 1);
    assert_eq!(check["metadata"]["tests"], tests(5, 0)["tests"]);
    assert_eq!(check["metadata"]["counts.json:tests"], tests(5, 0)["tests"]);
    assert_eq!(check["verdict"], "fail");
}

#[test]
fn report_counter_overflow_is_incomplete_with_preserved_evidence_and_blocked_dependents() {
    let root = fixture();
    let root = root.path();
    let external = tempfile::tempdir().unwrap();
    let source = external.path().join("producer.rs");
    let binary = external.path().join("producer.exe");
    std::fs::write(&source, PRODUCER).unwrap();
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
    std::fs::write(root.join(".gitignore"), "target/\n").unwrap();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.rs"), "fn value() {}\n").unwrap();

    for coverage in [false, true] {
        let (second, second_spec, second_count) = if coverage {
            (
                json!({"issues":[],"branch_coverage":true,"coverage_files":["src/a.rs"],"coverage":[{
                    "file":"src/a.rs","line":1,"hits":1,"branches_found":0,"branches_hit":0
                }]}),
                json!({"path":"target/second.json","format":"diagnostics","coverage_paths":["src/*.rs"],"minimum_coverage":100}),
                1,
            )
        } else {
            (
                tests(3, 0),
                json!({"path":"target/second.json","format":"diagnostics","minimum_tests":1}),
                3,
            )
        };
        policy(
            root,
            json!([
                {"id":"counts","argv":[binary],"tools":[{"id":"producer","argv":[binary,"--version"]}],
                 "reports":[{"path":"target/first.json","format":"diagnostics","minimum_tests":1},second_spec]},
                {"id":"dependent","argv":["git","--version"],"depends_on":["counts"]}
            ]),
        );
        let second_bytes = serde_json::to_vec(&second).unwrap();
        std::fs::write(root.join("second.input"), &second_bytes).unwrap();
        for failures in [0, 1] {
            let first_bytes = serde_json::to_vec(&tests(usize::MAX, failures)).unwrap();
            std::fs::write(root.join("first.input"), &first_bytes).unwrap();
            let output = cli(root, &["check", "--format", "json"]);
            assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked"));
            let value = report(&output, 2);
            assert_eq!(value["gate"]["complete"], false);
            let counts = &value["checks"][0];
            assert_eq!(counts["execution"]["status"], "tool_error");
            assert!(
                counts["execution"]["reason"]
                    .as_str()
                    .unwrap()
                    .contains("Matched entity count overflow"),
                "coverage={coverage}, failures={failures}: {}",
                counts["execution"]["reason"]
            );
            assert!(counts["verdict"].is_null());
            assert_eq!(counts["matched_entities"], usize::MAX);
            assert_eq!(counts["metadata"]["tests"]["executed"], usize::MAX);
            assert_eq!(counts["diagnostics"].as_array().unwrap().len(), failures);
            for (index, bytes) in [&first_bytes, &second_bytes].into_iter().enumerate() {
                let artifact = counts["execution"]["artifacts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|artifact| {
                        artifact["path"]
                            .as_str()
                            .unwrap()
                            .ends_with(&format!("report-{index}"))
                    })
                    .unwrap();
                assert_eq!(
                    std::fs::read(artifact["path"].as_str().unwrap()).unwrap(),
                    *bytes
                );
                assert_eq!(artifact["digest"], qualitygate::snapshot::digest(bytes));
            }
            assert_eq!(value["checks"][1]["execution"]["status"], "blocked");
            assert!(value["checks"][1]["execution"]["started_at_ms"].is_null());
        }
        std::fs::write(
            root.join("first.input"),
            serde_json::to_vec(&tests(2, 0)).unwrap(),
        )
        .unwrap();
        let repaired = report(&cli(root, &["check", "--format", "json"]), 0);
        assert_eq!(repaired["checks"][0]["matched_entities"], 2 + second_count);
        assert_eq!(
            repaired["checks"][0]["metadata"]["tests"]["executed"],
            if coverage { 2 } else { 5 }
        );
        assert_eq!(repaired["checks"][1]["verdict"], "pass");
        if !coverage {
            let mut first = tests(2, 0);
            first["tests"]["skipped"] = json!(usize::MAX);
            let mut second = tests(1, 0);
            second["tests"]["skipped"] = json!(1);
            std::fs::write(root.join("first.input"), first.to_string()).unwrap();
            std::fs::write(root.join("second.input"), second.to_string()).unwrap();
            let incomplete = report(&cli(root, &["check", "--format", "json"]), 2);
            let partial = &incomplete["checks"][0];
            assert!(
                partial["execution"]["reason"]
                    .as_str()
                    .unwrap()
                    .contains("Test counter overflow")
            );
            assert_eq!(partial["metadata"]["tests"], first["tests"]);
            assert!(partial["metadata"]["target/second.json:tests"].is_null());
            assert_eq!(partial["matched_entities"], 2);
        }
    }
}
