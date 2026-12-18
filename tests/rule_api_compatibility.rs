//! Public rule paths shared by the Cargo library and the Bazel aggregate.

use qualitygate::{adapters, config, domain, rule_catalog, rule_evaluation, snapshot};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[test]
fn established_rule_entry_points_use_the_same_public_types() {
    type Builtin = fn(&str, &config::RuleSetting, &snapshot::Snapshot) -> domain::CheckResult;
    type Custom =
        fn(&config::CustomRule, &config::RuleSetting, &snapshot::Snapshot) -> domain::CheckResult;

    let _: [Builtin; 2] = [
        adapters::rules::evaluate,
        rule_evaluation::builtin_rules::evaluate,
    ];
    let _: [Custom; 2] = [
        adapters::custom_rules::evaluate,
        rule_evaluation::custom_rules::evaluate,
    ];
    let _: adapters::facts::RuleFacts<'_> = rule_evaluation::evaluation_facts::RuleFacts::default();

    let expression: rule_catalog::operator::Expr = domain::operator::Expr::Bool { value: true };
    let facts: adapters::operators::Facts<'_> = rule_evaluation::operators_v2::Facts {
        entities: &[],
        complete: true,
    };
    assert!(
        adapters::operators::evaluate(&expression, facts)
            .unwrap()
            .passed
    );

    let expression: rule_catalog::operator_v3::Expr =
        domain::operator_v3::Expr::Bool { value: true };
    let primary: adapters::operators_v3::Collection<'_> =
        rule_evaluation::operators_v3::Collection {
            entities: Vec::new(),
            complete: true,
        };
    let collections = BTreeMap::from([("entities".to_owned(), primary)]);
    assert!(
        adapters::operators_v3::evaluate(&expression, &collections)
            .unwrap()
            .passed
    );
}

#[test]
fn established_diagnostic_paths_preserve_fingerprints() {
    let expected = snapshot::digest(b"sample\0src/lib.rs\0entity");
    for diagnostic in [
        adapters::rules::diagnostic,
        rule_evaluation::builtin_rules::diagnostic,
    ] {
        let result = diagnostic(
            "sample",
            Some("src/lib.rs"),
            None,
            "message".into(),
            serde_json::Value::Null,
            "fix",
            "entity",
        );
        assert_eq!(result.fingerprint, expected);
        assert_eq!(result.id, format!("sample:{}", &expected[7..23]));
    }
}

fn file_snapshot() -> snapshot::Snapshot {
    let files = BTreeMap::from([(
        "src/lib.rs".to_owned(),
        snapshot::File {
            bytes: b"#[test] fn example() {}\n".to_vec(),
            executable: false,
        },
    )]);
    snapshot::Snapshot {
        root: "/repo".into(),
        identity: snapshot::Identity {
            mode: "worktree".into(),
            base: "base".into(),
            head: "head".into(),
            content_digest: snapshot::content_digest(&files),
            verification_digest: None,
            merge_request: None,
        },
        changes: snapshot::compare_files(&BTreeMap::new(), &files),
        files,
        base_files: BTreeMap::new(),
        path_filter: None,
        commits: vec![],
        scope_evidence: Default::default(),
    }
}

fn file_rule(version: u32) -> Value {
    json!({
        "schema_version": version, "id": "inventory", "version": 7,
        "source": {"document":"AGENTS.md","section":"Files","content_hash":snapshot::digest(b"Files")},
        "requires_capabilities":["files"], "when":{"entity":"file","change":"all"},
        "then":{"min_count":1}, "fix":"Include a source file"
    })
}

fn assert_invalid_rule(value: Value, snapshot: &snapshot::Snapshot) {
    assert!(config::rule_schema::parse(&serde_json::to_vec(&value).unwrap()).is_err());
    // Library callers can also construct the public model without the YAML loader.
    let rule = serde_json::from_value(value.clone()).unwrap();
    let result = rule_evaluation::custom_rules::evaluate(&rule, &Default::default(), snapshot);
    assert_eq!(
        result.execution.status,
        domain::ExecutionStatus::Blocked,
        "{value} yielded {:?} with {:?}",
        result.verdict,
        result.metadata
    );
    assert_eq!(result.verdict, None);
    assert_eq!(result.rule_version, 7);
    assert!(!result.execution.reason.as_ref().unwrap().is_empty());
    let gate = domain::evaluate(&[result], &["inventory".into()], &[]);
    assert_eq!(gate.decision, domain::Decision::Incomplete);
}

#[test]
fn implicit_snapshot_files_remain_limited_to_direct_v1_calls() {
    let snapshot = file_snapshot();
    let mut value = file_rule(1);
    value
        .as_object_mut()
        .unwrap()
        .remove("requires_capabilities");
    value["when"] = json!({"entity":"file","change":"added"});
    for (pattern, expected) in [
        ("TODO", domain::Verdict::Pass),
        ("example", domain::Verdict::Fail),
    ] {
        value["then"] = json!({"forbid_pattern":pattern});
        assert!(config::rule_schema::parse(&serde_json::to_vec(&value).unwrap()).is_err());
        let rule = serde_json::from_value(value.clone()).unwrap();
        let result = adapters::custom_rules::evaluate(&rule, &Default::default(), &snapshot);
        assert_eq!(result.verdict, Some(expected));
        assert_eq!(result.metadata["requires_capabilities"], json!([]));
    }
    value["schema_version"] = json!(2);
    value["expression"] = json!({"op":"bool","value":true});
    assert_invalid_rule(value, &snapshot);
}

#[test]
fn direct_rule_evaluation_cannot_skip_a_required_versioned_assertion() {
    let snapshot = file_snapshot();
    for version in [2, 3, 4, 0, 5] {
        assert_invalid_rule(file_rule(version), &snapshot);
    }
    let mut empty = file_rule(1);
    empty.as_object_mut().unwrap().remove("then");
    assert_invalid_rule(empty, &snapshot);

    for version in 1..=4 {
        let mut rule = file_rule(version);
        let key = if version == 4 {
            "assertion"
        } else {
            "expression"
        };
        if version >= 2 {
            rule[key] = json!({"op":"bool","value":true});
        }
        let evaluate = |value: &Value| {
            let parsed = config::rule_schema::parse(&serde_json::to_vec(value).unwrap()).unwrap();
            adapters::custom_rules::evaluate(&parsed, &Default::default(), &snapshot)
        };
        assert_eq!(evaluate(&rule).verdict, Some(domain::Verdict::Pass));
        if version >= 2 {
            rule[key]["value"] = json!(false);
            let failed = evaluate(&rule);
            assert_eq!(failed.verdict, Some(domain::Verdict::Fail));
            assert_eq!(failed.metadata[key]["passed"], false);
        }
        rule[if version == 4 {
            "expression"
        } else {
            "assertion"
        }] = json!({"op":"bool","value":true});
        assert_invalid_rule(rule, &snapshot);
    }
    let mut legacy = file_rule(1);
    legacy["expression"] = json!({"op":"bool","value":true});
    assert_invalid_rule(legacy, &snapshot);
}

#[test]
fn file_inventory_assertions_cannot_be_skipped_by_a_delta_selection() {
    let mut snapshot = file_snapshot();
    snapshot.files.get_mut("src/lib.rs").unwrap().bytes =
        b"fn example() {\n    work();\n}\n".to_vec();
    snapshot.identity.content_digest = snapshot::content_digest(&snapshot.files);
    snapshot.changes = snapshot::compare_files(&snapshot.base_files, &snapshot.files);

    for version in 1..=4 {
        let mut rule = file_rule(version);
        if version >= 2 {
            let key = if version == 4 {
                "assertion"
            } else {
                "expression"
            };
            rule[key] = json!({"op":"bool","value":true});
        }
        rule["when"]["change"] = json!("added");
        for assertion in [
            json!({"max_lines":1}),
            json!({"max_total_words":1}),
            json!({"required_paths":["LICENSE"]}),
        ] {
            rule["then"] = assertion.clone();
            assert_invalid_rule(rule.clone(), &snapshot);
            let mut excluded = rule.clone();
            excluded["applies_to"] = json!({"paths":["docs/**"]});
            if version == 1 && assertion.get("max_lines").is_some() {
                // The direct V1 file API has no per-file checks for an empty selection.
                let raw = serde_json::from_value(excluded).unwrap();
                let result = adapters::custom_rules::evaluate(&raw, &Default::default(), &snapshot);
                assert_eq!(result.matched_entities, 0);
                assert_eq!(result.verdict, Some(domain::Verdict::Pass));
            } else {
                assert_invalid_rule(excluded, &snapshot);
            }
        }
        rule["when"]["change"] = json!("all");
        for (maximum, expected) in [(1, domain::Verdict::Fail), (3, domain::Verdict::Pass)] {
            rule["then"] = json!({"max_lines":maximum});
            let parsed = config::rule_schema::parse(&serde_json::to_vec(&rule).unwrap()).unwrap();
            let result = adapters::custom_rules::evaluate(&parsed, &Default::default(), &snapshot);
            assert_eq!(result.matched_entities, 1);
            assert_eq!(result.verdict, Some(expected));
        }
    }
}

#[test]
fn a_named_selector_cannot_replace_the_primary_collection() {
    let snapshot = file_snapshot();
    for version in [3, 4] {
        let mut value = file_rule(version);
        let key = if version == 4 {
            "assertion"
        } else {
            "expression"
        };
        value[key] = json!({
            "op":"compare","left":{"op":"count","input":{"op":"entities"}},
            "relation":"eq","right":{"op":"number","value":0}
        });
        let empty = json!({
            "when":{"entity":"file","change":"all"}, "requires_capabilities":["files"],
            "applies_to":{"paths":["docs/**"]}
        });
        value["sources"] = json!({"docs": empty});
        let rule = config::rule_schema::parse(&serde_json::to_vec(&value).unwrap()).unwrap();
        let result = adapters::custom_rules::evaluate(&rule, &Default::default(), &snapshot);
        assert_eq!(result.verdict, Some(domain::Verdict::Fail));
        assert_eq!(
            result.metadata[key]["sources"],
            json!({"docs":0,"entities":1})
        );
        value["sources"] = json!({"entities": empty});
        assert_invalid_rule(value, &snapshot);
    }
}

#[test]
fn a_missing_marker_binding_blocks_even_without_a_matching_test() {
    let snapshot = file_snapshot();
    let mut rule = file_rule(1);
    rule["requires_capabilities"] = json!(["test_methods", "comments"]);
    rule["when"] = json!({"entity":"test_method"});
    rule["then"] = json!({"require_marker":true});
    rule["applies_to"] = json!({"provenance_scope":"all_added_tests"});
    assert_invalid_rule(rule.clone(), &snapshot);
    rule["applies_to"]["paths"] = json!(["tests/**"]);
    assert_invalid_rule(rule, &snapshot);
}

#[test]
fn named_sources_have_their_own_scope_and_keep_the_legacy_projection() {
    let mut snapshot = file_snapshot();
    snapshot.path_filter = Some("docs".into());
    for version in [3, 4] {
        let mut value = file_rule(version);
        value["required"] = json!(false);
        value["severity"] = json!("warning");
        value["when"] = json!({"entity":"test_method"});
        value["requires_capabilities"] = json!(["test_methods", "comments"]);
        value["binding"] =
            json!({"marker":{"type":"comment","name":"Generated","fields":["author"]}});
        value["applies_to"] = json!({"provenance_scope":"all_added_tests"});
        value["then"] = json!({"require_marker":true});
        value["sources"] = json!({"tests":{
            "when":{"entity":"test_method"},"language":["rust"],
            "applies_to":{"paths":["src/**"]},"requires_capabilities":["test_methods"]
        }});
        let key = if version == 4 {
            "assertion"
        } else {
            "expression"
        };
        value[key] = json!({
            "op":"compare","left":{"op":"count","input":{"op":"source","name":"tests"}},
            "relation":"eq","right":{"op":"number","value":1}
        });
        let parent = config::rule_schema::parse(&serde_json::to_vec(&value).unwrap()).unwrap();
        let before = serde_json::to_vec(&parent).unwrap();
        let result = adapters::custom_rules::evaluate(&parent, &Default::default(), &snapshot);
        assert_eq!(result.verdict, Some(domain::Verdict::Pass), "{result:?}");
        assert_eq!(
            result.metadata[key]["sources"],
            json!({"entities":0, "tests":1})
        );

        let standalone = parent.for_source(&parent.sources["tests"]);
        assert_eq!(standalone.schema_version, 2);
        assert_eq!(standalone.id, parent.id);
        assert_eq!(standalone.version, parent.version);
        assert_eq!(standalone.severity, domain::Severity::Warning);
        assert!(!standalone.required);
        assert_eq!(standalone.language, ["rust"]);
        assert_eq!(standalone.applies_to.paths, ["src/**"]);
        assert!(standalone.applies_to.provenance_scope.is_none());
        assert!(standalone.binding.is_none());
        assert_eq!(standalone.then, config::Assertions::default());
        assert!(standalone.sources.is_empty() && standalone.fact_sources.is_empty());
        assert!(standalone.assertion.is_none());
        assert!(matches!(
            standalone.expression,
            Some(domain::operator_v3::Expr::Bool { value: true })
        ));
        assert_eq!(serde_json::to_vec(&parent).unwrap(), before);
    }
}

#[test]
fn declarations_are_checked_before_a_constant_expression_can_ignore_a_source() {
    let snapshot = file_snapshot();
    let source =
        json!({"when":{"entity":"file","change":"all"}, "requires_capabilities":["files"]});
    for version in [3, 4] {
        let mut value = file_rule(version);
        let key = if version == 4 {
            "assertion"
        } else {
            "expression"
        };
        value[key] = json!({"op":"bool","value":true});
        value["sources"] = json!({"docs":source});
        for edit in [
            json!({"requires_capabilities":[]}),
            json!({"requires_capabilities":["files","files"]}),
            json!({"applies_to":{"provenance_scope":"all_added_tests"}}),
            json!({"when":{"entity":"commit","change":"modified"},"requires_capabilities":["commits"]}),
        ] {
            let mut invalid = value.clone();
            invalid["sources"]["docs"]
                .as_object_mut()
                .unwrap()
                .extend(edit.as_object().unwrap().clone());
            assert_invalid_rule(invalid, &snapshot);
        }
        if version == 4 {
            value["fact_sources"] = json!({"docs":{
                "producer":"scan","schema":"function_metric","schema_version":1,
                "project":"app","metric":"cc","unit":"count","measurement":"cc-v1"
            }});
            assert_invalid_rule(value.clone(), &snapshot);
            let rule = serde_json::from_value(value).unwrap();
            let result = adapters::custom_rules::evaluate(&rule, &Default::default(), &snapshot);
            assert!(
                result
                    .execution
                    .reason
                    .unwrap()
                    .contains("Repeated source name: docs")
            );
        }
    }
}

fn checked_result(
    rule: &config::rule_schema::ValidatedRule<'_>,
    snapshot: &snapshot::Snapshot,
) -> domain::CheckResult {
    adapters::custom_rules::evaluate_validated(
        rule,
        &config::RuleSetting::default(),
        snapshot,
        &Default::default(),
    )
}

fn catalog_for(value: &Value) -> config::ExecutionCatalog {
    let config = config::Config {
        custom_rules: Some("qualitygate/rules".into()),
        ..Default::default()
    };
    let bytes = serde_json::to_vec(value).unwrap();
    config::ExecutionCatalog::load(
        &config,
        [("qualitygate/rules/files.yaml", bytes.as_slice())],
    )
    .unwrap()
}

#[test]
fn standalone_live_and_restored_declarations_produce_identical_reports_in_all_versions() {
    let snapshot = file_snapshot();
    for version in 1..=4 {
        let mut value = file_rule(version);
        if version >= 2 {
            let key = if version == 4 {
                "assertion"
            } else {
                "expression"
            };
            value[key] = json!({"op":"all","input":{"op":"entities"},"predicate":{
                "op":"matches","value":{"op":"field","name":"path"},"pattern":"^tests/"
            }});
        } else {
            value["then"] = json!({"min_count":2});
        }
        let bytes = serde_json::to_vec(&value).unwrap();
        let editable = config::rule_schema::parse(&bytes).unwrap();
        let checked = config::rule_schema::parse_validated(&bytes).unwrap();
        let live = catalog_for(&value);
        let archive = serde_json::to_vec(&*live).unwrap();
        let restored =
            config::ExecutionCatalog::from_frozen(serde_json::from_slice(&archive).unwrap())
                .unwrap();
        assert_eq!(archive, serde_json::to_vec(&*restored).unwrap());
        let raw = adapters::custom_rules::evaluate(&editable, &Default::default(), &snapshot);
        assert_eq!(raw.verdict, Some(domain::Verdict::Fail));
        let expected = serde_json::to_vec(&raw).unwrap();
        let check = |rule: &config::rule_schema::ValidatedRule<'_>| {
            assert_eq!(
                serde_json::to_vec(rule.definition()).unwrap(),
                serde_json::to_vec(&editable).unwrap()
            );
            assert_eq!(
                serde_json::to_vec(&checked_result(rule, &snapshot)).unwrap(),
                expected
            );
        };
        check(&checked);
        for catalog in [&live, &restored] {
            let (entry, rule) = catalog.entry("inventory").unwrap();
            let rule = rule.unwrap();
            assert!(std::ptr::eq(
                rule.definition(),
                entry.custom.as_ref().unwrap()
            ));
            check(&rule);
        }
        assert_eq!(checked.into_definition().schema_version, version);
    }
}

fn v2_path_rule(id: &str, pattern: &str) -> Value {
    let mut value = file_rule(2);
    value["id"] = json!(id);
    value["expression"] = json!({"op":"all","input":{"op":"entities"},"predicate":{
        "op":"matches","value":{"op":"field","name":"path"},"pattern":pattern
    }});
    value
}

#[test]
fn parallel_v2_selections_bind_patterns_by_rule_id_in_live_and_frozen_catalogs() {
    let policy = config::Config {
        custom_rules: Some("qualitygate/rules".into()),
        ..Default::default()
    };
    let src = serde_json::to_vec(&v2_path_rule("source-files", "^src/")).unwrap();
    let doc = serde_json::to_vec(&v2_path_rule("documentation", "^doc/")).unwrap();
    // File order, rule ID order and caller order must not decide which program runs.
    let files = [
        ("qualitygate/rules/z.yaml", doc.as_slice()),
        ("qualitygate/rules/a.yaml", src.as_slice()),
    ];
    let editable = config::catalog::Catalog::load(&policy, files).unwrap();
    let live = config::ExecutionCatalog::load(&policy, files).unwrap();
    assert_eq!(
        serde_json::to_vec(&editable).unwrap(),
        serde_json::to_vec(&*live).unwrap()
    );
    let frozen = config::ExecutionCatalog::from_frozen(editable).unwrap();
    let snapshot = &file_snapshot();
    std::thread::scope(|scope| {
        for catalog in [&live, &frozen] {
            for (id, expected) in [
                ("source-files", domain::Verdict::Pass),
                ("documentation", domain::Verdict::Fail),
            ] {
                scope.spawn(move || {
                    let rule = catalog.entry(id).unwrap().1.unwrap();
                    assert_eq!(rule.definition().id, id);
                    assert_eq!(checked_result(&rule, snapshot).verdict, Some(expected));
                });
            }
        }
    });
}

#[test]
fn prepared_v2_uses_fresh_facts_and_a_new_policy_even_for_the_same_id_and_version() {
    let first = catalog_for(&v2_path_rule("inventory", "^src/"));
    let second = catalog_for(&v2_path_rule("inventory", "^doc/"));
    let src = file_snapshot();
    let mut doc = file_snapshot();
    let file = doc.files.remove("src/lib.rs").unwrap();
    doc.files.insert("doc/lib.rs".into(), file);
    doc.identity.content_digest = snapshot::content_digest(&doc.files);
    doc.changes = snapshot::compare_files(&doc.base_files, &doc.files);
    for (catalog, pass, fail) in [(&first, &src, &doc), (&second, &doc, &src)] {
        let rule = catalog.entry("inventory").unwrap().1.unwrap();
        let passing = checked_result(&rule, pass);
        assert_eq!(passing.verdict, Some(domain::Verdict::Pass));
        let failing = checked_result(&rule, fail);
        assert_eq!(failing.verdict, Some(domain::Verdict::Fail));
        let observed = &failing.metadata["expression"]["false_observations"];
        assert_eq!(observed[0]["expression_path"], "/expression/predicate");
        assert_eq!(observed[1]["expression_path"], "/expression");
        assert_eq!(
            serde_json::to_vec(&passing).unwrap(),
            serde_json::to_vec(&checked_result(&rule, pass)).unwrap()
        );
    }
}

#[test]
fn restoring_a_catalog_requires_a_valid_declaration_and_the_right_entry_identity() {
    let mut value = file_rule(2);
    value["expression"] = json!({"op":"bool","value":true});
    let catalog = catalog_for(&value);
    assert!(catalog.entry("unknown").is_err());
    let mut policy = config::Config::default();
    policy.rules.insert("inventory".into(), Default::default());
    for ambiguous in [false, true] {
        let mut invalid = (*catalog).clone();
        let builtin = invalid.entries["line-ending"].builtin.clone().unwrap();
        let entry = invalid.entries.get_mut("inventory").unwrap();
        if ambiguous {
            entry.builtin = Some(builtin);
        } else {
            entry.custom = None;
        }
        assert!(
            invalid
                .resolve(&policy)
                .unwrap_err()
                .to_string()
                .contains("Inconsistent rule definition")
        );
        assert!(config::ExecutionCatalog::from_frozen(invalid).is_err());
    }
    for (field, invalid) in [
        ("id", json!("other")),
        (
            "expression",
            json!({"op":"map","input":{"op":"entities"},"as":"x","body":{"op":"var","name":"x"}}),
        ),
        ("expression", json!({"op":"number","value":1})),
        ("then", json!({"min_count":2,"max_count":1})),
        ("requires_capabilities", json!([])),
    ] {
        let mut archived = serde_json::to_value(&*catalog).unwrap();
        archived["entries"]["inventory"]["custom"][field] = invalid.clone();
        let raw = serde_json::from_value(archived).unwrap();
        assert!(
            config::ExecutionCatalog::from_frozen(raw).is_err(),
            "{field} = {invalid}"
        );
    }
}

#[test]
fn checked_rules_require_explicit_capabilities_and_still_block_for_missing_evidence() {
    let snapshot = file_snapshot();
    let mut legacy = file_rule(1);
    legacy
        .as_object_mut()
        .unwrap()
        .remove("requires_capabilities");
    assert!(config::rule_schema::parse_validated(&serde_json::to_vec(&legacy).unwrap()).is_err());
    let raw = serde_json::from_value(legacy).unwrap();
    assert_eq!(
        adapters::custom_rules::evaluate(&raw, &Default::default(), &snapshot).verdict,
        Some(domain::Verdict::Pass)
    );
    let mut value = file_rule(4);
    value["assertion"] = json!({"op":"bool","value":true});
    value["fact_sources"] = json!({"metrics":{
        "producer":"scan","schema":"function_metric","schema_version":1,
        "project":"app","metric":"cc","unit":"count","measurement":"cc-v1"
    }});
    let live = catalog_for(&value);
    let restored = config::ExecutionCatalog::from_frozen((*live).clone()).unwrap();
    for catalog in [&live, &restored] {
        let rule = catalog.entry("inventory").unwrap().1.unwrap();
        let result = checked_result(&rule, &snapshot);
        assert_eq!(result.execution.status, domain::ExecutionStatus::Blocked);
        assert_eq!(result.verdict, None);
        assert!(
            result
                .execution
                .reason
                .unwrap()
                .contains("producer is unavailable")
        );
    }
}

#[test]
fn v2_rejects_v3_operators_and_keeps_earlier_findings_on_the_direct_path() {
    let snapshot = file_snapshot();
    let entities = json!({"op":"entities"});
    let predicate = json!({"op":"bool","value":true});
    for (expression, message) in [
        (
            json!({"op":"all","as":"item","input":entities,"predicate":predicate}),
            "unknown field `as`",
        ),
        (
            json!({"op":"map","as":"item","input":entities,"body":{"op":"var","name":"item"}}),
            "unknown variant `map`",
        ),
        (
            json!({"op":"all","input":entities,"predicate":{"op":"matches",
            "value":{"op":"field","name":"path","of":entities},"pattern":"^src/"}}),
            "unknown field `of`",
        ),
        (
            json!({"op":"matches","value":{"op":"string","value":"name"},"pattern":"["}),
            "Invalid bounded regex",
        ),
    ] {
        let mut value = file_rule(2);
        value["then"] = json!({"min_count":2});
        value["expression"] = expression;
        let bytes = serde_json::to_vec(&value).unwrap();
        let rejected = config::rule_schema::parse_validated(&bytes).unwrap_err();
        assert_eq!(
            format!("{rejected:#}"),
            format!("{:#}", config::rule_schema::parse(&bytes).unwrap_err())
        );
        let raw = serde_json::from_value(value).unwrap();
        let result = adapters::custom_rules::evaluate(&raw, &Default::default(), &snapshot);
        assert_eq!(result.execution.status, domain::ExecutionStatus::Blocked);
        assert_eq!(result.verdict, None);
        assert_eq!(result.matched_entities, 1);
        assert_eq!(result.diagnostics.len(), 1);
        assert_eq!(result.diagnostics[0].evidence["assertion"], "min_count");
        let reason = result.execution.reason.unwrap();
        assert!(reason.contains(message), "{reason}");
    }
}

fn semantic_error(value: &Value, pointer: &str) {
    let bytes = serde_json::to_vec(value).unwrap();
    let (version, parsed, issues) = config::rule_schema::inspect_versioned(&bytes).unwrap();
    assert_eq!(version, value["schema_version"].as_u64().unwrap() as u32);
    assert!(parsed.is_none(), "{value}");
    assert_eq!(issues.len(), 1, "{value}");
    let issue = &issues[0];
    assert_eq!(issue.stage, "semantic", "{issue:?}");
    assert!(issue.schema_path.is_none());
    assert_eq!(issue.instance_path, pointer, "{issue:?}");
    assert!(value.pointer(pointer).is_some(), "{pointer}");
    assert!(!issue.message.is_empty() && issue.message.chars().count() <= 1024);
    let error = config::rule_schema::parse_validated(&bytes).unwrap_err();
    assert!(format!("{error:#}").contains(pointer), "{error:#}");
}

#[test]
fn commit_paths_are_rejected_even_when_no_commit_matches() {
    for version in 2..=4 {
        let key = if version == 4 {
            "assertion"
        } else {
            "expression"
        };
        let mut value = file_rule(version);
        value.as_object_mut().unwrap().remove("then");
        value["when"] = json!({"entity":"commit"});
        value["requires_capabilities"] = json!(["commits"]);
        value[key] = json!({"op":"all","input":{"op":"entities"},"predicate":{
            "op":"matches","pattern":"^feat","value":{"op":"field","name":"text"}
        }});
        let mut filtered = value.clone();
        filtered["applies_to"] = json!({"paths":["src/**"]});
        let bytes = serde_json::to_vec(&filtered).unwrap();
        let (_, parsed, issues) = config::rule_schema::inspect_versioned(&bytes).unwrap();
        assert!(parsed.is_none());
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].stage, "schema");
        assert_eq!(issues[0].instance_path, "/applies_to/paths");
        assert!(
            issues[0]
                .schema_path
                .as_ref()
                .unwrap()
                .ends_with("/maxItems")
        );
        assert_invalid_rule(filtered, &file_snapshot());
        let valid = catalog_for(&value);
        let rule = valid.entry("inventory").unwrap().1.unwrap();
        let mut snapshot = file_snapshot();
        assert_eq!(
            checked_result(&rule, &snapshot).verdict,
            Some(domain::Verdict::Pass)
        );
        value[key]["predicate"]["value"]["name"] = json!("path");
        assert_invalid_rule(value.clone(), &snapshot);
        semantic_error(&value, &format!("/{key}/predicate/value/name"));
        let mut frozen = (*valid).clone();
        frozen.entries.get_mut("inventory").unwrap().custom =
            Some(serde_json::from_value(value.clone()).unwrap());
        assert!(config::ExecutionCatalog::from_frozen(frozen).is_err());

        snapshot.commits.push(("id".into(), "fix typo".into()));
        assert_eq!(
            checked_result(&rule, &snapshot).verdict,
            Some(domain::Verdict::Fail)
        );
        assert_invalid_rule(value, &snapshot);
    }
}

#[test]
fn fields_on_lexical_variables_follow_the_original_source() {
    for version in [3, 4] {
        let key = if version == 4 {
            "assertion"
        } else {
            "expression"
        };
        let mut value = file_rule(version);
        value["sources"] =
            json!({"history":{"when":{"entity":"commit"},"requires_capabilities":["commits"]}});
        value[key] = json!({"op":"all","input":{"op":"filter","input":{"op":"source","name":"history"},
            "predicate":{"op":"bool","value":true}},"as":"commit",
            "predicate":{"op":"any","input":{"op":"entities"},"as":"file","predicate":{
                "op":"compare","left":{"op":"field","name":"text","of":{"op":"var","name":"commit"}},
                "relation":"eq","right":{"op":"field","name":"path","of":{"op":"var","name":"file"}}
            }}
        });
        let snapshot = file_snapshot();
        let live = catalog_for(&value);
        let rule = live.entry("inventory").unwrap().1.unwrap();
        assert_eq!(
            checked_result(&rule, &snapshot).verdict,
            Some(domain::Verdict::Pass)
        );
        value[key]["predicate"]["predicate"]["left"]["name"] = json!("path");
        assert_invalid_rule(value.clone(), &snapshot);
        semantic_error(&value, &format!("/{key}/predicate/predicate/left/name"));
    }
}

#[test]
fn optional_producer_fields_require_a_matching_scope_declaration() {
    for schema in ["function_metric", "clone_pair"] {
        let mut value = file_rule(4);
        let mut source = json!({"producer":"scan","schema":schema,"schema_version":1,"project":"app",
            "unit":"ratio","measurement":"score-v1"});
        if schema == "function_metric" {
            source["metric"] = json!("score");
        }
        value["fact_sources"] = json!({"scores":source});
        for field in ["target", "configuration"] {
            value["assertion"] = json!({"op":"or","args":[{"op":"bool","value":true},
                {"op":"all","input":{"op":"source","name":"scores"},"predicate":{
                    "op":"matches","value":{"op":"field","name":field},"pattern":".+"}}]});
            semantic_error(&value, "/assertion/args/1/predicate/value/name");
            value["fact_sources"]["scores"][field] = json!("release");
            let valid = catalog_for(&value);
            assert!(config::ExecutionCatalog::from_frozen((*valid).clone()).is_ok());
        }
    }
}

#[test]
fn semantic_errors_point_to_the_rejected_operand() {
    for version in 2..=4 {
        let key = if version == 4 {
            "assertion"
        } else {
            "expression"
        };
        for (predicate, relative) in [
            (
                json!({"op":"matches","value":{"op":"field","name":"name"},"pattern":"["}),
                "pattern",
            ),
            (
                json!({"op":"compare","left":{"op":"number","value":1},"relation":"eq","right":{"op":"bool","value":true}}),
                "right",
            ),
            (
                json!({"op":"in","value":{"op":"bool","value":true},"set":[{"type":"bool","value":true},{"type":"number","value":1}]}),
                "set/1",
            ),
            (
                json!({"op":"not","arg":{"op":"string","value":"mistake"}}),
                "arg",
            ),
        ] {
            let mut rule = file_rule(version);
            rule[key] = json!({"op":"all","input":{"op":"entities"},"predicate":{
                "op":"and","args":[{"op":"bool","value":true},predicate]}});
            semantic_error(&rule, &format!("/{key}/predicate/args/1/{relative}"));
        }
    }
}

#[test]
fn unreachable_collection_type_errors_point_to_the_operand() {
    for (version, key) in [(3, "expression"), (4, "assertion")] {
        for (operand, path) in [
            (json!({"op":"not","arg":{"op":"entities"}}), "arg"),
            (
                json!({"op":"any","input":{"op":"bool","value":false},
                "predicate":{"op":"bool","value":true}}),
                "input",
            ),
            (
                json!({"op":"compare","left":{"op":"string","value":"a"},
                "relation":"lt","right":{"op":"string","value":"b"}}),
                "relation",
            ),
        ] {
            let mut rule = file_rule(version);
            rule[key] = json!({"op":"or","args":[{"op":"bool","value":true},operand]});
            semantic_error(&rule, &format!("/{key}/args/1/{path}"));
        }
    }
}

#[test]
fn parallel_catalogs_keep_patterns_source_paths_and_current_facts_separate() {
    for version in 1..=4 {
        let mut value = file_rule(version);
        value["applies_to"] = json!({"paths":["src/**"]});
        value["then"] = json!({"name_pattern":"^src/", "require_pattern":"fn example", "forbid_pattern":"fn other"});
        if version >= 3 {
            value["sources"] = json!({"tests":{"when":{"entity":"test_method"},"requires_capabilities":["test_methods"],
               "applies_to":{"paths":["src/**"]}}});
        }
        let key = if version == 4 {
            "assertion"
        } else {
            "expression"
        };
        if version >= 2 {
            value[key] = json!({"op":"all","input":{"op":"entities"},"predicate":{
                "op":"matches","value":{"op":"field","name":"path"},"pattern":"^src/"}});
        }
        if version >= 3 {
            value[key] = json!({"op":"and","args":[value[key],
                {"op":"compare","relation":"eq","left":{"op":"count","input":{"op":"source","name":"tests"}},
                "right":{"op":"number","value":1}}]});
        }
        let mut blocked = value.clone();
        blocked["then"]["forbid_pattern"] = json!("example");
        if version >= 2 {
            let path = if version == 2 {
                "/predicate/pattern"
            } else {
                "/args/0/predicate/pattern"
            };
            *blocked[key].pointer_mut(path).unwrap() = json!("^tests/");
        }
        if version >= 3 {
            blocked["sources"]["tests"]["applies_to"]["paths"] = json!(["docs/**"]);
        }
        let good = catalog_for(&value);
        let bad = catalog_for(&blocked);
        let restored = config::ExecutionCatalog::from_frozen((*bad).clone()).unwrap();
        let snapshot = file_snapshot();
        std::thread::scope(|scope| {
            for (catalog, pass) in [
                (&good, true),
                (&bad, false),
                (&restored, false),
                (&good, true),
            ] {
                let snapshot = &snapshot;
                scope.spawn(move || {
                    let handle = catalog.entry("inventory").unwrap().1.unwrap();
                    for _ in 0..4 {
                        let outcome = checked_result(&handle, snapshot);
                        let raw = adapters::custom_rules::evaluate(
                            handle.definition(),
                            &Default::default(),
                            snapshot,
                        );
                        assert_eq!(
                            serde_json::to_vec(&outcome).unwrap(),
                            serde_json::to_vec(&raw).unwrap()
                        );
                        assert_eq!(
                            outcome.verdict,
                            Some(if pass {
                                domain::Verdict::Pass
                            } else {
                                domain::Verdict::Fail
                            })
                        );
                        if version >= 2 {
                            assert_eq!(outcome.metadata[key]["passed"], pass);
                        }
                        if version >= 3 {
                            assert_eq!(
                                outcome.metadata[key]["sources"]["tests"],
                                usize::from(pass)
                            );
                        }
                        if !pass {
                            assert_eq!(
                                outcome.diagnostics[0].evidence["assertion"],
                                "forbid_pattern"
                            );
                        }
                    }
                });
            }
        });
        let mut changed = file_snapshot();
        changed.files.get_mut("src/lib.rs").unwrap().bytes = b"#[test] fn other() {}\n".to_vec();
        changed.identity.content_digest = snapshot::content_digest(&changed.files);
        changed.changes = snapshot::compare_files(&BTreeMap::new(), &changed.files);
        let handle = good.entry("inventory").unwrap().1.unwrap();
        assert_eq!(
            checked_result(&handle, &changed).verdict,
            Some(domain::Verdict::Fail)
        );
        assert_eq!(
            checked_result(&handle, &snapshot).verdict,
            Some(domain::Verdict::Pass)
        );
    }
}

#[test]
fn editable_rules_block_inconsistent_counts_and_invalid_required_paths_before_measurement() {
    let snapshot = file_snapshot();
    for version in 1..=4 {
        let mut rule = file_rule(version);
        match version {
            2 | 3 => rule["expression"] = json!({"op":"bool","value":true}),
            4 => rule["assertion"] = json!({"op":"bool","value":true}),
            _ => {}
        }
        for assertions in [
            json!({"required_paths":["src/lib.rs","src/lib.rs"]}),
            json!({"required_paths":["src/*.rs"]}),
            json!({"required_paths":["../file"]}),
            json!({"required_paths":["src//lib.rs"]}),
            json!({"required_paths":(0..257).map(|i| format!("src/{i}.rs")).collect::<Vec<_>>()}),
            json!({"min_count":2,"max_count":1}),
        ] {
            rule["then"] = assertions;
            assert_invalid_rule(rule.clone(), &snapshot);
        }
        rule["then"] = json!({"required_paths":["src/lib.rs"], "min_count":1,"max_count":1});
        let valid =
            config::rule_schema::parse_validated(&serde_json::to_vec(&rule).unwrap()).unwrap();
        let direct =
            adapters::custom_rules::evaluate(valid.definition(), &Default::default(), &snapshot);
        assert_eq!(direct.verdict, Some(domain::Verdict::Pass));
        assert_eq!(json!(direct), json!(checked_result(&valid, &snapshot)));
    }
}
