//! The right side of contains can be shared only when it is independent of every caller.
use super::{Value, evaluate_paths, json};

fn projected(input: Value, explicit: bool) -> Value {
    let mut path = json!({"op":"field","name":"path"});
    if explicit {
        path["of"] = json!({"op":"var","name":"doc"});
    }
    json!({"op":"map","input":input,"as":"doc","body":path})
}

fn membership(input: Value) -> Value {
    json!({"op":"contains","input":input,"value":{"op":"field","name":"path"}})
}

fn over_files(op: &str, test: &Value) -> Value {
    let mut expression = json!({"op":op,"input":{"op":"entities"},"as":"file"});
    expression[if op == "map" { "body" } else { "predicate" }] = test.clone();
    expression
}

fn count(input: &Value, expected: usize) -> Value {
    json!({"op":"compare","relation":"eq","left":{"op":"count","input":input},
        "right":{"op":"number","value":expected}})
}

fn reports(expr: &Value, files: &[&str], docs: &[&str]) -> [Value; 2] {
    let (v3, v4) = evaluate_paths(expr, files, docs);
    let (v3, v4) = (v3.unwrap(), v4.unwrap());
    assert_eq!(
        (v3.passed, v3.operations, v3.scanned_bytes),
        (v4.passed, v4.operations, v4.scanned_bytes)
    );
    [json!(v3), json!(v4)]
}

#[test]
fn repeated_membership_projects_once_and_preserves_every_callers_evidence() {
    let paths: Vec<_> = (0..257).map(|i| format!("docs/字{i:04}.md")).collect();
    let files: Vec<_> = paths.iter().map(String::as_str).collect();
    let mut docs = files.clone();
    docs.remove(133);
    docs.reverse();
    docs.extend_from_within(..12);
    for explicit in [true, false] {
        let test = membership(projected(json!({"op":"source","name":"docs"}), explicit));
        for (expression, expected, observations) in [
            (over_files("all", &test), false, 2),
            (over_files("any", &test), true, 1),
            (count(&over_files("filter", &test), 256), true, 1),
            (
                json!({"op":"contains","input":over_files("map",&test),"value":{"op":"bool","value":false}}),
                true,
                2,
            ),
        ] {
            for report in reports(&expression, &files, &docs) {
                assert_eq!(report["passed"], expected);
                assert_eq!(report["omitted_observations"], 0);
                let rows = report["false_observations"].as_array().unwrap();
                assert_eq!(rows.len(), observations, "{expression}");
                if expression["op"] == "contains" {
                    // The outer contains also evaluates and observes the literal false.
                    assert!(
                        rows[1]["expression_path"]
                            .as_str()
                            .unwrap()
                            .ends_with("/value")
                    );
                    assert_eq!(rows[1]["bindings"], json!({}));
                    assert!(rows[1]["current"].is_null());
                }
                assert_eq!(rows[0]["current"]["entity_index"], 133);
                assert_eq!(rows[0]["bindings"], json!({"file":rows[0]["current"]}));
                assert!(report.get("missing_items").is_none());
            }
        }
    }
}

#[test]
fn repeated_membership_handles_thousands_of_sorted_or_equal_paths_in_budget() {
    let paths: Vec<_> = (0..4096).map(|i| format!("path/{i:04}.rs")).collect();
    let test = membership(projected(json!({"op":"entities"}), true));
    let expression = over_files("all", &test);
    for files in [
        paths.iter().map(String::as_str).collect::<Vec<_>>(),
        vec!["same"; 4096],
    ] {
        for report in reports(&expression, &files, &[]) {
            assert_eq!(report["passed"], true);
            assert!(report["operations"].as_u64().unwrap() < 100_000);
            assert!(
                report["scanned_bytes"].as_u64().unwrap()
                    >= files.iter().map(|p| p.len() as u64 * 2).sum()
            );
        }
    }
}

#[test]
fn repeated_membership_never_reuses_a_projection_that_reads_the_outer_binding() {
    let docs = json!({"op":"source","name":"docs"});
    let outer = json!({"op":"field","name":"path","of":{"op":"var","name":"file"}});
    let dependent = json!({"op":"map","input":docs,"as":"doc","body":outer});
    let query = json!({"op":"contains","input":dependent,"value":{"op":"string","value":"A"}});
    let expression = over_files("all", &query);
    for report in reports(&expression, &["A", "B", "A"], &["x", "y"]) {
        assert_eq!(report["passed"], false);
        assert_eq!(
            report["false_observations"][0]["current"]["entity_index"],
            1
        );
    }

    let selected = json!({"op":"filter","input":docs,"as":"d","predicate":{
        "op":"compare","relation":"eq","left":{"op":"field","name":"path"},"right":outer}});
    let expression = over_files("all", &membership(projected(selected, true)));
    for report in reports(&expression, &["A", "B", "A"], &["A", "B"]) {
        assert_eq!(report["passed"], true);
        assert_eq!(report["false_observations"].as_array().unwrap().len(), 3);
    }
}

#[test]
fn repeated_membership_keeps_inner_false_observations_and_checks_empty_sources() {
    let docs = json!({"op":"source","name":"docs"});
    let choices = json!({"op":"map","input":docs,"as":"doc","body":{"op":"bool","value":false}});
    let contains = json!({"op":"contains","input":choices,"value":{"op":"bool","value":false}});
    for report in reports(&over_files("all", &contains), &["a", "b", "c"], &["x", "y"]) {
        let rows = report["false_observations"].as_array().unwrap();
        // Each file observes two false map results and the false lookup value.
        assert_eq!(rows.len(), 9);
        for (file, group) in rows.chunks_exact(3).enumerate() {
            for (doc, row) in group[..2].iter().enumerate() {
                assert_eq!(row["bindings"]["file"]["entity_index"], file);
                assert_eq!(row["bindings"]["doc"]["entity_index"], doc);
            }
            assert_eq!(group[2]["current"]["entity_index"], file);
            assert!(group[2]["bindings"].get("doc").is_none());
            assert!(
                group[2]["expression_path"]
                    .as_str()
                    .unwrap()
                    .ends_with("/value")
            );
        }
    }
    let expression = over_files("all", &membership(projected(docs, false)));
    for report in reports(&expression, &["a"; 90], &[]) {
        assert_eq!(report["passed"], false);
        assert_eq!(report["false_observations"].as_array().unwrap().len(), 64);
        assert_eq!(report["omitted_observations"], 27);
    }
    for report in reports(&expression, &[], &["unused"; 300]) {
        assert_eq!(report["passed"], true);
        assert_eq!(report["operations"], 2);
    }
}

#[test]
fn repeated_membership_avoids_extra_index_scans_for_large_values_and_few_probes() {
    // Ten direct probes fit. Comparing the long column values to one another
    // while building an index can spend the remaining 32 MiB before lookup.
    let docs: Vec<_> = (0..16)
        .map(|i| format!("{i:02}{}", "x".repeat(90_000)))
        .collect();
    let docs: Vec<_> = docs.iter().map(String::as_str).collect();
    let query = membership(projected(json!({"op":"source","name":"docs"}), false));
    for report in reports(&over_files("any", &query), &["y"; 10], &docs) {
        assert_eq!(report["passed"], false);
        assert_eq!(report["scanned_bytes"], 10 * 16 * (90_002 + 1));
        assert_eq!(report["false_observations"].as_array().unwrap().len(), 11);
    }
}

#[test]
fn projected_membership_charges_every_probe_up_to_the_last_byte() {
    let long_path = "x".repeat(65_535);
    let docs = [long_path.as_str()];
    let mut files = ["y"; 512];
    let query = membership(projected(json!({"op":"source","name":"docs"}), false));
    let expression = over_files("any", &query);
    for report in reports(&expression, &files, &docs) {
        assert_eq!(report["passed"], false);
        assert_eq!(report["scanned_bytes"], 32 * 1024 * 1024);
    }

    files[511] = "yy";
    let (v3, v4) = evaluate_paths(&expression, &files, &docs);
    for error in [v3.unwrap_err(), v4.unwrap_err()] {
        assert!(
            error.to_string().contains("32 MiB scanned bytes"),
            "{error}"
        );
    }
}
