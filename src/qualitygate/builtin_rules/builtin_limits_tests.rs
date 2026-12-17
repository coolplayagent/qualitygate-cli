use super::*;
use crate::snapshot::{Change, File, Identity};
use serde_json::json;

fn snapshot(path: &str, text: &str) -> Snapshot {
    Snapshot {
        root: ".".into(),
        scope_evidence: Default::default(),
        identity: Identity {
            verification_digest: None,
            merge_request: None,
            mode: "worktree".into(),
            base: "base".into(),
            head: "head".into(),
            content_digest: "fixture".into(),
        },
        files: [(
            path.into(),
            File {
                bytes: text.as_bytes().into(),
                executable: false,
            },
        )]
        .into(),
        base_files: Default::default(),
        changes: [(
            path.into(),
            Change {
                kind: "added".into(),
                old_path: None,
                added_lines: (1..=text.lines().count()).collect(),
                removed_lines: Default::default(),
            },
        )]
        .into(),
        path_filter: None,
        commits: Vec::new(),
    }
}

fn bounded_incomplete(result: &CheckResult) {
    assert_eq!(result.execution.status, ExecutionStatus::Blocked);
    assert_eq!(result.verdict, None);
    assert!(result.diagnostics.len() <= MAX_DIAGNOSTICS);
    assert!(serde_json::to_vec(&result.diagnostics).unwrap().len() <= MAX_DIAGNOSTIC_BYTES);
    assert_eq!(result.metadata["diagnostic_output"]["complete"], false);
    assert_eq!(
        result.metadata["diagnostic_output"]["retained"],
        result.diagnostics.len()
    );
    assert_eq!(
        result.metadata["diagnostic_output"]["phase"],
        "rule_evaluation"
    );
}

#[test]
fn builtin_core_rejects_expanded_diagnostics_before_replay_binding() {
    // 18 KiB source previously yielded 12.9 MiB of completed diagnostic JSON.
    let input = snapshot("a.rs", &"x\n".repeat(9000));
    let mut setting = RuleSetting::default();
    setting.parameters.insert(
        "prohibited_patterns".into(),
        json!({"rust":["a?".repeat(256)]}),
    );
    let result = evaluate_as("review", "source-pattern", &setting, &input);
    bounded_incomplete(&result);
    assert!(!result.diagnostics.is_empty());
    assert!(result.diagnostics.len() < 9000);
}

#[test]
fn structural_comment_diagnostics_obey_the_shared_record_limit() {
    let input = snapshot("a.rs", &"// 中文\n".repeat(MAX_DIAGNOSTICS + 1));
    let mut setting = RuleSetting::default();
    setting
        .parameters
        .insert("language".into(), json!("english"));
    let result = evaluate("comment-language", &setting, &input);
    bounded_incomplete(&result);
    assert_eq!(result.diagnostics.len(), MAX_DIAGNOSTICS);
}

#[test]
fn parallel_file_workers_share_one_budget_before_retaining_batches() {
    let mut input = snapshot("0.rs", &"x\n".repeat(1000));
    for index in 1..32 {
        input
            .files
            .insert(format!("{index}.rs"), input.files["0.rs"].clone());
        input
            .changes
            .insert(format!("{index}.rs"), input.changes["0.rs"].clone());
    }
    let mut setting = RuleSetting::default();
    setting
        .parameters
        .insert("languages".into(), json!(["rust"]));
    setting.parameters.insert("pattern".into(), json!("x"));
    let result = evaluate_as("review", "file-pattern", &setting, &input);
    bounded_incomplete(&result);
    // Failed worker batches do not become partial successful findings.
    assert!(result.diagnostics.is_empty());
}

#[test]
fn syntax_guidance_is_charged_at_its_serialized_size() {
    use crate::domain::rule_guidance::{Diagnostic, MAX_TEXT_BYTES};

    // Both fields fit the literal limit. Each backslash takes two JSON bytes.
    let guidance = Diagnostic {
        message: "\\".repeat(MAX_TEXT_BYTES),
        fix: "\\".repeat(MAX_TEXT_BYTES),
    };
    let count = MAX_DIAGNOSTIC_BYTES / (4 * MAX_TEXT_BYTES) + 1;
    let source = format!("def update():\n{}", "    global state\n".repeat(count));
    let result = evaluate_with_guidance(
        "py-no-global-in-function",
        "language-syntax",
        &RuleSetting {
            parameters: [("languages".into(), json!(["python"]))].into(),
            ..Default::default()
        },
        &snapshot("state.py", &source),
        &crate::rule_engine::evaluation_facts::RuleFacts::default(),
        Some(&guidance),
    );
    bounded_incomplete(&result);
    assert!(!result.diagnostics.is_empty());
    assert!(result.diagnostics.len() < count);
    assert_eq!(result.diagnostics[0].message, guidance.message);
}

#[test]
fn global_declarations_require_complete_source_and_a_live_deadline() {
    let id = "py-no-global-in-function";
    let settings = RuleSetting {
        parameters: [("languages".into(), json!(["python"]))].into(),
        ..Default::default()
    };
    let mut input = snapshot("state.py", "def set_value(): global value\n");
    let mut expired = crate::adapters::diagnostic_budget::BuiltinResult::new(CheckResult::pending(
        id,
        true,
        Severity::Error,
    ));
    expired.expire_deadline();
    assert!(
        crate::builtin_rules::language_syntax::evaluate(
            &mut expired,
            &settings,
            &input,
            None,
            None
        )
        .is_err()
    );
    assert!(expired.verdict.is_none());
    assert!(expired.diagnostics.is_empty());
    input.files.get_mut("state.py").unwrap().bytes.push(0xff);
    for message in ["UTF-8", "absent from snapshot"] {
        let result = evaluate_as(id, "language-syntax", &settings, &input);
        assert_eq!(result.execution.status, ExecutionStatus::Blocked);
        assert!(result.execution.reason.unwrap().contains(message));
        assert!(result.verdict.is_none());
        assert!(result.diagnostics.is_empty());
        input.files.clear();
    }
}

#[test]
fn added_python_calls_need_no_retained_tree_until_a_partial_multiline_edit() {
    use crate::adapters::syntax::{self, python_calls, review};
    use std::time::{Duration, Instant};

    let cache = syntax::Cache::default();
    let path = "orders.py";
    let source = "from tempfile import mktemp\n(\n # note\n mktemp\n)()\neval(data)\n";
    let mut input = snapshot(path, source);
    let bytes = source.as_bytes();
    let deadline = Instant::now() + Duration::from_secs(10);
    // Populate just the completed fact table, as after tree eviction.
    syntax::cached_python_calls(Some(&cache), path, bytes, deadline, || {
        let tree = review::parse(bytes, "python", path, deadline)?;
        let view = review::View::for_kinds(
            &tree,
            bytes,
            &BTreeSet::new(),
            deadline,
            0,
            python_calls::KINDS,
        )?;
        python_calls::resolve(&view)
    })
    .unwrap();
    let retained = || {
        syntax::review_tree(Some(&cache), path, "python", bytes, deadline, || {
            anyhow::bail!("no retained tree")
        })
    };
    let run = |id: &str, input: &Snapshot| {
        let result = evaluate_with_context(
            id,
            "language-syntax",
            &RuleSetting {
                parameters: [("languages".into(), json!(["python"]))].into(),
                ..Default::default()
            },
            input,
            &crate::rule_engine::evaluation_facts::RuleFacts {
                syntax: Some(&cache),
                ..Default::default()
            },
        );
        assert!(result.verdict.is_some(), "{:?}", result.execution);
        result.matched_entities
    };
    for id in ["py-eval-exec", "py-tempfile-mktemp"] {
        assert_eq!(run(id, &input), 1);
        assert!(retained().is_err());
    }
    input.changes.get_mut(path).unwrap().added_lines = [3].into();
    assert_eq!(run("py-tempfile-mktemp", &input), 0);
    assert!(retained().is_ok());
    input.changes.get_mut(path).unwrap().added_lines = [4].into();
    assert_eq!(run("py-tempfile-mktemp", &input), 1);
}

#[test]
fn native_batches_preserve_snapshot_order_and_share_the_output_limit() {
    let mut input = snapshot("00.hpp", "void *p = NULL;\nvoid *q = NULL;\n");
    for index in 1..20 {
        let path = format!("{index:02}.hpp");
        input
            .files
            .insert(path.clone(), input.files["00.hpp"].clone());
        input.changes.insert(path, input.changes["00.hpp"].clone());
    }
    let run = |snapshot: &Snapshot| {
        evaluate_as(
            "cpp-use-nullptr",
            "native-syntax",
            &RuleSetting {
                parameters: [("languages".into(), json!(["cpp"]))].into(),
                ..Default::default()
            },
            snapshot,
        )
    };
    let result = run(&input);
    assert_eq!(result.verdict, Some(Verdict::Fail));
    assert_eq!(result.matched_entities, 40);
    assert_eq!(result.diagnostics.len(), 40);
    for (index, diagnostic) in result.diagnostics.iter().enumerate() {
        assert_eq!(diagnostic.file, Some(format!("{:02}.hpp", index / 2)));
        assert_eq!(diagnostic.range.as_ref().unwrap().start_line, 1 + index % 2);
    }
    input.files.get_mut("17.hpp").unwrap().bytes = b"void f( {".to_vec();
    let invalid = run(&input);
    assert_eq!(invalid.verdict, None);
    assert_eq!(invalid.execution.status, ExecutionStatus::Blocked);
    assert!(invalid.execution.reason.unwrap().contains("17.hpp"));
    assert!(invalid.diagnostics.is_empty());

    let source = "auto p = NULL;".repeat(MAX_DIAGNOSTICS / input.files.len() + 1);
    for file in input.files.values_mut() {
        file.bytes = source.as_bytes().to_vec();
    }
    let exhausted = run(&input);
    bounded_incomplete(&exhausted);
    assert!(exhausted.diagnostics.is_empty());
}

#[test]
fn parallel_call_rules_preserve_file_order_filters_and_incomplete_execution() {
    let mut input = snapshot(
        "00.ts",
        "new Function(s);\nsetTimeout('x');\nconst run = eval; run(s);\nconst ask = prompt; ask(s);\n",
    );
    for i in 1..20 {
        let path = format!("{i:02}.ts");
        input
            .files
            .insert(path.clone(), input.files["00.ts"].clone());
        input.changes.insert(path, input.changes["00.ts"].clone());
    }
    let cache = crate::adapters::syntax::Cache::default();
    let run = |input: &Snapshot, id: &str, pattern: &str| {
        evaluate_with_context(
            id,
            "language-syntax",
            &RuleSetting {
                parameters: [
                    ("languages".into(), json!(["typescript"])),
                    ("paths".into(), json!([pattern])),
                ]
                .into(),
                ..Default::default()
            },
            input,
            &crate::rule_engine::evaluation_facts::RuleFacts {
                syntax: Some(&cache),
                ..Default::default()
            },
        )
    };
    for (id, line) in [
        ("ts-no-implied-eval", 2),
        ("ts-no-eval", 3),
        ("ts-no-new-function", 1),
        ("ts-no-alert", 4),
    ] {
        let result = run(&input, id, "*.ts");
        assert_eq!(result.verdict, Some(Verdict::Fail));
        assert_eq!(result.matched_entities, 20);
        for (i, finding) in result.diagnostics.iter().enumerate() {
            assert_eq!(finding.file, Some(format!("{i:02}.ts")));
            assert_eq!(finding.range.as_ref().unwrap().start_line, line);
        }
    }
    input.files.get_mut("16.ts").unwrap().bytes = b"new Function(".to_vec();
    let blocked = run(&input, "ts-no-new-function", "*.ts");
    assert_eq!(blocked.verdict, None);
    assert_eq!(blocked.execution.status, ExecutionStatus::Blocked);
    assert!(blocked.execution.reason.unwrap().contains("16.ts"));
    assert!(blocked.diagnostics.is_empty());
    assert_eq!(
        run(&input, "ts-no-new-function", "0*.ts").matched_entities,
        10
    );
    let repeated = "Function();".repeat(MAX_DIAGNOSTICS / input.files.len() + 1);
    for file in input.files.values_mut() {
        file.bytes = repeated.as_bytes().to_vec();
    }
    let over = run(&input, "ts-no-new-function", "*.ts");
    bounded_incomplete(&over);
    assert!(over.diagnostics.is_empty());
}

#[test]
fn sparse_calls_only_follow_assignments_reachable_from_a_changed_target() {
    // The selected function and its neighbor both contain unrelated uses
    // of 'other'. Following those uses would exhaust the traversal budget.
    for (id, path, language, prefix, retained, suffix, rows, line) in [
        (
            "ts-no-eval",
            "a.ts",
            "typescript",
            "const read = eval;\n",
            "var item = other;\n",
            "function run() { const x = other; const use = read; use(value); }\n",
            9_000,
            9_002,
        ),
        (
            "ts-no-implied-eval",
            "a.ts",
            "typescript",
            "const code = 'tick'; const wait = window.setTimeout;\n",
            "var item = other;\n",
            "function run() { const x = other; const job = code; wait(job); }\n",
            15_000,
            15_002,
        ),
        (
            "py-eval-exec",
            "a.py",
            "python",
            "from builtins import eval as read\n",
            "item = other\n",
            "def run():\n    x = other\n    use = read\n    use(value)\n",
            13_000,
            13_005,
        ),
        (
            "py-tempfile-mktemp",
            "a.py",
            "python",
            "from tempfile import mktemp as read\n",
            "item = other\n",
            "def run():\n    x = other\n    use = read\n    use()\n",
            21_000,
            21_005,
        ),
        (
            "ts-no-eval",
            "a.ts",
            "typescript",
            "const read = eval;\n",
            "read(value);\n",
            "read(update);\n",
            15_000,
            15_002,
        ),
        (
            "ts-no-alert",
            "a.ts",
            "typescript",
            "const browser = window;\n",
            "browser.alert(value);\n",
            "browser.alert(update);\n",
            15_000,
            15_002,
        ),
        (
            "py-eval-exec",
            "a.py",
            "python",
            "from builtins import eval as read\n",
            "read(value)\n",
            "read(update)\n",
            15_000,
            15_002,
        ),
        (
            "ts-no-eval",
            "a.ts",
            "typescript",
            "const read = eval;\n",
            "var current = read; save(read);\n",
            "read(input);\n",
            12_000,
            12_002,
        ),
        (
            "py-eval-exec",
            "a.py",
            "python",
            "from builtins import eval as read\n",
            "current = read; save(read)\n",
            "read(input)\n",
            12_000,
            12_002,
        ),
    ] {
        let code = format!("{prefix}{}{suffix}", retained.repeat(rows));
        let mut input = snapshot(path, &code);
        let change = input.changes.get_mut(path).unwrap();
        change.kind = "modified".into();
        change.added_lines = [line].into();
        let result = evaluate_as(
            id,
            "language-syntax",
            &RuleSetting {
                parameters: [("languages".into(), json!([language]))].into(),
                ..Default::default()
            },
            &input,
        );
        assert_eq!(
            result.verdict,
            Some(Verdict::Fail),
            "{id}: {:?}",
            result.execution
        );
        assert_eq!(result.diagnostics.len(), 1, "{id}");
        assert_eq!(
            result.diagnostics[0].range.as_ref().unwrap().start_line,
            line
        );
    }
}

#[test]
fn repeated_parameter_names_do_not_consume_the_budget_of_unrelated_scopes() {
    use std::fmt::Write;

    for (id, lang, path, header, local, last) in [
        (
            "go-os-exit",
            "go",
            "a.go",
            "package p\nimport \"os\"\n",
            "(os Client) { os.Exit(1) }",
            "func run(){ os.Exit(2) }",
        ),
        (
            "go-unsafe-package",
            "go",
            "a.go",
            "package p\nimport \"unsafe\"\n",
            "(unsafe Client) { unsafe.Sizeof(x) }",
            "func run(){ unsafe.Sizeof(x) }",
        ),
        (
            "java-manual-gc",
            "java",
            "A.java",
            "class A {\n",
            "(Client System) { System.gc(); }",
            "void run(){ System.gc(); } }",
        ),
        (
            "java-thread-yield",
            "java",
            "A.java",
            "class A {\n",
            "(Client Thread) { Thread.yield(); }",
            "void run(){ Thread.yield(); } }",
        ),
        (
            "ts-no-arguments",
            "typescript",
            "a.js",
            "",
            "(arguments) { return arguments; }",
            "function run(){ return arguments; }",
        ),
    ] {
        let prefix = match lang {
            "go" => "func",
            "java" => "void",
            _ => "function",
        };
        let mut source = header.to_owned();
        for n in 0..800 {
            writeln!(source, "{prefix} f_{n}{local}").unwrap();
        }
        source.push_str(last);
        let mut input = snapshot(path, &source);
        let change = input.changes.get_mut(path).unwrap();
        change.kind = "modified".into();
        change.added_lines = (header.lines().count() + 1..=source.lines().count()).collect();
        let run = evaluate_as(
            id,
            "language-syntax",
            &RuleSetting {
                parameters: [("languages".into(), json!([lang]))].into(),
                ..Default::default()
            },
            &input,
        );
        assert!(run.verdict.is_some(), "{id}: {:?}", run.execution.reason);
        assert_eq!(run.matched_entities, 1, "{id}");
        assert_eq!(
            run.diagnostics[0].range.as_ref().unwrap().start_line,
            source.lines().count()
        );
    }
}

#[test]
fn changed_line_intersection_keeps_multiline_comment_and_import_ranges() {
    let mut input = snapshot("a.rs", "/*\n中文\n*/\nuse std::{\n    io,\n    fs\n};\n");
    input.changes.get_mut("a.rs").unwrap().added_lines = [2, 5].into();
    let mut comments = RuleSetting::default();
    comments
        .parameters
        .insert("language".into(), json!("english"));
    let result = evaluate("comment-language", &comments, &input);
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].range.as_ref().unwrap().start_line, 1);
    let mut imports = RuleSetting::default();
    imports
        .parameters
        .insert("forbidden_imports".into(), json!({"rust":["std"]}));
    let result = evaluate("import-boundary", &imports, &input);
    assert_eq!(result.diagnostics.len(), 1);
    input.changes.get_mut("a.rs").unwrap().added_lines = [8].into();
    assert!(
        evaluate("comment-language", &comments, &input)
            .diagnostics
            .is_empty()
    );
    assert!(
        evaluate("import-boundary", &imports, &input)
            .diagnostics
            .is_empty()
    );
}
