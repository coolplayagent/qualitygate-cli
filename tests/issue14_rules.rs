mod common;

use common::{cli, fixture, report};
use serde_json::Value;
use std::{fs, path::Path};

const CASES: &[(&str, &str, &str, &str)] = &[
    ("ts-no-eval", "error", "eval(input);\n", "parse(input);\n"),
    (
        "ts-no-debugger",
        "error",
        "debugger;\n",
        "const debuggerEnabled = false;\n",
    ),
    ("ts-no-alert", "warning", "alert('hi');\n", "showAlert();\n"),
    (
        "ts-no-implied-eval",
        "error",
        "setTimeout('tick()', 5);\n",
        "setTimeout(() => tick(), 5);\n",
    ),
    (
        "ts-no-new-function",
        "error",
        "new Function(source);\n",
        "function build() {}\n",
    ),
    (
        "ts-eqeqeq",
        "warning",
        "const equal = left == right;\n",
        "const equal = left === right;\n",
    ),
    (
        "ts-no-extend-native",
        "error",
        "Array.prototype.extra = 1;\n",
        "const extra = Array.prototype.extra;\n",
    ),
    (
        "ts-no-prototype-builtins",
        "warning",
        "obj.hasOwnProperty(key);\n",
        "Object.prototype.hasOwnProperty.call(obj, key);\n",
    ),
    (
        "ts-secure-randomness",
        "warning",
        "Math.random();\n",
        "crypto.getRandomValues(bytes);\n",
    ),
    (
        "ts-no-unsafe-postmessage",
        "warning",
        "window.postMessage(payload, '*');\n",
        "sendMessage(payload);\n",
    ),
    (
        "ts-no-commented-code",
        "warning",
        "// const old = 1;\n",
        "// Explain the behavior.\n",
    ),
    (
        "ts-no-personal-info-in-comments",
        "warning",
        "// email: alice@example.com\n",
        "// Explain the behavior.\n",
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
fn typescript_rules_are_discoverable_opt_in_and_reject_language_drift() {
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
                "typescript",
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
            serde_json::json!(["typescript"])
        );
        assert_eq!(
            entry["definition"]["builtin"]["defaults"]["severity"],
            *severity
        );
        assert_eq!(entry["definition"]["package"], "lang-typescript");
        assert_eq!(entry["enabled"], false);
    }
    for invalid in [
        "schema_version: 1\nrulesets: [lang-typescript]\nrules: {ts-no-eval: {parameters: {languages: [rust]}}}\n",
        "schema_version: 1\nrulesets: [lang-typescript]\nrules: {ts-no-alert: {parameters: {prohibited_patterns: {rust: ['alert']}}}}\n",
        "schema_version: 1\nrulesets: [lang-typescript]\nrules: {ts-eqeqeq: {parameters: {prohibited_patterns: {typescript: ['[']}}}}\n",
    ] {
        fs::write(root.join("qualitygate.yaml"), invalid).unwrap();
        assert_eq!(
            cli(root, &["config", "--show", "--format", "json"])
                .status
                .code(),
            Some(2),
            "{invalid}"
        );
    }
}

#[test]
fn typescript_patterns_find_changed_js_and_ts_lines_then_repair() {
    let repository = fixture();
    let root = repository.path();
    fs::create_dir(root.join("src")).unwrap();
    for (id, severity, bad, good) in CASES {
        fs::write(
            root.join("qualitygate.yaml"),
            format!("schema_version: 1\nrulesets: [lang-typescript]\nrules: {{{id}: {{}}}}\n"),
        )
        .unwrap();
        fs::write(root.join("src/sample.ts"), bad).unwrap();
        fs::write(root.join("src/other.py"), bad).unwrap();
        let failed = check(root, if *severity == "error" { 1 } else { 0 });
        assert_eq!(
            rule(&failed, id)["diagnostics"].as_array().unwrap().len(),
            1,
            "{id}"
        );
        assert_eq!(
            rule(&failed, id)["diagnostics"][0]["evidence"]["language"],
            "typescript"
        );
        fs::write(root.join("src/sample.ts"), good).unwrap();
        assert_eq!(
            rule(&check(root, 0), id)["diagnostics"]
                .as_array()
                .unwrap()
                .len(),
            0,
            "{id}"
        );
    }
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-typescript]\nrules: {ts-no-eval: {}}\n",
    )
    .unwrap();
    fs::write(root.join("src/sample.js"), "eval(input);\n").unwrap();
    assert_eq!(
        rule(&check(root, 1), "ts-no-eval")["diagnostics"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn dynamic_calls_bind_global_aliases_and_limit_edits_to_the_trigger() {
    let repo = fixture();
    let root = repo.path();
    let constructor = "ts-no-new-function";
    let timer = "ts-no-implied-eval";
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-typescript]\nrules: {ts-no-new-function: {}, ts-no-implied-eval: {}}\n",
    )
    .unwrap();
    let path = root.join("actions.ts");
    let source = r#"const {Function: Build, setTimeout: later} = globalThis;
new Build(
    source);
later(
    'start()',
    20);
window.setInterval(`tick()`, 20);
new (Function)('a'); Function('b');
function run(Function: Ctor, setTimeout: Fn) {
    new Function(); setTimeout("noop");
}
const view = {setInterval(_s: string) {}};
view.setInterval("tick()");
// new Function(); setTimeout('task');
const example = "new Function(); setTimeout('task');";
setTimeout(() => 'text', 10);
"#;
    fs::write(&path, source).unwrap();
    let report = check(root, 1);
    for (id, expected) in [(constructor, &[2, 8, 8][..]), (timer, &[4, 7][..])] {
        let row = rule(&report, id);
        let lines: Vec<_> = row["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["range"]["start_line"].as_u64().unwrap())
            .collect();
        assert_eq!(lines, expected, "{id}");
        assert_eq!(row["rule_version"], 2);
        assert_eq!(row["metadata"]["analysis"], "language-syntax");
    }
    common::git(root, &["add", "."]);
    common::git(root, &["commit", "-qm", "Existing calls"]);
    fs::write(
        &path,
        source
            .replace("source);", "other);")
            .replace("    20);", "    50);"),
    )
    .unwrap();
    check(root, 0);
    fs::write(&path, source.replace("'start()'", "'resume()'")).unwrap();
    let changed = check(root, 1);
    assert_eq!(rule(&changed, constructor)["matched_entities"], 0);
    let timer_hit = rule(&changed, timer);
    assert_eq!(timer_hit["matched_entities"], 1);
    assert_eq!(timer_hit["diagnostics"][0]["range"]["start_line"], 4);
    assert_eq!(timer_hit["diagnostics"][0]["range"]["end_line"], 6);
    fs::write(&path, "const Build = Function;\nnew Build(").unwrap();
    let broken = check(root, 2);
    for id in [constructor, timer] {
        assert!(rule(&broken, id)["verdict"].is_null());
    }
}

#[test]
fn sparse_dynamic_calls_keep_later_aliases_shadowing_and_unedited_parse_errors() {
    let repo = fixture();
    let root = repo.path();
    let constructor = "ts-no-new-function";
    let timer = "ts-no-implied-eval";
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-typescript]\nrules: {ts-no-new-function: {}, ts-no-implied-eval: {}, ts-no-alert: {}, ts-no-eval: {}}\n",
    ).unwrap();
    let path = root.join("orders.ts");
    let retained = "value += 1;\n".repeat(25_000);
    let source = |first: &str, last: &str, suffix: &str| {
        format!(
            "function build(){{ {first} }}\nlet value = 0;\n{retained}const host = globalThis;\nconst {{Function: Build, setTimeout: wait, eval: read, prompt: ask}} = host;\nconst job = 'tick';\n{last}\nconst setInterval = local;\n{suffix}"
        )
    };
    fs::write(&path, source("return 0;", "noop();", "")).unwrap();
    common::git(root, &["add", "."]);
    common::git(root, &["commit", "-qm", "Large TypeScript module"]);
    let first = "return new Build(code);";
    fs::write(&path, source(first, "wait(job + '()', 10);", "")).unwrap();
    let found = check(root, 1);
    for (id, line) in [(constructor, 1), (timer, 25_006)] {
        let result = rule(&found, id);
        assert_eq!(result["matched_entities"], 1, "{id}");
        assert_eq!(result["diagnostics"][0]["range"]["start_line"], line);
    }
    // Only the timer needs the value of its argument. A lookup on 'value'
    // would otherwise pull in 25,000 unrelated assignments for all four rules.
    fs::write(
        &path,
        source(
            "read(value); ask(value); new Build(value); other(value);",
            "wait(job, 10);",
            "",
        ),
    )
    .unwrap();
    let found = check(root, 1);
    for (id, line) in [
        (constructor, 1),
        ("ts-no-eval", 1),
        ("ts-no-alert", 1),
        (timer, 25_006),
    ] {
        let result = rule(&found, id);
        assert_eq!(result["matched_entities"], 1, "{id}");
        assert_eq!(result["diagnostics"][0]["range"]["start_line"], line);
    }
    fs::write(
        &path,
        source("return local.Function();", "setInterval('tick');", ""),
    )
    .unwrap();
    check(root, 0);
    // Adding just the keyword changes the existing, chained operand.
    let chain = |keyword: &str| {
        source(
            "return 0;",
            &format!("{keyword}\nBuild(raw).bind(null);"),
            "",
        )
    };
    fs::write(&path, chain("void 0;")).unwrap();
    common::git(root, &["add", "."]);
    common::git(root, &["commit", "-qm", "Existing chained call"]);
    fs::write(&path, chain("new")).unwrap();
    let found = check(root, 1);
    let build = rule(&found, constructor);
    assert_eq!(build["matched_entities"], 1);
    assert_eq!(build["diagnostics"][0]["range"]["start_line"], 25_006);
    assert_eq!(build["diagnostics"][0]["range"]["end_line"], 25_007);
    assert_eq!(rule(&found, timer)["matched_entities"], 0);
    fs::write(&path, source("return 0;", "noop();", "function broken(\n")).unwrap();
    common::git(root, &["add", "."]);
    common::git(root, &["commit", "-qm", "Unrelated existing syntax error"]);
    fs::write(&path, source(first, "noop();", "function broken(\n")).unwrap();
    let blocked = check(root, 2);
    for id in [constructor, timer, "ts-no-alert", "ts-no-eval"] {
        assert!(rule(&blocked, id)["verdict"].is_null());
        assert!(
            rule(&blocked, id)["execution"]["reason"]
                .as_str()
                .unwrap()
                .contains("parsed completely")
        );
    }
}

#[test]
fn typescript_eval_uses_lexical_values_and_static_global_members() {
    let repo = fixture();
    let root = repo.path();
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-typescript]\nrules: {ts-no-eval: {}}\n",
    )
    .unwrap();
    let path = root.join("example.ts");
    let source = r#"const docs="eval(code)";
// eval(code)
function call(eval: F) { eval(text); }
checker.eval(text);
(globalThis['eval'])(text);
window /* browser */ .eval /* call */ (text);
(eval)(text);
"#;
    fs::write(&path, source).unwrap();
    let result = check(root, 1);
    let row = rule(&result, "ts-no-eval");
    let lines = row["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["range"]["start_line"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(lines, [5, 6, 7]);
    assert_eq!(row["metadata"]["analysis"], "language-syntax");
    fs::write(
        &path,
        "import {eval, window} from './lib'; eval(text); window.eval(text);",
    )
    .unwrap();
    check(root, 0);
    fs::write(&path, "eval(").unwrap();
    assert!(rule(&check(root, 2), "ts-no-eval")["verdict"].is_null());
}

#[test]
fn sparse_browser_replacements_route_each_call_to_its_current_rule() {
    let repo = fixture();
    let root = repo.path();
    fs::write(root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-typescript]\nrules: {ts-no-eval: {}, ts-no-alert: {}, ts-no-implied-eval: {}, ts-no-new-function: {}}\n"
    ).unwrap();
    let file = root.join("actions.ts");
    let prefix = concat!(
        "const saved = globalThis.eval;\n",
        "const host = window;\n",
        "host['eval'] = parse;\n",
        "host.prompt = saved;\n",
        "host.Function = setTimeout;\n",
        "const code = 'refresh()';\n"
    );
    let retained = "var item = other;\n".repeat(6_000);
    fs::write(&file, format!("{prefix}{retained}noop();\n")).unwrap();
    common::git(root, &["add", "."]);
    common::git(root, &["commit", "-qm", "Existing browser replacements"]);
    fs::write(&file, format!(
        "{prefix}{retained}window.eval(data);\nprompt(data);\nglobalThis.Function(code, 5);\nsaved(data);\n"
    )).unwrap();
    let result = check(root, 1);
    assert_eq!(result["gate"]["complete"], true);
    for (id, lines) in [
        ("ts-no-alert", &[][..]),
        ("ts-no-eval", &[6_008, 6_010]),
        ("ts-no-implied-eval", &[6_009]),
        ("ts-no-new-function", &[]),
    ] {
        let row = rule(&result, id);
        assert_eq!(row["matched_entities"], lines.len(), "{id}");
        let observed = row["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["range"]["start_line"].as_u64().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(observed, lines, "{id}");
    }
}

#[test]
fn browser_lookups_stay_local_among_many_identically_named_parameters() {
    use std::fmt::Write;
    let repo = fixture();
    let root = repo.path();
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-typescript]\nrules: {ts-no-alert: {}, ts-no-eval: {}}\n",
    ).unwrap();
    let mut source = String::new();
    for i in 0..800 {
        writeln!(
            source,
            "function f_{i}(eval, prompt) {{ eval(data); prompt(data); }}"
        )
        .unwrap();
    }
    source.push_str("eval(input);\nprompt(name);\n");
    fs::write(root.join("generated.js"), source).unwrap();
    let result = check(root, 1);
    for (id, line) in [("ts-no-eval", 801), ("ts-no-alert", 802)] {
        let row = rule(&result, id);
        assert_eq!(row["execution"]["status"], "completed");
        assert_eq!(row["matched_entities"], 1);
        assert_eq!(row["diagnostics"][0]["range"]["start_line"], line);
    }
}
