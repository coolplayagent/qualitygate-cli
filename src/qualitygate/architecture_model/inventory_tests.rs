use super::*;
use serde_json::{Value as Json, json};

fn settings() -> Settings {
    serde_json::from_value(json!({"path":"architecture.yaml","source_paths":["src/**"]})).unwrap()
}

fn inventory() -> Json {
    json!({
        "schema_version": 1,
        "elements": [
            {"id":"other","kind":"package","paths":["lib/**", "src/shared/**"]},
            {"id":"domain","kind":"package","paths":["src/*.rs", "src/shared/**", "src/lib.rs"]}
        ],
        "interfaces":[{"id":"reader","direction":"required","element":"domain"}],
        "edges":[{"from":"domain","to":"other","kind":"calls"}]
    })
}

fn errors(settings: &Settings, bytes: &[u8]) -> ValidationErrors {
    Compiled::load(settings, bytes)
        .unwrap_err()
        .downcast::<ValidationErrors>()
        .unwrap()
}

#[test]
fn compiles_portable_patterns_and_exposes_verified_interfaces_edges_and_identity() {
    let config = settings();
    let bytes = serde_json::to_vec(&inventory()).unwrap();
    let compiled = Compiled::load(&config, &bytes).unwrap();
    assert!(compiled.require_mapping());
    assert!(compiled.in_scope("src/x/y.go"));
    assert!(!compiled.in_scope("lib/unused.rs"));
    assert_eq!(compiled.matching("src/lib.rs"), ["domain"]);
    assert!(compiled.matching("src/nested/lib.rs").is_empty());
    assert_eq!(compiled.matching("src/shared/a"), ["domain", "other"]);
    assert_eq!(compiled.elements(), 2);
    assert_eq!(compiled.interfaces(), 1);
    assert_eq!(
        compiled.inventory().interfaces[0].direction,
        Direction::Required
    );
    assert_eq!(compiled.inventory().edges[0].to, "other");
    assert_eq!(compiled.digest(), crate::domain::digest::sha256(&bytes));
    assert_eq!(
        config.missing().diagnostics[0].field.as_deref(),
        Some("architecture.path")
    );
}

#[test]
fn all_independent_semantic_errors_are_located_in_one_pass() {
    let mut raw = inventory();
    raw["elements"][1]["id"] = json!("other");
    raw["elements"][1]["paths"] = json!(["../outside"]);
    raw["interfaces"][0]
        .as_object_mut()
        .unwrap()
        .remove("direction");
    raw["edges"] = json!([]);
    let error = errors(&settings(), &serde_json::to_vec(&raw).unwrap());
    let seen: Vec<_> = error
        .diagnostics
        .iter()
        .map(|d| (d.code.as_str(), d.field.as_deref().unwrap()))
        .collect();
    assert_eq!(
        seen,
        [
            ("architecture.duplicate_element", "other"),
            ("architecture.path_escape", "other"),
            ("architecture.unknown_element", "reader"),
            ("architecture.interface_direction", "reader")
        ]
    );
}

#[test]
fn malformed_fields_preserve_declared_ids_and_independent_path_and_reference_errors() {
    let bytes = br#"
schema_version: 1
elements:
  - {id: api, paths: [123, ../offsite]}
interfaces:
  - {id: provided-api, element: api, direction: provided}
  - {id: incomplete, direction: broken}
edges:
  - {from: api, to: undeclared}
"#;
    let invalid = errors(&settings(), bytes);
    let diagnostics: Vec<_> = invalid
        .diagnostics
        .iter()
        .map(|d| (d.code.as_str(), d.field.as_deref().unwrap()))
        .collect();
    assert_eq!(
        diagnostics,
        [
            ("architecture.invalid_inventory", "api"), // missing kind
            ("architecture.invalid_inventory", "api"), // non-string path
            ("architecture.path_escape", "api"),
            ("architecture.invalid_inventory", "incomplete"),
            ("architecture.interface_direction", "incomplete"),
            ("architecture.invalid_inventory", "edges[0]"),
            ("architecture.unknown_element", "undeclared"),
        ]
    );
}

#[test]
fn non_mapping_rows_keep_table_locations_and_do_not_hide_later_references() {
    let invalid = errors(
        &settings(),
        br#"
schema_version: 1
elements: [null, {id: api, kind: module, paths: [src/api]}]
interfaces: [7, {id: reader, element: api, direction: required}]
edges: [[], {from: api, to: absent, kind: uses}]
"#,
    );
    let observed: Vec<_> = invalid
        .diagnostics
        .iter()
        .map(|d| (d.code.as_str(), d.field.as_deref().unwrap()))
        .collect();
    assert_eq!(
        observed,
        [
            ("architecture.invalid_inventory", "elements[0]"),
            ("architecture.invalid_inventory", "interfaces[0]"),
            ("architecture.invalid_inventory", "edges[0]"),
            ("architecture.unknown_element", "absent"),
        ]
    );
}

#[test]
fn rejects_independently_malformed_rows_and_top_level_shapes() {
    let mut raw = inventory();
    raw["elements"][0]["unknown"] = json!("typo");
    raw["elements"][1]["kind"] = json!(" ");
    raw["elements"][1]["paths"] = json!([]);
    raw["interfaces"] = json!([
        {"id":"reader","element":"domain","direction":"provided"},
        {"id":"reader","element":"domain","direction":42},
        {"id":"domain","element":"domain","direction":"required"},
        {"id":"bad id","element":"domain","direction":"required"}]);
    raw["edges"][0]["kind"] = json!("\u{0000}");
    raw["edges"][0]["to"] = json!("absent");
    let err = errors(&settings(), &serde_json::to_vec(&raw).unwrap());
    assert_eq!(
        err.diagnostics
            .iter()
            .filter(|d| d.code == "architecture.duplicate_interface")
            .count(),
        2
    );
    assert!(
        err.diagnostics
            .iter()
            .any(|d| d.code == "architecture.interface_direction")
    );
    assert!(
        err.diagnostics
            .iter()
            .any(|d| d.code == "architecture.unknown_element"
                && d.field.as_deref() == Some("absent"))
    );
    assert!(
        err.diagnostics
            .iter()
            .filter(|d| d.code == "architecture.invalid_inventory")
            .count()
            >= 4
    );

    for bytes in [
        "schema_version: 1\nelements: []\nelements: []\n",
        "schema_version: 1\nnonesuch: []",
        "schema_version: 7\nelements: [{id: e, kind: app, paths: ['src/**']}]",
    ] {
        assert_eq!(
            errors(&settings(), bytes.as_bytes()).diagnostics[0].code,
            "architecture.invalid_inventory"
        );
    }
}

#[test]
fn path_and_glob_failures_are_checked_before_scheduling() {
    for path in [
        "/etc/a",
        "C:/elsewhere",
        "dir/../a",
        "dir//a",
        "./model",
        ".git/config",
        "dir\\model",
        "",
    ] {
        let config = Settings {
            path: path.into(),
            ..settings()
        };
        assert_eq!(
            errors(&config, b"").diagnostics[0].code,
            "architecture.path_escape",
            "{path}"
        );
    }
    let config = Settings {
        source_paths: vec![],
        ..settings()
    };
    assert_eq!(
        errors(&config, b"").diagnostics[0].code,
        "architecture.invalid_inventory"
    );
    for (pattern, code) in [
        ("../**".into(), "architecture.path_escape"),
        ("[".into(), "architecture.invalid_glob"),
        ("?".repeat(1025), "architecture.invalid_glob"),
    ] {
        let config = Settings {
            source_paths: vec![pattern],
            ..settings()
        };
        assert_eq!(errors(&config, b"").diagnostics[0].code, code);
    }
    let config = "schema_version: 1\narchitecture: {path: architecture.yaml, source_paths: ['src/**']}\nchecks: [{id: architecture-coverage, argv: [test]}]";
    assert!(
        crate::config::parse(config.as_bytes())
            .unwrap_err()
            .to_string()
            .contains("reserved")
    );
}

#[test]
fn accepts_limits_and_rejects_the_first_excess_element_edge_or_byte() {
    let mut raw = inventory();
    raw["elements"] = Json::Array(
        (0..256)
            .map(|i| json!({"id":format!("e{i}"),"kind":"module","paths":[format!("src/{i}/**")]}))
            .collect(),
    );
    raw["interfaces"] = json!([]);
    raw["edges"] = Json::Array(vec![json!({"from":"e0","to":"e1","kind":"calls"}); 1024]);
    let mut bytes = serde_json::to_vec(&raw).unwrap();
    bytes.resize(crate::config::MAX_CONFIG_BYTES, b' ');
    assert_eq!(Compiled::load(&settings(), &bytes).unwrap().elements(), 256);
    bytes.push(b' ');
    assert_eq!(
        errors(&settings(), &bytes).diagnostics[0].code,
        "architecture.inventory_limit"
    );

    raw["edges"]
        .as_array_mut()
        .unwrap()
        .push(json!({"from":"e0","to":"e1","kind":"calls"}));
    raw["elements"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"excess","kind":"module","paths":["src/**"]}));
    let errors = errors(&settings(), &serde_json::to_vec(&raw).unwrap());
    assert_eq!(errors.diagnostics.len(), 2);
    assert!(
        errors
            .diagnostics
            .iter()
            .all(|d| d.code == "architecture.inventory_limit")
    );
    let empty = br#"{"schema_version":1,"elements":[]}"#;
    assert_eq!(
        Compiled::load(&settings(), empty)
            .unwrap_err()
            .downcast::<ValidationErrors>()
            .unwrap()
            .diagnostics[0]
            .field
            .as_deref(),
        Some("elements")
    );
}
