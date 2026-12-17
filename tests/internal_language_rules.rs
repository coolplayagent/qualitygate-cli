mod common;

use common::{cli, fixture, report};
use serde_json::Value;
use std::{fs, path::Path};

const CASES: &[(&str, &str, &str, &str, &str, &str)] = &[
    (
        "py-none-comparison",
        "python",
        "lang-python",
        "src/sample.py",
        "if value == None:\n    pass\n",
        "if value is None:\n    pass\n",
    ),
    (
        "py-walrus-operator",
        "python",
        "lang-python",
        "src/sample.py",
        "if (count := len(items)) > 0:\n    pass\n",
        "count = len(items)\n",
    ),
    (
        "py-lambda-assignment",
        "python",
        "lang-python",
        "src/sample.py",
        "handler = lambda x: x + 1\n",
        "def handler(x):\n    return x + 1\n",
    ),
    (
        "go-unsafe-package",
        "go",
        "lang-go",
        "src/sample.go",
        "package sample\nimport \"unsafe\"\nfunc f() { pointer := unsafe.Pointer(&value) }\n",
        "package sample\nfunc f() { pointer := &value }\n",
    ),
    (
        "go-os-exit",
        "go",
        "lang-go",
        "src/sample.go",
        "package sample\nimport \"os\"\nfunc f() { os.Exit(1) }\n",
        "package sample\nfunc f() { return }\n",
    ),
    (
        "go-import-alias",
        "go",
        "lang-go",
        "src/sample.go",
        "package sample\nimport f \"fmt\"\n",
        "package sample\nimport \"fmt\"\n",
    ),
    (
        "ts-no-with",
        "typescript",
        "lang-typescript",
        "src/sample.ts",
        "with (obj) { run(); }\n",
        "run(obj);\n",
    ),
    (
        "ts-no-var",
        "typescript",
        "lang-typescript",
        "src/sample.ts",
        "var count = 0;\n",
        "let count = 0;\n",
    ),
    (
        "ts-no-arguments",
        "typescript",
        "lang-typescript",
        "src/sample.ts",
        "function sum() { return arguments.length; }\n",
        "function sum(...items) { return items.length; }\n",
    ),
    (
        "shell-eval",
        "shell",
        "lang-shell",
        "src/sample.sh",
        "#!/bin/sh\neval \"$cmd\"\n",
        "#!/bin/sh\nrun \"$cmd\"\n",
    ),
    (
        "shell-alias",
        "shell",
        "lang-shell",
        "src/sample.sh",
        "#!/bin/sh\nalias ll='ls -l'\n",
        "#!/bin/sh\nll() { ls -l \"$@\"; }\n",
    ),
    (
        "shell-chmod-read",
        "shell",
        "lang-shell",
        "src/sample.sh",
        "#!/bin/sh\nchmod a-r secret.txt\n",
        "#!/bin/sh\nchmod u-r secret.txt\n",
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

fn config(package: &str, rule: &str) -> String {
    format!("schema_version: 1\nrulesets: [{package}]\nrules: {{{rule}: {{}}}}\n")
}

// These expected declarations were collected independently with JUnit,
// go test, libtest, node:test and unittest. Keep the regular suite offline.
#[test]
fn test_naming_agrees_with_five_runner_inventories() {
    let repository = fixture();
    let root = repository.path();
    // An unmatched prefix makes every selected declaration visible.
    for (path, source) in [
        (
            "qualitygate.yaml",
            r#"schema_version: 1
rules:
  test-naming:
    parameters:
      languages: [python, java, go, typescript, rust]
      patterns: {python: "^reserved_", java: "^reserved_", go: "^reserved_", typescript: "^reserved_", rust: "^reserved_"}
"#,
        ),
        (
            "OrdersTest.java",
            r#"import java.lang.annotation.*;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.params.ParameterizedTest;
import org.junit.jupiter.params.provider.ValueSource;
@Retention(RetentionPolicy.RUNTIME)
@Target({ElementType.METHOD, ElementType.ANNOTATION_TYPE})
@Test @interface OnCommit {}
@Retention(RetentionPolicy.RUNTIME)
@Target(ElementType.METHOD)
@OnCommit @interface OnCI {}
class OrdersTest {
    @Test void directJava() {}
    @OnCommit void onCommitJava() {}
    @OnCI void onCIJava() {}
    @ParameterizedTest @ValueSource(ints={1,2}) void parametersJava(int n) {}
}
class ShadowTest {
    @Retention(RetentionPolicy.RUNTIME)
    @interface Test {}
    @Test void localJava() {}
    @org.junit.jupiter.api.Test void explicitJava() {}
}
"#,
        ),
        (
            "go.mod",
            r#"module fixture.local/methods

go 1.24
"#,
        ),
        (
            "orders_test.go",
            r#"package orders
import probe "testing"
func TestSubmit(t *probe.T) {}
func TestUnnamed(*probe.T) {}
func helperForOrders(t *probe.T) {}
"#,
        ),
        (
            "extra_test.go",
            r#"package orders
import . "testing"
func TestDot(*T) {}
"#,
        ),
        (
            "ordinary.go",
            r#"package orders
import "testing"
func TestOrdinary(t *testing.T) {}
"#,
        ),
        (
            "orders.rs",
            r#"#[test]
// The attribute still applies.
fn rust_submit() { assert_eq!(1 + 1, 2); }
mod suite {
    #[test]
    fn rust_nested() { assert_eq!(2 * 2, 4); }
}
"#,
        ),
        (
            "orders.test.cjs",
            r#"const {test: scenario, it: specify} = require('node:test');
const check = require('node:test');
scenario('node_submit', () => {});
specify('node_update', () => {});
check('node_default', () => {});
check.it('node_member', () => {});
function local(test) { test('local_helper', () => {}); }
local(() => {});
"#,
        ),
        (
            "test_orders.py",
            r#"import unittest

class TestOrders(unittest.TestCase):
    def test_python_submit(self):
        def test_local():
            return 7
        self.assertEqual(7, test_local())

    @unittest.skipUnless(True, "enabled")
    def test_python_update(self):
        self.assertTrue(True)
"#,
        ),
    ] {
        fs::write(root.join(path), source).unwrap();
    }
    let result = report(
        &cli(
            root,
            &[
                "check",
                "--worktree",
                "--profile",
                "full",
                "--format",
                "json",
            ],
        ),
        1,
    );
    assert_eq!(result["gate"]["complete"], true);
    let check = rule(&result, "test-naming");
    assert_eq!(check["execution"]["status"], "completed");
    let mut actual: Vec<_> = check["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| {
            (
                finding["file"].as_str().unwrap(),
                finding["evidence"]["symbol"].as_str().unwrap(),
                finding["range"]["start_line"].as_u64().unwrap(),
            )
        })
        .collect();
    actual.sort_unstable();
    let mut expected = [
        ("OrdersTest.java", "OrdersTest#directJava()", 12),
        ("OrdersTest.java", "OrdersTest#onCommitJava()", 13),
        ("OrdersTest.java", "OrdersTest#onCIJava()", 14),
        // Two parameterized invocations share one source declaration.
        ("OrdersTest.java", "OrdersTest#parametersJava(int)", 15),
        ("OrdersTest.java", "ShadowTest#explicitJava()", 21),
        ("extra_test.go", "#TestDot", 3),
        ("orders_test.go", "#TestSubmit", 3),
        ("orders_test.go", "#TestUnnamed", 4),
        ("orders.rs", "#rust_submit", 1),
        ("orders.rs", "suite#rust_nested", 5),
        ("orders.test.cjs", "#node_submit", 3),
        ("orders.test.cjs", "#node_update", 4),
        ("orders.test.cjs", "#node_default", 5),
        ("orders.test.cjs", "#node_member", 6),
        ("test_orders.py", "TestOrders#test_python_submit", 4),
        ("test_orders.py", "TestOrders#test_python_update", 9),
    ];
    expected.sort_unstable();
    assert_eq!(actual, expected);
    assert_eq!(check["matched_entities"], expected.len());
}

#[test]
fn syntax_reviews_bind_the_trigger_to_code_inside_the_changed_file() {
    let repository = fixture();
    let root = repository.path();
    fs::write(root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-typescript, lang-go, lang-python]\nrules:\n  ts-eqeqeq: {}\n  ts-no-debugger: {}\n  go-dot-import: {}\n  go-relative-import-path: {}\n  py-mutable-default-argument: {}\n  py-assert-in-production: {}\n").unwrap();
    fs::write(root.join("app.ts"), "const sample = 'a == b';\n// debugger;\nif (ready) { debugger; }\nconst matches = left\n== right;\n").unwrap();
    fs::write(root.join("app.go"), "package app\nimport (\n . `fmt`\n dep \"../local\"\n)\nvar sample = `\nimport . \"strings\"\nimport \"./not-a-package\"\n`\n").unwrap();
    fs::write(root.join("app.py"), "example = '''\ndef example(items=[]): pass\nassert ignored\n'''\ndef create(\n    ids: list[int] = [1],\n):\n    if ids: assert(ids)\n").unwrap();
    let result = check(root, 1);
    assert_eq!(result["gate"]["complete"], true);
    for (id, kind, line) in [
        ("ts-eqeqeq", "binary_expression", 4),
        ("ts-no-debugger", "debugger_statement", 3),
        ("go-dot-import", "import_spec", 3),
        ("go-relative-import-path", "import_spec", 4),
        ("py-mutable-default-argument", "typed_default_parameter", 6),
        ("py-assert-in-production", "assert_statement", 8),
    ] {
        let selected = rule(&result, id);
        assert_eq!(selected["rule_version"], 2, "{id}");
        assert_eq!(selected["matched_entities"], 1, "{id}");
        assert_eq!(selected["diagnostics"].as_array().unwrap().len(), 1, "{id}");
        let diagnostic = &selected["diagnostics"][0];
        assert_eq!(diagnostic["evidence"]["node_kind"], kind, "{id}");
        assert_eq!(diagnostic["range"]["start_line"], line, "{id}");
    }
    fs::write(root.join("app.go"), "package app\nimport \"fmt\"\n").unwrap();
    fs::write(
        root.join("app.ts"),
        "const sample = 'a == b';\nconst matches = left === right;\n",
    )
    .unwrap();
    fs::write(root.join("app.py"), "def create(ids=None): pass\n").unwrap();
    let clean = check(root, 0);
    for rule in clean["checks"].as_array().unwrap() {
        assert_eq!(rule["verdict"], "pass");
    }
    fs::write(root.join("app.ts"), "const broken = (\n").unwrap();
    let incomplete = check(root, 2);
    for id in ["ts-eqeqeq", "ts-no-debugger"] {
        assert_eq!(rule(&incomplete, id)["execution"]["status"], "blocked");
        assert!(rule(&incomplete, id)["verdict"].is_null());
    }
}

#[test]
fn retained_python_findings_do_not_reappear_for_unrelated_argument_changes() {
    let repository = fixture();
    let root = repository.path();
    fs::write(root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-python]\nrules: {py-none-comparison: {}, py-sql-string-format: {}}\n"
    ).unwrap();
    let source = "valid = (None == value\n         != known)\nclient.execute(\n    query % item,\n    [previous],\n)\n";
    let path = root.join("queries.py");
    fs::write(&path, source).unwrap();
    common::git(root, &["add", "."]);
    common::git(root, &["commit", "-qm", "baseline"]);
    let other = source
        .replace("known", "other")
        .replace("previous", "current");
    fs::write(&path, &other).unwrap();
    let clean = check(root, 0);
    for id in ["py-none-comparison", "py-sql-string-format"] {
        assert_eq!(rule(&clean, id)["matched_entities"], 0);
    }
    fs::write(
        &path,
        other
            .replace("== value", "!= value")
            .replace("% item", "% row"),
    )
    .unwrap();
    let changed = check(root, 1);
    for (id, start, end) in [("py-none-comparison", 1, 2), ("py-sql-string-format", 3, 6)] {
        let selected = rule(&changed, id);
        assert_eq!(selected["matched_entities"], 1);
        assert_eq!(
            selected["diagnostics"][0]["range"],
            serde_json::json!({"start_line":start,"end_line":end})
        );
    }
}

#[test]
fn exception_reviews_distinguish_code_from_docs_and_local_control_flow() {
    let repository = fixture();
    let root = repository.path();
    fs::write(root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-python, lang-java]\nrules:\n  py-bare-except: {}\n  java-empty-catch: {}\n  java-finally-exit: {}\n").unwrap();
    let java = r#"class Orders {
    String note = "catch (Exception e) {}";
    String docs = "finally { throw ex; }";
    int submit(int input) {
        try { return 100 / input; }
        catch (ArithmeticException error) {
            /* intentionally empty */
        }
        finally {
            if (input == 0) return -1;
        }
        return 0;
    }
    void nested() {
        try { submit(1); }
        finally { Runnable help = () -> { return; }; help.run(); }
    }
}
"#;
    let python =
        "\"\"\"\nexcept:\n    pass\n\"\"\"\ntry:\n    submit()\nexcept \\\n:\n    recover()\n";
    fs::write(root.join("Orders.java"), java).unwrap();
    fs::write(root.join("orders.py"), python).unwrap();
    let cases = [
        ("java-empty-catch", "catch_clause", 6),
        ("java-finally-exit", "return_statement", 10),
        ("py-bare-except", "except_clause", 7),
    ];
    let result = check(root, 1);
    assert_eq!(result["gate"]["complete"], true);
    for (id, kind, line) in cases {
        let found = rule(&result, id);
        let diagnostics = found["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1, "{id}");
        assert_eq!(diagnostics[0]["range"]["start_line"], line, "{id}");
        assert_eq!(diagnostics[0]["evidence"]["node_kind"], kind, "{id}");
        assert_eq!(found["matched_entities"], 1);
        assert_eq!(found["rule_version"], 2);
    }
    fs::write(
        root.join("Orders.java"),
        java.replace("/* intentionally empty */", "throw error;")
            .replace("if (input == 0) return -1;", "input = 0;")
            .replace("        return 0;\n", ""),
    )
    .unwrap();
    fs::write(
        root.join("orders.py"),
        python.replace("except \\", "except ValueError \\"),
    )
    .unwrap();
    let fixed = check(root, 0);
    for (id, _, _) in cases {
        assert_eq!(rule(&fixed, id)["verdict"], "pass");
    }
    fs::write(root.join("Orders.java"), "catch (Exception e) {}\n").unwrap();
    fs::write(root.join("orders.py"), "except:\n").unwrap();
    let incomplete = check(root, 2);
    for (id, _, _) in cases {
        assert_eq!(rule(&incomplete, id)["execution"]["status"], "blocked");
        assert!(rule(&incomplete, id)["verdict"].is_null());
    }
}

#[test]
fn call_reviews_require_static_owners_and_report_the_changed_invocation() {
    let repository = fixture();
    let root = repository.path();
    fs::write(root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-java, lang-typescript]\nrules:\n  java-manual-gc: {}\n  java-thread-yield: {}\n  java-implicit-locale: {}\n  ts-no-alert: {}\n").unwrap();
    let java = r#"class Review {
    String exampleGc = "System.gc()";
    String exampleYield = "Thread.yield()";
    String exampleCase = "item.toLowerCase()";

    String render(String value) {
        System /* method */ .gc();
        java.lang.Thread .yield();
        return value.toLowerCase(/* default locale */);
    }
}
"#;
    let ts = r#"const helpText = "alert('example')";
const memoryLog = { alert: (text: string) => text.length };
memoryLog.alert("count");
window.alert /* modal */ ("refresh");
"#;
    fs::write(root.join("Review.java"), java).unwrap();
    fs::write(root.join("forms.ts"), ts).unwrap();
    let cases = [
        ("java-manual-gc", "method_invocation", 7),
        ("java-thread-yield", "method_invocation", 8),
        ("java-implicit-locale", "method_invocation", 9),
        ("ts-no-alert", "call_expression", 4),
    ];
    let result = check(root, 1);
    assert_eq!(
        result["gate"]["blockers"],
        serde_json::json!(["java-manual-gc"])
    );
    for (id, kind, line) in cases {
        let found = rule(&result, id);
        assert_eq!(found["rule_version"], 2, "{id}");
        assert_eq!(found["execution"]["status"], "completed", "{id}");
        assert_eq!(found["matched_entities"], 1, "{id}");
        let diagnostics = found["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1, "{id}");
        assert_eq!(diagnostics[0]["evidence"]["node_kind"], kind);
        assert_eq!(
            diagnostics[0]["range"],
            serde_json::json!({"start_line":line,"end_line":line})
        );
    }
    fs::write(
        root.join("Review.java"),
        java.replace("System /* method */ .gc();", "")
            .replace("java.lang.Thread .yield();", "")
            .replace("/* default locale */", "java.util.Locale.ROOT"),
    )
    .unwrap();
    fs::write(
        root.join("forms.ts"),
        ts.replace("window.alert", "memoryLog.alert"),
    )
    .unwrap();
    let fixed = check(root, 0);
    for (id, _, _) in cases {
        assert_eq!(rule(&fixed, id)["verdict"], "pass");
    }
    fs::write(root.join("Review.java"), "class Review { void render() {").unwrap();
    fs::write(root.join("forms.ts"), "window.alert(").unwrap();
    let incomplete = check(root, 2);
    for (id, _, _) in cases {
        assert_eq!(
            rule(&incomplete, id)["execution"]["status"],
            "blocked",
            "{id}"
        );
        assert!(rule(&incomplete, id)["verdict"].is_null());
    }
}

#[test]
fn migrated_syntax_rules_reject_legacy_regex_overrides() {
    let repository = fixture();
    let root = repository.path();
    for (language, id) in [
        ("java", "java-empty-catch"),
        ("java", "java-finally-exit"),
        ("java", "java-implicit-locale"),
        ("java", "java-manual-gc"),
        ("java", "java-thread-yield"),
        ("java", "java-thread-stop"),
        ("python", "py-eval-exec"),
        ("python", "py-tempfile-mktemp"),
        ("python", "py-bare-except"),
        ("python", "py-assert-in-production"),
        ("python", "py-mutable-default-argument"),
        ("go", "go-relative-import-path"),
        ("go", "go-dot-import"),
        ("typescript", "ts-eqeqeq"),
        ("typescript", "ts-no-alert"),
        ("typescript", "ts-no-eval"),
        ("typescript", "ts-no-implied-eval"),
        ("typescript", "ts-no-new-function"),
        ("typescript", "ts-no-debugger"),
    ] {
        let config = serde_json::json!({
            "schema_version":1, "rulesets":[format!("lang-{language}")],
            "rules":{id:{"parameters":{"prohibited_patterns":{language:["legacy"]}}}}
        });
        fs::write(root.join("qualitygate.yaml"), config.to_string()).unwrap();
        let result = cli(root, &["config", "--show", "--format", "json"]);
        assert_eq!(result.status.code(), Some(2), "{id}");
        let message = format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(message.contains("prohibited_patterns"), "{id}: {message}");
    }
}

#[test]
fn internal_language_rules_are_discoverable_with_fixed_scope() {
    let repository = fixture();
    let root = repository.path();
    for (id, language, package, _, _, _) in CASES {
        let list = report(
            &cli(
                root,
                &[
                    "rules",
                    "list",
                    "--source",
                    "builtin",
                    "--language",
                    language,
                    "--format",
                    "json",
                ],
            ),
            0,
        );
        let entry = list["rules"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == *id)
            .unwrap();
        assert_eq!(
            entry["definition"]["builtin"]["language"],
            serde_json::json!([language])
        );
        assert_eq!(
            entry["definition"]["builtin"]["defaults"]["severity"],
            "warning"
        );
        assert_eq!(entry["definition"]["package"], *package);
        assert_eq!(entry["enabled"], false);
    }
}

#[test]
fn internal_language_rules_match_only_their_language_and_clear_after_repair() {
    let repository = fixture();
    let root = repository.path();
    fs::create_dir_all(root.join("src")).unwrap();
    for (id, language, package, path, bad, good) in CASES {
        fs::write(root.join("qualitygate.yaml"), config(package, id)).unwrap();
        fs::write(root.join(path), bad).unwrap();
        let failed = check(root, 0);
        let diagnostics = rule(&failed, id)["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1, "{id}");
        assert_eq!(diagnostics[0]["evidence"]["language"], *language);
        fs::write(root.join(path), good).unwrap();
        assert!(
            rule(&check(root, 0), id)["diagnostics"]
                .as_array()
                .unwrap()
                .is_empty(),
            "{id}"
        );
    }
}

#[test]
fn internal_language_rules_reject_language_drift() {
    let repository = fixture();
    let root = repository.path();
    for (package, rule_id, language) in [
        ("lang-python", "py-none-comparison", "go"),
        ("lang-go", "go-os-exit", "python"),
        ("lang-typescript", "ts-no-var", "go"),
        ("lang-shell", "shell-eval", "python"),
    ] {
        fs::write(
            root.join("qualitygate.yaml"),
            format!(
                "schema_version: 1\nrulesets: [{package}]\nrules: {{{rule_id}: {{parameters: {{languages: [{language}]}}}}}}\n"
            ),
        )
        .unwrap();
        assert_eq!(
            cli(root, &["config", "--show", "--format", "json"])
                .status
                .code(),
            Some(2),
            "{rule_id}"
        );
    }
}

#[test]
fn review_rules_ignore_documentation_properties_and_non_command_arguments() {
    let repository = fixture();
    let root = repository.path();
    fs::create_dir_all(root.join("src")).unwrap();
    for (id, language, package, path, _, _) in CASES {
        let source = match *language {
            "python" => "example = '''\nvalue == None\ncount := 1\nhandler = lambda x: x\n'''\n",
            "go" => {
                "package sample\nvar example = `\nunsafe.Pointer(x)\nos.Exit(1)\nimport f \"fmt\"\n`\n"
            }
            "typescript" => {
                "const example = `\nwith (obj) {}\nvar count = 1;\narguments.length\n`;\nconst obj = {arguments: 1};\nobj.arguments;\n"
            }
            "shell" => {
                "#!/bin/sh\necho 'eval \"$cmd\"'\necho '\nalias ll=ls\n'\nchmod 0644 ./a-r\n"
            }
            _ => unreachable!(),
        };
        fs::write(root.join("qualitygate.yaml"), config(package, id)).unwrap();
        fs::write(root.join(path), source).unwrap();
        assert!(
            rule(&check(root, 0), id)["diagnostics"]
                .as_array()
                .unwrap()
                .is_empty(),
            "{id}"
        );
    }
}

#[test]
fn many_sibling_scopes_keep_only_the_unshadowed_java_and_go_targets() {
    use std::fmt::Write;

    let repository = fixture();
    let root = repository.path();
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-java, lang-go]\nrules:\n  java-manual-gc: {}\n  go-os-exit: {severity: error}\n",
    ).unwrap();
    let go = "package example\nimport proc \"os\"\nvar _ = proc.Environ\ntype local struct{}\nfunc (local) Exit(code int) {}\n";
    fs::write(root.join("scoped.go"), go).unwrap();
    common::git(root, &["add", "."]);
    common::git(root, &["commit", "-qm", "retain Go import"]);
    let mut go = go.to_owned();
    let mut java = String::from("class Scoped {\n  interface Local { void gc(); }\n");
    for n in 0..1_600 {
        writeln!(go, "func f{n}(proc local) {{ proc.Exit(0) }}").unwrap();
        writeln!(java, "  void f{n}(Local System) {{ System.gc(); }}").unwrap();
    }
    let examples = [
        (
            "go-os-exit",
            "scoped.go",
            go,
            "func finish() { proc.Exit(0) }\n",
            "func finish(proc local) { proc.Exit(0) }\n",
        ),
        (
            "java-manual-gc",
            "Scoped.java",
            java,
            "  void finish() { System.gc(); }\n}\n",
            "  void finish(Local System) { System.gc(); }\n}\n",
        ),
    ];
    for (_, path, body, hit, _) in &examples {
        fs::write(root.join(path), format!("{body}{hit}")).unwrap();
    }
    let result = check(root, 1);
    for (id, path, body, _, clean) in &examples {
        let issues = rule(&result, id)["diagnostics"].as_array().unwrap();
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0]["file"], *path);
        let line = body.lines().count() + 1;
        assert_eq!(
            issues[0]["range"],
            serde_json::json!({"start_line":line,"end_line":line})
        );
        fs::write(root.join(path), format!("{body}{clean}")).unwrap();
    }
    let fixed = check(root, 0);
    for (id, ..) in examples {
        assert_eq!(rule(&fixed, id)["diagnostics"], serde_json::json!([]));
    }
}

#[test]
fn changed_go_imports_review_retained_calls_and_local_shadowing_removes_the_signal() {
    let repository = fixture();
    let root = repository.path();
    fs::write(
        root.join("qualitygate.yaml"),
        config("lang-go", "go-os-exit"),
    )
    .unwrap();
    fs::write(
        root.join("sample.go"),
        "package sample\nimport stop \"example.com/os\"\nfunc f(){ stop.Exit(1) }\n",
    )
    .unwrap();
    common::git(root, &["add", "."]);
    common::git(root, &["commit", "-qm", "baseline"]);
    fs::write(
        root.join("sample.go"),
        "package sample\nimport stop \"os\"\nfunc f(){ stop.Exit(1) }\n",
    )
    .unwrap();
    let result = check(root, 0);
    let diagnostics = rule(&result, "go-os-exit")["diagnostics"]
        .as_array()
        .unwrap();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0]["range"]["start_line"], 2);
    fs::write(
        root.join("sample.go"),
        "package sample\nimport stop \"os\"\nfunc f(stop Service){ stop.Exit(1) }\n",
    )
    .unwrap();
    assert!(
        rule(&check(root, 0), "go-os-exit")["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn syntax_rules_use_selected_source_and_policy_not_dirty_worktree_bytes() {
    let repository = fixture();
    let root = repository.path();
    fs::write(
        root.join("qualitygate.yaml"),
        config("lang-python", "py-none-comparison"),
    )
    .unwrap();
    fs::write(root.join("sample.py"), "value is None\n").unwrap();
    common::git(root, &["add", "."]);
    common::git(root, &["commit", "-qm", "baseline"]);
    fs::write(root.join("sample.py"), "value == None\n").unwrap();
    common::git(root, &["add", "sample.py"]);
    fs::write(root.join("sample.py"), "value is None\n").unwrap();
    assert!(
        rule(&check(root, 0), "py-none-comparison")["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    fs::write(root.join("qualitygate.yaml"), "schema_version: 1\nrulesets: [lang-python]\nrules: {py-none-comparison: {parameters: {languages: [go]}}}\n").unwrap();
    let staged = report(
        &cli(
            root,
            &[
                "check",
                "--staged",
                "--profile",
                "quick",
                "--format",
                "json",
            ],
        ),
        0,
    );
    assert_eq!(
        rule(&staged, "py-none-comparison")["diagnostics"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    check(root, 2);
}

#[test]
fn syntax_errors_and_regex_overrides_are_incomplete_but_excluded_sources_are_not_parsed() {
    let repository = fixture();
    let root = repository.path();
    fs::write(
        root.join("qualitygate.yaml"),
        config("lang-python", "py-none-comparison"),
    )
    .unwrap();
    fs::write(root.join("sample.py"), "if (value == None:\n").unwrap();
    let result = check(root, 2);
    assert!(rule(&result, "py-none-comparison")["verdict"].is_null());
    fs::write(root.join("qualitygate.yaml"), "schema_version: 1\nrulesets: [lang-python]\nrules: {py-none-comparison: {parameters: {paths: ['src/**']}}}\n").unwrap();
    assert_eq!(
        rule(&check(root, 0), "py-none-comparison")["execution"]["status"],
        "completed"
    );
    fs::write(root.join("qualitygate.yaml"), "schema_version: 1\nrulesets: [lang-python]\nrules: {py-none-comparison: {parameters: {prohibited_patterns: {python: ['None']}}}}\n").unwrap();
    assert_eq!(
        cli(root, &["config", "--show", "--format", "json"])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn junit_composed_annotations_use_each_selected_snapshot_across_files() {
    use common::git;
    let dir = fixture();
    let root = dir.path();
    fs::write(root.join("qualitygate.yaml"),"schema_version: 1\nrulesets: [lang-java]\nrules: {junit-naming: {parameters: {paths: ['tests/**']}}}\n").unwrap();
    for folder in ["meta", "tests", "other"] {
        fs::create_dir(root.join(folder)).unwrap();
    }
    let fast = root.join("meta/Fast.java");
    let definition = "package meta;\n@org.junit.jupiter.api.Test public @interface Fast {}\n";
    fs::write(&fast, definition).unwrap();
    fs::write(
        root.join("meta/Case.java"),
        "package meta; @Fast public @interface Case {}\n",
    )
    .unwrap();
    fs::write(
        root.join("other/Case.java"),
        "package other; public @interface Case {}\n",
    )
    .unwrap();
    fs::write(
        root.join("tests/Local.java"),
        "package suite; import meta.Case; @Case @interface Local {}\n",
    )
    .unwrap();
    fs::write(
        root.join("tests/Test.java"),
        "package suite; @interface Test {}\n",
    )
    .unwrap();
    fs::write(
        root.join("other/Broken.java"),
        "class Broken { void invalid( {\n",
    )
    .unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "annotation definitions"]);
    let source = r#"package suite;
import meta.Case;
class Orders {
    @Case void imported() {}
    @Local void samePackage() {}
    @meta.Fast void qualified() {}
    @other.Case void unrelated() {}
    @Test void localShadow() {}
    class Child {
        @interface Case {}
        @Case void innerShadow() {}
    }
}
"#;
    let path = root.join("tests/Orders.java");
    fs::write(&path, source).unwrap();
    git(root, &["add", "tests/Orders.java"]);
    let failed = check(root, 1);
    let row = rule(&failed, "junit-naming");
    let lines = row["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["range"]["start_line"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(lines, [4, 5, 6]);
    assert_eq!(row["matched_entities"], 3);
    fs::write(&fast, "package meta; public @interface Fast {}\n").unwrap();
    let clean = check(root, 0);
    assert_eq!(rule(&clean, "junit-naming")["matched_entities"], 0);
    let staged = report(&cli(root, &["check", "--staged", "--format", "json"]), 1);
    assert_eq!(rule(&staged, "junit-naming")["matched_entities"], 3);
    fs::write(&fast, definition).unwrap();
    git(root, &["commit", "-qm", "test methods"]);
    fs::write(
        &path,
        source.replace("imported() {}", "imported() { work(); }"),
    )
    .unwrap();
    assert_eq!(rule(&check(root, 0), "junit-naming")["matched_entities"], 0);
    fs::write(&fast, "package meta; public @interface Fast {}\n").unwrap();
    git(root, &["add", "meta/Fast.java"]);
    git(root, &["commit", "-qm", "no longer tests"]);
    fs::write(&fast, definition).unwrap();
    let new_tests = check(root, 1);
    assert_eq!(rule(&new_tests, "junit-naming")["matched_entities"], 3);
}

#[test]
fn junit_ambiguous_cross_file_composition_is_incomplete_only_when_used() {
    let dir = fixture();
    let root = dir.path();
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-java]\nrules: {junit-naming: {}}\n",
    )
    .unwrap();
    for package in ["alpha", "beta"] {
        fs::write(
            root.join(format!("{package}.java")),
            format!("package {package}; @org.junit.jupiter.api.Test @interface Fast {{}}"),
        )
        .unwrap();
    }
    fs::write(
        root.join("Example.java"),
        "package cases; import alpha.*; import beta.*; class Example { @Fast void wrong() {} }",
    )
    .unwrap();
    let ambiguous = check(root, 2);
    let row = rule(&ambiguous, "junit-naming");
    assert!(row["verdict"].is_null());
    assert!(
        row["execution"]["reason"]
            .as_str()
            .unwrap()
            .contains("Fast")
    );
    fs::write(
        root.join("Example.java"),
        "package cases; import alpha.Fast; import beta.*; class Example { @Fast void wrong() {} }",
    )
    .unwrap();
    assert_eq!(rule(&check(root, 1), "junit-naming")["matched_entities"], 1);
    fs::write(root.join("Example.java"), "package cases; import alpha.*; import beta.*; class Example { @org.junit.jupiter.api.Test void should_work_when_valid() {} }").unwrap();
    assert_eq!(rule(&check(root, 0), "junit-naming")["matched_entities"], 1);
}
