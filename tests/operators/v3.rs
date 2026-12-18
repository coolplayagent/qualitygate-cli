use super::*;

#[cfg(unix)]
#[path = "portable.rs"]
mod portable;

fn rule(expression: Value) -> Value {
    let mut value = candidate(expression);
    value["schema_version"] = json!(3);
    value["language"] = json!([]);
    value["requires_capabilities"] = json!(["files"]);
    value["when"] = json!({"entity":"file","change":"any"});
    value["applies_to"] = json!({"paths":["src/**/*.rs"]});
    value["sources"] = json!({"tests":{"when":{"entity":"file","change":"all"},"applies_to":{"paths":["tests/**/*.rs"]},"requires_capabilities":["files"]}});
    value
}
fn correspondence() -> Value {
    let expected = json!({"op":"map","input":{"op":"entities"},"as":"source","body":{"op":"replace","value":{"op":"replace","value":{"op":"field","name":"path","of":{"op":"var","name":"source"}},"from":"src/","to":"tests/"},"from":".rs","to":"_test.rs"}});
    json!({"op":"subset","left":{"op":"distinct","input":expected},"right":{"op":"map","input":{"op":"source","name":"tests"},"as":"test","body":{"op":"field","name":"path"}}})
}
fn install(root: &Path, value: &Value) {
    std::fs::write(
        root.join("qualitygate/rules/test-contract.yaml"),
        serde_norway::to_string(value).unwrap(),
    )
    .unwrap();
    reviews::record(root).unwrap();
}
#[test]
fn v3_multisource_rules_include_unchanged_tests_and_bind_selected_snapshots() {
    let dir = setup();
    let root = dir.path();
    std::fs::create_dir(root.join("tests")).unwrap();
    std::fs::write(root.join("src/a.rs"), "fn a() {}\n").unwrap();
    std::fs::write(root.join("tests/a_test.rs"), "#[test] fn test_a() {}\n").unwrap();
    install(root, &rule(correspondence()));
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "baseline"]);
    std::fs::write(root.join("src/a.rs"), "fn a() { }\n").unwrap();
    let pass = check(root, 0);
    let expression = &pass["checks"][0]["metadata"]["expression"];
    assert_eq!(expression["sources"]["tests"], 1);
    assert_eq!(expression["sources"]["entities"], 1);
    let scoped = report(
        &cli(root, &["check", "--path", "src", "--format", "json"]),
        0,
    );
    assert_eq!(
        scoped["checks"][0]["metadata"]["expression"]["sources"]["tests"],
        1
    );
    git(root, &["add", "src/a.rs"]);
    let staged = report(&cli(root, &["check", "--staged", "--format", "json"]), 0);
    std::fs::remove_file(root.join("tests/a_test.rs")).unwrap();
    report(&cli(root, &["check", "--staged", "--format", "json"]), 0);
    let failed = check(root, 1);
    assert_ne!(
        staged["snapshot"]["content_digest"],
        failed["snapshot"]["content_digest"]
    );
    assert_eq!(
        failed["checks"][0]["metadata"]["expression"]["sources"]["tests"],
        0
    );
    std::fs::create_dir_all(root.join("src/sub")).unwrap();
    std::fs::write(root.join("src/sub/a.rs"), "fn a() {}\n").unwrap();
    std::fs::write(root.join("tests/a_test.rs"), "#[test] fn test_a() {}\n").unwrap();
    check(root, 1); // Same basename in another directory is not a corresponding test.
    std::fs::create_dir(root.join("tests/sub")).unwrap();
    std::fs::write(root.join("tests/sub/a_test.rs"), "#[test] fn test_a() {}\n").unwrap();
    check(root, 0);
    std::fs::rename(root.join("src/sub/a.rs"), root.join("src/sub/b.rs")).unwrap();
    check(root, 1);
    std::fs::rename(
        root.join("tests/sub/a_test.rs"),
        root.join("tests/sub/b_test.rs"),
    )
    .unwrap();
    check(root, 0);
    std::fs::write(root.join("AGENTS.md"), "# Tests\nChanged requirement\n").unwrap();
    check(root, 2);
}

#[test]
fn v3_file_correspondence_scales_without_relaxing_shared_budgets() {
    let dir = setup();
    let root = dir.path();
    std::fs::create_dir(root.join("tests")).unwrap();
    install(root, &rule(correspondence()));
    for index in 0..1000 {
        std::fs::write(root.join(format!("src/f{index}.rs")), "fn f() {}\n").unwrap();
        std::fs::write(
            root.join(format!("tests/f{index}_test.rs")),
            "#[test] fn test_f() {}\n",
        )
        .unwrap();
    }
    let passed = check(root, 0);
    let expression = &passed["checks"][0]["metadata"]["expression"];
    assert_eq!(expression["sources"]["entities"], 1000);
    assert_eq!(expression["sources"]["tests"], 1000);
    assert!(expression["operations"].as_u64().unwrap() < 100_000);
    assert!(expression["scanned_bytes"].as_u64().unwrap() < 32 * 1024 * 1024);
    assert!(expression["materialized_bytes"].as_u64().unwrap() < 32 * 1024 * 1024);

    std::fs::remove_file(root.join("tests/f999_test.rs")).unwrap();
    let failed = check(root, 1);
    assert_eq!(failed["gate"]["complete"], true);
    assert_eq!(
        failed["checks"][0]["metadata"]["expression"]["passed"],
        false
    );
    assert_eq!(
        failed["checks"][0]["metadata"]["expression"]["sources"]["tests"],
        999
    );
    std::fs::write(root.join("tests/f999_test.rs"), "#[test] fn test_f() {}\n").unwrap();
    check(root, 0);
}
#[test]
fn v3_authoring_schemas_and_mixed_packages_preserve_legacy_protocols() {
    let dir = setup();
    let root = dir.path();
    let value = rule(correspondence());
    let schema = report(&cli(root, &["schema", "operator-rule-v3"]), 0);
    assert_eq!(
        schema,
        serde_json::from_str::<Value>(include_str!(
            "../../skills/qualitygate-cli/references/schemas/operator-rule-v3.schema.json"
        ))
        .unwrap()
    );
    assert!(
        jsonschema::draft202012::new(&schema)
            .unwrap()
            .is_valid(&value)
    );
    write_candidate(root, &value);
    let validation = report(
        &cli(
            root,
            &["rules", "validate", "candidate.yaml", "--format", "json"],
        ),
        0,
    );
    assert_eq!(
        validation["files"][0]["schema_id"],
        "urn:qualitygate:project-rule:3"
    );
    let mut new = value.clone();
    new["id"] = json!("correspondence");
    write_candidate(root, &new);
    let generated = report(
        &cli(
            root,
            &[
                "rules",
                "generate",
                "--input",
                "candidate.yaml",
                "--format",
                "json",
            ],
        ),
        0,
    );
    assert_eq!(generated["schema_id"], "urn:qualitygate:project-rule:3");
    let mixed = report(
        &cli(
            root,
            &["rules", "validate", "qualitygate/rules", "--format", "json"],
        ),
        0,
    );
    assert_eq!(mixed["files"].as_array().unwrap().len(), 2);
    let family = report(&cli(root, &["schema", "project-rule-family"]), 0);
    assert_eq!(
        mixed["schema_digest"],
        qualitygate::snapshot::digest(&serde_json::to_vec(&family).unwrap())
    );
    for version in [1, 2] {
        let mut invalid = value.clone();
        invalid["schema_version"] = json!(version);
        write_candidate(root, &invalid);
        report(
            &cli(
                root,
                &["rules", "validate", "candidate.yaml", "--format", "json"],
            ),
            1,
        );
    }
    for (pointer, bad) in [
        ("/sources/tests/when/entity", json!("test_method")),
        ("/sources/tests/requires_capabilities", json!([])),
        ("/expression/left/input/as", json!("bad name")),
    ] {
        let mut invalid = value.clone();
        *invalid.pointer_mut(pointer).unwrap() = bad;
        write_candidate(root, &invalid);
        report(
            &cli(
                root,
                &["rules", "validate", "candidate.yaml", "--format", "json"],
            ),
            1,
        );
    }
    let capabilities = report(&cli(root, &["capabilities", "--format", "json"]), 0);
    assert!(
        capabilities["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("rules.operators.v3"))
    );
}
#[test]
fn v3_unused_sources_require_complete_parsing_and_project_evidence() {
    let dir = setup();
    let root = dir.path();
    let mut value = rule(json!({"op":"bool","value":true}));
    value["sources"]["syntax"] = json!({"language":["rust"],"when":{"entity":"test_method"},"requires_capabilities":["test_methods"],"applies_to":{"paths":["src/**"]}});
    install(root, &value);
    std::fs::write(root.join("src/a.rs"), "#[test] fn broken( {\n").unwrap();
    let incomplete = check(root, 2);
    assert!(incomplete["checks"][0]["verdict"].is_null());
    std::fs::write(root.join("src/a.rs"), "#[test] fn test_a() {}\n").unwrap();
    check(root, 0);
    value["sources"]["syntax"]["requires_capabilities"] =
        json!(["test_methods", "dependency_resolution"]);
    install(root, &value);
    assert!(check(root, 2).to_string().contains("dependency_resolution"));
}
#[test]
fn v3_exhaustion_preserves_fixed_violations_and_policy_changes_need_new_review() {
    let dir = setup();
    let root = dir.path();
    let nested = json!({"op":"all","input":{"op":"entities"},"predicate":{"op":"all","input":{"op":"entities"},"predicate":{"op":"bool","value":true}}});
    let mut value = rule(nested);
    value["then"] = json!({"min_count":400});
    install(root, &value);
    for index in 0..300 {
        std::fs::write(root.join(format!("src/f{index}.rs")), "fn f() {}\n").unwrap();
    }
    let incomplete = check(root, 2);
    let result = &incomplete["checks"][0];
    assert!(
        result["execution"]["reason"]
            .as_str()
            .unwrap()
            .contains("operations")
    );
    assert_eq!(
        result["diagnostics"][0]["evidence"]["assertion"],
        "min_count"
    );
    value["expression"] = json!({"op":"bool","value":true});
    value["then"] = json!({});
    std::fs::write(
        root.join("qualitygate/rules/test-contract.yaml"),
        serde_norway::to_string(&value).unwrap(),
    )
    .unwrap();
    check(root, 2);
    reviews::record(root).unwrap();
    check(root, 0);
}

#[test]
fn packaged_correspondence_example_is_source_bound_and_executable() {
    let dir = fixture();
    let root = dir.path();
    let document = "skills/qualitygate-cli/references/operators-v3.md";
    std::fs::create_dir_all(root.join("skills/qualitygate-cli/references")).unwrap();
    std::fs::write(
        root.join(document),
        include_str!("../../skills/qualitygate-cli/references/operators-v3.md"),
    )
    .unwrap();
    std::fs::write(
        root.join(".gitattributes"),
        include_str!("../../.gitattributes"),
    )
    .unwrap();
    // Reproduce Windows-style checkout conversion on every platform. The
    // packaged source hash remains a byte-exact contract, including line endings.
    git(root, &["config", "core.autocrlf", "true"]);
    git(root, &["add", ".gitattributes", document]);
    std::fs::remove_file(root.join(document)).unwrap();
    git(root, &["checkout", "--", document]);
    assert_eq!(
        std::fs::read(root.join(document)).unwrap(),
        include_bytes!("../../skills/qualitygate-cli/references/operators-v3.md")
    );
    let example =
        include_str!("../../skills/qualitygate-cli/references/examples/operators-v3.yaml");
    std::fs::write(root.join("candidate.yaml"), example).unwrap();
    let value: Value = serde_norway::from_str(example).unwrap();
    let bound = report(
        &cli(
            root,
            &[
                "rules",
                "source",
                "--document",
                document,
                "--section",
                "File correspondence",
                "--format",
                "json",
            ],
        ),
        0,
    );
    assert_eq!(value["source"], bound["source"]);
    report(
        &cli(
            root,
            &["rules", "validate", "candidate.yaml", "--format", "json"],
        ),
        0,
    );
    report(
        &cli(
            root,
            &[
                "rules",
                "generate",
                "--input",
                "candidate.yaml",
                "--format",
                "json",
            ],
        ),
        0,
    );
    std::fs::write(root.join("qualitygate.yaml"), "schema_version: 1\nrulesets: []\ncustom_rules: qualitygate/rules\nrules: {source-test-correspondence: {}}\n").unwrap();
    reviews::record(root).unwrap();
    std::fs::create_dir_all(root.join("src/nested")).unwrap();
    std::fs::write(root.join("src/nested/widget.rs"), "fn widget() {}\n").unwrap();
    check(root, 1);
    std::fs::create_dir_all(root.join("tests/nested")).unwrap();
    std::fs::write(
        root.join("tests/nested/widget_test.rs"),
        "#[test] fn widget_test() {}\n",
    )
    .unwrap();
    check(root, 0);
    std::fs::create_dir_all(root.join("src/nested/src")).unwrap();
    std::fs::write(
        root.join("src/nested/src/types.rs.backup.rs"),
        "fn types() {}",
    )
    .unwrap();
    let missing = check(root, 1);
    assert_eq!(
        missing["checks"][0]["metadata"]["expression"]["missing_items"]["samples"][0]["expected_path"],
        "tests/nested/src/types.rs.backup_test.rs"
    );
    std::fs::create_dir_all(root.join("tests/nested/src")).unwrap();
    std::fs::write(
        root.join("tests/nested/src/types.rs.backup_test.rs"),
        "#[test] fn types_test() {}",
    )
    .unwrap();
    check(root, 0);
}

#[test]
fn v3_acquisition_exhaustion_keeps_prior_violations_and_never_claims_complete_inputs() {
    let dir = setup();
    let root = dir.path();
    let mut value = rule(json!({"op":"bool","value":true}));
    value["sources"] = json!({});
    for index in 0..16 {
        value["sources"][format!("source{index}")] = json!({
            "when":{"entity":"file","change":"all"},
            "applies_to":{"paths":["src/**/*.rs"]},
            "requires_capabilities":["files"]
        });
    }
    value["then"] = json!({"min_count":2});
    install(root, &value);
    std::fs::write(root.join("src/a.rs"), vec![b'a'; 2 * 1024 * 1024]).unwrap();
    let incomplete = check(root, 2);
    let result = &incomplete["checks"][0];
    assert_eq!(incomplete["gate"]["complete"], false);
    assert!(
        result["execution"]["reason"]
            .as_str()
            .unwrap()
            .contains("32 MiB facts")
    );
    assert_eq!(
        result["diagnostics"][0]["evidence"]["assertion"],
        "min_count"
    );
    assert!(result["metadata"].get("expression_inputs").is_none());
    // Every source is still visited when the root expression is a constant.
    value["sources"] = json!({});
    value["then"] = json!({});
    install(root, &value);
    check(root, 0);
}

fn anchored_comparison(version: u32, operation: &str) -> Value {
    let mut expression = correspondence();
    expression["left"]["input"]["body"]["op"] = json!("replace_suffix");
    expression["left"]["input"]["body"]["value"]["op"] = json!("replace_prefix");
    if operation == "difference" {
        expression["op"] = json!("difference");
        expression["left"] = expression["left"]["input"].take();
        expression = json!({"op":"compare","relation":"eq","left":{"op":"count","input":expression},"right":{"op":"number","value":0}});
    }
    let mut candidate = rule(expression);
    if version == 4 {
        candidate["schema_version"] = json!(4);
        candidate["assertion"] = candidate
            .as_object_mut()
            .unwrap()
            .remove("expression")
            .unwrap();
    }
    candidate
}

#[test]
fn ordered_file_sets_report_all_missing_counts_and_repair_within_the_same_budget() {
    let dir = setup();
    let root = dir.path();
    let mut rules = json!({"test-contract": {}});
    for version in [3, 4] {
        for op in ["subset", "difference"] {
            let id = format!("paths-{op}-v{version}");
            let mut def = anchored_comparison(version, op);
            def["id"] = json!(id);
            rules[&id] = json!({});
            std::fs::write(
                root.join(format!("qualitygate/rules/{id}.yaml")),
                serde_norway::to_string(&def).unwrap(),
            )
            .unwrap();
        }
    }
    let policy = json!({"schema_version":1, "rulesets":[], "custom_rules":"qualitygate/rules", "rules":rules});
    std::fs::write(
        root.join("qualitygate.yaml"),
        serde_norway::to_string(&policy).unwrap(),
    )
    .unwrap();
    install(root, &rule(correspondence()));
    std::fs::create_dir(root.join("tests")).unwrap();
    for i in 0..4096 {
        std::fs::write(root.join(format!("src/f{i:04}.rs")), "// source\n").unwrap();
        if i % 5 != 0 {
            std::fs::write(root.join(format!("tests/f{i:04}_test.rs")), "// test\n").unwrap();
        }
    }
    for missing in [true, false] {
        if !missing {
            for i in (0..4096).step_by(5) {
                std::fs::write(root.join(format!("tests/f{i:04}_test.rs")), "// test\n").unwrap();
            }
        }
        let report = check(root, i32::from(missing));
        assert_eq!(report["gate"]["complete"], true);
        let checks = report["checks"].as_array().unwrap();
        assert_eq!(checks.len(), 5);
        for check in checks {
            let id = check["id"].as_str().unwrap();
            let field = if id.ends_with("-v4") {
                "assertion"
            } else {
                "expression"
            };
            let result = &check["metadata"][field];
            assert_eq!(result["sources"]["entities"], 4096, "{id}");
            assert_eq!(
                result["sources"]["tests"],
                if missing { 3276 } else { 4096 }
            );
            assert_eq!(result["passed"], !missing, "{id}");
            assert!(result["operations"].as_u64().unwrap() < 100_000);
            if missing {
                let gaps = &result["missing_items"];
                assert_eq!(gaps["total"], 820);
                assert_eq!(gaps["omitted"], 804);
                assert_eq!(gaps["samples"][15]["origin"]["file"], "src/f0075.rs");
                assert_eq!(gaps["samples"][15]["expected_path"], "tests/f0075_test.rs");
            } else {
                assert!(result.get("missing_items").is_none());
            }
        }
    }
}

#[test]
fn anchored_paths_and_missing_origins_agree_across_both_operator_versions() {
    for version in [3, 4] {
        let dir = setup();
        let root = dir.path();
        let field = if version == 3 {
            "expression"
        } else {
            "assertion"
        };
        for path in [
            "src/nested/src/widget.rs",
            "src/types.rs.backup.rs",
            "tests/nested/tests/widget_test.rs",
            "tests/types_test.rs.backup_test.rs",
        ] {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "// path correspondence\n").unwrap();
        }
        for op in ["subset", "difference"] {
            install(root, &anchored_comparison(version, op));
            let report = check(root, 1);
            let result = &report["checks"][0];
            let missing = &result["metadata"][field]["missing_items"];
            assert_eq!(missing["total"], 2);
            assert_eq!(missing["omitted"], 0);
            assert_eq!(
                &result["diagnostics"][0]["evidence"]["outcome"]["missing_items"],
                missing
            );
            assert!(result["diagnostics"][0]["file"].is_null());
            let samples = missing["samples"].as_array().unwrap();
            assert_eq!(samples.len(), 2);
            let path = if op == "difference" {
                format!("/{field}/left/input")
            } else {
                format!("/{field}")
            };
            for (item, source, target) in [
                (
                    &samples[0],
                    "src/nested/src/widget.rs",
                    "tests/nested/src/widget_test.rs",
                ),
                (
                    &samples[1],
                    "src/types.rs.backup.rs",
                    "tests/types.rs.backup_test.rs",
                ),
            ] {
                assert_eq!(item["expression_path"], path);
                assert_eq!(item["origin"]["source"], "entities");
                assert_eq!(item["origin"]["file"], source);
                assert_eq!(item["expected_path"], target);
                assert_eq!(item["path_truncated"], false);
            }
        }
        std::fs::create_dir_all(root.join("tests/nested/src")).unwrap();
        for path in [
            "tests/nested/src/widget_test.rs",
            "tests/types.rs.backup_test.rs",
        ] {
            std::fs::write(root.join(path), "// test\n").unwrap();
        }
        let pass = check(root, 0);
        assert!(
            pass["checks"][0]["metadata"][field]
                .get("missing_items")
                .is_none()
        );
        let capabilities = report(&cli(root, &["capabilities", "--format", "json"]), 0);
        assert!(
            capabilities["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("rules.operators.anchored-replace.v1"))
        );
        assert!(
            capabilities["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!("rules.operators.difference.v1"))
        );
    }
}

#[test]
fn anchored_and_set_operations_are_strict_about_shapes_and_scalar_types() {
    let root = setup();
    let folder = root.path();
    for version in [3, 4] {
        let field = if version == 3 {
            "expression"
        } else {
            "assertion"
        };
        for (pointer, replacement) in [
            ("/left/input/body/from", json!("")),
            ("/left/input/body/value/from", json!("")),
            (
                "/left/input/body/value/value",
                json!({"op":"bool","value":true}),
            ),
            ("/right", json!({"op":"entities"})),
            ("/right/body", json!({"op":"number","value":1})),
            (
                "/left/input/body",
                json!({"op":"replace_suffix","value":{"op":"string","value":"n"},"from":"x","to":"y","all":true}),
            ),
        ] {
            let mut invalid = anchored_comparison(version, "subset");
            *invalid[field].pointer_mut(pointer).unwrap() = replacement;
            write_candidate(folder, &invalid);
            report(
                &cli(
                    folder,
                    &["rules", "validate", "candidate.yaml", "--format", "json"],
                ),
                1,
            );
        }
        let mut invalid = anchored_comparison(version, "difference");
        invalid[field]["left"]["input"]["right"]["body"] = json!({"op":"number","value":1});
        write_candidate(folder, &invalid);
        report(
            &cli(
                folder,
                &["rules", "validate", "candidate.yaml", "--format", "json"],
            ),
            1,
        );
    }
}

#[test]
fn v2_conversion_agrees_with_the_original_wire_decoder_on_the_common_language() {
    use qualitygate::rule_catalog::{operator as v2, operator_v3 as v3};
    let row = |op: &str| {
        json!({"op":op,"input":{"op":"entities"},"predicate":{
        "op":"matches","pattern":"^.*/[0-9]+$","value":{"op":"field","name":"path"}}})
    };
    let filter = row("filter");
    for wire in [
        json!({"op":"or","args":[row("any"),row("all")]}),
        json!({"op":"not","arg":{"op":"bool","value":false}}),
        json!({"op":"and","args":[{"op":"compare","relation":"ge","left":{"op":"count","input":filter},"right":{"op":"number","value":i64::MIN}},
            {"op":"in","value":{"op":"number","value":i64::MAX},"set":[{"type":"number","value":i64::MAX}]}]}),
        json!({"op":"in","value":{"op":"string","value":"路径"},"set":[{"type":"string","value":"路径"}]}),
        json!({"op":"in","value":{"op":"bool","value":false},"set":[{"type":"bool","value":true}]}),
    ] {
        let typed: v3::Expr = serde_json::from_value(wire.clone()).unwrap();
        let converted = typed.legacy().unwrap();
        let decoded: v2::Expr = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(serde_json::to_value(&converted).unwrap(), wire);
        assert_eq!(serde_json::to_value(&decoded).unwrap(), wire);
        let checked = converted.validate().unwrap();
        let original = decoded.validate().unwrap();
        assert_eq!(checked.requires_path, original.requires_path);
        assert!(checked.patterns.keys().eq(original.patterns.keys()));
    }
}

#[test]
fn v2_conversion_enforces_depth_width_size_and_byte_budgets_before_copying() {
    use qualitygate::rule_catalog::{operator as v2, operator_v3::Expr};
    let yes = Expr::Bool { value: true };
    let mut nested = yes.clone();
    for _ in 0..v2::MAX_DEPTH {
        nested = Expr::Not {
            arg: Box::new(nested),
        };
    }
    assert!(nested.legacy().unwrap().validate().is_ok());
    let group = |n| Expr::Or {
        args: vec![yes.clone(); n],
    };
    let nodes = |last| Expr::And {
        args: vec![group(64), group(64), group(64), group(last)],
    };
    assert!(nodes(59).legacy().unwrap().validate().is_ok());
    let text = |n| Expr::String {
        value: "文".repeat(n),
    };
    let member = |n| Expr::In {
        value: Box::new(yes.clone()),
        set: vec![v2::Scalar::Bool(true); n],
    };
    let pattern = |n| Expr::Matches {
        value: Box::new(text(1)),
        pattern: "x".repeat(n),
    };
    assert!(member(64).legacy().unwrap().validate().is_ok());
    assert!(text(1365).legacy().is_ok());
    assert!(pattern(1024).legacy().is_ok());
    for (expr, reason) in [
        (
            Expr::Not {
                arg: Box::new(nested),
            },
            "depth",
        ),
        (nodes(60), "256 nodes"),
        (group(65), "1..64"),
        (text(1366), "4096"),
        (member(65), "1..64"),
        (
            Expr::In {
                value: Box::new(text(1)),
                set: vec![v2::Scalar::String("a".repeat(4097))],
            },
            "4096",
        ),
        (pattern(1025), "1024"),
    ] {
        let error = expr.legacy().expect_err("unbounded V2 conversion");
        assert!(error.contains(reason), "{error}");
    }
}

// Every version runs the complete language it publishes against the same two files.
// A new operator must be represented in an executable example before this test passes.
fn all_operators(version: u32) -> Value {
    let path = json!({"op":"field","name":"path"});
    let selected = json!({"op":"filter","input":{"op":"entities"},"predicate":
        {"op":"matches","value":path,"pattern":"^src/"}});
    let mut clauses = vec![
        json!({"op":"all","input":selected,"predicate":{"op":"in","value":path,
            "set":[{"type":"string","value":"src/a.rs"}]}}),
        json!({"op":"or","args":[{"op":"not","arg":{"op":"bool","value":true}},
            {"op":"any","input":{"op":"entities"},"predicate":{
                "op":"compare","left":path,"relation":"eq","right":{"op":"string","value":"src/a.rs"}}}]}),
        json!({"op":"compare","left":{"op":"count","input":selected},"relation":"eq","right":{"op":"number","value":1}}),
    ];
    if version >= 3 {
        let bound = json!({"op":"field","of":{"op":"var","name":"item"},"name":"path"});
        let prefix = json!({"op":"replace_prefix","value":bound,"from":"src/","to":"tests/"});
        let suffix = json!({"op":"replace_suffix","value":prefix,"from":".rs","to":".md"});
        let mapped = json!({"op":"map","input":{"op":"entities"},"as":"item","body":suffix});
        let docs =
            json!({"op":"map","input":{"op":"source","name":"tests"},"as":"item","body":path});
        let expected = json!({"op":"distinct","input":mapped});
        clauses.push(json!({"op":"subset","left":expected,"right":docs}));
        clauses.push(json!({"op":"contains","input":docs,"value":{"op":"concat","args":[
            {"op":"string","value":"tests/"},{"op":"replace","value":{"op":"string","value":"a.rs"},"from":"rs","to":"md"}]}}));
        clauses.push(
            json!({"op":"compare","relation":"eq","right":{"op":"number","value":0},
            "left":{"op":"count","input":{"op":"difference","left":expected,"right":docs}}}),
        );
    }
    if version == 4 {
        clauses.push(
            json!({"op":"compare","relation":"lt","left":{"op":"number","value":1},
            "right":{"op":"decimal","value":{"coefficient":"1000000001","scale":9}}}),
        );
    }
    json!({"op":"and","args":clauses})
}

fn check_operator_set(version: u32, expression: &Value) {
    use qualitygate::rule_catalog::{operator as v2, operator_v3 as v3};
    use std::collections::BTreeSet;

    let schema = qualitygate::config::rule_schema::document_version(version).unwrap();
    let expected: BTreeSet<String> =
        serde_json::from_value(schema["$defs"]["expression"]["properties"]["op"]["enum"].clone())
            .unwrap();
    let mut seen = BTreeSet::new();
    let mut stack = vec![expression];
    while let Some(node) = stack.pop() {
        if let Some(op) = node["op"].as_str() {
            seen.insert(op.to_owned());
            if version == 3 {
                let typed: v3::Expr = serde_json::from_value(node.clone()).unwrap();
                let old = serde_json::from_value::<v2::Expr>(node.clone());
                let converted = v2::Expr::try_from(&typed);
                match (old, converted) {
                    (Ok(decoded), Ok(converted)) => {
                        assert_eq!(json!(decoded), json!(converted));
                    }
                    (Err(_), Err(error)) => {
                        let path = error.instance_path.strip_prefix("/expression").unwrap();
                        assert!(node.pointer(path).is_some(), "{path} in {node}");
                    }
                    mismatch => panic!("V2 wire compatibility mismatch for {op}: {mismatch:?}"),
                }
            }
        }
        match node {
            Value::Object(map) => stack.extend(map.values()),
            Value::Array(items) => stack.extend(items),
            _ => {}
        }
    }
    assert_eq!(seen, expected);
}

#[tokio::test]
async fn every_published_operator_runs_in_both_editable_and_validated_rules() {
    use qualitygate::{
        config::rule_schema, domain::Verdict, rule_evaluation::custom_rules, snapshot,
    };
    let repo = fixture();
    for path in ["src/a.rs", "tests/a.md"] {
        let file = repo.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "sample\n").unwrap();
    }
    let snapshot = snapshot::capture(
        repo.path(),
        &snapshot::Selection::Worktree {
            base: "HEAD".into(),
        },
    )
    .await
    .unwrap();
    for version in 2..=4 {
        let expression = all_operators(version);
        check_operator_set(version, &expression);
        let mut declaration = rule(expression);
        declaration["schema_version"] = json!(version);
        declaration["when"]["change"] = json!("all");
        declaration["applies_to"]["paths"] = json!(["src/a.rs"]);
        if version == 2 {
            declaration.as_object_mut().unwrap().remove("sources");
        } else {
            declaration["sources"]["tests"]["applies_to"]["paths"] = json!(["tests/a.md"]);
        }
        if version == 4 {
            declaration["assertion"] = declaration
                .as_object_mut()
                .unwrap()
                .remove("expression")
                .unwrap();
        }
        let checked =
            rule_schema::parse_validated(&serde_json::to_vec(&declaration).unwrap()).unwrap();
        let direct = custom_rules::evaluate(checked.definition(), &Default::default(), &snapshot);
        let prepared = custom_rules::evaluate_validated(
            &checked,
            &Default::default(),
            &snapshot,
            &Default::default(),
        );
        assert_eq!(
            direct.verdict,
            Some(Verdict::Pass),
            "V{version}: {direct:?}"
        );
        assert_eq!(json!(direct), json!(prepared));
    }
}

#[test]
fn raw_source_and_variable_names_cannot_expand_rejection_messages() {
    for op in ["source", "var"] {
        let expr = json!({"op":op, "name":"a".repeat(65536)});
        let (v3, v4) = evaluate_paths(&expr, &[], &[]);
        for error in [v3.unwrap_err(), v4.unwrap_err()] {
            let message = error.to_string();
            assert!(
                message.len() < 128,
                "unexpected diagnostic size {}",
                message.len()
            );
            assert!(message.contains("64"), "{message}");
        }
    }
}
