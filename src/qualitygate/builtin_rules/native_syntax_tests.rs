use super::*;

fn matches(id: &str, source: &str) -> usize {
    let deadline = Instant::now() + Duration::from_secs(2);
    let tree = parse(source.as_bytes(), "cpp", deadline).unwrap();
    let mut pending = vec![tree.root_node()];
    let mut count = 0;
    while let Some(node) = pending.pop() {
        if let Some(kind) = NativeKind::of(node.kind())
            && let Some((target, _)) = candidate_focus(kind, node, source.as_bytes())
            && target == target_for(id).unwrap()
        {
            if target == NativeTarget::ObjectMacro {
                let value = node.child_by_field_name("value").unwrap();
                count += usize::from(
                    numeric_macro(text(value, source.as_bytes()), deadline, &mut 0).unwrap(),
                );
            } else {
                count += 1;
            }
        }
        let mut cursor = node.walk();
        pending.extend(node.children(&mut cursor));
    }
    count
}

#[test]
fn syntax_distinguishes_tokens_and_calls_from_documentation_and_unrelated_names() {
    for (id, source) in [
        ("c-no-atoi", "int f() { return std::atoi(text); }"),
        ("c-no-atoi", "int f() { return ::atoll(text); }"),
        ("c-no-atoi", "int f() { return ::std::atoi(text); }"),
        ("c-no-atoi", "int f() { return (::atoi)(text); }"),
        ("c-no-atoi", "int f() { return ((::std::atoll))(text); }"),
        (
            "c-no-process-launch",
            "int f() { return (std::system)(name); }",
        ),
        (
            "c-no-process-launch",
            "void f() { ::CreateProcessW(args); }",
        ),
        ("c-no-goto", "void f() { goto\n end; end: return; }"),
        ("cpp-no-const-cast", "auto x = const_cast\n<int*>(p);"),
        (
            "cpp-no-reinterpret-cast",
            "auto x = reinterpret_cast /* rationale */ <int*>(p);",
        ),
        (
            "cpp-no-delete-this",
            "void f() { delete /* owned */ (/* me */ this); }",
        ),
        ("cpp-use-nullptr", "auto x = NULL;"),
        (
            "cpp-no-using-namespace-in-header",
            "namespace x { using\n namespace std; }",
        ),
    ] {
        assert_eq!(matches(id, source), 1, "{id}: {source}");
        let documentation = format!("/* {source} */\nconst char *s = R\"x({source})x\";");
        // Comments containing nested comment delimiters are not valid C++; use the literal alone.
        let documentation = if source.contains("/*") {
            format!("const char *s = R\"x({source})x\";")
        } else {
            documentation
        };
        assert_eq!(matches(id, &documentation), 0, "{id}: documentation");
    }
    for (id, source) in [
        (
            "c-no-atoi",
            "void f() { custom::atoi(x); obj.atoi(x); obj->atof(x); }",
        ),
        (
            "c-no-process-launch",
            "int system(const char*); void f() { custom::system(x); obj.system(x); }",
        ),
        ("c-no-atoi", "auto p = (::std::atoi*)(arg);"),
        ("c-no-atoi", "auto p = (const std::atol)(arg);"),
        ("c-no-atoi", "auto p = (std::atof) arg;"),
        ("c-no-atoi", "auto p = (lib::atoi)(arg);"),
        ("c-no-process-launch", "auto r = (custom::system)(value);"),
        ("cpp-no-const-cast", "auto x = static_cast<int>(p);"),
        ("cpp-no-delete-this", "void f() { delete other; }"),
        ("cpp-use-nullptr", "auto x = nullptr; int NULLABLE = 1;"),
        (
            "cpp-no-using-namespace-in-header",
            "using std::string; namespace x = std;",
        ),
    ] {
        assert_eq!(matches(id, source), 0, "{id}: {source}");
    }
}

#[test]
fn smart_pointer_rule_recognizes_constructors_without_matching_other_allocations() {
    for source in [
        "std::unique_ptr<Widget> x{new Widget()};",
        "::std::unique_ptr<Widget> x{new Widget()};",
        "auto x = std::shared_ptr<Widget>{new Widget()};",
        "std::unique_ptr<Widget> x(new Widget());",
        "auto x = std::shared_ptr<Widget>(new Widget());",
        "auto x = std::shared_ptr<Widget>((/* direct */ (new Widget())));",
        "std::unique_ptr<std::vector<int>> x(new std::vector<int>());",
    ] {
        assert_eq!(
            matches("cpp-prefer-make-smart-pointer", source),
            1,
            "{source}"
        );
    }
    for source in [
        "void f() { auto x = new Widget(); }",
        "auto x = std::make_shared<Widget>();",
        "auto x = custom::unique_ptr<Widget>(new Widget());",
        "auto x = unique_ptr<Widget>(new Widget());",
        "auto x = std::wrapper<Widget>(new Widget());",
        "std::unique_ptr<Widget> x; auto other = new Widget();",
        "auto x = std::unique_ptr<Widget>(factory(new Widget()));",
        "auto x = std::unique_ptr<Widget>{factory()};",
        "Handle make_handle() { return {new Widget()}; }",
    ] {
        assert_eq!(
            matches("cpp-prefer-make-smart-pointer", source),
            0,
            "{source}"
        );
    }
}

#[test]
fn numeric_macros_require_a_single_literal_expression() {
    for value in [
        "16",
        "-16",
        "(+16)",
        "0xffU",
        "0b1010",
        "1.5e-2",
        "16 /* count */",
        "16 // count",
    ] {
        assert!(
            numeric_macro(value, Instant::now() + Duration::from_secs(2), &mut 0).unwrap(),
            "{value}"
        );
        assert_eq!(
            matches("cpp-no-macro-constant", &format!("#define LIMIT {value}\n")),
            1,
            "{value}"
        );
    }
    for value in [
        "",
        "identifier",
        "1 + 2",
        "\"16\"",
        "sizeof(int)",
        "1; f()",
        "1, other = 2",
        "~1",
        "(",
    ] {
        assert!(
            !numeric_macro(value, Instant::now() + Duration::from_secs(2), &mut 0).unwrap(),
            "{value}"
        );
    }
    assert_eq!(
        matches("cpp-no-macro-constant", "#define FLAG\n#define F(x) 16\n"),
        0
    );
}

#[test]
fn native_index_rejects_a_foreign_grammar_before_classifying_symbols() {
    let deadline = Instant::now() + Duration::from_secs(10);
    let bytes = b"class Example {}";
    let parsed = syntax::review_tree(None, "input.c", "c", bytes, deadline, || {
        review::parse(bytes, "java", "input.java", deadline)
    })
    .unwrap();
    assert!(
        parsed
            .native_positions(deadline)
            .is_err_and(|error| error.to_string().contains("Unknown native syntax grammar"))
    );
}

#[test]
fn cached_native_positions_match_full_walks_after_literals_and_nested_calls() {
    use crate::adapters::syntax::{Cache, review_tree};
    let cache = Cache::default();
    let deadline = Instant::now() + Duration::from_secs(10);
    for (language, path, source) in [
        (
            "cpp",
            "a.hpp",
            r#"
#define LIMIT 16
using namespace std;
const char *note = R"txt(ignore NULL)txt";
void f() {
    /* goto end; */ auto x = NULL;
    auto n = std::atoi(convert("ignore\\n"));
    auto m = (std::atoi)(s);
    if (m) goto out;
    delete p;
    out:;
    auto p = std::unique_ptr<int>(new int(1));
    auto q = reinterpret_cast<int*>(p.get());
}"#,
        ),
        (
            "c",
            "a.c",
            r#"
char ch = 'x';
void f(void) {
    // ignore atoi("2");
    if (atoi("1")) goto out;
    system(name());
    out: return;
}"#,
        ),
    ] {
        let source = source.as_bytes();
        let first = review_tree(Some(&cache), path, language, source, deadline, || {
            parse(source, language, deadline)
        })
        .unwrap();
        let reused = review_tree(Some(&cache), path, language, source, deadline, || {
            panic!("same immutable tree must be reusable")
        })
        .unwrap();
        assert!(reused.native_positions(Instant::now()).is_err());
        let positions = reused.native_positions(deadline).unwrap();
        assert!(first.native_positions(Instant::now()).is_err());
        assert!(std::ptr::eq(
            positions,
            first.native_positions(deadline).unwrap()
        ));
        let mut pending = vec![first.tree.root_node()];
        let mut indexed = reused.tree.walk();
        let mut visits = 0;
        let mut calls = positions.for_kind(NativeKind::CallOrCast).iter();
        let mut jumps = positions.for_kind(NativeKind::Goto).iter();
        let mut deletes = positions.for_kind(NativeKind::Delete).iter();
        let mut allocations = positions.for_kind(NativeKind::New).iter();
        let mut nulls = positions.for_kind(NativeKind::Null).iter();
        let mut macros = positions.for_kind(NativeKind::Macro).iter();
        let mut imports = positions.for_kind(NativeKind::Using).iter();
        while let Some(expected) = pending.pop() {
            visits += 1;
            // Independent walk and grouping, including excluded nodes in
            // the visit count and validating every retained cursor position.
            let group = match expected.kind() {
                "call_expression" | "cast_expression" => Some(&mut calls),
                "goto_statement" => Some(&mut jumps),
                "delete_expression" => Some(&mut deletes),
                "new_expression" => Some(&mut allocations),
                "null" => Some(&mut nulls),
                "preproc_def" => Some(&mut macros),
                "using_declaration" => Some(&mut imports),
                _ => None,
            };
            if let Some(group) = group {
                let &index = group.next().unwrap();
                indexed.goto_descendant(index);
                assert_eq!(indexed.descendant_index(), index);
                assert_eq!(indexed.node().kind(), expected.kind());
                assert_eq!(indexed.node().byte_range(), expected.byte_range());
            }
            if !matches!(
                expected.kind(),
                "comment" | "string_literal" | "raw_string_literal" | "char_literal"
            ) {
                for child in (0..expected.child_count()).rev() {
                    pending.push(expected.child(child as u32).unwrap());
                }
            }
        }
        assert_eq!(positions.visited, visits);
        for mut group in [calls, jumps, deletes, allocations, nulls, macros, imports] {
            assert_eq!(group.next(), None);
        }
    }
}

#[test]
fn native_parsing_fails_closed_on_invalid_or_unbounded_input() {
    let deadline = Instant::now() + Duration::from_secs(2);
    assert!(parse(b"void f( {", "cpp", deadline).is_err());
    assert!(parse(&vec![b' '; MAX_BYTES + 1], "c", deadline).is_err());
    assert!(parse(b"int x;", "c", Instant::now()).is_err());
    assert!(numeric_macro("16", Instant::now(), &mut 0).is_err());
    assert!(parse(b"int x;", "c", deadline).is_ok());
}

fn snapshot(path: &str, bytes: Vec<u8>, added_lines: &[usize]) -> Snapshot {
    use crate::snapshot::{Change, File, Identity};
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
        files: [(
            path.into(),
            File {
                bytes,
                executable: false,
            },
        )]
        .into(),
        base_files: Default::default(),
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

fn evaluate(
    id: &str,
    snapshot: &Snapshot,
    parameters: serde_json::Value,
) -> crate::domain::CheckResult {
    crate::builtin_rules::dispatch::evaluate_as(
        id,
        "native-syntax",
        &RuleSetting {
            parameters: serde_json::from_value(parameters).unwrap(),
            ..RuleSetting::default()
        },
        snapshot,
    )
}

#[test]
fn evaluator_rejects_missing_invalid_and_unbounded_evidence() {
    let config = serde_json::json!({"languages":["cpp"]});
    for source in [
        vec![255],
        b"void f( {".to_vec(),
        vec![b' '; MAX_BYTES + 1],
        "int x;\n".repeat(50_000).into_bytes(),
    ] {
        let result = evaluate(
            "cpp-use-nullptr",
            &snapshot("x.cpp", source, &[1]),
            config.clone(),
        );
        assert!(result.verdict.is_none(), "{:?}", result.execution);
    }
    let mut input = snapshot("x.cpp", b"auto x = NULL;".to_vec(), &[1]);
    input.files.clear();
    assert!(
        evaluate("cpp-use-nullptr", &input, config.clone())
            .verdict
            .is_none()
    );
    input.changes.get_mut("x.cpp").unwrap().kind = "deleted".into();
    assert_eq!(
        evaluate("cpp-use-nullptr", &input, config.clone()).verdict,
        Some(crate::domain::Verdict::Pass)
    );
    let input = snapshot("x.cpp", b"auto x = NULL;".to_vec(), &[1]);
    for parameters in [
        serde_json::json!({}),
        serde_json::json!({"languages":["c"]}),
    ] {
        assert!(
            evaluate("cpp-use-nullptr", &input, parameters)
                .verdict
                .is_none()
        );
    }
    assert!(evaluate("unknown", &input, config).verdict.is_none());
}

#[test]
fn evaluator_selects_fixed_languages_paths_and_changed_ranges() {
    let source = b"void f() {\ngoto end; end: return;\n}\n".to_vec();
    for path in ["x.c", "x.h", "x.cpp"] {
        let input = snapshot(path, source.clone(), &[2]);
        let result = evaluate(
            "c-no-goto",
            &input,
            serde_json::json!({"languages":["c","cpp"]}),
        );
        assert_eq!(result.diagnostics.len(), 1, "{path}");
    }
    for (path, lines, config) in [
        ("x.c", vec![2], serde_json::json!({"languages":["cpp"]})),
        ("x.txt", vec![2], serde_json::json!({"languages":["cpp"]})),
        ("x.cpp", vec![], serde_json::json!({"languages":["cpp"]})),
        (
            "x.cpp",
            vec![2],
            serde_json::json!({"languages":["cpp"],"paths":["include/**"]}),
        ),
    ] {
        let result = evaluate(
            "cpp-use-nullptr",
            &snapshot(path, source.clone(), &lines),
            config,
        );
        assert_eq!(result.verdict, Some(crate::domain::Verdict::Pass));
    }
    let input = snapshot("x.cpp", b"using namespace std;".to_vec(), &[1]);
    assert!(
        evaluate(
            "cpp-no-using-namespace-in-header",
            &input,
            serde_json::json!({"languages":["cpp"]})
        )
        .diagnostics
        .is_empty()
    );
}

#[test]
fn numeric_macro_subtrees_share_the_file_node_budget() {
    let mut visited = MAX_NODES;
    assert!(numeric_macro("16", Instant::now() + Duration::from_secs(2), &mut visited).is_err());
}

#[test]
fn c_family_rules_accept_both_c_and_cpp_header_syntax() {
    for source in [
        "struct C { int value; }; void f() { goto end; end: return; }",
        "namespace api { class C { void f() { goto end; end: return; } }; }",
        "int f(int x) { int n = _Generic(x, int: 1, default: 2); goto end; end: return n; }",
    ] {
        let result = evaluate(
            "c-no-goto",
            &snapshot("api.h", source.as_bytes().to_vec(), &[1]),
            serde_json::json!({"languages":["c","cpp"]}),
        );
        assert_eq!(
            result.diagnostics.len(),
            1,
            "{source}: {:?}",
            result.execution
        );
    }
}

#[test]
fn changed_token_selection_ignores_comments_and_bounds_traversal_even_without_a_match() {
    let source = b"void f() {\n// changed rationale\nauto value = NULL;\n}\n";
    let deadline = Instant::now() + Duration::from_secs(2);
    let tree = parse(source, "cpp", deadline).unwrap();
    assert!(!changed_token(tree.root_node(), &[2].into(), deadline, &mut 0).unwrap());
    assert!(changed_token(tree.root_node(), &[3].into(), deadline, &mut 0).unwrap());
    assert!(!changed_token(tree.root_node(), &[99].into(), deadline, &mut 0).unwrap());
    let mut visited = MAX_NODES;
    assert!(changed_token(tree.root_node(), &[99].into(), deadline, &mut visited).is_err());
    for replacement in ["16; int extra", "16, extra=2", "-(-16)", "+(+16)"] {
        let expected = replacement.starts_with(['-', '+']);
        assert_eq!(
            numeric_macro(replacement, deadline, &mut 0).unwrap(),
            expected,
            "{replacement}"
        );
    }
}
fn selected(
    cache: Option<&syntax::Cache>,
    source: &[u8],
    lines: &[usize],
    id: &str,
) -> Result<Vec<Diagnostic>> {
    let change = Change {
        kind: "modified".into(),
        old_path: None,
        removed_lines: Default::default(),
        added_lines: lines.iter().copied().collect(),
    };
    inspect(
        &BuiltinResult::new(crate::domain::CheckResult::pending(
            id,
            true,
            crate::domain::Severity::Error,
        )),
        &NativeInput {
            path: "input.hpp",
            language: "cpp",
            bytes: source,
            change: &change,
        },
        target_for(id)?,
        cache,
    )
}

#[test]
fn native_groups_share_locations_but_recheck_selection_and_macro_values() {
    let cache = syntax::Cache::default();
    let source = br#"void *p = NULL;
int f() { return std::atoi(atoi(s)); }
void jump() { goto end; end: return; }
void launch() { ::CreateProcessW(args); }
auto x = const_cast<int*>(q);
struct X { void drop() { delete this; } };
#define LIMIT 16
auto y = reinterpret_cast<int*>(p);
using namespace std;
std::unique_ptr<Widget> w{new Widget()};
#define OTHER variable
#define COUNT (-17)
"#;
    let all = (1..=12).collect::<Vec<_>>();
    for (id, expected) in [
        ("cpp-use-nullptr", vec![1]),
        ("c-no-atoi", vec![2, 2]),
        ("c-no-goto", vec![3]),
        ("c-no-process-launch", vec![4]),
        ("cpp-no-const-cast", vec![5]),
        ("cpp-no-delete-this", vec![6]),
        ("cpp-no-macro-constant", vec![7, 12]),
        ("cpp-no-reinterpret-cast", vec![8]),
        ("cpp-no-using-namespace-in-header", vec![9]),
        ("cpp-prefer-make-smart-pointer", vec![10]),
    ] {
        let hits = selected(Some(&cache), source, &all, id).unwrap();
        let rows: Vec<_> = hits
            .iter()
            .map(|d| d.range.as_ref().unwrap().start_line)
            .collect();
        assert_eq!(rows, expected, "{id}");
        let cold = selected(None, source, &all, id).unwrap();
        assert_eq!(
            serde_json::to_value(&hits).unwrap(),
            serde_json::to_value(cold).unwrap()
        );
        if hits.len() > 1 {
            assert_ne!(hits[0].fingerprint, hits[1].fingerprint);
        }
        for line in &all {
            let single = selected(Some(&cache), source, &[*line], id).unwrap();
            let expected: Vec<_> = hits
                .iter()
                .filter(|d| d.range.as_ref().unwrap().start_line == *line)
                .collect();
            assert_eq!(
                serde_json::to_value(single).unwrap(),
                serde_json::to_value(expected).unwrap(),
                "{id} on line {line}"
            );
        }
    }
    assert!(selected(Some(&cache), b"void f( {", &all, "c-no-goto").is_err());
}

#[test]
fn exhausted_selection_is_not_partial_evidence_or_an_error_for_an_unrelated_rule() {
    let cache = syntax::Cache::default();
    let mut source = String::from(
        "void f(int a){if(a) goto done; if(!a) goto done; goto done; done: return;}\n#define LIMIT 16\n",
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    let prefix = syntax::review_tree(
        None,
        "input.hpp",
        "cpp",
        source.as_bytes(),
        deadline,
        || parse(source.as_bytes(), "cpp", deadline),
    )
    .unwrap();
    // Three steps cover all three unchanged spans. On the edited row the
    // first goto costs two, the second exhausts the budget and the third
    // must be skipped. No partial evidence can escape from the first goto.
    let remaining = MAX_NODES - prefix.native_positions(deadline).unwrap().visited - 3;
    source.push_str(&"//\n".repeat(remaining));
    let source = source.as_bytes();
    let run = |id| selected(Some(&cache), source, &[1, 2], id);
    assert!(run("cpp-use-nullptr").unwrap().is_empty());
    for id in ["c-no-goto", "cpp-no-macro-constant", "c-no-goto"] {
        let error = run(id).unwrap_err();
        assert!(
            format!("{error:#}").contains("200000 nodes"),
            "{id}: {error:#}"
        );
    }
    assert!(run("cpp-no-delete-this").unwrap().is_empty());
    // Replacing the selected rows requires fresh syntax selection.
    assert!(
        selected(Some(&cache), source, &[3], "c-no-goto")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn dense_comments_preserve_native_counts_locations_and_exact_tree_identity() {
    for language in ["c", "cpp"] {
        let deadline = Instant::now() + Duration::from_secs(10);
        let cache = syntax::Cache::default();
        let docs = "// 例 goto misleading; /* utf-8 */\n".repeat(180);
        let body = "void g(){goto done; done: return;}\n";
        for source in [
            format!("{docs}{body}"),
            format!("{body}{docs}#define LIMIT 23\n"),
            format!("{body}{}", docs.trim_end()),
            format!("{docs}{body}{docs}"),
            format!("{docs}{body}").replace('\n', "\r\n"),
            docs.clone(),
        ] {
            let bytes = source.as_bytes();
            let (small, omitted) =
                native_tree(Some(&cache), "input.h", language, &source, deadline).unwrap();
            assert_eq!(omitted, 178, "{language}");
            let original =
                syntax::review_tree(Some(&cache), "input.h", language, bytes, deadline, || {
                    parse(bytes, language, deadline)
                })
                .unwrap();
            let lines = (1..=source.lines().count()).collect();
            let full = select_sites(&original, bytes, &lines, 0, deadline).unwrap();
            let fast = select_sites(&small, bytes, &lines, omitted, deadline).unwrap();
            assert_eq!(full.visited, fast.visited);
            for (whole, compact) in full.groups.iter().zip(&fast.groups) {
                assert_eq!(whole.token_steps, compact.token_steps);
                assert_eq!(whole.sites.len(), compact.sites.len());
                for (a, b) in whole.sites.iter().zip(&compact.sites) {
                    assert_eq!(a.anchor, b.anchor);
                    assert_eq!(a.lines, b.lines);
                    assert_eq!(a.kind, b.kind);
                    assert_eq!(a.anchor_kind, b.anchor_kind);
                    assert_eq!(
                        a.definition
                            .as_ref()
                            .map(|d| (&d.value, d.changed, d.token_steps)),
                        b.definition
                            .as_ref()
                            .map(|d| (&d.value, d.changed, d.token_steps))
                    );
                }
            }
            let raw_count = original.tree.root_node().descendant_count();
            assert_eq!(
                raw_count,
                small.tree.root_node().descendant_count() + omitted
            );
        }
    }
}

#[test]
fn native_comments_in_ambiguous_contexts_require_the_original_parse() {
    let deadline = Instant::now() + Duration::from_secs(10);
    let comments = "// text\n".repeat(160);
    for source in [
        format!("/*\n{comments}*/\n"),
        format!("/*\n{comments}// */\n{comments}"),
        format!("const char *s = R\"abc(\n{comments})abc\";\n"),
        format!("#if ON\n{comments}#endif\n"),
        format!("void f() {{\n{comments}}}\n"),
        "// continues \\\n".repeat(160),
        "// doc ??/\n".repeat(160),
        "// doc \0\n".repeat(160),
        "// doc \rint x;\n".repeat(160),
    ] {
        let expected = parse(source.as_bytes(), "cpp", deadline);
        let actual = native_tree(None, "input.hpp", "cpp", &source, deadline);
        assert_eq!(expected.is_ok(), actual.is_ok());
        if let Ok((parsed, count)) = actual {
            assert_eq!(count, 0);
            assert_eq!(
                parsed.tree.root_node().to_sexp(),
                expected.unwrap().root_node().to_sexp()
            );
        }
    }
    for broken in [
        format!("void bad( {{\n{comments}"),
        format!("/*\n{comments}// */ void bad( {{\n{comments}*/\n"),
    ] {
        assert!(parse(broken.as_bytes(), "cpp", deadline).is_err());
        assert!(native_tree(None, "input.hpp", "cpp", &broken, deadline).is_err());
    }
    assert!(native_tree(None, "input.hpp", "cpp", &comments, Instant::now()).is_err());
    let over_budget = selected(
        None,
        "//\n".repeat(MAX_NODES).as_bytes(),
        &[1],
        "cpp-use-nullptr",
    );
    assert!(format!("{:#}", over_budget.unwrap_err()).contains("200000 nodes"));
}
