mod common;

use common::{cli, fixture, git, report};
use serde_json::{Value, json};
use std::{fs, path::Path};

const ID: &str = "dependency-graph";

fn write(root: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, bytes).unwrap();
}

fn policy(root: &Path, parameters: Value) {
    let config = json!({
        "schema_version": 1, "rulesets": ["shared"],
        "architecture": {"path": "architecture.yaml", "source_paths":["src/**"]},
        "rules": {ID: {"enabled": true, "required":true, "severity":"error", "parameters":parameters}}
    });
    write(root, "qualitygate.yaml", config.to_string());
}

fn inventory(root: &Path, edges: &[(&str, &str)]) {
    let uses: Vec<_> = edges
        .iter()
        .map(|(from, to)| json!({"from":from,"to":to,"kind":"uses"}))
        .collect();
    write(root, "architecture.yaml", json!({
        "schema_version":1, "elements":[
            {"id":"A","kind":"module","paths":["src/a.ts"]}, {"id":"B","kind":"module","paths":["src/b.ts"]},
            {"id":"C","kind":"module","paths":["src/c.ts"]}
        ],"edges":uses
    }).to_string());
}

fn baseline(root: &Path, parameters: Value, edges: &[(&str, &str)], a: &str) {
    policy(root, parameters);
    inventory(root, edges);
    write(root, "src/a.ts", a);
    write(root, "src/b.ts", "export const b = 2;\n");
    write(root, "src/c.ts", "export const c = 3;\n");
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "Reviewed architecture"]);
}

fn graph(root: &Path, selector: &[&str], exit: i32) -> Value {
    let mut argv = vec!["check", "--profile", "full", "--format", "json"];
    argv.extend_from_slice(selector);
    let result = report(&cli(root, &argv), exit);
    result["checks"]
        .as_array()
        .expect("planned checks")
        .iter()
        .find(|check| check["id"] == ID)
        .expect("graph check")
        .clone()
}

#[test]
fn added_import_closes_a_cycle_through_unchanged_source_and_replays_the_index() {
    let repo = fixture();
    let root = repo.path();
    baseline(
        root,
        json!({}),
        &[("A", "B"), ("B", "A")],
        "import './b';\n",
    );
    write(
        root,
        "src/b.ts",
        "export const b = 2;\nexport { a } from './a';\n",
    );
    git(root, &["add", "src/b.ts"]);
    // Neither dirty source nor a dirty model can override an explicitly selected staged snapshot.
    write(root, "src/b.ts", "export const b = 2;\n");
    write(
        root,
        "architecture.yaml",
        "this is outside the selected policy snapshot",
    );
    let selected = ["--staged", "--policy-ref", "HEAD", "--path", "src/b.ts"];
    let outcome = graph(root, &selected, 1);
    let diagnostics = outcome["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1);
    let cycle = &diagnostics[0];
    assert_eq!(cycle["evidence"]["cycle"], json!(["A", "B", "A"]));
    assert_eq!(cycle["evidence"]["hops"].as_array().unwrap().len(), 2);
    assert_eq!(cycle["file"], "src/b.ts");
    assert_eq!(cycle["range"]["start_line"], 2);
    assert_eq!(
        graph(root, &selected, 1)["diagnostics"][0]["fingerprint"],
        cycle["fingerprint"]
    );
    assert_eq!(
        graph(root, &["--staged", "--path", "src/c.ts"], 0)["diagnostics"],
        json!([])
    );
}

#[test]
fn edge_permissions_and_undeclared_modes_have_distinct_verdicts() {
    for (params, edge, class, exit) in [
        (
            json!({"layers":[["A"],["B","C"]],"undeclared":"incomplete"}),
            "a",
            "reverse_dependency",
            1,
        ),
        (json!({"layers":[["A"],["B","C"]]}), "c", "undeclared", 1),
        (json!({"undeclared":"incomplete"}), "c", "undeclared", 2),
    ] {
        let repo = fixture();
        let root = repo.path();
        baseline(root, params, &[], "export const a = 1;\n");
        write(root, "src/b.ts", format!("import './{edge}';\n"));
        let outcome = graph(root, &[], exit);
        assert_eq!(
            outcome["diagnostics"][0]["evidence"]["classification"],
            class
        );
        assert_eq!(outcome["diagnostics"][0]["file"], "src/b.ts");
        assert_eq!(outcome["verdict"].is_null(), exit == 2);
    }
}

#[test]
fn unresolved_percent_counts_observations_before_edge_deduplication_and_excludes_externals() {
    let repo = fixture();
    let root = repo.path();
    baseline(
        root,
        json!({"max_unresolved_percent":50}),
        &[("A", "B")],
        "export const a = 1;\n",
    );
    write(
        root,
        "src/a.ts",
        "import './b';\nimport(call());\nimport 'node:fs';\n",
    );
    let allowed = graph(root, &[], 0);
    assert_eq!(allowed["metadata"]["unresolved_imports"], 1);
    assert_eq!(allowed["metadata"]["unresolved_denominator"], 2);
    write(
        root,
        "src/a.ts",
        "import './b';\nimport(call());\nimport('unknown-alias');\nimport 'node:fs';\n",
    );
    let incomplete = graph(root, &[], 2);
    assert_eq!(incomplete["metadata"]["unresolved_imports"], 2);
    assert_eq!(incomplete["metadata"]["unresolved_denominator"], 3);
    assert!(incomplete["verdict"].is_null());
}

#[test]
fn reviewed_model_changes_can_expose_existing_imports() {
    let repo = fixture();
    let root = repo.path();
    baseline(root, json!({}), &[("A", "B")], "import './b';\n");
    inventory(root, &[]);
    let outcome = graph(root, &["--path", "architecture.yaml"], 1);
    assert_eq!(outcome["diagnostics"][0]["file"], "architecture.yaml");
    assert_eq!(
        outcome["diagnostics"][0]["evidence"]["classification"],
        "undeclared"
    );
}

#[test]
fn graph_requires_opt_in_and_has_discoverable_parameter_contracts() {
    let repo = fixture();
    let root = repo.path();
    baseline(root, json!({}), &[], "export const a = 1;\n");
    let description = report(
        &cli(root, &["rules", "describe", ID, "--format", "json"]),
        0,
    );
    assert!(description.to_string().contains("max_unresolved_percent"));
    let schema = report(
        &cli(
            root,
            &["rules", "schema", "--builtin", ID, "--format", "json"],
        ),
        0,
    );
    assert!(schema.to_string().contains("layers"));
    write(
        root,
        "qualitygate.yaml",
        "schema_version: 1\nrulesets: [shared]\narchitecture: {path: architecture.yaml, source_paths: ['src/**']}\n",
    );
    write(root, "src/a.ts", "import './b';\n");
    let outcome = report(&cli(root, &["check", "--format", "json"]), 0);
    assert!(
        outcome["checks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|check| check["id"] != ID)
    );
}
