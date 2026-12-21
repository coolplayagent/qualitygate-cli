use super::*;

#[test]
fn either_changed_endpoint_can_introduce_a_finding_but_an_unrelated_edit_cannot() {
    let source = "void f(){\n p=alloc(n);\n use(p->field);\n log();\n}\n";
    let cache = syntax::Cache::default();
    for (edit, related) in [(2, Some(3)), (3, Some(2)), (4, None)] {
        let mut input = snapshot("a.c", None, source);
        input.changes.get_mut("a.c").unwrap().added_lines = [edit].into();
        let r = run(ALLOC, &setting(ALLOC), &input, Some(&cache));
        assert_eq!(r.diagnostics.len(), usize::from(related.is_some()));
        if let Some(line) = related {
            let d = &r.diagnostics[0];
            assert_eq!(d.range.as_ref().unwrap().start_line, edit);
            assert_eq!(d.evidence["related_line"], line);
        }
    }
}

#[test]
fn incomplete_inputs_missing_policy_and_deadlines_never_look_like_clean_code() {
    let s = setting(LAYOUT);
    let previous = "struct Shared { int a; };";
    let mut input = snapshot("test.h", Some(previous), "struct Shared { int b; };");
    for (name, value) in [
        ("languages", json!(["java"])),
        ("shared_structs", json!([])),
        ("shared_structs", json!(["bad name"])),
        ("paths", json!("path")),
        ("paths", json!(["["])),
        ("paths", json!([4])),
    ] {
        let mut invalid = s.clone();
        invalid.parameters.insert(name.to_owned(), value);
        assert!(run(LAYOUT, &invalid, &input, None).verdict.is_none());
    }
    let mut invalid = s.clone();
    invalid.parameters.remove("shared_structs");
    assert!(run(LAYOUT, &invalid, &input, None).verdict.is_none());
    let mut result = BuiltinResult::new(CheckResult::pending(LAYOUT, false, Severity::Warning));
    result.expire_deadline();
    assert!(evaluate(&mut result, &s, &input, None, None).is_err());
    input.base_files.clear();
    assert!(run(LAYOUT, &s, &input, None).verdict.is_none());
    input.files.clear();
    assert!(run(LAYOUT, &s, &input, None).verdict.is_none());
    for (before, after) in [
        ("struct Shared {", previous),
        (previous, "struct Shared {"),
        (
            previous,
            "struct Shared {\n#ifdef ONE\n int x;\n#endif\n int a;\n};",
        ),
        (previous, "struct Shared {int x;}; struct Shared {int a;};"),
    ] {
        let input = snapshot("test.h", Some(before), after);
        let r = run(LAYOUT, &s, &input, None);
        assert!(r.verdict.is_none(), "{before} -> {after}");
        assert!(r.diagnostics.is_empty());
    }
    let bad = snapshot("a.c", None, "void f(");
    assert!(run(ALLOC, &setting(ALLOC), &bad, None).verdict.is_none());
    assert!(
        run("c-unknown", &setting(ALLOC), &bad, None)
            .verdict
            .is_none()
    );
    check(ALLOC, "notes.txt", None, "void f(){p=alloc(n); *p=1;}", 0);
}

#[test]
fn format_and_layout_observations_identify_the_first_conflict() {
    let format = check(
        TYPE,
        "a.cc",
        None,
        r#"void f(){int *p; printf("%d %s",42,p);}"#,
        1,
    );
    let evidence = &format.diagnostics[0].evidence;
    assert_eq!(evidence["argument_index"], 2);
    assert_eq!(evidence["expected_type"], "char pointer");
    assert_eq!(evidence["observed_type"], "pointer");
    let count = check(COUNT, "a.c", None, r#"void f(){printf("%*.*s", n);}"#, 1);
    assert_eq!(count.diagnostics[0].evidence["expected_arguments"], 3);
    assert_eq!(count.diagnostics[0].evidence["supplied_arguments"], 1);
    let old = "struct Shared { int a; int b; };";
    for (now, expected) in [
        ("struct Shared {int a; int more; int b;};", "inserted_field"),
        ("struct Shared {int a;};", "removed_field"),
        ("struct Shared {int b; int a;};", "reordered_fields"),
        ("struct Shared {long a; int b;};", "type_spelling_change"),
        ("struct Shared {int c; int b;};", "field_change"),
        ("struct Shared {int a:2; int b;};", "bit_field_change"),
        ("struct Other {int a; int b;};", "removed_record"),
    ] {
        let result = check(LAYOUT, "a.h", Some(old), now, 1);
        let d = &result.diagnostics[0];
        assert_eq!(d.evidence["change_kind"], expected);
        assert_eq!(d.evidence["symbol"], "Shared");
    }
    let mut cfg = setting(LAYOUT);
    cfg.parameters
        .insert("shared_structs".into(), json!(["Shared", "Private"]));
    let changes = snapshot(
        "a.h",
        Some("struct Shared { int a; }; struct Private { int a; };"),
        "int other;",
    );
    let result = run(LAYOUT, &cfg, &changes, None);
    assert_eq!(result.diagnostics.len(), 2);
    assert_ne!(
        result.diagnostics[0].fingerprint,
        result.diagnostics[1].fingerprint
    );
    let excessive = snapshot(
        "a.c",
        None,
        &format!("void f(){{printf(\"{}\");}}", "%d".repeat(16_385)),
    );
    let result = run(COUNT, &setting(COUNT), &excessive, None);
    assert!(result.verdict.is_none());
    assert!(result.execution.reason.unwrap().contains("16384"));
}

#[test]
fn target_dependent_widths_keep_evidence_without_guessing_the_platform() {
    for (format, expected) in [
        ("%lld", "long long"),
        ("%zd", "ssize_t"),
        ("%zu", "size_t"),
        ("%td", "ptrdiff_t"),
        ("%tu", "unsigned ptrdiff_t"),
        ("%jd", "intmax_t"),
        ("%ju", "uintmax_t"),
    ] {
        let source = format!("void f() {{ printf(\"{format}\", \"word\"); }}");
        let result = check(TYPE, "width.c", None, &source, 1);
        assert_eq!(result.diagnostics[0].evidence["expected_type"], expected);
    }
    statements(
        TYPE,
        &[
            ("long long n; printf(\"%lld\",n);", 0),
            ("Widget *p; printf(\"%s\",p);", 0),
            ("Word w; printf(\"%d\",w);", 0),
            ("printf(\"%d\",0xFFFFFFFF);", 0),
            ("printf(\"%d\",999999999999999);", 0),
            ("printf(L\"%d\", \"word\");", 0),
            ("long n; {int n; printf(\"%d\",n);} printf(\"%d\",n);", 1),
            ("{long n;} {int n; printf(\"%d\",n);}", 0),
        ],
    );
}

#[test]
fn batch_layout_diffs_keep_baseline_and_head_paired() {
    let old = "struct Shared { int a; int b; };";
    let added = "struct Shared { int a; int b; int c; };";
    let changed = "struct Shared { int a; int c; int b; };";
    let mut input = snapshot("skip.h", Some(old), added);
    for i in (0..20).rev() {
        let pair = snapshot(&format!("s{i:02}.hpp"), Some(old), changed);
        input.files.extend(pair.files);
        input.base_files.extend(pair.base_files);
    }
    input.changes = compare_files(&input.base_files, &input.files);
    let result = run(LAYOUT, &setting(LAYOUT), &input, None);
    assert_eq!(result.verdict, Some(Verdict::Fail));
    assert_eq!(result.diagnostics.len(), 20);
    for (i, d) in result.diagnostics.iter().enumerate() {
        let path = format!("s{i:02}.hpp");
        assert_eq!(d.file.as_ref(), Some(&path));
        assert_eq!(d.evidence["baseline_path"], path);
    }
}

#[test]
fn layout_distinguishes_type_aliases_bit_widths_and_instance_storage() {
    for (before, after, kind) in [
        (
            "uint32_t flags:20;",
            "__u32 flags:20;",
            "type_spelling_change",
        ),
        (
            "volatile uint8_t status;",
            "volatile __u8 status;",
            "type_spelling_change",
        ),
        ("long long x;", "int x;", "type_spelling_change"),
        ("uint32_t flags:20;", "__u32 flags:19;", "bit_field_change"),
        ("int n;", "void (*callback)(int); int n;", "inserted_field"),
    ] {
        let result = check(
            LAYOUT,
            "a.hpp",
            Some(&format!("struct Shared {{ {before} }};")),
            &format!("struct Shared {{ {after} }};"),
            1,
        );
        assert_eq!(result.diagnostics[0].evidence["change_kind"], kind);
    }
    check(
        LAYOUT,
        "a.hpp",
        Some("struct Shared { int n; };"),
        "struct Shared { static int count; void flush(); int n; };",
        0,
    );
    check(
        PARTIAL,
        "a.cc",
        None,
        "struct Item { static int count; void flush(); int n; }; void f(){Item *p = array_push(a); p->n = 1;}",
        0,
    );
}

#[test]
fn failed_native_syntax_identifies_the_first_bad_location_without_source_text() {
    let macro_source = "#define BYTES \\\n  (/* n */ 2 + /* m */ 3)\nint b;\n";
    let directive = snapshot("directive.c", None, macro_source);
    let broken = run(COUNT, &setting(COUNT), &directive, None);
    assert!(broken.verdict.is_none());
    assert!(
        broken
            .execution
            .reason
            .unwrap()
            .contains("directive.c:1:1 (")
    );
    for path in ["broken.c", "broken.cc"] {
        let is_c = path.ends_with(".c");
        // The grammars recover a missing semicolon at different tokens.
        // Verify their exact parser locations, not an inferred repair line.
        for (source, location) in [
            (
                "void f(){\n  int n = ;\n  char *s = \"private\";\n}\n",
                if is_c { "2:10" } else { "2:9" },
            ),
            (
                "void f(){\n  call(\"private\")\n}\n",
                if is_c { "2:18" } else { "3:2" },
            ),
            ("void f(){\n  ???;\n  return;\n}\n", "2:3"),
        ] {
            let input = snapshot(path, None, source);
            let cache = syntax::Cache::default();
            for rule in [ALLOC, COUNT] {
                let broken = run(rule, &setting(rule), &input, Some(&cache));
                assert!(broken.verdict.is_none());
                assert!(broken.diagnostics.is_empty());
                let error = broken.execution.reason.unwrap();
                assert!(error.contains(&format!("{path}:{location} (")), "{error}");
                assert!(error.contains("one-based byte column"));
                assert!(!error.contains("private"));
            }
        }
    }
}
