mod common;

use common::{cli, fixture, report};
use serde_json::Value;
use std::{fs, path::Path};

const CASES: &[(&str, &str, &str, &str)] = &[
    (
        "py-eval-exec",
        "error",
        "eval(user_input)\n",
        "parse(user_input)\n",
    ),
    (
        "py-shell-equals-true",
        "error",
        "subprocess.run(command, shell=True)\n",
        "subprocess.run(argv, shell=False)\n",
    ),
    (
        "py-insecure-randomness",
        "warning",
        "token = random.randint(0, 100)\n",
        "token = secrets.randbelow(100)\n",
    ),
    (
        "py-tls-verify-disabled",
        "error",
        "requests.get(url, verify=False)\n",
        "requests.get(url, verify=True)\n",
    ),
    (
        "py-yaml-unsafe-load",
        "error",
        "config = yaml.load(text)\n",
        "config = yaml.safe_load(text)\n",
    ),
    (
        "py-sql-string-format",
        "error",
        "cursor.execute(f\"SELECT * FROM users WHERE id={user_id}\")\n",
        "cursor.execute(\"SELECT * FROM users WHERE id=?\", (user_id,))\n",
    ),
    (
        "py-hardcoded-credentials",
        "error",
        "password = \"secret123\"\n",
        "password = os.environ[\"PASSWORD\"]\n",
    ),
    (
        "py-tempfile-mktemp",
        "error",
        "path = tempfile.mktemp()\n",
        "path = tempfile.mkstemp()\n",
    ),
    (
        "py-bare-except",
        "warning",
        "try:\n    run()\nexcept:\n    recover()\n",
        "try:\n    run()\nexcept ValueError:\n    recover()\n",
    ),
    (
        "py-no-global-in-function",
        "error",
        "def configure(value):\n    global invalidator\n    invalidator = value\n",
        "def configure(value, registry):\n    registry.invalidator = value\n",
    ),
    (
        "py-mutable-default-argument",
        "warning",
        "def collect(items=[]): pass\n",
        "def collect(items=None): pass\n",
    ),
    (
        "py-assert-in-production",
        "warning",
        "assert authorized\n",
        "if not authorized: raise PermissionError()\n",
    ),
    (
        "py-sensitive-info-in-log",
        "warning",
        "logger.info(\"password=%s\", password)\n",
        "logger.info(\"user=%s\", user)\n",
    ),
    (
        "py-pickle-load",
        "error",
        "value = pickle.loads(data)\n",
        "value = json.loads(data)\n",
    ),
];

fn check(root: &Path, expected: i32) -> Value {
    report(
        &cli(
            root,
            &[
                "check",
                "--worktree",
                "--profile",
                "quick",
                "--format",
                "json",
            ],
        ),
        expected,
    )
}

fn rule<'a>(report: &'a Value, id: &str) -> &'a Value {
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["id"] == id)
        .unwrap()
}

#[test]
fn tempfile_calls_follow_imports_and_rebindings_but_only_changed_callees_count() {
    let repo = fixture();
    let root = repo.path();
    let id = "py-tempfile-mktemp";
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-python]\nrules: {py-tempfile-mktemp: {}}\n",
    )
    .unwrap();
    let path = root.join("names.py");
    let source = r#"import tempfile as tmp
from tempfile import mktemp as reserve
name = tmp.mktemp
name(); reserve()
path = (tmp.mktemp
        (suffix='.log'))
name = tmp.mkstemp
name()
def service(tmp, reserve):
    return tmp.mktemp(), reserve()
# tempfile.mktemp()
example = 'tempfile.mktemp()'
obj.tempfile.mktemp()
"#;
    fs::write(&path, source).unwrap();
    let report = check(root, 1);
    let row = rule(&report, id);
    let lines: Vec<_> = row["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["range"]["start_line"].as_u64().unwrap())
        .collect();
    assert_eq!(lines, [4, 4, 5]);
    assert_eq!(row["rule_version"], 2);
    assert_eq!(row["metadata"]["analysis"], "language-syntax");
    assert_eq!(row["diagnostics"][2]["range"]["end_line"], 6);
    common::git(root, &["add", "."]);
    common::git(root, &["commit", "-qm", "Existing temporary names"]);
    fs::write(&path, source.replace("tmp.mktemp\n", "tmp.mkstemp\n")).unwrap();
    check(root, 0);
    fs::write(&path, source.replace("suffix='.log'", "suffix='.out'")).unwrap();
    assert_eq!(rule(&check(root, 1), id)["matched_entities"], 1);
    fs::write(&path, "from tempfile import mktemp\nmktemp(\n").unwrap();
    assert!(rule(&check(root, 2), id)["verdict"].is_null());
}

#[test]
fn python_unpacking_preserves_call_targets_across_swaps_and_sparse_edits() {
    let repo = fixture();
    let root = repo.path();
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-python]\nrules: {py-eval-exec: {}, py-tempfile-mktemp: {}}\n",
    )
    .unwrap();
    let path = root.join("swap.py");
    let prefix = "from builtins import eval as read\nimport tempfile as tmp\nfirst, second = read, tmp.mktemp\n[first, second] = [second, first]\n";
    let assert_swap = |offset: usize| {
        let result = check(root, 1);
        for (id, line) in [("py-tempfile-mktemp", 5), ("py-eval-exec", 6)] {
            let check = rule(&result, id);
            assert_eq!(check["execution"]["status"], "completed");
            assert_eq!(check["matched_entities"], 1);
            let range = &check["diagnostics"][0]["range"];
            assert_eq!(range["start_line"], offset + line);
            assert_eq!(range["end_line"], offset + line);
        }
    };
    fs::write(&path, format!("{prefix}first()\nsecond(text)\n")).unwrap();
    assert_swap(0);
    let retained = "item = other\n".repeat(6_000);
    fs::write(&path, format!("{prefix}{retained}make()\nparse(text)\n")).unwrap();
    common::git(root, &["add", "."]);
    common::git(
        root,
        &[
            "commit",
            "-qm",
            "Keep aliases above a large unchanged region",
        ],
    );
    fs::write(&path, format!("{prefix}{retained}first()\nsecond(text)\n")).unwrap();
    assert_swap(6_000);
    fs::write(
        &path,
        format!("{prefix}{retained}first, second = callbacks\nfirst()\nsecond(text)\n"),
    )
    .unwrap();
    check(root, 0);
}

#[test]
fn sparse_python_call_edits_preserve_bindings_and_validate_unedited_syntax() {
    let repo = fixture();
    let root = repo.path();
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-python]\nrules: {py-eval-exec: {}}\n",
    )
    .unwrap();
    let path = root.join("orders.py");
    let tail = "value += 1\n".repeat(25_000);
    let write = |expr: &str| {
        fs::write(
            &path,
            format!("from builtins import eval as read\nvalue = {expr}\n{tail}"),
        )
        .unwrap();
    };
    write("0");
    common::git(root, &["add", "."]);
    common::git(root, &["commit", "-qm", "Large Python module"]);
    write("read(raw)");
    let found = check(root, 1);
    let call = rule(&found, "py-eval-exec");
    assert_eq!(call["matched_entities"], 1);
    assert_eq!(call["diagnostics"][0]["range"]["start_line"], 2);
    write("parse(raw)");
    assert_eq!(rule(&check(root, 0), "py-eval-exec")["matched_entities"], 0);

    // A statement near the end may use a chain of earlier aliases. A
    // deferred body may instead see an import after the changed line.
    let large = |body: &str, last: &str, origin: &str| {
        fs::write(
            &path,
            format!("def check(text):\n    return {body}(text)\nvalue = 0\n{tail}from {origin} import eval as run\nread = run\nuse = read\nvalue = {last}(text)\n"),
        ).unwrap();
    };
    large("parse", "parse", "builtins");
    common::git(
        root,
        &["commit", "-qam", "Late imports in a large Python module"],
    );
    large("run", "use", "builtins");
    let verdict = check(root, 1);
    let calls = rule(&verdict, "py-eval-exec");
    assert_eq!(calls["matched_entities"], 2);
    assert_eq!(calls["diagnostics"][0]["range"]["start_line"], 2);
    assert_eq!(calls["diagnostics"][1]["range"]["start_line"], 25_007);
    large("run", "use", "app");
    assert_eq!(rule(&check(root, 0), "py-eval-exec")["matched_entities"], 0);

    // A malformed suffix is still a parse failure even if only line one changed.
    let edit = |expr: &str| fs::write(&path, format!("value = {expr}\nunclosed = (\n")).unwrap();
    edit("0");
    common::git(root, &["commit", "-qam", "Existing incomplete source"]);
    edit("parse(raw)");
    let broken = check(root, 2);
    assert_eq!(broken["gate"]["decision"], "incomplete");
    assert!(rule(&broken, "py-eval-exec")["verdict"].is_null());
}

#[test]
fn python_rules_are_discoverable_opt_in_and_reject_scope_drift() {
    let repository = fixture();
    let root = repository.path();
    let list = report(
        &cli(
            root,
            &[
                "rules",
                "list",
                "--source",
                "builtin",
                "--language",
                "python",
                "--format",
                "json",
            ],
        ),
        0,
    );
    for (id, severity, _, _) in CASES {
        let entry = list["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == *id)
            .unwrap();
        assert_eq!(
            entry["definition"]["builtin"]["language"],
            serde_json::json!(["python"])
        );
        assert_eq!(
            entry["definition"]["builtin"]["defaults"]["severity"],
            *severity
        );
        assert_eq!(entry["definition"]["package"], "lang-python");
        assert_eq!(entry["enabled"], false);
    }
    for invalid in [
        "schema_version: 1\nrulesets: [lang-python]\nrules: {py-eval-exec: {parameters: {languages: [go]}}}\n",
        "schema_version: 1\nrulesets: [lang-python]\nrules: {py-no-global-in-function: {parameters: {languages: [go]}}}\n",
        "schema_version: 1\nrulesets: [lang-python]\nrules: {py-no-global-in-function: {parameters: {prohibited_patterns: {python: ['global']}}}}\n",
        "schema_version: 1\nrulesets: [lang-python]\nrules: {py-bare-except: {parameters: {prohibited_patterns: {go: ['except:']}}}}\n",
        "schema_version: 1\nrulesets: [lang-python]\nrules: {py-pickle-load: {parameters: {prohibited_patterns: {python: ['[']}}}}\n",
    ] {
        fs::write(root.join("qualitygate.yaml"), invalid).unwrap();
        assert_eq!(
            cli(root, &["config", "--show", "--format", "json"])
                .status
                .code(),
            Some(2)
        );
    }
}

#[test]
fn python_global_declarations_follow_the_selected_snapshot_and_policy() {
    let repo = fixture();
    let root = repo.path();
    let id = "py-no-global-in-function";
    let config = root.join("qualitygate.yaml");
    let policy = format!(
        "schema_version: 1\nrulesets: [lang-python]\nrules:\n  {id}:\n    parameters:\n      paths: ['src/**']\n"
    );
    fs::write(&config, &policy).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    let module = root.join("src/agent.py");
    let base = "def existing():\n    global old\n    old = 0\n";
    fs::write(&module, base).unwrap();
    common::git(root, &["add", "."]);
    common::git(root, &["commit", "-qm", "Existing global declaration"]);

    let detail = report(
        &cli(root, &["rules", "describe", id, "--format", "json"]),
        0,
    );
    assert_eq!(detail["category"], "style");
    assert!(detail["spec"].as_str().unwrap().contains("global"));
    let source = r#"def existing():
    global old
    old = 1
global module_name
def outer():
    local = "global text"
    # global comment
    def inner():
        nonlocal local
        global nested
    class Local:
        global class_name
        @classmethod
        def reset(cls): global method_name
async def configure():
    if ready:
        global first, \
            second
"#;
    fs::write(&module, source).unwrap();
    fs::write(root.join("outside.py"), "def excluded(): global ignored\n").unwrap();
    common::git(root, &["add", "."]);
    fs::write(&module, base.replace("old = 0", "old = 1")).unwrap();
    let clean = check(root, 0);
    assert_eq!(rule(&clean, id)["matched_entities"], 0);
    let staged = report(
        &cli(
            root,
            &["check", "--staged", "--profile", "full", "--format", "json"],
        ),
        1,
    );
    assert_eq!(staged["gate"]["complete"], true);
    assert_eq!(staged["gate"]["decision"], "fail");
    let row = rule(&staged, id);
    assert_eq!(row["rule_version"], 1);
    assert_eq!(row["required"], true);
    assert_eq!(row["severity"], "error");
    assert_eq!(row["metadata"]["analysis"], "language-syntax");
    assert_eq!(row["matched_entities"], 3);
    let findings = row["diagnostics"].as_array().unwrap();
    assert_eq!(findings.len(), 3);
    for (finding, (start, end)) in findings.iter().zip([(10, 10), (14, 14), (17, 18)]) {
        assert_eq!(finding["file"], "src/agent.py");
        assert_eq!(finding["range"]["start_line"], start);
        assert_eq!(finding["range"]["end_line"], end);
        assert_eq!(finding["evidence"]["node_kind"], "global_statement");
        assert!(finding["message"].as_str().unwrap().contains("global"));
        assert!(finding["fix"].as_str().unwrap().contains("state object"));
    }

    fs::write(&config, format!("{policy}    severity: warning\n")).unwrap();
    fs::write(&module, source).unwrap();
    let warning = check(root, 0);
    assert_eq!(warning["gate"]["decision"], "pass");
    assert_eq!(rule(&warning, id)["verdict"], "fail");
    assert_eq!(rule(&warning, id)["severity"], "warning");
    assert_eq!(rule(&warning, id)["matched_entities"], 3);
    fs::write(
        &module,
        "def broken():\n    global active\n    active = (\n",
    )
    .unwrap();
    let broken = check(root, 2);
    assert_eq!(broken["gate"]["complete"], false);
    assert_eq!(broken["gate"]["decision"], "incomplete");
    assert_eq!(rule(&broken, id)["execution"]["status"], "blocked");
    assert!(rule(&broken, id)["verdict"].is_null());
}

#[test]
fn python_patterns_find_changed_lines_then_repair() {
    let repository = fixture();
    let root = repository.path();
    fs::create_dir(root.join("src")).unwrap();
    for (id, severity, bad, good) in CASES {
        fs::write(
            root.join("qualitygate.yaml"),
            format!("schema_version: 1\nrulesets: [lang-python]\nrules: {{{id}: {{}}}}\n"),
        )
        .unwrap();
        fs::write(root.join("src/sample.py"), bad).unwrap();
        fs::write(root.join("src/other.go"), bad).unwrap();
        let failed = check(root, if *severity == "error" { 1 } else { 0 });
        assert_eq!(
            rule(&failed, id)["diagnostics"].as_array().unwrap().len(),
            1,
            "{id}"
        );
        assert_eq!(
            rule(&failed, id)["diagnostics"][0]["evidence"]["language"],
            "python"
        );
        fs::write(root.join("src/sample.py"), good).unwrap();
        assert_eq!(
            rule(&check(root, 0), id)["diagnostics"]
                .as_array()
                .unwrap()
                .len(),
            0,
            "{id}"
        );
    }
}

#[test]
fn sql_query_review_accepts_bound_parameters_and_reports_actual_formatting() {
    let repository = fixture();
    let root = repository.path();
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-python]\nrules: {py-sql-string-format: {}}\n",
    )
    .unwrap();
    for (source, code, verdict) in [
        (
            r#"cursor.execute("SELECT * FROM users WHERE id=%s", (user_id,))"#,
            0,
            "pass",
        ),
        (
            r#"cursor.executemany("SELECT * FROM users WHERE id=%(id)s", rows)"#,
            0,
            "pass",
        ),
        (
            r#"cursor.execute("SELECT * FROM users WHERE id=%s" % (user_id,))"#,
            1,
            "fail",
        ),
        (
            r#"cursor.execute("SELECT * FROM users WHERE id={}".format(user_id))"#,
            1,
            "fail",
        ),
        ("cursor.execute(\n f\"SELECT {user_id}\"\n)\n", 1, "fail"),
    ] {
        fs::write(root.join("query.py"), source).unwrap();
        let result = check(root, code);
        let selected = rule(&result, "py-sql-string-format");
        assert_eq!(selected["verdict"], verdict, "{source}");
        assert_eq!(selected["required"], true);
        assert_eq!(selected["severity"], "error");
        assert_eq!(selected["metadata"]["analysis"], "language-syntax");
    }
    fs::write(root.join("query.py"), "cursor.execute(").unwrap();
    assert_eq!(check(root, 2)["gate"]["decision"], "incomplete");
    fs::write(root.join("query.py"), [255]).unwrap();
    assert_eq!(check(root, 2)["gate"]["decision"], "incomplete");
    fs::write(root.join("qualitygate.yaml"), "schema_version: 1\nrulesets: [lang-python]\nrules: {py-sql-string-format: {parameters: {prohibited_patterns: {python: ['%']}}}}\n").unwrap();
    report(&cli(root, &["config", "--show", "--format", "json"]), 2);
}

#[test]
fn python_default_constructors_and_direct_calls_use_the_enclosing_binding() {
    let repo = fixture();
    let root = repo.path();
    fs::write(root.join("qualitygate.yaml"),"schema_version: 1\nrulesets: [lang-python]\nrules: {py-mutable-default-argument: {}, py-eval-exec: {}}\n").unwrap();
    let source = r#"import builtins as b
from builtins import list as build, exec as run
def outer(dict, eval):
    def inner(value=dict()): return value
    eval("local")
def top(list, items=list()): return items
def other(a=build(), b=b.set()): return a,b
def skip(value=None): return value
object.eval("ordinary")
"exec(code)"
run(text)
(b.eval)(text)
def deferred():
    make = later
    def nested(items=make()): return items
    read = parse
    read(text)
    shadow = eval
    return shadow(text)
from builtins import list as later, eval as parse
from app import eval
"#;
    let path = root.join("module.py");
    fs::write(&path, source).unwrap();
    let report = check(root, 1);
    for (id, lines) in [
        ("py-mutable-default-argument", vec![6, 7, 7, 15]),
        ("py-eval-exec", vec![11, 12, 17]),
    ] {
        let row = rule(&report, id);
        let observed = row["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["range"]["start_line"].as_u64().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(observed, lines, "{id}");
        assert_eq!(row["metadata"]["analysis"], "language-syntax");
    }
    fs::write(
        &path,
        "from app import dict as list, eval\ndef f(value=list()): return eval(value)\n",
    )
    .unwrap();
    let clean = check(root, 0);
    assert_eq!(
        rule(&clean, "py-mutable-default-argument")["matched_entities"],
        0
    );
}
