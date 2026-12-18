mod common;
#[path = "common/reviews.rs"]
mod reviews;
use common::*;
use serde_json::{Value, json};
use std::path::Path;

const SOURCE: &str = "# Tests\nAdd at least one named test for the changed behavior.\n";

fn evaluate_paths(
    expression: &Value,
    files: &[&str],
    docs: &[&str],
) -> (
    anyhow::Result<qualitygate::rule_evaluation::operators_v3::Outcome>,
    anyhow::Result<qualitygate::rule_evaluation::operators_v4::Outcome>,
) {
    use qualitygate::{
        rule_catalog::operator_v4::SourceType,
        rule_evaluation::{operators_v2 as v2, operators_v3 as v3, operators_v4 as v4},
    };
    use std::collections::BTreeMap;
    let mut named = BTreeMap::new();
    let mut typed = BTreeMap::new();
    for (name, paths) in [("entities", files), ("docs", docs)] {
        let entities = paths
            .iter()
            .map(|path| v2::Entity {
                name: path,
                text: "",
                path: Some(path),
                range: None,
            })
            .collect();
        named.insert(
            name.to_owned(),
            v3::Collection {
                entities,
                complete: true,
            },
        );
        let records = paths
            .iter()
            .map(|path| v4::Record::syntax(path, "", Some(path), None))
            .collect();
        typed.insert(
            name.to_owned(),
            v4::Collection {
                records,
                complete: true,
                source_type: SourceType::Syntax,
            },
        );
    }
    (
        v3::evaluate(&serde_json::from_value(expression.clone()).unwrap(), &named),
        v4::evaluate(&serde_json::from_value(expression.clone()).unwrap(), &typed),
    )
}

#[test]
fn v3_and_v4_path_sets_agree_with_independent_membership_and_budget_limits() {
    use std::collections::BTreeSet;
    let project = |input: Value| {
        json!({
            "op":"map", "input":input, "as":"file",
            "body":{"op":"field","of":{"op":"var","name":"file"},"name":"path"}
        })
    };
    let left = project(json!({"op":"entities"}));
    let right = project(json!({"op":"source","name":"docs"}));
    let subset = json!({"op":"subset","left":left,"right":right});
    let difference = json!({"op":"difference","left":left,"right":right});
    let cases: &[&[&str]] = &[
        &[],
        &["a.rs"],
        &["a.rs", "a.rs", "模块.rs", "b.rs"],
        &["b.rs", "模块.rs", "a.rs"],
        &[
            "z.rs",
            "é.rs",
            "z.rs",
            "e\u{301}.rs",
            "a.rs",
            "c.rs",
            "c.rs",
            "b.rs",
        ],
    ];
    for &files in cases {
        for &docs in cases {
            let file_set: BTreeSet<_> = files.iter().collect();
            let doc_set: BTreeSet<_> = docs.iter().collect();
            let missing = file_set.difference(&doc_set).count();
            let count = json!({
                "op":"compare","relation":"eq","left":{"op":"count","input":difference},
                "right":{"op":"number","value":missing}
            });
            for (expression, expected) in [(&subset, missing == 0), (&count, true)] {
                let (v3, v4) = evaluate_paths(expression, files, docs);
                let (v3, v4) = (v3.unwrap(), v4.unwrap());
                assert_eq!(v3.passed, expected, "{files:?} vs {docs:?}");
                assert_eq!(v4.passed, expected, "{files:?} vs {docs:?}");
                assert_eq!(v3.sources, v4.sources);
                assert_eq!(v3.operations, v4.operations);
                assert_eq!(v3.scanned_bytes, v4.scanned_bytes);
                assert_eq!(
                    v3.missing_items.as_ref().map(|items| items.total),
                    v4.missing_items.as_ref().map(|items| items.total)
                );
            }
        }
    }
}

#[test]
fn v3_and_v4_limit_false_observations_after_counting_the_root() {
    let expression = json!({
        "op":"all","input":{"op":"entities"},"as":"item",
        "predicate":{"op":"bool","value":false}
    });
    for count in [0, 62, 63, 64, 65] {
        let (v3, v4) = evaluate_paths(&expression, &vec!["src/例.rs"; count], &[]);
        let v3 = v3.unwrap();
        let v4 = v4.unwrap();
        assert_eq!(v3.operations, v4.operations);
        let observations = count + usize::from(count > 0);
        for (root, outcome) in [("/expression", json!(v3)), ("/assertion", json!(v4))] {
            assert_eq!(outcome["passed"], count == 0);
            let retained = outcome["false_observations"].as_array().unwrap();
            assert_eq!(retained.len(), observations.min(64));
            assert_eq!(
                outcome["omitted_observations"],
                observations.saturating_sub(64)
            );
            for (index, observation) in retained.iter().enumerate() {
                if index == count {
                    assert_eq!(
                        observation,
                        &json!({
                            "expression_path":root,"current":null,"bindings":{}
                        })
                    );
                } else {
                    assert_eq!(observation["expression_path"], format!("{root}/predicate"));
                    let current = &observation["current"];
                    assert_eq!(current["entity_index"], index);
                    assert_eq!(current["source"], "entities");
                    assert_eq!(current["file"], "src/例.rs");
                    assert_eq!(observation["bindings"], json!({"item":current}));
                }
            }
        }
    }
}

#[test]
fn filtered_paths_keep_original_indices_and_lexical_bindings_in_both_versions() {
    let selected = json!({
        "op":"filter","input":{"op":"entities"},"as":"candidate",
        "predicate":{"op":"matches","value":{"op":"field","name":"path"},"pattern":"^src/"}
    });
    let doc_path = json!({
        "op":"replace_suffix","from":".rs","to":".md",
        "value":{"op":"replace_prefix","from":"src/","to":"docs/",
            "value":{"op":"field","of":{"op":"var","name":"file"},"name":"path"}}
    });
    let expression = json!({
        "op":"all","input":selected,"as":"file","predicate":{
            "op":"any","input":{"op":"source","name":"docs"},"as":"doc","predicate":{
                "op":"compare","relation":"eq","left":doc_path,"right":{"op":"field","name":"path"}
            }
        }
    });
    let files = ["src/例.rs", "ignore.rs", "src/missing.rs"];
    let (v3, v4) = evaluate_paths(&expression, &files, &["docs/例.md", "docs/other.md"]);
    let v3 = v3.unwrap();
    let v4 = v4.unwrap();
    assert!(!v3.passed && !v4.passed);
    assert_eq!(v3.operations, v4.operations);
    assert_eq!(v3.scanned_bytes, v4.scanned_bytes);
    for (root, observations) in [
        ("/expression", json!(v3.false_observations)),
        ("/assertion", json!(v4.false_observations)),
    ] {
        // One rejected filter item, three failed pairs, one failed any and the root.
        let rows = observations.as_array().unwrap();
        assert_eq!(rows.len(), 6);
        assert_eq!(
            rows[0]["expression_path"],
            format!("{root}/input/predicate")
        );
        assert_eq!(rows[0]["bindings"], json!({"candidate":rows[0]["current"]}));
        assert_eq!(rows[0]["current"]["entity_index"], 1);
        for (row, (file, doc)) in rows[1..4].iter().zip([(0, 1), (2, 0), (2, 1)]) {
            assert_eq!(
                row["expression_path"],
                format!("{root}/predicate/predicate")
            );
            let bindings = &row["bindings"];
            assert_eq!(bindings.as_object().unwrap().len(), 2);
            assert_eq!(bindings["file"]["source"], "entities");
            assert_eq!(bindings["file"]["entity_index"], file);
            assert_eq!(bindings["doc"]["source"], "docs");
            assert_eq!(bindings["doc"]["entity_index"], doc);
            assert_eq!(bindings["doc"], row["current"]);
        }
        assert_eq!(rows[4]["expression_path"], format!("{root}/predicate"));
        assert_eq!(rows[4]["current"]["entity_index"], 2);
        assert_eq!(rows[4]["bindings"], json!({"file":rows[4]["current"]}));
        assert_eq!(
            rows[5],
            json!({"expression_path":root,"bindings":{},"current":null})
        );
    }

    // The first source also matches despite an extra document that is not a match.
    let (v3, v4) = evaluate_paths(&expression, &files, &["docs/例.md", "docs/missing.md"]);
    assert!(v3.unwrap().passed && v4.unwrap().passed);
}

#[test]
fn decisive_boolean_operands_cannot_hide_exhausted_v3_or_v4_loops() {
    let expression = json!({"op":"or","args":[
        {"op":"bool","value":true},
        {"op":"all","input":{"op":"entities"},"predicate":{
            "op":"any","input":{"op":"entities"},"predicate":{"op":"bool","value":false}
        }}
    ]});
    for count in [4, 240] {
        let (v3, v4) = evaluate_paths(&expression, &vec!["a.rs"; count], &[]);
        if count == 4 {
            assert!(v3.unwrap().passed && v4.unwrap().passed);
        } else {
            for error in [v3.unwrap_err(), v4.unwrap_err()] {
                assert!(error.to_string().contains("100000 operations"), "{error:#}");
            }
        }
    }
}

#[test]
fn shared_walk_charges_each_string_and_operand_in_a_decided_branch() {
    let program = json!({"op":"or","args":[
        {"op":"bool","value":true},
        {"op":"in","value":{"op":"concat","args":[
            {"op":"string","value":"甲"},{"op":"string","value":"!"}
        ]},"set":[{"type":"string","value":"甲!"},{"type":"string","value":"no"}]},
        {"op":"not","arg":{"op":"matches","pattern":"^ab$","value":{
            "op":"replace","value":{"op":"string","value":"a界"},"from":"界","to":"b"
        }}},
        {"op":"compare","left":{"op":"number","value":i64::MIN},"relation":"lt",
            "right":{"op":"number","value":i64::MAX}}
    ]});
    let (v3, v4) = evaluate_paths(&program, &[], &[]);
    for (root, outcome) in [
        ("/expression", json!(v3.unwrap())),
        ("/assertion", json!(v4.unwrap())),
    ] {
        // 13 expression nodes plus both membership probes and the integer comparison.
        assert_eq!(outcome["operations"], 16);
        // Concat scans 4 bytes, membership compares 8 and 6, replace scans 7 + 4,
        // and the regex sees the two output bytes.
        assert_eq!(outcome["scanned_bytes"], 31);
        // Literals, concat and membership cost 12 + 6. Replacement costs 4 + 2 + 2.
        assert_eq!(outcome["materialized_bytes"], 26);
        assert_eq!(outcome["passed"], true);
        assert_eq!(
            outcome["false_observations"],
            json!([{
                "expression_path":format!("{root}/args/2"), "current":null, "bindings":{}
            }])
        );
    }
}

#[test]
fn v3_and_v4_membership_preserves_booleans_and_adjacent_large_integers() {
    // Converting this odd integer to f64 would make it equal to its lower neighbor.
    let odd = (1_i64 << 53) + 1;
    let neighbors = [json!(odd - 1), json!(odd + 1)];
    for (kind, value, set, passed, observation) in [
        (
            "bool",
            json!(false),
            vec![json!(false), json!(true)],
            true,
            Some("/value"),
        ),
        ("bool", json!(true), vec![json!(false)], false, Some("")),
        ("bool", json!(true), vec![json!(true)], true, None),
        ("number", json!(odd), neighbors.to_vec(), false, Some("")),
        ("number", json!(odd - 1), vec![json!(odd)], false, Some("")),
        ("number", json!(odd + 1), neighbors.to_vec(), true, None),
    ] {
        let choices: Vec<_> = set
            .into_iter()
            .map(|item| json!({"type":kind,"value":item}))
            .collect();
        let expression = json!({"op":"in","value":{"op":kind,"value":value},"set":choices});
        let (v3, v4) = evaluate_paths(&expression, &[], &[]);
        for (root, outcome) in [
            ("/expression", json!(v3.unwrap())),
            ("/assertion", json!(v4.unwrap())),
        ] {
            assert_eq!(outcome["passed"], passed, "{expression}");
            // The in node, its operand and one comparison per candidate, even after a match.
            assert_eq!(outcome["operations"], 2 + choices.len());
            assert_eq!(outcome["scanned_bytes"], 0);
            assert_eq!(outcome["materialized_bytes"], 0);
            let observed = outcome["false_observations"].as_array().unwrap();
            assert_eq!(observed.len(), usize::from(observation.is_some()));
            if let Some(suffix) = observation {
                assert_eq!(observed[0]["expression_path"], format!("{root}{suffix}"));
            }
        }
    }
}

#[test]
fn v3_and_v4_check_scalar_types_even_after_a_decisive_boolean() {
    let mixed = json!({"op":"in","value":{"op":"bool","value":true},"set":[
        {"type":"bool","value":true},{"type":"number","value":1}
    ]});
    let field = json!({"op":"matches","pattern":"^src/","value":{
        "op":"field","name":"path","of":{"op":"string","value":"src/lib.rs"}
    }});
    for (invalid, expected) in [
        (mixed, "type mismatch"),
        (field, "Fields require an entity"),
    ] {
        let program = json!({"op":"or","args":[{"op":"bool","value":true},invalid]});
        let (v3, v4) = evaluate_paths(&program, &[], &[]);
        for error in [v3.unwrap_err(), v4.unwrap_err()] {
            assert!(error.to_string().contains(expected), "{error:#}");
        }
    }
}

#[test]
fn both_versions_accept_exactly_the_operation_limit_and_block_one_step_later() {
    // Two negations, all and entities, then one source visit, iteration and
    // constant predicate per entity. 4 + 3 * 33,332 is exactly 100,000.
    let files = vec!["a"; 33_332];
    let at_limit = json!({"op":"not","arg":{"op":"not","arg":{
        "op":"all","input":{"op":"entities"},"predicate":{"op":"bool","value":true}
    }}});
    let (v3, v4) = evaluate_paths(&at_limit, &files, &[]);
    let (v3, v4) = (v3.unwrap(), v4.unwrap());
    assert!(v3.passed && v4.passed);
    assert_eq!((v3.operations, v4.operations), (100_000, 100_000));
    let over_limit = json!({"op":"not","arg":at_limit});
    let (v3, v4) = evaluate_paths(&over_limit, &files, &[]);
    for error in [v3.unwrap_err(), v4.unwrap_err()] {
        assert_eq!(error.to_string(), "Expression exceeded 100000 operations");
    }
}

#[test]
fn full_depth_paths_retain_argument_indices_even_in_decided_boolean_branches() {
    use qualitygate::{
        rule_catalog::operator_v4::SourceType,
        rule_evaluation::{operators_v2 as v2, operators_v3 as v3, operators_v4 as v4},
    };
    use std::collections::BTreeMap;

    let mut args = vec![json!({"op":"bool","value":true}); 12];
    let mut nested = json!({"op":"bool","value":false});
    for _ in 0..15 {
        nested = json!({"op":"not","arg":nested});
    }
    args.push(nested);
    let expr = json!({"op":"or","args":args});
    let v2 = v2::evaluate(
        &serde_json::from_value(expr.clone()).unwrap(),
        v2::Facts {
            entities: &[],
            complete: true,
        },
    )
    .unwrap();
    let named = BTreeMap::from([(
        "entities".to_owned(),
        v3::Collection {
            entities: vec![],
            complete: true,
        },
    )]);
    let typed = BTreeMap::from([(
        "entities".to_owned(),
        v4::Collection {
            records: vec![],
            complete: true,
            source_type: SourceType::Syntax,
        },
    )]);
    let v3 = v3::evaluate(&serde_json::from_value(expr.clone()).unwrap(), &named).unwrap();
    let v4 = v4::evaluate(&serde_json::from_value(expr).unwrap(), &typed).unwrap();
    for (root, result) in [
        ("/expression", json!(v2)),
        ("/expression", json!(v3)),
        ("/assertion", json!(v4)),
    ] {
        assert_eq!(result["passed"], true);
        assert_eq!(result["operations"], 29);
        assert_eq!(result["omitted_observations"], 0);
        let observations = result["false_observations"].as_array().unwrap();
        assert_eq!(observations.len(), 8);
        for (index, observed) in observations.iter().enumerate() {
            let suffix = "/arg".repeat(15 - 2 * index);
            assert_eq!(
                observed["expression_path"],
                format!("{root}/args/12{suffix}")
            );
        }
    }
}

#[test]
fn sibling_bindings_keep_source_relative_indices_and_release_inner_names() {
    use qualitygate::{
        rule_catalog::operator_v4::SourceType,
        rule_evaluation::{operators_v2 as v2, operators_v3 as v3, operators_v4 as v4},
    };
    use std::collections::BTreeMap;

    let input = json!({"op":"source","name":"tests"});
    let name = |binding| json!({"op":"field","name":"name","of":{"op":"var","name":binding}});
    let expr = json!({"op":"or","args":[
        {"op":"all","input":{"op":"entities"},"as":"item","predicate":{
            "op":"any","input":input,"as":"candidate","predicate":{
                "op":"compare","relation":"eq","left":name("item"),"right":name("candidate")}}},
        {"op":"all","input":input,"as":"item","predicate":{
            "op":"compare","relation":"eq","left":name("item"),"right":{"op":"string","value":"ready"}}}
    ]});
    let make = |name, file| v2::Entity {
        name,
        path: Some(file),
        text: "",
        range: None,
    };
    let sources = BTreeMap::from([
        (
            "entities".to_owned(),
            v3::Collection {
                entities: vec![make("ready", "src/order.rs")],
                complete: true,
            },
        ),
        (
            "tests".to_owned(),
            v3::Collection {
                entities: vec![make("ready", "tests/a.rs"), make("other", "tests/b.rs")],
                complete: true,
            },
        ),
    ]);
    let typed = sources
        .iter()
        .map(|(name, source)| {
            (
                name.clone(),
                v4::Collection {
                    records: source
                        .entities
                        .iter()
                        .map(|e| v4::Record::syntax(e.name, e.text, e.path, e.range))
                        .collect(),
                    complete: true,
                    source_type: SourceType::Syntax,
                },
            )
        })
        .collect();
    let v3 = v3::evaluate(&serde_json::from_value(expr.clone()).unwrap(), &sources).unwrap();
    let v4 = v4::evaluate(&serde_json::from_value(expr).unwrap(), &typed).unwrap();
    for (root, result) in [("/expression", json!(v3)), ("/assertion", json!(v4))] {
        // The first candidate already satisfies "any". Its second iteration
        // and the sibling "all" still produce distinct false observations.
        assert_eq!(result["passed"], true);
        let observed = result["false_observations"].as_array().unwrap();
        assert_eq!(observed.len(), 3);
        let nested = &observed[0];
        let sibling = &observed[1];
        assert_eq!(
            nested["expression_path"],
            format!("{root}/args/0/predicate/predicate")
        );
        assert_eq!(nested["bindings"]["item"]["source"], "entities");
        assert_eq!(nested["bindings"]["item"]["entity_index"], 0);
        assert_eq!(nested["bindings"]["candidate"], sibling["bindings"]["item"]);
        assert_eq!(
            sibling["expression_path"],
            format!("{root}/args/1/predicate")
        );
        assert_eq!(sibling["bindings"].as_object().unwrap().len(), 1);
        assert_eq!(sibling["bindings"]["item"], sibling["current"]);
        assert_eq!(sibling["current"]["source"], "tests");
        assert_eq!(sibling["current"]["entity_index"], 1);
        assert_eq!(sibling["current"]["file"], "tests/b.rs");
        assert_eq!(observed[2]["expression_path"], format!("{root}/args/1"));
        assert_eq!(observed[2]["bindings"], json!({}));
        assert!(observed[2]["current"].is_null());
    }
}

#[test]
fn historical_cargo_v4_paths_share_the_evaluator_collection_type() {
    use qualitygate::{
        rule_catalog::{operator_v4::Expr, operator_v4_types::SourceType},
        rule_evaluation::{operators_v4, operators_v4_facts},
    };
    use std::collections::BTreeMap;

    let collection = operators_v4_facts::Collection {
        records: Vec::new(),
        complete: true,
        source_type: SourceType::Syntax,
    };
    let inputs = BTreeMap::from([("entities".to_owned(), collection)]);
    assert!(
        operators_v4::evaluate(&Expr::Bool { value: true }, &inputs)
            .unwrap()
            .passed
    );
}

fn candidate(expression: Value) -> Value {
    json!({"schema_version":2,"id":"test-contract","version":1,
        "source":{"document":"AGENTS.md","section":"Tests","content_hash":qualitygate::snapshot::digest(SOURCE.as_bytes())},
        "language":["rust"],"requires_capabilities":["test_methods"],"when":{"entity":"test_method"},
        "expression":expression,"fix":"Add a test named test_ for the changed behavior"})
}
fn program() -> Value {
    json!({"op":"and","args":[
        {"op":"compare","left":{"op":"count","input":{"op":"entities"}},"relation":"ge","right":{"op":"number","value":1}},
        {"op":"all","input":{"op":"entities"},"predicate":{"op":"matches","value":{"op":"field","name":"name"},"pattern":"^test_"}}
    ]})
}
fn write_candidate(root: &Path, value: &Value) {
    std::fs::write(
        root.join("candidate.yaml"),
        serde_norway::to_string(value).unwrap(),
    )
    .unwrap();
}
fn setup() -> tempfile::TempDir {
    let root = fixture();
    std::fs::write(root.path().join("AGENTS.md"), SOURCE).unwrap();
    write_candidate(root.path(), &candidate(program()));
    let generated = report(
        &cli(
            root.path(),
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
    assert_eq!(generated["schema_id"], "urn:qualitygate:project-rule:2");
    std::fs::write(root.path().join("qualitygate.yaml"),"schema_version: 1\nrulesets: []\ncustom_rules: qualitygate/rules\nrules: {test-contract: {}}\n").unwrap();
    reviews::record(root.path()).unwrap();
    std::fs::create_dir(root.path().join("src")).unwrap();
    root
}
fn check(root: &Path, code: i32) -> Value {
    report(&cli(root, &["check", "--format", "json"]), code)
}

#[test]
fn v2_operators_compose_ast_and_regex_without_changing_the_v1_schema() {
    let root = setup();
    let root = root.path();
    let empty = check(root, 1);
    assert_eq!(empty["checks"][0]["metadata"]["expression"]["entities"], 0);
    std::fs::write(
        root.join("src/lib.rs"),
        "// #[test] fn test_fake() {}\n#[test] fn bad_name() {}\n",
    )
    .unwrap();
    let bad = check(root, 1);
    assert_eq!(bad["checks"][0]["metadata"]["expression"]["entities"], 1);
    let observation = &bad["checks"][0]["metadata"]["expression"]["false_observations"][0];
    assert_eq!(
        observation["expression_path"],
        "/expression/args/1/predicate"
    );
    assert_eq!(observation["file"], "src/lib.rs");
    assert_eq!(observation["range"]["start_line"], 2);
    std::fs::write(
        root.join("src/lib.rs"),
        "#[test] fn test_behavior() { assert!(true); }\n",
    )
    .unwrap();
    let passed = check(root, 0);
    assert_eq!(
        passed["checks"][0]["metadata"]["expression"]["passed"],
        true
    );
    let schema = report(&cli(root, &["schema", "operator-rule"]), 0);
    assert_eq!(
        schema,
        serde_json::from_str::<Value>(include_str!(
            "../skills/qualitygate-cli/references/schemas/operator-rule.schema.json"
        ))
        .unwrap()
    );
    assert!(
        jsonschema::draft202012::new(&schema)
            .unwrap()
            .is_valid(&candidate(program()))
    );
    let v1 = report(&cli(root, &["rules", "schema"]), 0);
    assert_eq!(v1["$id"], "urn:qualitygate:project-rule:1");
    assert!(
        !jsonschema::draft202012::new(&v1)
            .unwrap()
            .is_valid(&candidate(program()))
    );
    let mut old = candidate(program());
    old["schema_version"] = json!(1);
    old["then"] = json!({"min_count":1});
    write_candidate(root, &old);
    report(
        &cli(
            root,
            &["rules", "validate", "candidate.yaml", "--format", "json"],
        ),
        1,
    );
    old.as_object_mut().unwrap().remove("expression");
    write_candidate(root, &old);
    report(
        &cli(
            root,
            &["rules", "validate", "candidate.yaml", "--format", "json"],
        ),
        0,
    );
}

#[test]
fn v2_authoring_binds_the_actual_schema_and_rejects_invalid_types_and_budgets() {
    let root = setup();
    let root = root.path();
    let validated = report(
        &cli(
            root,
            &["rules", "validate", "candidate.yaml", "--format", "json"],
        ),
        0,
    );
    assert_eq!(
        validated["files"][0]["schema_id"],
        "urn:qualitygate:project-rule:2"
    );
    let family = report(&cli(root, &["schema", "project-rule-family"]), 0);
    assert_eq!(validated["schema_id"], family["$id"]);
    assert_eq!(
        validated["schema_digest"],
        qualitygate::snapshot::digest(&serde_json::to_vec(&family).unwrap())
    );
    let validator = jsonschema::draft202012::new(&family).unwrap();
    assert!(validator.is_valid(&candidate(program())));
    let mut old = candidate(program());
    old["schema_version"] = json!(1);
    old["id"] = json!("old-contract");
    old["then"] = json!({"min_count":1});
    old.as_object_mut().unwrap().remove("expression");
    assert!(validator.is_valid(&old));
    std::fs::write(
        root.join("qualitygate/rules/old-contract.yaml"),
        serde_norway::to_string(&old).unwrap(),
    )
    .unwrap();
    let mixed = report(
        &cli(
            root,
            &["rules", "validate", "qualitygate/rules", "--format", "json"],
        ),
        0,
    );
    assert_eq!(mixed["schema_id"], family["$id"]);
    assert_eq!(mixed["files"].as_array().unwrap().len(), 2);
    let mut nested = json!({"op":"bool","value":true});
    for _ in 0..17 {
        nested = json!({"op":"not","arg":nested});
    }
    for expression in [
        json!({"op":"all","input":{"op":"number","value":1},"predicate":{"op":"bool","value":true}}),
        json!({"op":"field","name":"name"}),
        json!({"op":"eval","code":"return true"}),
        json!({"op":"bool","value":true,"extra":1}),
        json!({"op":"matches","value":{"op":"string","value":"x"},"pattern":"["}),
        nested,
    ] {
        write_candidate(root, &candidate(expression));
        report(
            &cli(
                root,
                &["rules", "validate", "candidate.yaml", "--format", "json"],
            ),
            1,
        );
    }
    let mut missing = candidate(program());
    missing.as_object_mut().unwrap().remove("expression");
    write_candidate(root, &missing);
    report(
        &cli(
            root,
            &["rules", "validate", "candidate.yaml", "--format", "json"],
        ),
        1,
    );
}

#[test]
fn parser_and_required_fact_gaps_cannot_be_hidden_by_a_true_expression() {
    let root = setup();
    let root = root.path();
    let mut rule = candidate(json!({"op":"not","arg":{"op":"bool","value":false}}));
    std::fs::write(
        root.join("qualitygate/rules/test-contract.yaml"),
        serde_norway::to_string(&rule).unwrap(),
    )
    .unwrap();
    reviews::record(root).unwrap();
    std::fs::write(root.join("src/lib.rs"), "#[test] fn broken( {\n").unwrap();
    let malformed = check(root, 2);
    assert!(malformed["checks"][0]["verdict"].is_null());
    assert!(malformed["checks"][0]["metadata"]["expression"].is_null());
    std::fs::write(root.join("src/lib.rs"), "#[test] fn test_behavior() {}\n").unwrap();
    rule["requires_capabilities"] = json!(["test_methods", "dependency_resolution"]);
    std::fs::write(
        root.join("qualitygate/rules/test-contract.yaml"),
        serde_norway::to_string(&rule).unwrap(),
    )
    .unwrap();
    reviews::record(root).unwrap();
    let missing = check(root, 2);
    assert!(missing.to_string().contains("dependency_resolution"));
    assert!(missing["checks"][0]["verdict"].is_null());
}

#[test]
fn source_changes_and_staged_selection_bind_expression_results_to_the_selected_snapshot() {
    let root = setup();
    let root = root.path();
    std::fs::write(root.join("src/lib.rs"), "#[test] fn test_behavior() {}\n").unwrap();
    git(root, &["add", "."]);
    let staged = report(&cli(root, &["check", "--staged", "--format", "json"]), 0);
    std::fs::write(root.join("src/lib.rs"), "#[test] fn bad_name() {}\n").unwrap();
    report(&cli(root, &["check", "--staged", "--format", "json"]), 0);
    let changed = check(root, 1);
    assert_ne!(
        staged["snapshot"]["content_digest"],
        changed["snapshot"]["content_digest"]
    );
    std::fs::write(root.join("AGENTS.md"), "# Tests\nChanged requirement.\n").unwrap();
    assert!(
        check(root, 2)["checks"][0]["execution"]["reason"]
            .as_str()
            .unwrap()
            .contains("digest changed")
    );
}

#[test]
fn operator_exhaustion_is_incomplete_and_retains_fixed_assertion_violations() {
    let root = setup();
    let root = root.path();
    let mut rule = candidate(json!({"op":"all","input":{"op":"entities"},"predicate":{
        "op":"all","input":{"op":"entities"},"predicate":{"op":"bool","value":true}}}));
    rule["then"] = json!({"min_count":400});
    std::fs::write(
        root.join("qualitygate/rules/test-contract.yaml"),
        serde_norway::to_string(&rule).unwrap(),
    )
    .unwrap();
    reviews::record(root).unwrap();
    let source = (0..300)
        .map(|i| format!("#[test] fn test_{i}() {{}}\n"))
        .collect::<String>();
    std::fs::write(root.join("src/lib.rs"), source).unwrap();
    let exhausted = check(root, 2);
    let result = &exhausted["checks"][0];
    assert!(result["verdict"].is_null());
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
}

#[tokio::test]
async fn unused_declared_project_facts_still_require_a_supported_snapshot_binding() {
    let root = setup();
    let snapshot = qualitygate::snapshot::capture(
        root.path(),
        &qualitygate::snapshot::Selection::Worktree {
            base: "HEAD".into(),
        },
    )
    .await
    .unwrap();
    let mut value = candidate(json!({"op":"bool","value":true}));
    value["requires_capabilities"] = json!(["test_methods", "dependency_resolution"]);
    let rule =
        qualitygate::config::rule_schema::parse(&serde_json::to_vec(&value).unwrap()).unwrap();
    let project = json!({"schema_version":1,"ecosystem":"maven","root":".","manifest":"pom.xml","coordinate":"fixture",
        "source_root":"src/main/java","test_source_root":"src/test/java","declared":[],"resolved":[],
        "producer_check":"fixture-producer","snapshot_digest":snapshot.identity.content_digest});
    for (field, invalid) in [
        ("schema_version", json!(99)),
        ("ecosystem", json!("unknown")),
        ("snapshot_digest", json!("another snapshot")),
    ] {
        let mut facts = project.clone();
        facts[field] = invalid;
        let facts = serde_json::from_value(facts).unwrap();
        let result = qualitygate::adapters::custom_rules::evaluate_with_projects(
            &rule,
            &qualitygate::config::RuleSetting::default(),
            &snapshot,
            &[facts],
        );
        assert!(result.verdict.is_none());
        assert!(
            result
                .execution
                .reason
                .unwrap()
                .contains("Required project facts")
        );
    }
}

#[path = "operators/membership.rs"]
mod membership;

#[path = "operators/v3.rs"]
mod v3;
