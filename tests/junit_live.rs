//! Run the task shipped in the Skill against real pytest XML and exit codes.
mod common;

use common::*;
use serde_json::{Value, json};
use std::{fs, io::Read, path::Path, process::Command};

#[test]
#[ignore = "requires Python and pytest 8.4.2 on PATH, mandatory coverage-producers CI job"]
fn module_and_console_pytest_require_evidence_even_with_a_successful_exit() {
    let repository = fixture();
    let root = repository.path();
    fs::write(
        root.join(".gitignore"),
        "results.xml\n.pytest_cache/\n__pycache__/\n",
    )
    .unwrap();
    let version = Command::new("python")
        .args(["-E", "-P", "-m", "pytest", "--version"])
        .output()
        .unwrap();
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        "pytest 8.4.2"
    );
    for (module, report_enabled, skip, expected) in [
        (false, false, true, 2),
        (true, false, true, 2),
        (true, true, true, 1),
        (true, true, false, 0),
    ] {
        let marker = if skip {
            "@pytest.mark.skip(reason='fixture gap')\n"
        } else {
            ""
        };
        fs::write(
            root.join("test_behavior.py"),
            format!("import pytest\n{marker}def test_orders():\n    assert 1 + 1 == 2\n"),
        )
        .unwrap();
        let mut argv = if module {
            vec!["python", "-E", "-P", "-m", "pytest"]
        } else {
            vec!["pytest"]
        };
        argv.extend(["-q", "--junitxml=results.xml"]);
        let reports = if report_enabled {
            json!([{"path":"results.xml","format":"junit","minimum_tests":1}])
        } else {
            json!([])
        };
        let policy = json!({"schema_version":1,"checks":[{
            "id":"orders","argv":argv,"reports":reports,
            "tools":[{"id":"pytest","argv":["python","-E","-P","-m","pytest","--version"]}]
        }]});
        fs::write(root.join("qualitygate.yaml"), policy.to_string()).unwrap();
        let value = report(
            &cli(root, &["check", "--worktree", "--format", "json"]),
            expected,
        );
        let check = &value["checks"][0];
        assert_eq!(check["execution"]["exit_code"], 0);
        if report_enabled {
            assert_eq!(check["metadata"]["tests"]["skipped"], usize::from(skip));
            assert_eq!(check["metadata"]["tests"]["executed"], usize::from(!skip));
        } else {
            assert_eq!(check["execution"]["status"], "tool_error");
            assert!(
                check["execution"]["reason"]
                    .as_str()
                    .unwrap()
                    .contains("test-count report")
            );
            assert!(check["verdict"].is_null());
        }
    }
}

const IMPLEMENTATION: &str = r#"
import sqlite3

def place_order(db, key):
    with sqlite3.connect(db) as connection:
        connection.execute("create table if not exists orders (request_key text)")
        seen = connection.execute("select 1 from orders where request_key = ?", (key,)).fetchone()
        if not seen:
            connection.execute("insert into orders values (?)", (key,))
"#;

const TARGET: &str = r#"
def test_duplicate_request(tmp_path):
    db = tmp_path / "orders.db"
    place_order(db, "duplicate")
    place_order(db, "duplicate")
    with sqlite3.connect(db) as independent:
        assert independent.execute("select request_key from orders").fetchall() == [("duplicate",)]
"#;
const CONTROL: &str = "\ndef test_smoke():\n    assert callable(place_order)\n";

// Only execute the known fixture after checking the ZIP identity and bytes.
// Exercise it without pytest in new processes, then read the durable rows.
fn exported_orders(root: &Path, value: &Value) -> Vec<String> {
    let delivery = &value["delivery"];
    assert_eq!(delivery["snapshot"], value["report"]["snapshot"]);
    let artifact = &delivery["artifact"];
    let path = Path::new(artifact["path"].as_str().unwrap());
    let identity = qualitygate::snapshot::delivery::identify(path).unwrap();
    assert_eq!(artifact["digest"], identity.digest);
    assert_eq!(artifact["bytes"], identity.bytes);
    let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let isolated = tempfile::tempdir().unwrap();
    for file in [
        "orders.py",
        "tests/test_orders.py",
        "task.yaml",
        "qualitygate.yaml",
    ] {
        let mut bytes = Vec::new();
        zip.by_name(file).unwrap().read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, fs::read(root.join(file)).unwrap(), "{file}");
        if file == "orders.py" {
            fs::write(isolated.path().join(file), bytes).unwrap();
        }
    }
    let execute = |script: &str, args: &[&str]| {
        let output = Command::new("python")
            .current_dir(isolated.path())
            .args(["-I", "-B", "-S", "-c", script])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    };
    for key in ["a", "b", "a"] {
        execute(
            "import runpy, sys; runpy.run_path('orders.py')['place_order']('probe.db', sys.argv[1])",
            &[key],
        );
    }
    let rows = execute(
        r#"import json, sqlite3
with sqlite3.connect("file:probe.db?mode=ro", uri=True) as reader:
    print(json.dumps([r[0] for r in reader.execute('select request_key from orders order by request_key')]))"#,
        &[],
    );
    serde_json::from_slice(&rows).unwrap()
}

#[test]
#[ignore = "requires pytest 8.4.2 on PATH, mandatory coverage-producers CI job"]
fn skill_task_rejects_missing_skipped_and_failed_orders_with_real_pytest() {
    let version = Command::new("pytest").arg("--version").output().unwrap();
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        "pytest 8.4.2"
    );
    let repository = fixture();
    let root = repository.path();
    let guide = include_str!("../skills/qualitygate-cli/references/junit-evidence.md")
        .replace("\r\n", "\n");
    let task = guide
        .split_once("```yaml\n")
        .unwrap()
        .1
        .split_once("\n```")
        .unwrap()
        .0;
    fs::write(root.join("task.yaml"), task).unwrap();
    fs::write(root.join("qualitygate.yaml"), "schema_version: 1\n").unwrap();
    fs::write(
        root.join(".gitignore"),
        "target/\n.pytest_cache/\n__pycache__/\n",
    )
    .unwrap();
    fs::create_dir(root.join("tests")).unwrap();
    fs::write(root.join("tests/__init__.py"), "").unwrap();
    let renamed = TARGET.replace("test_duplicate_request", "test_another_request");
    let skipped = format!("\n@pytest.mark.skip(reason='fixture gap'){TARGET}");
    let broken = IMPLEMENTATION.replace("if not seen:", "if True:");
    let weak = TARGET.replace(" == [(\"duplicate\",)]", "");
    assert_ne!(weak, TARGET);
    for (source, cases, expected, outcome, executed, pytest_status, expected_rows) in [
        (
            broken.as_str(),
            format!("{TARGET}{CONTROL}"),
            1,
            "failed",
            2,
            1,
            None,
        ),
        (
            IMPLEMENTATION,
            format!("{renamed}{CONTROL}"),
            2,
            "missing",
            2,
            0,
            None,
        ),
        (
            IMPLEMENTATION,
            format!("{CONTROL}{skipped}"),
            2,
            "skipped",
            1,
            0,
            None,
        ),
        // A weaker assertion preserves the identity and passes on a broken
        // implementation. The independent observation must expose the extra row.
        (
            broken.as_str(),
            format!("{weak}{CONTROL}"),
            0,
            "passed",
            2,
            0,
            Some(vec!["a", "a", "b"]),
        ),
        (
            IMPLEMENTATION,
            format!("{CONTROL}{TARGET}"),
            0,
            "passed",
            2,
            0,
            Some(vec!["a", "b"]),
        ),
        (
            IMPLEMENTATION,
            format!("{TARGET}{CONTROL}"),
            0,
            "passed",
            2,
            0,
            Some(vec!["a", "b"]),
        ),
    ] {
        fs::write(root.join("orders.py"), source).unwrap();
        fs::write(
            root.join("tests/test_orders.py"),
            format!("import sqlite3\nimport pytest\nfrom orders import place_order\n{cases}"),
        )
        .unwrap();
        let target = tempfile::tempdir().unwrap();
        let value = report(
            &cli(
                root,
                &[
                    "check",
                    "--worktree",
                    "--profile",
                    "full",
                    "--task",
                    "task.yaml",
                    "--format",
                    "json",
                    "--export-delivery",
                    target.path().to_str().unwrap(),
                ],
            ),
            expected,
        );
        let checked = &value["report"];
        let id = &checked["plan"]["acceptance"]["duplicate-request"];
        let check = checked["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|check| check["id"] == *id)
            .unwrap();
        assert_eq!(check["execution"]["exit_code"], pytest_status);
        assert_eq!(
            check["metadata"]["target/tests.xml:expected_cases"][0]["outcome"],
            outcome
        );
        assert_eq!(check["metadata"]["tests"]["executed"], executed);
        let raw = check["execution"]["artifacts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["path"].as_str().unwrap().ends_with("report-0"))
            .unwrap();
        let bytes = fs::read(raw["path"].as_str().unwrap()).unwrap();
        assert_eq!(qualitygate::snapshot::digest(&bytes), raw["digest"]);
        let xml = roxmltree::Document::parse(std::str::from_utf8(&bytes).unwrap()).unwrap();
        assert_eq!(
            xml.descendants()
                .filter(|node| node.has_tag_name("testcase"))
                .count(),
            2
        );
        assert_eq!(checked["gate"]["complete"], expected != 2);
        assert_eq!(
            value["delivery"]["artifact"]["path"].is_string(),
            expected == 0
        );
        assert_eq!(
            fs::read_dir(target.path()).unwrap().count(),
            usize::from(expected == 0)
        );
        if let Some(rows) = expected_rows {
            assert_eq!(exported_orders(root, &value), rows);
        }
    }
    #[cfg(unix)]
    missing_runner_blocks_the_same_task(root);
}

#[cfg(unix)]
fn missing_runner_blocks_the_same_task(root: &Path) {
    let isolated = tempfile::tempdir().unwrap();
    let git = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|path| path.join("git"))
        .find(|path| path.is_file())
        .unwrap();
    std::os::unix::fs::symlink(git.canonicalize().unwrap(), isolated.path().join("git")).unwrap();
    let run = |subcommand, extra: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_qualitygate"))
            .env(
                "QUALITYGATE_HOME",
                root.join(".git/qualitygate-test-evidence"),
            )
            .env("PATH", isolated.path())
            .arg("--root")
            .arg(root)
            .args([
                subcommand,
                "--worktree",
                "--task",
                "task.yaml",
                "--format",
                "json",
            ])
            .args(extra)
            .output()
            .unwrap();
        report(&output, 2)
    };
    let doctor = run("doctor", &[]);
    assert_eq!(doctor["scope"], "preflight");
    assert!(
        doctor["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["code"] == "command.executable_missing")
    );
    let target = tempfile::tempdir().unwrap();
    let result = run(
        "check",
        &["--export-delivery", target.path().to_str().unwrap()],
    );
    assert_eq!(result["report"]["gate"]["decision"], "incomplete");
    let check = &result["report"]["checks"][0];
    assert!(check["verdict"].is_null());
    assert!(
        check["execution"]["reason"]
            .as_str()
            .unwrap()
            .contains("pytest")
    );
    assert!(result["delivery"].is_null());
    assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
}
