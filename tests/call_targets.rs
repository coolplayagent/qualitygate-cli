//! Frozen call-target examples. Positions below are the expected source
//! spans. No example is executed, including functions inside strings.
mod common;

use common::{cli, fixture, git, report};
use std::{collections::BTreeMap, fs};

type Example = (&'static str, Option<(usize, usize)>, &'static str);

const TEMPFILE: &[Example] = &[
    (
        "direct.py",
        Some((2, 2)),
        "import tempfile\ntempfile.mktemp()\n",
    ),
    (
        "spacing.py",
        Some((2, 2)),
        "import tempfile\ntempfile.mktemp  (suffix='.txt')\n",
    ),
    (
        "alias.py",
        Some((2, 2)),
        "import tempfile as tmp\ntmp.mktemp()\n",
    ),
    (
        "split.py",
        Some((2, 3)),
        "import tempfile\nname = (tempfile.mktemp\n        ())\n",
    ),
    (
        "import.py",
        Some((2, 2)),
        "from tempfile import mktemp\nmktemp()\n",
    ),
    (
        "assignment.py",
        Some((3, 3)),
        "import tempfile\nget_name = tempfile.mktemp\nget_name()\n",
    ),
    ("comment.py", None, "# tempfile.mktemp()\n"),
    ("string.py", None, "example = 'tempfile.mktemp()'\n"),
    (
        "shadow.py",
        None,
        "import tempfile\ndef local(tempfile):\n    return tempfile.mktemp()\n",
    ),
    (
        "member.py",
        None,
        "def name(custom):\n    return custom.tempfile.mktemp()\n",
    ),
    (
        "alternative.py",
        None,
        "import tempfile\ntempfile.TemporaryFile()\n",
    ),
    (
        "reference.py",
        None,
        "import tempfile\nget_name = tempfile.mktemp\n",
    ),
];

const TIMERS: &[Example] = &[
    ("direct.ts", Some((1, 1)), "setTimeout('1', 1);\n"),
    ("spacing.ts", Some((1, 1)), "setInterval (  \"1\", 10);\n"),
    (
        "alias.ts",
        Some((2, 2)),
        "const delay = setTimeout;\ndelay('1', 10);\n",
    ),
    ("split.ts", Some((1, 2)), "setTimeout(\n  '1', 1);\n"),
    ("qualified.ts", Some((1, 1)), "window.setTimeout('1', 1);\n"),
    ("template.ts", Some((1, 1)), "setInterval(`1`, 10);\n"),
    ("comment.ts", None, "// setTimeout('1', 1);\n"),
    ("string.ts", None, "const text = \"setTimeout('1', 1)\";\n"),
    (
        "shadow.ts",
        None,
        "function run(setTimeout: (s: string) => void) { setTimeout('1'); }\n",
    ),
    (
        "member.ts",
        None,
        "const view = { setInterval(_s: string) {} };\nview.setInterval('1');\n",
    ),
    ("alternative.ts", None, "setTimeout(() => '1', 10);\n"),
    ("reference.ts", None, "const delay = setInterval;\n"),
];

const CONSTRUCTORS: &[Example] = &[
    ("direct.ts", Some((1, 1)), "new Function('return 1');\n"),
    (
        "spacing.ts",
        Some((1, 1)),
        "new   Function  ('return 1');\n",
    ),
    (
        "alias.ts",
        Some((2, 2)),
        "const Build = Function;\nnew Build('return 1');\n",
    ),
    ("split.ts", Some((1, 2)), "new Function\n  ('return 1');\n"),
    (
        "qualified.ts",
        Some((1, 1)),
        "new globalThis.Function('return 1');\n",
    ),
    (
        "parentheses.ts",
        Some((1, 1)),
        "new (Function)('return 1');\n",
    ),
    ("comment.ts", None, "// new Function('return 1');\n"),
    (
        "string.ts",
        None,
        "const text = \"new Function('return 1')\";\n",
    ),
    (
        "shadow.ts",
        None,
        "function make(Function: new () => object) { return new Function(); }\n",
    ),
    (
        "member.ts",
        None,
        "class Local { Function() { return 1; } }\nnew Local().Function();\n",
    ),
    (
        "alternative.ts",
        None,
        "function inc(n: number) { return n + 1; }\n",
    ),
    ("reference.ts", None, "const Build = Function;\n"),
];

#[test]
fn selected_snapshot_matches_the_labeled_calls_and_excludes_all_decoys() {
    let repo = fixture();
    let root = repo.path();
    fs::write(
        root.join("qualitygate.yaml"),
        r#"schema_version: 1
rulesets: [core, lang-python, lang-typescript]
rules:
  py-tempfile-mktemp: {}
  ts-no-new-function: {}
  ts-no-implied-eval: {}
"#,
    )
    .unwrap();
    git(root, &["add", "qualitygate.yaml"]);
    git(root, &["commit", "-qm", "Select all three checks"]);

    let mut expected = BTreeMap::new();
    for (id, examples) in [
        ("py-tempfile-mktemp", TEMPFILE),
        ("ts-no-new-function", CONSTRUCTORS),
        ("ts-no-implied-eval", TIMERS),
    ] {
        assert_eq!(examples.len(), 12);
        fs::create_dir_all(root.join("src").join(id)).unwrap();
        for &(file, span, code) in examples {
            let path = format!("src/{id}/{file}");
            fs::write(root.join(&path), code).unwrap();
            if let Some(span) = span {
                assert!(expected.insert((id, path), span).is_none());
            }
        }
    }
    assert_eq!(expected.len(), 18);
    git(root, &["add", "src"]);
    for (_, file) in expected.keys() {
        let clean = if file.ends_with(".py") {
            "pass\n"
        } else {
            "void 0;\n"
        };
        fs::write(root.join(file), clean).unwrap();
    }
    for (mode, status) in [("--staged", 1), ("--worktree", 0)] {
        let run = report(
            &cli(
                root,
                &["check", mode, "--profile", "full", "--format", "json"],
            ),
            status,
        );
        assert_eq!(run["gate"]["complete"], true);
        assert_eq!(
            run["selection"]["changed_files"].as_array().unwrap().len(),
            36
        );
        let checks = run["checks"].as_array().unwrap();
        assert_eq!(checks.len(), 3);
        let mut observed = BTreeMap::new();
        for check in checks {
            let id = check["id"].as_str().unwrap();
            assert_eq!(check["rule_version"], 2);
            assert_eq!(check["execution"]["status"], "completed");
            assert_eq!(check["matched_entities"], if status == 1 { 6 } else { 0 });
            for finding in check["diagnostics"].as_array().unwrap() {
                let path = finding["file"].as_str().unwrap().to_string();
                let line = |field: &str| finding["range"][field].as_u64().unwrap() as usize;
                let span = (line("start_line"), line("end_line"));
                assert!(observed.insert((id, path), span).is_none());
            }
        }
        if status == 1 {
            assert_eq!(observed, expected);
        } else {
            assert!(observed.is_empty());
        }
    }
}

// Each file isolates one call. In particular, a matching spelling in a
// declaration, a tagged template or a new expression is not a browser call.
const EVALUATORS: &[Example] = &[
    ("direct.js", Some((1, 1)), "eval(source);"),
    ("indirect.js", Some((1, 1)), "(0, eval)(source);"),
    ("alias.ts", Some((2, 2)), "const run = eval;\nrun(source);"),
    (
        "object.ts",
        Some((2, 2)),
        "const env = window;\nenv['eval'](source);",
    ),
    (
        "split.ts",
        Some((2, 4)),
        "const {eval: run} = globalThis;\nrun\n /* call */\n (source);",
    ),
    ("typed.ts", Some((1, 1)), "(eval as Runner)?.(code);"),
    (
        "deferred.ts",
        Some((1, 1)),
        "function read(){ return run(code); }\nconst run = globalThis.eval;",
    ),
    (
        "nested.tsx",
        Some((2, 2)),
        "const run = window.eval;\nconst v = <div>{run(code)}</div>;",
    ),
    (
        "namespace.ts",
        None,
        "namespace window { export function eval(){} }\nwindow.eval();",
    ),
    (
        "import.ts",
        None,
        "import window = UI.Window;\nwindow.eval();",
    ),
    (
        "declare.ts",
        None,
        "declare function eval(s: string): string;\neval(source);",
    ),
    ("replaced.js", None, "eval = parse;\neval(source);"),
    (
        "local.ts",
        None,
        "function read(window: Env){ const run = window.eval; return run(code); }",
    ),
    (
        "later.ts",
        None,
        "let run = eval;\nrun = parse;\nrun(source);",
    ),
    ("dynamic.ts", None, "const key = 'eval'; window[key](code);"),
    ("constructor.ts", None, "new window.eval(code);"),
];

const DIALOGS: &[Example] = &[
    ("direct.js", Some((1, 1)), "confirm(question);"),
    ("indirect.js", Some((1, 1)), "(0, window.prompt)(question);"),
    (
        "alias.ts",
        Some((2, 2)),
        "const notify = alert;\nnotify(message);",
    ),
    (
        "object.ts",
        Some((2, 2)),
        "const env = globalThis;\nenv?.confirm(question);",
    ),
    (
        "split.ts",
        Some((2, 3)),
        "const {['prompt']: ask} = window;\nask(\n  question);",
    ),
    ("typed.ts", Some((1, 1)), "globalThis.alert!(message);"),
    (
        "deferred.ts",
        Some((1, 1)),
        "const run = () => ask(question);\nconst ask = window.confirm;",
    ),
    (
        "assigned.ts",
        Some((3, 3)),
        "let ask;\nask = window['prompt'];\nask(question);",
    ),
    (
        "namespace.ts",
        None,
        "namespace globalThis { export function alert(){} }\nglobalThis.alert();",
    ),
    (
        "import.ts",
        None,
        "import alert = ui.alert;\nalert(message);",
    ),
    (
        "declare.ts",
        None,
        "declare function prompt(): string;\nprompt();",
    ),
    ("replaced.js", None, "confirm = local;\nconfirm(question);"),
    (
        "local.ts",
        None,
        "function run(alert: Fn){ const notify = alert; notify(message); }",
    ),
    (
        "later.ts",
        None,
        "let ask = prompt;\nif (override) ask = custom;\nask(question);",
    ),
    ("dynamic.ts", None, "window[dialog](question);"),
    ("tag.ts", None, "alert`message`;"),
];

#[test]
fn browser_call_targets_match_the_labeled_global_values_and_exclude_replacements() {
    let repo = fixture();
    let root = repo.path();
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [lang-typescript]\nrules: {ts-no-eval: {}, ts-no-alert: {severity: error}}\n",
    ).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "Select browser checks"]);
    let mut expected = BTreeMap::new();
    for (id, examples) in [("ts-no-eval", EVALUATORS), ("ts-no-alert", DIALOGS)] {
        assert_eq!(examples.len(), 16);
        fs::create_dir(root.join(id)).unwrap();
        for &(file, span, code) in examples {
            let path = format!("{id}/{file}");
            fs::write(root.join(&path), code).unwrap();
            if let Some(span) = span {
                assert!(expected.insert((id, path), span).is_none());
            }
        }
    }
    assert_eq!(expected.len(), 16);
    let run = report(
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
    assert_eq!(run["gate"]["complete"], true);
    assert_eq!(
        run["selection"]["changed_files"].as_array().unwrap().len(),
        32
    );
    let checks = run["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 2);
    let mut observed = BTreeMap::new();
    for check in checks {
        let id = check["id"].as_str().unwrap();
        assert_eq!(check["execution"]["status"], "completed");
        let findings = check["diagnostics"].as_array().unwrap();
        assert_eq!(check["matched_entities"], findings.len());
        for finding in findings {
            let path = finding["file"].as_str().unwrap().to_owned();
            let line = |field: &str| finding["range"][field].as_u64().unwrap() as usize;
            assert_eq!(finding["evidence"]["node_kind"], "call_expression");
            assert!(
                observed
                    .insert((id, path), (line("start_line"), line("end_line")))
                    .is_none()
            );
        }
    }
    assert_eq!(observed, expected);
}

// These combinations are correlated by construction. Keep them separate
// from the frozen examples so a new spelling cannot change their totals.
struct CallVariant {
    rule: &'static str,
    code: String,
    positive: bool,
    line: usize,
}

type Variants = BTreeMap<String, CallVariant>;

fn add_variant(
    cases: &mut Variants,
    rule: &'static str,
    ext: &str,
    preamble: &str,
    expression: &str,
    positive: bool,
) {
    let file = format!("{rule}/case-{:03}.{ext}", cases.len());
    assert!(!expression.contains('\n'));
    assert!(preamble.is_empty() || preamble.ends_with('\n'));
    cases.insert(
        file,
        CallVariant {
            rule,
            code: format!("{preamble}{expression}\n"),
            positive,
            line: preamble.lines().count() + 1,
        },
    );
}

fn call_variants() -> Variants {
    let mut cases = Variants::new();
    // Vary lexical spelling, irrelevant branches and the order of saved
    // references. The function at the changed call site is known by construction.
    for (id, name, args) in [
        ("ts-no-eval", "eval", "input"),
        ("ts-no-alert", "confirm", "question"),
        ("ts-no-new-function", "Function", "text"),
        ("ts-no-implied-eval", "setInterval", "'tick()', 5"),
    ] {
        for global in ["window", "globalThis"] {
            for (decl, key) in [
                (
                    format!("const alias = host.{name};"),
                    format!("host.{name}"),
                ),
                (
                    format!("const alias = host['{name}'];"),
                    format!("host['{name}']"),
                ),
                (
                    format!("const {{{name}: alias}} = host;"),
                    format!("host.{name}"),
                ),
                (
                    format!("let alias = local;\nalias = (host.{name} as Handler);"),
                    format!("host.{name}"),
                ),
            ] {
                for positive in [true, false] {
                    let update = format!("{key} = replacement;");
                    let steps = if positive {
                        format!("{decl}\n{update}")
                    } else {
                        format!("{update}\n{decl}")
                    };
                    let head = format!(
                        "const host = {global};\n{steps}\nfunction ignore(alias: Handler) {{ alias(input); }}\n"
                    );
                    for callee in ["alias", "(0, alias)", "(alias as Handler)"] {
                        add_variant(
                            &mut cases,
                            id,
                            "ts",
                            &head,
                            &format!("{callee}({args});"),
                            positive,
                        );
                    }
                }
            }
        }
    }
    for (module, name, id) in [
        ("tempfile", "mktemp", "py-tempfile-mktemp"),
        ("builtins", "eval", "py-eval-exec"),
    ] {
        for (open, close) in [("(", ")"), ("[", "]")] {
            for (rhs_open, rhs_close) in [("(", ")"), ("[", "]")] {
                for direct in [true, false] {
                    for swap in [true, false] {
                        let rhs = if direct {
                            "original, local"
                        } else {
                            "local, original"
                        };
                        let mut head = format!(
                            "from {module} import {name} as original\n{open}reader, other{close} = {rhs_open}{rhs}{rhs_close}\n"
                        );
                        if swap {
                            head.push_str("reader, other = other, reader\n");
                        }
                        add_variant(&mut cases, id, "py", &head, "reader()", direct != swap);
                    }
                }
            }
        }
    }
    for (id, name) in [
        ("c-no-atoi", "atoi"),
        ("c-no-atoi", "atol"),
        ("c-no-process-launch", "system"),
        ("c-no-process-launch", "popen"),
    ] {
        for (qualifier, positive) in [
            ("", true),
            ("::", true),
            ("std::", true),
            ("::std::", true),
            ("vendor::", false),
            ("object.", false),
            ("object->", false),
            ("std::other::", false),
        ] {
            for depth in 0..=3 {
                let call = format!(
                    "{}{qualifier}{name}{}",
                    "(".repeat(depth),
                    ")".repeat(depth)
                );
                let args = if name == "popen" { "s, mode" } else { "s" };
                add_variant(
                    &mut cases,
                    id,
                    "cpp",
                    "",
                    &format!("void read() {{ {call}({args}); }}"),
                    positive,
                );
            }
        }
    }
    for ty in ["unique_ptr", "shared_ptr"] {
        for prefix in ["std::", "::std::", "vendor::"] {
            for (open, close) in [("(", ")"), ("{", "}")] {
                for (allocation, first) in [
                    ("new Widget()", true),
                    ("((new Widget()))", true),
                    ("factory(new Widget())", false),
                ] {
                    let id = "cpp-prefer-make-smart-pointer";
                    let ty = format!("{prefix}{ty}<Widget>");
                    for expr in [
                        format!("{ty} x{open}{allocation}{close};"),
                        format!("auto x = {ty}{open}{allocation}{close};"),
                    ] {
                        add_variant(
                            &mut cases,
                            id,
                            "cpp",
                            "",
                            &expr,
                            first && prefix != "vendor::",
                        );
                    }
                }
            }
        }
    }
    cases
}

#[test]
fn call_variants_keep_exact_rule_and_source_locations_across_nine_checks() {
    use serde_json::json;
    let cases = call_variants();
    assert_eq!(cases.len(), 424);
    let repo = fixture();
    let root = repo.path();
    let rules = cases
        .values()
        .map(|c| (c.rule.to_owned(), json!({"severity":"error"})))
        .collect::<serde_json::Map<_, _>>();
    assert_eq!(rules.len(), 9);
    let config = json!({
        "schema_version":1,
        "rulesets":["core","lang-typescript","lang-python","lang-c","lang-cpp"],
        "rules":rules,
    });
    fs::write(
        root.join("qualitygate.yaml"),
        serde_json::to_vec(&config).unwrap(),
    )
    .unwrap();
    git(root, &["add", "qualitygate.yaml"]);
    git(
        root,
        &["commit", "-qm", "Select call and smart-pointer checks"],
    );
    let mut expected = BTreeMap::new();
    for (path, case) in &cases {
        fs::create_dir_all(root.join(case.rule)).unwrap();
        fs::write(root.join(path), &case.code).unwrap();
        if case.positive {
            expected.insert(path.as_str(), (case.rule, case.line, case.line));
        }
    }
    assert_eq!(expected.len(), 208);
    git(root, &["add", "."]);
    let run = report(
        &cli(
            root,
            &["check", "--staged", "--profile", "full", "--format", "json"],
        ),
        1,
    );
    assert_eq!(run["gate"]["complete"], true);
    assert_eq!(
        run["selection"]["changed_files"].as_array().unwrap().len(),
        cases.len()
    );
    let checks = run["checks"].as_array().unwrap();
    assert_eq!(checks.len(), rules.len());
    for check in checks {
        let id = check["id"].as_str().unwrap();
        assert!(rules.contains_key(id));
        assert_eq!(check["execution"]["status"], "completed");
        let findings = check["diagnostics"].as_array().unwrap();
        assert_eq!(check["matched_entities"], findings.len());
        for finding in findings {
            let path = finding["file"].as_str().unwrap();
            let line = |field: &str| finding["range"][field].as_u64().unwrap() as usize;
            let found = (id, line("start_line"), line("end_line"));
            assert_eq!(
                expected.remove(path),
                Some(found),
                "{path}\n{}",
                cases[path].code
            );
        }
    }
    assert!(expected.is_empty(), "missing calls: {expected:?}");
}
