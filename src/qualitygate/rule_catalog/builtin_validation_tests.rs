use super::*;
use serde_json::{Value, json};

fn setting(parameters: Value) -> RuleSetting {
    serde_json::from_value(json!({"enabled":true,"parameters":parameters})).unwrap()
}

#[test]
fn artifact_hygiene_requires_bounded_parameters_and_an_enabled_detector() {
    for candidate in [
        json!({}),
        json!({"scan_content": false, "binary_extensions": []}),
        json!({"scan_content": 1}),
        json!({"binary_extensions": "so"}),
        json!({"binary_extensions": [true]}),
        json!({"binary_extensions": ["so"]}),
        json!({"binary_extensions": [".so.1"]}),
        json!({"binary_extensions": [".So", ".sO"]}),
        json!({"binary_extensions": [format!(".{}", "a".repeat(32))]}),
        json!({"binary_extensions": vec![".so"; 129]}),
        json!({"max_added_bytes": 0}),
        json!({"max_added_bytes": 8 * 1024 * 1024 + 1}),
        json!({"scan_content": true, "allow_paths": vec!["foo/*"; 257]}),
        json!({"scan_content": true, "allow_paths": ["/fixtures/**"]}),
        json!({"scan_content": true, "allow_paths": ["a/../fixtures/**"]}),
        json!({"scan_content": true, "allow_paths": ["fixtures/["]}),
        json!({"scan_content": true, "allow_paths": ["a".repeat(1025)]}),
        json!({"scan_content": true, "languages": ["rust"]}),
    ] {
        assert!(
            validate(
                "no-committed-binaries",
                "artifact-hygiene",
                &[],
                &setting(candidate.clone())
            )
            .is_err(),
            "{candidate}"
        );
    }

    let candidate = setting(json!({
        "binary_extensions": [".SO", ".PyC"],
        "max_added_bytes": 8 * 1024 * 1024,
        "allow_paths": ["fixtures/*", "testdata/**"],
        "scan_content": true,
    }));
    let parameters = ArtifactHygieneParameters::from_parameters(&candidate.parameters).unwrap();
    assert_eq!(
        parameters.binary_extensions,
        [".pyc".into(), ".so".into()].into()
    );
    assert_eq!(parameters.max_added_bytes, Some(8 * 1024 * 1024));
    assert!(parameters.scan_content);
    assert!(parameters.allow_paths.is_match("fixtures/sample.png"));
    assert!(
        !parameters
            .allow_paths
            .is_match("fixtures/nested/sample.png")
    );
    assert!(
        parameters
            .allow_paths
            .is_match("testdata/nested/sample.png")
    );

    for candidate in [
        json!({"binary_extensions": [".so"]}),
        json!({"scan_content": true, "binary_extensions": []}),
        json!({"max_added_bytes": 1}),
    ] {
        assert!(
            validate(
                "no-committed-binaries",
                "artifact-hygiene",
                &[],
                &setting(candidate)
            )
            .is_ok()
        );
    }
}

#[test]
fn malformed_parameter_values_cannot_silently_weaken_builtin_checks() {
    for (implementation, key, values) in [
        (
            "commit-message",
            "pattern",
            vec![json!(""), json!("x".repeat(513)), json!("["), json!(4)],
        ),
        (
            "test-naming",
            "patterns",
            vec![json!([]), json!({"rust":true}), json!({"rust":"["})],
        ),
        (
            "test-naming",
            "paths",
            vec![json!("src"), json!([1]), json!([""]), json!(["["])],
        ),
        (
            "comment-language",
            "exempt_patterns",
            vec![json!(["["]), json!([false])],
        ),
        (
            "test-naming",
            "languages",
            vec![json!(["unknown"]), json!([1])],
        ),
        (
            "diff-size",
            "max_added_lines",
            vec![json!(0), json!(-1), json!(1.5)],
        ),
        (
            "parameterized-tests",
            "minimum_similar",
            vec![json!(1), json!(false)],
        ),
        (
            "comment-language",
            "language",
            vec![json!("unknown"), json!(null)],
        ),
        (
            "ai-code-traceability",
            "provenance_scope",
            vec![json!("unknown"), json!(null)],
        ),
        (
            "ai-code-traceability",
            "marker",
            vec![
                json!({"type":"unsupported","name":"Marker"}),
                json!({"type":"comment","name":" "}),
                json!({"type":"comment","name":"Marker","fields":["bad field"]}),
            ],
        ),
        (
            "test-annotation-dependency",
            "annotation",
            vec![
                json!(""),
                json!("1Test"),
                json!("a.b"),
                json!("x".repeat(129)),
                json!(true),
            ],
        ),
        (
            "test-annotation-dependency",
            "group",
            vec![
                json!(""),
                json!("group/invalid"),
                json!("x".repeat(129)),
                json!(false),
            ],
        ),
    ] {
        for value in values {
            let mut parameters = json!({});
            parameters[key] = value.clone();
            assert!(
                validate(implementation, implementation, &[], &setting(parameters)).is_err(),
                "{implementation}.{key}={value}"
            );
        }
    }
    assert!(
        validate(
            "x",
            "line-ending",
            &[],
            &setting(json!({"misspelled":true}))
        )
        .is_err()
    );
    assert!(validate("x", "unknown", &[], &setting(json!({}))).is_err());
    for (implementation, parameters) in [
        ("commit-message", json!({"pattern":"^fix:"})),
        (
            "test-naming",
            json!({"patterns":{"rust":"^test_"},"paths":["src/**"],"languages":["rust"]}),
        ),
        (
            "comment-language",
            json!({"language":"bilingual","exempt_patterns":["license"]}),
        ),
        (
            "ai-code-traceability",
            json!({"provenance_scope":"ai_only","marker":{"type":"comment","name":"Generated","fields":["author"]}}),
        ),
        ("parameterized-tests", json!({"minimum_similar":2})),
    ] {
        validate(implementation, implementation, &[], &setting(parameters)).unwrap();
    }
}

#[test]
fn regex_maps_require_bounded_distinct_patterns_and_supported_languages() {
    for value in [
        json!({}),
        json!([]),
        json!({"ruby":["x"]}),
        json!({"rust":"x"}),
        json!({"rust":[]}),
        json!({"rust":[1]}),
        json!({"rust":[""]}),
        json!({"rust":["x","x"]}),
        json!({"rust":["["]}),
        json!({"rust":["x".repeat(513)]}),
        json!({"rust":vec!["x";33]}),
    ] {
        assert!(
            pattern_map("prohibited_patterns", &value, true).is_err(),
            "{value}"
        );
    }
    let entries: serde_json::Map<String, Value> = (0..33)
        .map(|i| (format!("lang{i}"), json!(["x"])))
        .collect();
    assert!(pattern_map("prohibited_patterns", &Value::Object(entries), true).is_err());
    assert!(pattern_map("forbidden_imports", &json!({"cpp":["x"]}), false).is_err());
    pattern_map(
        "prohibited_patterns",
        &json!({"c":["x"],"cpp":["y"],"all":["z"]}),
        true,
    )
    .unwrap();
}

#[test]
fn language_specific_rules_refuse_scope_changes_and_missing_required_contracts() {
    for (builtin, language) in [
        ("shell-fixture", "shell"),
        ("rust-fixture", "rust"),
        ("ts-fixture", "typescript"),
        ("go-fixture", "go"),
        ("py-fixture", "python"),
        ("cpp-fixture", "cpp"),
        ("java-fixture", "java"),
    ] {
        let mut parameters =
            json!({"languages":[language],"prohibited_patterns":{language:["forbidden"]}});
        validate(
            builtin,
            "source-pattern",
            &[language.into()],
            &setting(parameters.clone()),
        )
        .unwrap();
        parameters["languages"] = json!(["rust", "java"]);
        assert!(
            validate(
                builtin,
                "source-pattern",
                &[language.into()],
                &setting(parameters.clone())
            )
            .is_err()
        );
        parameters["languages"] = json!([language]);
        parameters["prohibited_patterns"] = json!({"all":["forbidden"]});
        assert!(
            validate(
                builtin,
                "source-pattern",
                &[language.into()],
                &setting(parameters)
            )
            .is_err()
        );
    }
    let both = json!({"languages":["c","cpp"],"prohibited_patterns":{"c":["x"],"cpp":["x"]}});
    let c_languages = ["c".into(), "cpp".into()];
    validate(
        "c-fixture",
        "source-pattern",
        &c_languages,
        &setting(both.clone()),
    )
    .unwrap();
    for (key, value) in [
        ("languages", json!(["c"])),
        ("prohibited_patterns", json!({"c":["x"]})),
    ] {
        let mut changed = both.clone();
        changed[key] = value;
        assert!(
            validate(
                "c-fixture",
                "source-pattern",
                &c_languages,
                &setting(changed)
            )
            .is_err()
        );
    }
    for implementation in [
        "test-naming-strict",
        "test-annotation-dependency",
        "file-pattern",
        "native-syntax",
        "language-syntax",
        "shell-shebang",
        "shell-commented-code",
    ] {
        assert!(
            validate(
                implementation,
                implementation,
                &["java".into()],
                &setting(json!({"languages":["rust"]}))
            )
            .is_err()
        );
    }
    assert!(
        validate_with_scope(
            "python-test-naming",
            "test-naming",
            &["python".into()],
            Some(LanguageScope::Fixed),
            &setting(json!({"languages":["java"]}))
        )
        .is_err()
    );
    assert!(
        validate_with_scope(
            "security-sensitive-api",
            "source-pattern",
            &["java".into()],
            Some(LanguageScope::Subset),
            &setting(json!({"languages":["rust"],"prohibited_patterns":{"all":["x"]}}))
        )
        .is_err()
    );
    assert!(
        validate_with_scope(
            "security-sensitive-api",
            "source-pattern",
            &["java".into()],
            Some(LanguageScope::Subset),
            &setting(json!({"languages":["java"],"prohibited_patterns":{"rust":["x"]}}))
        )
        .is_err()
    );
    for (builtin, implementation, parameters) in [
        (
            "no-test-sleep",
            "source-pattern",
            json!({"prohibited_patterns":{"all":["sleep"]}}),
        ),
        ("source-pattern", "source-pattern", json!({})),
        ("import-boundary", "import-boundary", json!({})),
        (
            "test-annotation-dependency",
            "test-annotation-dependency",
            json!({"languages":["java"]}),
        ),
        ("java-files", "file-pattern", json!({"languages":["java"]})),
    ] {
        assert!(
            validate(
                builtin,
                implementation,
                &["java".into()],
                &setting(parameters)
            )
            .is_err()
        );
    }
}

#[test]
fn fixed_language_scopes_and_rule_specific_parameters_are_not_interchangeable() {
    let python = &["python".to_owned()];
    let scope = setting(json!({"languages": ["python"]}));
    for id in ["no-print", "no-os-path", "no-bare-except"] {
        validate(id, "file-syntax", python, &scope).unwrap();
        assert!(validate(id, "file-syntax", &[], &scope).is_err());
    }
    assert!(validate("unregistered", "file-syntax", python, &scope).is_err());
    for params in [json!({"languages":[]}), json!({"languages":[],"paths":[]})] {
        let error = validate("no-test-sleep", "file-syntax", &[], &setting(params)).unwrap_err();
        assert!(error.to_string().contains("test path glob"));
    }
    validate(
        "no-test-sleep",
        "file-syntax",
        &[],
        &setting(json!({"languages":[],"paths":["tests/**"]})),
    )
    .unwrap();
    let native = &["c".to_owned(), "cpp".to_owned()];
    for (id, key) in [
        ("c-shared-struct-layout", "shared_structs"),
        ("c-protocol-case-sensitive", "protocol_fields"),
    ] {
        let candidate = |extra: Value| {
            let mut rule = setting(json!({"languages":native}));
            if !extra.is_null() {
                rule.parameters.insert(key.to_owned(), extra);
            }
            validate(id, "language-syntax", native, &rule)
        };
        assert!(
            candidate(Value::Null)
                .unwrap_err()
                .to_string()
                .contains(key)
        );
        assert!(candidate(json!(["bad.name"])).is_err());
        assert!(candidate(json!(["A", "A"])).is_err());
        candidate(json!(["A", "B"])).unwrap();
        let bad = setting(json!({"languages":["python"],key:["A"]}));
        assert!(validate("py-unsafe-tar-extractall", "language-syntax", python, &bad).is_err());
    }
}

#[test]
fn invalid_builtin_settings_report_the_first_actionable_problem_in_order() {
    for (id, implementation, parameters, expected) in [
        (
            "no-print",
            "file-syntax",
            json!({"languages": 0}),
            r#"no-print requires languages: ["python"]"#,
        ),
        (
            "c-shared-struct-layout",
            "language-syntax",
            json!({"languages": 0}),
            "c-shared-struct-layout requires shared_structs when enabled",
        ),
        (
            "fixture",
            "source-pattern",
            json!({"languages": 0, "unknown": true}),
            "languages must be an array",
        ),
        (
            "fixture",
            "source-pattern",
            json!({"languages": ["rust"]}),
            "source-pattern requires prohibited_patterns",
        ),
        (
            "fixture",
            "file-pattern",
            json!({"languages": ["rust"]}),
            r#"fixture requires languages: ["java"]"#,
        ),
        (
            "fixture",
            "file-pattern",
            json!({"languages": ["java"]}),
            "file-pattern requires pattern",
        ),
    ] {
        let error =
            validate(id, implementation, &["java".into()], &setting(parameters)).unwrap_err();
        assert_eq!(error.to_string(), expected, "{id} ({implementation})");
    }
}
