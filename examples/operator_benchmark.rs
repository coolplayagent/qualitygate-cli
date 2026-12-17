//! Time complete bounded evaluations on already acquired facts. Run the same
//! source against each build and compare outcome digests before timing data.
use qualitygate::{
    domain::digest::sha256,
    rule_catalog::operator_v4::SourceType,
    rule_evaluation::{operators_v2 as v2, operators_v3 as v3, operators_v4 as v4},
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, hint::black_box, time::Instant};

const ENTITIES: usize = 7_000;
const FILE: &str = "src/order.rs";
const WARM_UPS: usize = 3;
// Exercise repetition and digest checks without timing a full suite in CI.
const SAMPLES: usize = if cfg!(test) { 2 } else { 31 };

fn program(named: bool) -> Value {
    let comparison = |name: &str, value: &str| {
        let mut field = json!({"op":"field", "name":name});
        if named {
            field["of"] = json!({"op":"var","name":"order"});
        }
        json!({"op":"compare","left":field,"relation":"eq","right":{"op":"string","value":value}})
    };
    let mut expression = json!({
        "op":"all", "input":{"op":"entities"},
        "predicate":{"op":"and","args":[comparison("name", "ready"), comparison("path", FILE)]}
    });
    if named {
        expression["as"] = json!("order");
    }
    expression
}

fn measure<T: Serialize>(version: u8, failing: bool, mut run: impl FnMut() -> T) -> Value {
    let mut samples = Vec::with_capacity(SAMPLES);
    let mut expected = None;
    for iteration in 0..WARM_UPS + SAMPLES {
        let started = Instant::now();
        let result = black_box(run());
        let elapsed = started.elapsed().as_nanos();
        // Verify the entire outcome including observation order, lexical
        // bindings, truncated evidence and counters outside the interval.
        let bytes = serde_json::to_vec(&result).unwrap();
        let digest = sha256(&bytes);
        assert_eq!(&digest, expected.get_or_insert_with(|| digest.clone()));
        if iteration == 0 {
            let value: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(value["passed"], !failing);
            assert_eq!(value["entities"], ENTITIES);
            assert_eq!(
                value["operations"],
                2 + ENTITIES * if version == 2 { 9 } else { 13 }
            );
            assert_eq!(value["scanned_bytes"], 2 * ENTITIES * (5 + FILE.len()));
            let observations = value["false_observations"].as_array().unwrap();
            assert_eq!(observations.len(), if failing { 64 } else { 0 });
            assert_eq!(
                value["omitted_observations"],
                if failing {
                    2 * (ENTITIES / 7) + 1 - 64
                } else {
                    0
                }
            );
            if failing {
                let root = if version == 4 {
                    "/assertion"
                } else {
                    "/expression"
                };
                assert_eq!(
                    observations[0]["expression_path"],
                    format!("{root}/predicate/args/0")
                );
                assert_eq!(
                    observations[1]["expression_path"],
                    format!("{root}/predicate")
                );
                for (index, pair) in observations.chunks_exact(2).enumerate() {
                    for observed in pair {
                        let location = if version == 2 {
                            observed
                        } else {
                            &observed["bindings"]["order"]
                        };
                        assert_eq!(location["entity_index"], 7 * index);
                        assert_eq!(location["file"], FILE);
                    }
                }
            }
        }
        if iteration >= WARM_UPS {
            samples.push(elapsed);
        }
    }
    let mut sorted = samples.clone();
    sorted.sort_unstable();
    json!({"version":version, "failing":failing, "entities":ENTITIES, "warm_ups":WARM_UPS,
        "outcome_digest":expected, "median_ns":sorted[SAMPLES.div_ceil(2) - 1],
        "p95_ns":sorted[(95 * SAMPLES).div_ceil(100) - 1], "samples_ns":samples})
}

fn run_suite(failing: bool) -> [Value; 3] {
    let entities = (0..ENTITIES)
        .map(|index| v2::Entity {
            name: if failing && index % 7 == 0 {
                "other"
            } else {
                "ready"
            },
            text: "",
            path: Some(FILE),
            range: None,
        })
        .collect();
    let inputs = BTreeMap::from([(
        "entities".into(),
        v3::Collection {
            entities,
            complete: true,
        },
    )]);
    let entities = &inputs["entities"].entities;
    let records = entities
        .iter()
        .map(|e| v4::Record::syntax(e.name, e.text, e.path, e.range))
        .collect();
    let typed = BTreeMap::from([(
        "entities".into(),
        v4::Collection {
            records,
            complete: true,
            source_type: SourceType::Syntax,
        },
    )]);
    let v2 = serde_json::from_value(program(false)).unwrap();
    let v3 = serde_json::from_value(program(true)).unwrap();
    let v4 = serde_json::from_value(program(true)).unwrap();
    [
        measure(2, failing, || {
            v2::evaluate(
                &v2,
                v2::Facts {
                    entities,
                    complete: true,
                },
            )
            .unwrap()
        }),
        measure(3, failing, || v3::evaluate(&v3, &inputs).unwrap()),
        measure(4, failing, || v4::evaluate(&v4, &typed).unwrap()),
    ]
}

fn main() {
    for failing in [false, true] {
        for sample in run_suite(failing) {
            println!("{sample}");
        }
    }
}

#[test]
fn operator_benchmark_checks_complete_outcomes_for_both_verdicts() {
    for failing in [false, true] {
        for sample in run_suite(failing) {
            assert_eq!(sample["samples_ns"].as_array().unwrap().len(), SAMPLES);
            assert!(sample["outcome_digest"].is_string());
        }
    }
}
