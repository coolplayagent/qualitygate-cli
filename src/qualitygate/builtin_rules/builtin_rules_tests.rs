use super::*;
use crate::snapshot::{Change, File, Identity, Snapshot};

fn snapshot(path: &str, base: &str, current: &str, added_lines: &[usize]) -> Snapshot {
    let file = |text: &str| File {
        bytes: text.as_bytes().to_vec(),
        executable: false,
    };
    Snapshot {
        scope_evidence: Default::default(),
        root: ".".into(),
        identity: Identity {
            verification_digest: None,
            merge_request: None,
            mode: "worktree".into(),
            base: "base".into(),
            head: "head".into(),
            content_digest: "digest".into(),
        },
        files: [(path.into(), file(current))].into(),
        base_files: [(path.into(), file(base))].into(),
        changes: [(
            path.into(),
            Change {
                kind: "modified".into(),
                old_path: Some(path.into()),
                removed_lines: Default::default(),
                added_lines: added_lines.iter().copied().collect(),
            },
        )]
        .into(),
        path_filter: None,
        commits: Vec::new(),
    }
}

fn setting(value: serde_json::Value) -> RuleSetting {
    RuleSetting {
        severity: Severity::Warning,
        parameters: serde_json::from_value(value).unwrap(),
        ..RuleSetting::default()
    }
}

#[test]
fn syntax_dispatch_rejects_unknown_ids_and_wrong_languages_before_scanning() {
    use serde_json::json;

    let mut empty = snapshot("empty.go", "", "", &[]);
    empty.files.clear();
    empty.changes.clear();
    for (id, language, reason) in [
        ("go-unknown", "go", "Unsupported language syntax rule"),
        ("go-os-exit", "python", "requires languages"),
        ("ts-no-eval", "python", "requires languages"),
    ] {
        let result = evaluate_as(
            id,
            "language-syntax",
            &setting(json!({"languages":[language]})),
            &empty,
        );
        assert_eq!(result.execution.status, ExecutionStatus::Blocked, "{id}");
        assert!(result.execution.reason.unwrap().contains(reason));
        assert!(result.verdict.is_none());
    }
    let valid = evaluate_as(
        "go-os-exit",
        "language-syntax",
        &setting(json!({"languages":["go"]})),
        &empty,
    );
    assert_eq!(valid.verdict, Some(Verdict::Pass));
}

#[test]
fn line_endings_only_default_to_lf_for_new_files_and_require_recorded_inputs() {
    let path = "src/lib.rs";
    let before = snapshot(path, "old\r\n", "new\n", &[1]);
    let check = |input: &Snapshot| evaluate("line-ending", &RuleSetting::default(), input);
    assert_eq!(check(&before).verdict, Some(Verdict::Fail));
    for side in ["head", "base", "old_path", "deleted_but_present"] {
        let mut partial = before.clone();
        match side {
            "head" => partial.files.clear(),
            "base" => partial.base_files.clear(),
            "old_path" => partial.changes.get_mut(path).unwrap().old_path = None,
            _ => partial.changes.get_mut(path).unwrap().kind = "deleted".into(),
        }
        let blocked = check(&partial);
        assert_eq!(blocked.execution.status, ExecutionStatus::Blocked, "{side}");
        assert_eq!(blocked.verdict, None);
        partial.path_filter = Some("other/".into());
        assert_eq!(check(&partial).verdict, Some(Verdict::Pass));
    }
    let mut new = before.clone();
    new.base_files.clear();
    new.changes = crate::snapshot::compare_files(&new.base_files, &new.files);
    assert_eq!(check(&new).verdict, Some(Verdict::Pass));
    new.files.get_mut(path).unwrap().bytes = b"new\r\n".to_vec();
    new.changes = crate::snapshot::compare_files(&new.base_files, &new.files);
    assert_eq!(check(&new).verdict, Some(Verdict::Fail));
    let mut deleted = before;
    deleted.files.clear();
    deleted.changes = crate::snapshot::compare_files(&deleted.base_files, &deleted.files);
    assert_eq!(check(&deleted).matched_entities, 0);
    assert_eq!(check(&deleted).verdict, Some(Verdict::Pass));
}

#[test]
fn python_globals_belong_to_the_nearest_scope_and_count_once_per_statement() {
    let source = r#"global module_name
if ready:
    global another_module_name
class Top:
    global class_name
    @classmethod
    async def configure(cls):
        if ready:
            global first, second
def outer():
    """global docstring"""
    name = "global literal"
    # global comment
    get_name = lambda: name
    class Local:
        global local_class_name
        def update(self): global method_name
    def inner():
        nonlocal name
        global nested
    global one; global two
    global continued, \
        last
    last = name
"#;
    let settings = setting(serde_json::json!({"languages": ["python"]}));
    let cache = crate::adapters::syntax::Cache::default();
    let facts = crate::rule_engine::evaluation_facts::RuleFacts {
        syntax: Some(&cache),
        ..Default::default()
    };
    let run = |rows: &[usize]| {
        evaluate_with_context(
            "py-no-global-in-function",
            "language-syntax",
            &settings,
            &snapshot("state.py", "", source, rows),
            &facts,
        )
    };
    let spans = [(9, 9), (17, 17), (20, 20), (21, 21), (21, 21), (22, 23)];
    let all = run(&(1..=source.lines().count()).collect::<Vec<_>>());
    assert_eq!(all.verdict, Some(Verdict::Fail), "{:?}", all.execution);
    assert_eq!(all.matched_entities, spans.len());
    assert_eq!(all.diagnostics.len(), spans.len());
    for (diagnostic, (start, end)) in all.diagnostics.iter().zip(spans) {
        let range = diagnostic.range.as_ref().unwrap();
        assert_eq!((range.start_line, range.end_line), (start, end));
        assert_eq!(diagnostic.evidence["node_kind"], "global_statement");
    }
    assert_ne!(
        all.diagnostics[3].fingerprint,
        all.diagnostics[4].fingerprint
    );
    for line in 1..=source.lines().count() {
        let expected = spans
            .iter()
            .filter(|&&(start, end)| (start..=end).contains(&line))
            .count();
        let result = run(&[line]);
        assert_eq!(result.matched_entities, expected, "line {line}");
        assert_eq!(result.diagnostics.len(), expected);
        assert_eq!(
            result.verdict,
            Some(if expected == 0 {
                Verdict::Pass
            } else {
                Verdict::Fail
            })
        );
    }
}

#[test]
fn review_cache_shares_parse_only_and_rechecks_changed_tokens() {
    let cache = crate::adapters::syntax::Cache::default();
    let facts = crate::rule_engine::evaluation_facts::RuleFacts {
        syntax: Some(&cache),
        ..Default::default()
    };
    for (id, implementation, language, path, source, selected) in [
        (
            "ts-no-debugger",
            "language-syntax",
            "typescript",
            "x.ts",
            "debugger;\na == b;",
            1,
        ),
        (
            "ts-eqeqeq",
            "language-syntax",
            "typescript",
            "x.ts",
            "debugger;\na == b;",
            2,
        ),
        (
            "cpp-use-nullptr",
            "native-syntax",
            "cpp",
            "x.cpp",
            "int* x = NULL;\nint i = 0;",
            1,
        ),
    ] {
        let setting = RuleSetting {
            parameters: [("languages".into(), serde_json::json!([language]))].into(),
            ..Default::default()
        };
        for line in [1, 2, 1] {
            let input = snapshot(path, "", source, &[line]);
            let cached = crate::builtin_rules::dispatch::evaluate_with_context(
                id,
                implementation,
                &setting,
                &input,
                &facts,
            );
            let fresh =
                crate::builtin_rules::dispatch::evaluate_as(id, implementation, &setting, &input);
            assert_eq!(cached.matched_entities, usize::from(line == selected));
            assert!(cached.verdict.is_some());
            assert_eq!(
                serde_json::to_value(cached).unwrap(),
                serde_json::to_value(fresh).unwrap()
            );
        }
    }
}

#[test]
fn source_patterns_only_report_added_source_lines() {
    let source = "fn retained() { unsafe { retained(); } }\nfn added() { unsafe { added(); } }\n";
    let result = evaluate_as(
        "security-sensitive-api",
        "source-pattern",
        &setting(serde_json::json!({"prohibited_patterns":{"rust":["\\bunsafe\\s*\\{"]}})),
        &snapshot("src/lib.rs", source, source, &[2]),
    );
    assert_eq!(result.verdict, Some(Verdict::Fail));
    assert_eq!(result.matched_entities, 1);
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].range.as_ref().unwrap().start_line, 2);
    assert_eq!(result.severity, Severity::Warning);
}

#[test]
fn source_patterns_visit_only_mapped_lines_and_preserve_pattern_order() {
    let settings = setting(serde_json::json!({
        "prohibited_patterns":{"all":["TODO", "FIXME"],"rust":["TODO","^//","^$"]}
    }));
    let mut input = snapshot(
        "src/lib.rs",
        "// a\rb\r\nold\nkeep\n",
        "// a\rb\r\n// TODO FIXME\r\nkeep\n\n// TODO",
        &[],
    );
    input.changes = crate::snapshot::compare_files(&input.base_files, &input.files);
    let result = evaluate_as("review", "source-pattern", &settings, &input);
    assert_eq!(result.execution.status, ExecutionStatus::Completed);
    assert_eq!(result.matched_entities, 3);
    let diagnostics: Vec<_> = result
        .diagnostics
        .iter()
        .map(|d| {
            (
                d.range.as_ref().unwrap().start_line,
                d.evidence["pattern"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        diagnostics,
        [
            (2, "TODO"),
            (2, "FIXME"),
            (2, "^//"),
            (4, "^$"),
            (5, "TODO"),
            (5, "^//")
        ]
    );
    for missing in [0, 6, usize::MAX] {
        input.changes.get_mut("src/lib.rs").unwrap().added_lines = [missing].into();
        let result = evaluate_as("review", "source-pattern", &settings, &input);
        assert_eq!(result.execution.status, ExecutionStatus::Blocked);
        assert_eq!(result.verdict, None);
    }
}

#[test]
fn packaged_review_signals_retain_actionable_evidence_without_claiming_semantic_proof() {
    let cases = [
        (
            include_str!(
                "../../../skills/qualitygate-cli/references/rules/lang-cpp/cpp-disabled-test.yaml"
            ),
            "test.cpp",
            "// Reason: instability; issue: TEST-42; replacement: retries.\nTEST(Cache, DISABLED_ready) {}\n",
            2,
            "replacement coverage",
        ),
        (
            include_str!(
                "../../../skills/qualitygate-cli/references/rules/lang-c/c-ignored-atomic-cas.yaml"
            ),
            "state.c",
            "(void) atomic_compare_exchange_strong_explicit(&value, &expected, desired, success, failure);\n",
            1,
            "success and failure",
        ),
        (
            include_str!(
                "../../../skills/qualitygate-cli/references/rules/shared/workaround-marker.yaml"
            ),
            "lib.rs",
            "// workaround: issue BUG-42; owner maintainer; remove after corrected release.\n",
            1,
            "removal plan",
        ),
    ];
    for (yaml, path, source, line, expected_guidance) in cases {
        let rule: crate::config::catalog::Builtin = serde_norway::from_str(yaml).unwrap();
        let mut input = snapshot(path, "", source, &[line]);
        let result = evaluate_with_guidance(
            &rule.id,
            &rule.implementation,
            &rule.defaults,
            &input,
            &crate::rule_engine::evaluation_facts::RuleFacts::default(),
            rule.diagnostic.as_ref(),
        );
        assert_eq!(result.execution.status, ExecutionStatus::Completed);
        assert_eq!(result.verdict, Some(Verdict::Fail));
        assert!(!result.required);
        assert_eq!(result.severity, Severity::Warning);
        assert_eq!(result.diagnostics.len(), 1);
        let diagnostic = &result.diagnostics[0];
        assert_eq!(diagnostic.file.as_deref(), Some(path));
        assert_eq!(diagnostic.range.as_ref().unwrap().start_line, line);
        assert!(diagnostic.message.contains("review signal, not proof"));
        assert!(diagnostic.fix.contains(expected_guidance));
        assert!(diagnostic.evidence["pattern"].is_string());

        // Optionality does not turn unavailable source evidence into a pass.
        input.files.clear();
        let unavailable = evaluate_with_guidance(
            &rule.id,
            &rule.implementation,
            &rule.defaults,
            &input,
            &crate::rule_engine::evaluation_facts::RuleFacts::default(),
            rule.diagnostic.as_ref(),
        );
        assert_eq!(unavailable.execution.status, ExecutionStatus::Blocked);
        assert_eq!(unavailable.verdict, None);
    }
}

#[test]
fn presentation_comes_from_the_definition_and_cannot_mask_execution_gaps() {
    let settings = setting(serde_json::json!({"prohibited_patterns":{"rust":["risk"]}}));
    let input = snapshot("src/lib.rs", "", "risk();", &[1]);
    let guidance = crate::domain::rule_guidance::Diagnostic {
        message: "Review the selected API".into(),
        fix: "Check the failure path".into(),
    };
    let facts = crate::rule_engine::evaluation_facts::RuleFacts::default();
    let result = evaluate_with_guidance(
        "any-reviewed-id",
        "source-pattern",
        &settings,
        &input,
        &facts,
        Some(&guidance),
    );
    assert_eq!(result.verdict, Some(Verdict::Fail));
    assert_eq!(
        result.diagnostics[0].message,
        "Review the selected API; matched pattern \"risk\""
    );
    assert_eq!(result.diagnostics[0].fix, guidance.fix);
    let generic = evaluate_as("any-reviewed-id", "source-pattern", &settings, &input);
    assert_eq!(
        generic.diagnostics[0].message,
        "Changed source line matches configured review pattern \"risk\""
    );
    assert_eq!(
        generic.diagnostics[0].fingerprint,
        result.diagnostics[0].fingerprint
    );
    for (implementation, guidance) in [
        ("line-ending", guidance.clone()),
        (
            "source-pattern",
            crate::domain::rule_guidance::Diagnostic {
                message: " ".into(),
                ..guidance
            },
        ),
    ] {
        let result = evaluate_with_guidance(
            "review",
            implementation,
            &settings,
            &input,
            &facts,
            Some(&guidance),
        );
        assert_eq!(result.execution.status, ExecutionStatus::Blocked);
        assert_eq!(result.verdict, None);
    }
}

#[test]
fn syntax_guidance_preserves_evidence_for_statements_and_buffered_calls() {
    let settings = setting(serde_json::json!({"languages": ["python"]}));
    let facts = crate::rule_engine::evaluation_facts::RuleFacts::default();
    let wording = crate::domain::rule_guidance::Diagnostic {
        message: "Review the selected syntax".into(),
        fix: "Pass the dependency as an argument".into(),
    };
    let input = snapshot("state.py", "", "def f(): global name; eval(text)\n", &[1]);
    for id in ["py-no-global-in-function", "py-eval-exec"] {
        let run =
            |text| evaluate_with_guidance(id, "language-syntax", &settings, &input, &facts, text);
        let generic = run(None);
        let mut guided = run(Some(&wording));
        assert_eq!(guided.verdict, Some(Verdict::Fail));
        assert_eq!(guided.diagnostics.len(), 1);
        let diagnostic = &mut guided.diagnostics[0];
        assert_eq!(diagnostic.message, wording.message);
        assert_eq!(diagnostic.fix, wording.fix);
        diagnostic
            .message
            .clone_from(&generic.diagnostics[0].message);
        diagnostic.fix.clone_from(&generic.diagnostics[0].fix);
        assert_eq!(
            serde_json::to_value(guided).unwrap(),
            serde_json::to_value(generic).unwrap()
        );
        let invalid = crate::domain::rule_guidance::Diagnostic {
            fix: " ".into(),
            ..wording.clone()
        };
        let blocked = run(Some(&invalid));
        assert_eq!(blocked.execution.status, ExecutionStatus::Blocked);
        assert!(blocked.verdict.is_none());
    }
}

#[test]
fn source_pattern_configuration_gaps_remain_incomplete() {
    let result = evaluate_as(
        "security-sensitive-api",
        "source-pattern",
        &setting(serde_json::json!({"prohibited_patterns":{}})),
        &snapshot("src/lib.rs", "", "fn added() {}\n", &[1]),
    );
    assert_eq!(result.verdict, None);
    assert!(
        result
            .execution
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("requires 1..32"))
    );
}

#[test]
fn source_pattern_scope_handles_deletions_unselected_paths_and_missing_or_binary_inputs() {
    use serde_json::json;
    let selected = setting(
        json!({"prohibited_patterns":{"rust":["unsafe"]},"paths":["src/**"],"languages":["rust"]}),
    );
    for path in ["tests/test.rs", "src/readme.txt"] {
        let result = evaluate_as(
            "sensitive",
            "source-pattern",
            &selected,
            &snapshot(path, "", "unsafe", &[1]),
        );
        assert!(result.diagnostics.is_empty());
        assert_eq!(result.execution.status, ExecutionStatus::Completed);
    }
    let mut input = snapshot("src/lib.rs", "old", "unsafe", &[1]);
    input.files.clear();
    assert_eq!(
        evaluate_as("sensitive", "source-pattern", &selected, &input)
            .execution
            .status,
        ExecutionStatus::Blocked
    );
    input.changes.get_mut("src/lib.rs").unwrap().kind = "deleted".into();
    assert_eq!(
        evaluate_as("sensitive", "source-pattern", &selected, &input)
            .execution
            .status,
        ExecutionStatus::Completed
    );
    let mut input = snapshot("src/lib.rs", "old", "unsafe", &[1]);
    input.files.get_mut("src/lib.rs").unwrap().bytes = vec![0xff];
    assert_eq!(
        evaluate_as("sensitive", "source-pattern", &selected, &input)
            .execution
            .status,
        ExecutionStatus::Blocked
    );
    for params in [
        json!({"prohibited_patterns":{"unknown":["unsafe"]}}),
        json!({"prohibited_patterns":{"rust":[]}}),
        json!({"prohibited_patterns":{"rust":["same","same"]}}),
        json!({"prohibited_patterns":{"rust":["["]}}),
        json!({"prohibited_patterns":{"rust":["unsafe"]},"paths":["["]}),
    ] {
        let result = evaluate_as(
            "sensitive",
            "source-pattern",
            &setting(params),
            &snapshot("src/lib.rs", "", "unsafe", &[1]),
        );
        assert_eq!(result.execution.status, ExecutionStatus::Blocked);
    }
    let result = evaluate_as(
        "missing",
        "unknown-adapter",
        &RuleSetting::default(),
        &snapshot("src/lib.rs", "", "unsafe", &[1]),
    );
    assert_eq!(result.execution.status, ExecutionStatus::Blocked);
    let provenance = RuleSetting {
        provenance: Some(serde_json::from_value(json!({"evidence_file":"origin.json"})).unwrap()),
        ..Default::default()
    };
    assert_eq!(
        evaluate_as(
            "line-ending",
            "line-ending",
            &provenance,
            &snapshot("src/lib.rs", "", "new", &[1])
        )
        .execution
        .status,
        ExecutionStatus::Blocked
    );
}
