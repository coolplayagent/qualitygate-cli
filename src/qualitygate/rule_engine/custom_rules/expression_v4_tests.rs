use super::*;
use crate::rule_catalog::operator_v4::Expr;
use crate::tool_evidence::decimal::Decimal;
use serde_json::json;
use std::sync::Arc;

fn snapshot() -> Snapshot {
    snapshot_with(b"fn left() {\n}\nfn right() {\n}\n")
}

fn snapshot_with(bytes: &[u8]) -> Snapshot {
    let files = BTreeMap::from([(
        "src/lib.rs".into(),
        crate::snapshot::File {
            bytes: bytes.to_vec(),
            executable: false,
        },
    )]);
    Snapshot {
        scope_evidence: Default::default(),
        root: "/repo".into(),
        identity: crate::snapshot::Identity {
            verification_digest: None,
            mode: "worktree".into(),
            base: "base".into(),
            head: "head".into(),
            content_digest: crate::snapshot::content_digest(&files),
            merge_request: None,
        },
        changes: crate::snapshot::compare_files(&BTreeMap::new(), &files),
        files,
        base_files: BTreeMap::new(),
        path_filter: None,
        commits: vec![],
    }
}
fn rule() -> CustomRule {
    serde_json::from_value(json!({"schema_version":4,"id":"clone-limit","version":1,
        "source":{"document":"AGENTS.md","section":"Clones","content_hash":format!("sha256:{}","0".repeat(64))},
        "requires_capabilities":["files"],"when":{"entity":"file","change":"all"},"fix":"Remove clone",
        "fact_sources":{"pairs":{"producer":"scan","schema":"clone_pair","schema_version":1,"project":"app",
            "unit":"ratio","measurement":"clone-v1","similarity_floor":{"coefficient":"8","scale":1}}},
        "assertion":{"op":"all","input":{"op":"source","name":"pairs"},"as":"pair",
            "predicate":{"op":"compare","left":{"op":"field","name":"similarity"},"relation":"lt",
                "right":{"op":"decimal","value":{"coefficient":"8","scale":1}}}}})).unwrap()
}
fn collection() -> ToolFacts {
    let left = json!({"file":"src/lib.rs","start_line":1,"end_line":2,"symbol":"app::left"});
    let right = json!({"file":"src/lib.rs","start_line":3,"end_line":4,"symbol":"app::right"});
    serde_json::from_value(
        json!({"protocol_version":1,"schema":"clone_pair","schema_version":1,
        "producer":"scan","snapshot_digest":snapshot().identity.content_digest,"tool_id":"fixture","tool_version":"1",
        "artifact_digest":crate::snapshot::digest(b"artifact"),"scope":{"project":"app"},"complete":true,
        "inventory":{"files":["src/lib.rs"],"entities":[
            {"namespace":"app","name":"left","location":left},
            {"namespace":"app","name":"right","location":right}]},
        "clone_measurement":"clone-v1","records":[{"kind":"clone_pair","id":"pair",
            "left":left,"right":right,"similarity":{"coefficient":"81","scale":2},
            "unit":"ratio","measurement":"clone-v1","left_nodes":5,"right_nodes":5}]}),
    )
    .unwrap()
}
fn run(rule: &CustomRule, collection: Option<ToolFacts>) -> CheckResult {
    run_in(&snapshot(), rule, collection)
}

fn run_in(snapshot: &Snapshot, rule: &CustomRule, collection: Option<ToolFacts>) -> CheckResult {
    let inputs = collection.map(|facts| BTreeMap::from([("scan".into(), Arc::new(facts))]));
    super::super::evaluate_with_context(
        rule,
        &RuleSetting::default(),
        snapshot,
        &crate::rule_engine::evaluation_facts::RuleFacts {
            tool_facts: inputs.as_ref(),
            ..Default::default()
        },
    )
}
#[test]
fn prepared_clone_assertions_recheck_snapshot_and_complete_evidence_on_every_run() {
    let rule = rule();
    let checked =
        crate::config::rule_schema::parse_validated(&serde_json::to_vec(&rule).unwrap()).unwrap();
    let evaluate = |facts| {
        let inputs = BTreeMap::from([("scan".into(), Arc::new(facts))]);
        super::super::evaluate_validated(
            &checked,
            &RuleSetting::default(),
            &snapshot(),
            &BorrowedRuleFacts {
                tool_facts: Some(&inputs),
                ..Default::default()
            },
        )
    };
    let expected = run(&rule, Some(collection()));
    assert_eq!(expected.verdict, Some(Verdict::Fail));
    let expected = serde_json::to_vec(&expected).unwrap();
    assert_eq!(
        serde_json::to_vec(&evaluate(collection())).unwrap(),
        expected
    );
    let mut stale = collection();
    stale.snapshot_digest = "previous".into();
    let mut partial = collection();
    partial.complete = false;
    for invalid in [stale, partial] {
        let result = evaluate(invalid);
        assert_eq!(result.execution.status, ExecutionStatus::Blocked);
        assert_eq!(result.verdict, None);
        assert!(!result.metadata.contains_key("assertion"));
    }
    assert_eq!(
        serde_json::to_vec(&evaluate(collection())).unwrap(),
        expected
    );
}

#[test]
fn metric_sources_check_the_contract_and_validate_records_before_filtering() {
    let mut rule = rule();
    rule.fact_sources = serde_json::from_value(json!({"metrics":{
        "producer":"scan","schema":"function_metric","schema_version":1,
        "project":"app","target":"lib","configuration":"test",
        "metric":"cc","measurement":"complexity-v1","unit":"count"
    }}))
    .unwrap();
    rule.assertion = Some(Expr::Bool { value: true });
    let mut facts = collection();
    facts.schema = FactSchema::FunctionMetric;
    facts.scope.target = Some("lib".into());
    facts.scope.configuration = Some("test".into());
    facts.clone_measurement = None;
    facts.metric_definitions = serde_json::from_value(json!([
        {"metric":"cc","measurement":"complexity-v1","unit":"count"},
        {"metric":"lines","measurement":"lines-v1","unit":"count"}
    ]))
    .unwrap();
    let metric = |name: &str, measurement: &str| {
        serde_json::from_value(json!({
            "kind":"metric", "id":name, "location":facts.inventory.entities[0].location,
            "metric":name, "value":{"coefficient":"2","scale":0},
            "measurement":measurement, "unit":"count"
        }))
        .unwrap()
    };
    facts.records = vec![metric("cc", "complexity-v1"), metric("lines", "lines-v1")];
    // Both declared metrics are present for only the first of two functions.
    let missing = run(&rule, Some(facts.clone()));
    assert_eq!(missing.execution.status, ExecutionStatus::Blocked);
    assert!(missing.verdict.is_none());
    assert!(missing.execution.reason.unwrap().contains("every entity"));
    let mut omitted = facts.clone();
    let second = omitted.inventory.entities.pop().unwrap();
    let removed = run(&rule, Some(omitted.clone()));
    assert_eq!(removed.execution.status, ExecutionStatus::Blocked);
    assert_eq!(removed.verdict, None);
    assert!(
        removed
            .execution
            .reason
            .unwrap()
            .contains("function inventory")
    );

    let single = snapshot_with(b"fn left() {\n}\n");
    omitted
        .snapshot_digest
        .clone_from(&single.identity.content_digest);
    let complete = run_in(&single, &rule, Some(omitted));
    assert_eq!(complete.verdict, Some(Verdict::Pass), "{complete:?}");
    assert_eq!(complete.metadata["assertion"]["sources"]["metrics"], 1);

    let mut both = facts.clone();
    for record in &facts.records {
        let FactRecord::Metric(mut metric) = record.clone() else {
            unreachable!()
        };
        metric.id.push_str("-right");
        metric.location = second.location.clone();
        both.records.push(FactRecord::Metric(metric));
    }
    let restored = run(&rule, Some(both.clone()));
    assert_eq!(restored.verdict, Some(Verdict::Pass));
    assert_eq!(restored.metadata["assertion"]["sources"]["metrics"], 2);
    let facts = both.clone();
    both.records.pop(); // The missing line metric is outside the rule filter.
    let partial = run(&rule, Some(both));
    assert_eq!(partial.execution.status, ExecutionStatus::Blocked);
    assert_eq!(partial.verdict, None);

    for fault in [
        "scope",
        "definition",
        "unit",
        "measurement",
        "filtered_count",
        "filtered_location",
        "duplicate_metric",
        "duplicate_id",
        "duplicate_definition",
        "unknown_definition",
        "unknown_location",
        "no_tool",
        "no_version",
        "no_artifact",
    ] {
        let mut invalid = facts.clone();
        match fault {
            "scope" => invalid.scope.configuration = Some("release".into()),
            "definition" => invalid.metric_definitions[0].measurement = "new".into(),
            "no_tool" => invalid.tool_id.clear(),
            "no_version" => invalid.tool_version.clear(),
            "no_artifact" => invalid.artifact_digest.clear(),
            "duplicate_definition" => invalid
                .metric_definitions
                .push(invalid.metric_definitions[0].clone()),
            "duplicate_metric" => {
                let FactRecord::Metric(mut metric) = invalid.records[0].clone() else {
                    unreachable!()
                };
                metric.id.push_str("-other");
                invalid.records.push(FactRecord::Metric(metric));
            }
            "duplicate_id" => {
                let FactRecord::Metric(metric) = &mut invalid.records[1] else {
                    unreachable!()
                };
                metric.id = "cc".into();
            }
            "unknown_definition" => invalid.metric_definitions[1].metric = "branches".into(),
            _ => {
                let index = usize::from(fault.starts_with("filtered_"));
                let FactRecord::Metric(record) = &mut invalid.records[index] else {
                    unreachable!()
                };
                match fault {
                    "unknown_location" => record.location.symbol.push_str("_unexpected"),
                    "unit" => record.unit = "score".into(),
                    "measurement" => record.measurement = "new".into(),
                    "filtered_count" => record.value = Decimal::from_i64(-1),
                    _ => record.location.start_line = 0,
                }
            }
        }
        let result = run(&rule, Some(invalid));
        assert_eq!(result.execution.status, ExecutionStatus::Blocked, "{fault}");
        assert!(result.verdict.is_none() && !result.metadata.contains_key("assertion_inputs"));
    }
}

#[test]
fn clone_source_filters_preserve_both_locations_and_refuse_broader_acquisition_claims() {
    let rule = rule();
    let result = run(&rule, Some(collection()));
    assert_eq!(result.verdict, Some(Verdict::Fail), "{result:?}");
    assert_eq!(result.metadata["assertion"]["sources"]["pairs"], 1);
    let observations = result.metadata["assertion"]["false_observations"]
        .as_array()
        .unwrap();
    let located = observations
        .iter()
        .find(|observation| observation["bindings"]["pair"].is_object())
        .unwrap();
    assert_eq!(
        located["bindings"]["pair"]["related"][0]["symbol"],
        "app::left"
    );
    assert_eq!(
        located["bindings"]["pair"]["related"][1]["symbol"],
        "app::right"
    );

    for filter in ["floor", "lines", "nodes"] {
        let mut acquired = collection();
        match filter {
            "floor" => acquired.similarity_floor = Decimal::parse("0.82").unwrap(),
            "lines" => acquired.minimum_lines = 3,
            _ => acquired.minimum_nodes = 6,
        }
        let result = run(&rule, Some(acquired));
        assert_eq!(
            result.execution.status,
            ExecutionStatus::Blocked,
            "{filter}: {result:?}"
        );
        assert!(result.verdict.is_none());
    }
    let mut restricted = rule.clone();
    restricted
        .fact_sources
        .get_mut("pairs")
        .unwrap()
        .similarity_floor = Decimal::parse("0.82").unwrap();
    let empty = run(&restricted, Some(collection()));
    assert_eq!(empty.verdict, Some(Verdict::Pass));
    assert_eq!(empty.metadata["assertion"]["sources"]["pairs"], 0);
    restricted.assertion = Some(serde_json::from_value(json!({"op":"compare", "left":{"op":"count","input":{"op":"source","name":"pairs"}},"relation":"ge","right":{"op":"number","value":1}})).unwrap());
    assert_eq!(
        run(&restricted, Some(collection())).verdict,
        Some(Verdict::Fail)
    );
}
#[test]
fn missing_incomplete_malformed_and_misbound_sources_block_before_assertion_short_circuit() {
    let mut rule = rule();
    rule.assertion = Some(serde_json::from_value(json!({"op":"bool","value":true})).unwrap());
    assert_eq!(run(&rule, None).execution.status, ExecutionStatus::Blocked);
    for fault in [
        "incomplete",
        "protocol",
        "version",
        "snapshot",
        "producer",
        "scope",
        "measurement",
        "range",
        "precision",
        "similarity",
        "nodes",
        "universe",
    ] {
        let mut facts = collection();
        match fault {
            "incomplete" => facts.complete = false,
            "protocol" => facts.protocol_version = 2,
            "version" => facts.schema_version = 2,
            "snapshot" => facts.snapshot_digest = "old".into(),
            "producer" => facts.producer = "other".into(),
            "scope" => facts.scope.target = Some("//app:lib".into()),
            "measurement" => facts.clone_measurement = None,
            "universe" => facts.similarity_floor.scale = 19,
            _ => {
                let FactRecord::ClonePair(pair) = &mut facts.records[0] else {
                    unreachable!()
                };
                match fault {
                    "range" => pair.left.start_line = 0,
                    "precision" => pair.similarity.scale = 19,
                    "nodes" => pair.left_nodes = -1,
                    _ => pair.similarity = Decimal::from_i64(2),
                }
            }
        }
        let result = run(&rule, Some(facts));
        assert_eq!(
            result.execution.status,
            ExecutionStatus::Blocked,
            "{fault}: {result:?}"
        );
        assert!(result.verdict.is_none());
    }
}
#[test]
fn unfiltered_clone_evidence_must_account_for_every_pair_before_selection() {
    let mut rule = rule();
    // Every observation would be outside the rule's filter.
    let source = rule.fact_sources.get_mut("pairs").unwrap();
    source.similarity_floor = Decimal::from_i64(1);
    source.minimum_lines = 2;
    source.minimum_nodes = 1;
    let checked =
        crate::config::rule_schema::parse_validated(&serde_json::to_vec(&rule).unwrap()).unwrap();
    let evaluate = |facts| {
        let inputs = BTreeMap::from([("scan".into(), Arc::new(facts))]);
        super::super::evaluate_validated(
            &checked,
            &RuleSetting::default(),
            &snapshot(),
            &BorrowedRuleFacts {
                tool_facts: Some(&inputs),
                ..Default::default()
            },
        )
    };
    let complete = evaluate(collection());
    assert_eq!(complete.verdict, Some(Verdict::Pass));
    assert_eq!(complete.metadata["assertion"]["sources"]["pairs"], 0);
    for fault in [
        "missing",
        "repeated",
        "reversed",
        "self",
        "outside",
        "duplicate-name",
        "duplicate-location",
        "file",
        "file-repeated",
        "unknown-file",
        "floor",
        "nodes",
        "lines",
        "empty-id",
    ] {
        let mut facts = collection();
        match fault {
            "missing" => facts.records.clear(),
            "repeated" => facts.records.push(facts.records[0].clone()),
            "duplicate-name" => facts.inventory.entities[1].name = "left".into(),
            "duplicate-location" => {
                facts.inventory.entities[1].location = facts.inventory.entities[0].location.clone()
            }
            "file" => facts.inventory.files.clear(),
            "file-repeated" => facts.inventory.files.push("src/lib.rs".into()),
            "unknown-file" => facts.inventory.files.push("src/missing.rs".into()),
            _ => {
                let FactRecord::ClonePair(pair) = &mut facts.records[0] else {
                    unreachable!()
                };
                match fault {
                    "reversed" => std::mem::swap(&mut pair.left, &mut pair.right),
                    "self" => pair.right = pair.left.clone(),
                    "outside" => pair.right.symbol = "app::foreign".into(),
                    "floor" => facts.similarity_floor = Decimal::parse("0.85").unwrap(),
                    "nodes" => pair.left_nodes = 0,
                    "lines" => {
                        pair.right.end_line = pair.right.start_line;
                        facts.inventory.entities[1].location = pair.right.clone();
                    }
                    _ => pair.id.clear(),
                }
            }
        }
        if fault == "nodes" {
            facts.minimum_nodes = 1;
        }
        if fault == "lines" {
            facts.minimum_lines = 2;
        }
        let result = evaluate(facts);
        assert_eq!(result.execution.status, ExecutionStatus::Blocked, "{fault}");
        assert_eq!(result.verdict, None);
        assert!(!result.metadata.contains_key("assertion"));
    }
    // The producer's explicit lower bound can exclude an otherwise expected pair.
    let mut filtered = collection();
    filtered.similarity_floor = Decimal::parse("0.85").unwrap();
    filtered.records.clear();
    assert_eq!(evaluate(filtered).verdict, Some(Verdict::Pass));
    assert_eq!(evaluate(collection()).verdict, Some(Verdict::Pass));
}

fn empty_inventory_evaluator(rule: &CustomRule) -> impl Fn(&Snapshot, ToolFacts) -> CheckResult {
    let checked =
        crate::config::rule_schema::parse_validated(&serde_json::to_vec(rule).unwrap()).unwrap();
    let cache = crate::adapters::syntax::Cache::default();
    move |snapshot, mut facts| {
        facts
            .snapshot_digest
            .clone_from(&snapshot.identity.content_digest);
        facts.inventory.entities.clear();
        facts.records.clear();
        let tools = BTreeMap::from([("scan".into(), Arc::new(facts))]);
        let inputs = BorrowedRuleFacts {
            syntax: Some(&cache),
            tool_facts: Some(&tools),
            ..Default::default()
        };
        let result =
            super::super::evaluate_validated(&checked, &Default::default(), snapshot, &inputs);
        let direct = super::super::evaluate_borrowed(rule, &Default::default(), snapshot, &inputs);
        assert_eq!(json!(result), json!(direct));
        result
    }
}

#[test]
fn metric_envelopes_check_acquisition_bounds_even_without_records() {
    let mut rule = rule();
    rule.assertion = Some(Expr::Bool { value: true });
    rule.fact_sources = serde_json::from_value(json!({"metrics":{
        "producer":"scan","schema":"function_metric","schema_version":1,
        "project":"app","metric":"cc","measurement":"cc-v1","unit":"count"
    }}))
    .unwrap();
    let evaluate = empty_inventory_evaluator(&rule);
    let snapshot = snapshot_with(b"// no measured functions\n");
    let mut facts = collection();
    facts.schema = FactSchema::FunctionMetric;
    facts.clone_measurement = None;
    facts.metric_definitions = serde_json::from_value(json!([
        {"metric":"cc","measurement":"cc-v1","unit":"count"}
    ]))
    .unwrap();

    let malformed = |coefficient: &str, scale| Decimal {
        coefficient: coefficient.into(),
        scale,
    };
    for (lines, floor) in [
        (0, Decimal::from_i64(0)),
        (1, Decimal::from_i64(-1)),
        (1, Decimal::from_i64(2)),
        (1, malformed("0", 1)),
        (1, malformed("1", 19)),
    ] {
        let mut invalid = facts.clone();
        invalid.minimum_lines = lines;
        invalid.similarity_floor = floor.clone();
        let result = evaluate(&snapshot, invalid);
        assert_eq!(
            result.execution.status,
            ExecutionStatus::Blocked,
            "{lines} {floor:?}"
        );
        assert_eq!(result.verdict, None);
        assert!(!result.metadata.contains_key("assertion"));
    }
    for floor in [0, 1] {
        facts.similarity_floor = Decimal::from_i64(floor);
        assert_eq!(
            evaluate(&snapshot, facts.clone()).verdict,
            Some(Verdict::Pass)
        );
    }
}

#[test]
fn empty_producer_inventory_requires_empty_source_scope_even_for_constant_assertions() {
    let mut rule = rule();
    rule.assertion = Some(Expr::Bool { value: true });
    let evaluate = empty_inventory_evaluator(&rule);
    for (bytes, valid) in [
        ("fn left() {}\n", false),
        ("mod tests { fn excluded() {} }\n", true),
        ("fn broken(\n", false),
        ("mod tests { fn excluded() {} }\n", true),
    ] {
        let snapshot = snapshot_with(bytes.as_bytes());
        let result = evaluate(&snapshot, collection());
        if valid {
            assert_eq!(result.verdict, Some(Verdict::Pass));
            assert_eq!(result.metadata["assertion"]["sources"]["pairs"], 0);
        } else {
            assert_eq!(result.execution.status, ExecutionStatus::Blocked, "{bytes}");
            assert_eq!(result.verdict, None);
        }
    }
}

#[test]
fn a_consistent_inventory_and_pair_cannot_point_beyond_snapshot_lines() {
    let mut rule = rule();
    rule.fact_sources.get_mut("pairs").unwrap().similarity_floor = Decimal::from_i64(1);
    let valid = run(&rule, Some(collection()));
    assert_eq!(valid.verdict, Some(Verdict::Pass));
    assert_eq!(valid.metadata["assertion"]["sources"]["pairs"], 0);
    for end in [5, usize::MAX] {
        let mut facts = collection();
        let FactRecord::ClonePair(pair) = &mut facts.records[0] else {
            unreachable!()
        };
        pair.right.end_line = end;
        facts.inventory.entities[1].location = pair.right.clone();
        let rejected = run(&rule, Some(facts));
        assert_eq!(
            rejected.execution.status,
            ExecutionStatus::Blocked,
            "line {end}"
        );
        assert_eq!(rejected.verdict, None);
        assert!(
            rejected
                .execution
                .reason
                .unwrap()
                .contains("snapshot lines")
        );
    }
}

#[test]
fn a_nonempty_artifact_label_is_not_a_report_digest() {
    let mut facts = collection();
    facts.artifact_digest = "artifact".into();
    let rejected = run(&rule(), Some(facts));
    assert_eq!(rejected.execution.status, ExecutionStatus::Blocked);
    assert!(rejected.execution.reason.unwrap().contains("digest"));
    assert_eq!(rejected.verdict, None);
    assert_eq!(
        run(&rule(), Some(collection())).verdict,
        Some(Verdict::Fail)
    );
}

#[test]
fn inventory_rejects_expired_acquisition_and_uncaptured_files() {
    let mut facts = collection();
    let expired = Instant::now();
    assert!(CheckedInventory::new(&facts.inventory, expired).is_err());
    facts.inventory.files[0] = "different.rs".into();
    assert!(CheckedInventory::new(&facts.inventory, selection::Budget::new().deadline()).is_err());
}

#[test]
fn shared_envelopes_and_filtered_records_consume_each_rules_input_budget() {
    let mut rule = rule();
    rule.fact_sources.get_mut("pairs").unwrap().similarity_floor = Decimal::parse("0.9").unwrap();
    let mut facts = collection();
    facts.inventory.files[0] = "x".repeat(crate::domain::operator::MAX_FACT_BYTES);
    assert_eq!(
        run(&rule, Some(facts)).execution.status,
        ExecutionStatus::Blocked
    );
    let mut facts = collection();
    facts.records = vec![facts.records[0].clone(); crate::domain::operator::MAX_ENTITIES];
    // The entire input is charged before filtering or building a duplicate index.
    let result = run(&rule, Some(facts));
    assert_eq!(result.execution.status, ExecutionStatus::Blocked);
    assert!(result.execution.reason.unwrap().contains("32 MiB"));
}

#[test]
fn syntax_projection_is_reserved_while_original_subjects_are_retained() {
    let mut subject = Subject {
        name: "example".into(),
        text: "x".repeat(1024),
        file: Some("src/lib.rs".into()),
        range: None,
        identity: "example".into(),
        declaration: None,
        triggered: true,
    };
    let mut budget = selection::Budget::new();
    budget
        .reserve(
            subject.name.len(),
            subject.text.len(),
            subject.file.as_ref().unwrap().len(),
        )
        .unwrap();
    let projected = syntax_collection(std::slice::from_ref(&subject), &mut budget).unwrap();
    assert_eq!(projected.records.len(), 1);
    subject.text = "x".repeat(crate::domain::operator::MAX_FACT_BYTES / 2);
    let mut budget = selection::Budget::new();
    budget
        .reserve(
            subject.name.len(),
            subject.text.len(),
            subject.file.as_ref().unwrap().len(),
        )
        .unwrap();
    assert!(
        syntax_collection(&[subject], &mut budget)
            .err()
            .unwrap()
            .to_string()
            .contains("32 MiB")
    );
}

#[test]
fn same_file_in_distinct_target_configurations_retains_each_scope_and_requires_both() {
    let mut rule = rule();
    let template = rule.fact_sources.remove("pairs").unwrap();
    let mut inputs = BTreeMap::new();
    let mut assertions = Vec::new();
    for (name, configuration, value) in [("debug", "dbg", "0.81"), ("release", "opt", "0.9")] {
        let producer = format!("scan_{name}");
        let target = format!("//app:{name}");
        let mut source = template.clone();
        source.producer = producer.clone();
        source.target = Some(target.clone());
        source.configuration = Some(configuration.into());
        rule.fact_sources.insert(name.into(), source);
        let mut facts = collection();
        facts.producer = producer.clone();
        facts.scope.target = Some(target.clone());
        facts.scope.configuration = Some(configuration.into());
        let FactRecord::ClonePair(pair) = &mut facts.records[0] else {
            unreachable!()
        };
        pair.similarity = Decimal::parse(value).unwrap();
        inputs.insert(producer, Arc::new(facts));
        assertions.push(
            json!({"op":"compare","left":{"op":"count","input":{"op":"source","name":name}},
            "relation":"eq","right":{"op":"number","value":1}}),
        );
        assertions.push(json!({"op":"all","input":{"op":"source","name":name},"predicate":{"op":"and","args":[
            {"op":"compare","left":{"op":"field","name":"target"},"relation":"eq","right":{"op":"string","value":target}},
            {"op":"compare","left":{"op":"field","name":"configuration"},"relation":"eq","right":{"op":"string","value":configuration}},
            {"op":"compare","left":{"op":"field","name":"similarity"},"relation":"eq","right":{"op":"decimal","value":Decimal::parse(value).unwrap()}}
        ]}}));
    }
    rule.assertion = Some(serde_json::from_value(json!({"op":"and","args":assertions})).unwrap());
    let evaluate = |inputs: &BTreeMap<_, _>| {
        super::super::evaluate_with_context(
            &rule,
            &RuleSetting::default(),
            &snapshot(),
            &crate::rule_engine::evaluation_facts::RuleFacts {
                tool_facts: Some(inputs),
                ..Default::default()
            },
        )
    };
    // Both collections deliberately reuse the same record ID and locations.
    let result = evaluate(&inputs);
    assert_eq!(result.verdict, Some(Verdict::Pass), "{result:?}");
    assert_eq!(result.metadata["assertion"]["sources"]["debug"], 1);
    assert_eq!(result.metadata["assertion"]["sources"]["release"], 1);
    let release = inputs.remove("scan_release").unwrap();
    let missing = evaluate(&inputs);
    assert_eq!(missing.execution.status, ExecutionStatus::Blocked);
    assert!(missing.verdict.is_none());
    inputs.insert("scan_release".into(), release);
    Arc::make_mut(inputs.get_mut("scan_release").unwrap())
        .scope
        .configuration = Some("dbg".into());
    let mismatched = evaluate(&inputs);
    assert_eq!(mismatched.execution.status, ExecutionStatus::Blocked);
    assert!(mismatched.verdict.is_none());
}

#[test]
fn dryer_serialized_boundary_cannot_turn_filtered_omissions_into_empty_passes() {
    use crate::tool_evidence::contracts::DRYER_VERSION;
    let measurement = format!("dryer@{DRYER_VERSION}/structural_jaccard_12dp");
    let boundary = Decimal::parse("0.526315789474").unwrap();
    let mut rule = rule();
    let source = rule.fact_sources.get_mut("pairs").unwrap();
    source.measurement = measurement.clone();
    source.similarity_floor = boundary.clone();
    rule.assertion = Some(
        serde_json::from_value(json!({"op":"compare",
        "left":{"op":"count","input":{"op":"source","name":"pairs"}},"relation":"eq",
        "right":{"op":"number","value":0}}))
        .unwrap(),
    );
    let mut omitted = collection();
    omitted.clone_measurement = Some(measurement.clone());
    omitted.similarity_floor = boundary.clone();
    omitted.records.clear();
    let result = run(&rule, Some(omitted));
    assert_eq!(result.execution.status, ExecutionStatus::Blocked);
    assert!(result.verdict.is_none());
    for floor in ["0.526315789473", "0"] {
        let mut complete = collection();
        complete.clone_measurement = Some(measurement.clone());
        complete.similarity_floor = Decimal::parse(floor).unwrap();
        let FactRecord::ClonePair(pair) = &mut complete.records[0] else {
            unreachable!()
        };
        pair.measurement = measurement.clone();
        pair.similarity = boundary.clone();
        let result = run(&rule, Some(complete));
        assert_eq!(result.verdict, Some(Verdict::Fail), "{floor}: {result:?}");
        assert_eq!(result.metadata["assertion"]["sources"]["pairs"], 1);
    }
}

#[test]
fn a_shared_producer_still_checks_each_sources_threshold_and_scope() {
    let mut rule = rule();
    rule.assertion = Some(Expr::Bool { value: true });
    let mut strict = rule.fact_sources["pairs"].clone();
    strict.similarity_floor = Decimal::parse("0.9").unwrap();
    rule.fact_sources.insert("strict".into(), strict);
    let result = run(&rule, Some(collection()));
    assert_eq!(result.verdict, Some(Verdict::Pass));
    assert_eq!(result.metadata["assertion"]["sources"]["pairs"], 1);
    assert_eq!(result.metadata["assertion"]["sources"]["strict"], 0);

    let mut filtered = collection();
    filtered.similarity_floor = Decimal::parse("0.8").unwrap();
    rule.fact_sources
        .get_mut("strict")
        .unwrap()
        .similarity_floor = Decimal::parse("0.7").unwrap();
    let invalid = run(&rule, Some(filtered));
    assert_eq!(invalid.execution.status, ExecutionStatus::Blocked);
    assert_eq!(invalid.verdict, None);
    rule.fact_sources.get_mut("strict").unwrap().target = Some("other".into());
    let different = run(&rule, Some(collection()));
    assert_eq!(different.execution.status, ExecutionStatus::Blocked);
    assert_eq!(different.verdict, None);
}
