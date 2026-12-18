use super::*;
use crate::rule_catalog::operator_v4::{Dimension, Field, SourceType};
use crate::{
    domain::operator::MAX_FACT_BYTES, rule_catalog::operator_v4::Scalar,
    tool_evidence::decimal::Decimal as ExactDecimal,
};
use serde_json::{Value, json};

fn expression(value: Value) -> Expr {
    serde_json::from_value(value).unwrap()
}
fn metric(value: &str) -> Record {
    Record {
        fields: BTreeMap::from([
            (
                Field::Value,
                Scalar::Decimal(ExactDecimal::parse(value).unwrap()),
            ),
            (Field::Unit, Scalar::String("score".into())),
            (Field::Measurement, Scalar::String("observed-v1".into())),
            (Field::Path, Scalar::String("src/lib.rs".into())),
        ]),
        locations: vec![crate::tool_evidence::contracts::Location {
            file: "src/lib.rs".into(),
            start_line: 2,
            end_line: 4,
            symbol: "calculate".into(),
        }],
    }
}

fn collections() -> BTreeMap<String, Collection> {
    let dimension = Dimension {
        schema: crate::rule_catalog::operator_v4::FactSchema::FunctionMetric,
        unit: "score".into(),
        measurement: "observed-v1".into(),
    };
    BTreeMap::from([
        (
            "entities".into(),
            Collection {
                records: vec![
                    Record::syntax("a", "text-a", Some("a.rs"), None),
                    Record::syntax("b", "text-b", Some("b.rs"), None),
                ],
                complete: true,
                source_type: SourceType::Syntax,
            },
        ),
        (
            "metrics".into(),
            Collection {
                records: vec![metric("0.81"), metric("0.8")],
                complete: true,
                source_type: SourceType::Metric(dimension),
            },
        ),
    ])
}
fn metric_assertion(limit: &str) -> Expr {
    expression(
        json!({"op":"all","input":{"op":"source","name":"metrics"},"as":"m","predicate":{"op":"compare","left":{"op":"field","name":"value","of":{"op":"var","name":"m"}},"relation":"le","right":{"op":"decimal","value":ExactDecimal::parse(limit).unwrap()}}}),
    )
}
#[test]
fn exact_thresholds_keep_false_observation_locations_and_bound_source_metadata() {
    let inputs = collections();
    assert!(evaluate(&metric_assertion("0.81"), &inputs).unwrap().passed);
    let outcome = evaluate(&metric_assertion("0.809999999999999999"), &inputs).unwrap();
    assert!(!outcome.passed);
    assert_eq!(outcome.sources["metrics"], 2);
    let observation = outcome
        .false_observations
        .iter()
        .find(|observation| observation.bindings.contains_key("m"))
        .unwrap();
    assert_eq!(
        observation.bindings["m"].file.as_deref(),
        Some("src/lib.rs")
    );
    assert_eq!(observation.bindings["m"].related.len(), 1);
    let mut bad = collections();
    bad.get_mut("metrics").unwrap().records[0]
        .fields
        .insert(Field::Unit, Scalar::String("percent".into()));
    assert!(evaluate(&metric_assertion("1"), &bad).is_err());
}
#[test]
fn incomplete_missing_and_invalid_facts_never_become_empty_passes() {
    let mut inputs = collections();
    inputs.get_mut("metrics").unwrap().complete = false;
    assert!(evaluate(&metric_assertion("1"), &inputs).is_err());
    inputs.get_mut("metrics").unwrap().complete = true;
    inputs.get_mut("metrics").unwrap().records.clear();
    assert!(evaluate(&metric_assertion("1"), &inputs).unwrap().passed);
    let any = expression(
        json!({"op":"any","input":{"op":"source","name":"metrics"},"predicate":{"op":"bool","value":true}}),
    );
    assert!(!evaluate(&any, &inputs).unwrap().passed);
    inputs.remove("entities");
    assert!(evaluate(&any, &inputs).is_err());
    let mut bad = collections();
    bad.get_mut("metrics").unwrap().records[0]
        .fields
        .remove(&Field::Value);
    assert!(evaluate(&metric_assertion("1"), &bad).is_err());
    bad.get_mut("metrics").unwrap().records[0]
        .fields
        .insert(Field::Value, Scalar::String("0.8".into()));
    assert!(evaluate(&metric_assertion("1"), &bad).is_err());
}
#[test]
fn finite_composition_preserves_set_count_projection_and_string_semantics() {
    let projected = json!({"op":"map","input":{"op":"entities"},"as":"e","body":{"op":"field","name":"name","of":{"op":"var","name":"e"}}});
    let names = json!({"op":"distinct","input":projected});
    let input = collections();
    for expr in [
        json!({"op":"compare","left":{"op":"count","input":names},"relation":"eq","right":{"op":"number","value":2}}),
        json!({"op":"contains","input":projected,"value":{"op":"string","value":"a"}}),
        json!({"op":"subset","left":names,"right":projected}),
        json!({"op":"all","input":{"op":"filter","input":{"op":"entities"},"predicate":{"op":"matches","value":{"op":"field","name":"name"},"pattern":"^[ab]$"}},"predicate":{"op":"in","value":{"op":"field","name":"name"},"set":[{"type":"string","value":"a"},{"type":"string","value":"b"}]}}),
        json!({"op":"compare","left":{"op":"concat","args":[{"op":"string","value":"a"},{"op":"replace","value":{"op":"string","value":"cc"},"from":"c","to":"b"}]},"relation":"eq","right":{"op":"string","value":"abb"}}),
        json!({"op":"and","args":[{"op":"not","arg":{"op":"bool","value":false}},{"op":"or","args":[{"op":"bool","value":false},{"op":"bool","value":true}]}]}),
        json!({"op":"all","input":{"op":"source","name":"metrics"},"predicate":{"op":"in","value":{"op":"field","name":"value"},"set":[{"type":"decimal","value":{"coefficient":"8","scale":1}},{"type":"decimal","value":{"coefficient":"81","scale":2}}]}}),
    ] {
        assert!(
            evaluate(&expression(expr.clone()), &input).unwrap().passed,
            "{expr}"
        );
    }
}
#[test]
fn evaluation_budgets_and_large_distinct_sets_are_bounded() {
    let mut inputs = collections();
    inputs.get_mut("entities").unwrap().records = (0..100)
        .map(|n| Record::syntax(&n.to_string(), "", None, None))
        .collect();
    let names =
        json!({"op":"map","input":{"op":"entities"},"as":"e","body":{"op":"field","name":"name"}});
    let expr =
        expression(json!({"op":"subset","left":{"op":"distinct","input":names},"right":names}));
    assert!(evaluate(&expr, &inputs).unwrap().passed);
    assert!(evaluate_since(&expr, &inputs, Instant::now() - Duration::from_secs(31)).is_err());
    inputs.get_mut("entities").unwrap().records = vec![Record::syntax(
        "a",
        &"x".repeat(MAX_FACT_BYTES + 1),
        None,
        None,
    )];
    assert!(evaluate(&expr, &inputs).is_err());
}

#[test]
fn observation_pointers_use_assertion_and_report_truncated_paths_without_ranges() {
    let mut inputs = collections();
    inputs.get_mut("entities").unwrap().records = vec![Record::syntax(
        "long_path",
        "",
        Some(&"界".repeat(1025)),
        None,
    )];
    let assertion = expression(json!({"op":"all","input":{"op":"entities"},
        "predicate":{"op":"bool","value":false}}));
    let outcome = evaluate(&assertion, &inputs).unwrap();
    assert!(!outcome.passed);
    assert!(
        outcome
            .false_observations
            .iter()
            .all(|observation| observation.expression_path.starts_with("/assertion"))
    );
    let located = outcome
        .false_observations
        .iter()
        .find_map(|observation| observation.current.as_ref())
        .unwrap();
    assert_eq!(located.file.as_ref().unwrap().chars().count(), 1024);
    assert!(located.file_truncated);
    assert!(located.range.is_none());
}

#[test]
fn typed_difference_keeps_exact_decimals_and_related_producer_locations() {
    let values = json!({"op":"map","input":{"op":"source","name":"metrics"},"as":"m","body":{"op":"field","name":"value"}});
    let accepted = json!({"op":"map","input":{"op":"entities"},"as":"e","body":{"op":"decimal","value":{"coefficient":"8","scale":1}}});
    let diff = json!({"op":"difference","left":values,"right":accepted});
    let expr = expression(
        json!({"op":"compare","relation":"eq","left":{"op":"count","input":diff},"right":{"op":"number","value":1}}),
    );
    let outcome = evaluate(&expr, &collections()).unwrap();
    assert!(outcome.passed);
    let details = outcome.missing_items.unwrap();
    assert_eq!(details.total, 1);
    let item = &details.samples[0];
    assert_eq!(item.expression_path, "/assertion/left/input");
    assert!(item.expected_path.is_none());
    let origin = item.origin.as_ref().unwrap();
    assert_eq!(origin.source, "metrics");
    assert_eq!(origin.entity_index, 0);
    assert_eq!((origin.related.len(), origin.related[0].start_line), (1, 2));
    let path = json!({"op":"map","input":{"op":"source","name":"metrics"},"as":"m","body":{"op":"replace_prefix","value":{"op":"field","name":"path"},"from":"src/","to":"tests/"}});
    let empty =
        json!({"op":"map","input":{"op":"entities"},"as":"e","body":{"op":"field","name":"path"}});
    let subset = expression(json!({"op":"subset","left":path,"right":empty}));
    let result = evaluate(&subset, &collections()).unwrap();
    let samples = result.missing_items.unwrap();
    assert_eq!(samples.total, 2);
    assert_eq!(
        samples.samples[0].expected_path.as_deref(),
        Some("tests/lib.rs")
    );
}

#[test]
fn empty_collections_still_require_valid_measurement_identities() {
    let expression = Expr::Bool { value: true };
    for identity in ["".to_owned(), "a".repeat(1025), "test\nname".into()] {
        let mut inputs = collections();
        let facts = inputs.get_mut("metrics").unwrap();
        facts.records.clear();
        let SourceType::Metric(dimension) = &mut facts.source_type else {
            unreachable!()
        };
        dimension.measurement = identity;
        let reason = evaluate(&expression, &inputs).unwrap_err();
        assert!(reason.to_string().contains("measurement identity"));
    }
}

#[test]
fn checked_metrics_still_charge_preparation_and_get_a_fresh_deadline_on_reuse() {
    let inputs = collections();
    let assertion = metric_assertion("1");
    let sources = BTreeMap::from([("metrics".into(), inputs["metrics"].source_type.clone())]);
    let checked = assertion.validate(&sources).unwrap();
    let run = |elapsed| evaluate_checked(&assertion, &checked, &inputs, elapsed);
    let expected = evaluate(&assertion, &inputs).unwrap();
    for spent in [Duration::from_secs(MAX_SECONDS), Duration::MAX] {
        assert!(run(spent).unwrap_err().to_string().contains("deadline"));
        assert_eq!(json!(run(Duration::ZERO).unwrap()), json!(expected));
    }
}

#[test]
fn projected_membership_keeps_exact_measurements_and_never_reuses_a_prior_run() {
    let assertion = expression(json!({
        "op":"all","input":{"op":"source","name":"observed"},"as":"row",
        "predicate":{"op":"contains",
          "input":{"op":"map","input":{"op":"source","name":"metrics"},"as":"known",
            "body":{"op":"field","name":"value","of":{"op":"var","name":"known"}}},
          "value":{"op":"field","name":"value","of":{"op":"var","name":"row"}}
        }
    }));
    let scores = || {
        (0..257)
            .map(|i| metric(&format!("0.80000000000000{i:03}1")))
            .collect()
    };
    let mut inputs = collections();
    let mut observed = collections().remove("metrics").unwrap();
    observed.records = scores();
    inputs.get_mut("metrics").unwrap().records = scores();
    inputs.insert("observed".into(), observed);
    assert!(evaluate(&assertion, &inputs).unwrap().passed);

    let known = &mut inputs.get_mut("metrics").unwrap().records;
    let removed = known.remove(173);
    // Differ only in the eighteenth decimal place and move to the end.
    known.push(metric("0.800000000000001732"));
    let result = evaluate(&assertion, &inputs).unwrap();
    assert!(!result.passed);
    assert_eq!(result.false_observations.len(), 2);
    let origin = result.false_observations[0].current.as_ref().unwrap();
    assert_eq!(
        (origin.source.as_str(), origin.entity_index),
        ("observed", 173)
    );
    assert_eq!(origin.related[0].symbol, "calculate");

    let known = inputs.get_mut("metrics").unwrap();
    *known.records.last_mut().unwrap() = removed;
    assert!(evaluate(&assertion, &inputs).unwrap().passed);
    inputs.get_mut("metrics").unwrap().complete = false;
    assert!(
        evaluate(&assertion, &inputs)
            .unwrap_err()
            .to_string()
            .contains("incomplete")
    );
}
