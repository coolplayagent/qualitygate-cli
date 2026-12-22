use super::*;

#[test]
fn graph_schema_matches_discovery_and_parameter_shapes() {
    let document = dependency_graph_schema().unwrap();
    let validator = jsonschema::draft202012::new(&document).unwrap();
    let catalog = crate::config::catalog::Catalog::load(&Default::default(), []).unwrap();
    let builtin = catalog.entries["dependency-graph"]
        .builtin
        .as_ref()
        .unwrap();
    assert!(!builtin.defaults.enabled && builtin.defaults.required);
    let described = describe_builtin(builtin).unwrap();
    for descriptor in described {
        let name = descriptor["name"].as_str().unwrap();
        let mut schema = descriptor["schema"].clone();
        schema["description"] = descriptor["description"].clone();
        assert_eq!(document["properties"][name], schema);
    }
    for (parameters, expected) in [
        (json!({}), true),
        (
            json!({"layers":[["core"],["ui"]],"undeclared":"incomplete","max_unresolved_percent":7}),
            true,
        ),
        (json!({"undeclared":"off"}), false),
        (json!({"layers":[["x","x"]]}), false),
        (json!({"max_unresolved_percent":-1}), false),
        (json!({"bad":true}), false),
    ] {
        assert_eq!(validator.is_valid(&parameters), expected);
        assert_eq!(
            rule_parameters::DependencyGraphParameters::from_parameters(
                &serde_json::from_value(parameters).unwrap()
            )
            .is_ok(),
            expected
        );
    }
}

#[test]
fn syntax_definition_schema_and_parameter_edits_enforce_the_same_name_lists() {
    let schema = language_syntax_schema().unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    let catalog = crate::config::catalog::Catalog::load(
        &crate::config::Config {
            rulesets: vec!["lang-c".into(), "lang-yaml".into()],
            ..Default::default()
        },
        [],
    )
    .unwrap();
    for (id, key, other) in [
        (
            "c-shared-struct-layout",
            "shared_structs",
            "protocol_fields",
        ),
        (
            "c-protocol-case-sensitive",
            "protocol_fields",
            "shared_structs",
        ),
    ] {
        let builtin = catalog.entries[id].builtin.as_ref().unwrap();
        let descriptors = describe_builtin(builtin).unwrap();
        assert!(!descriptors.iter().any(|d| d["name"] == other));
        let names = descriptors.iter().find(|d| d["name"] == key).unwrap();
        assert_eq!(names["required"], true);
        assert_eq!(
            names["schema"],
            schema["properties"]["defaults"]["properties"]["parameters"]["properties"][key]
        );
        let mut definition = json!({
            "id":id,"version":1,"description":"review","spec":"review","language":["c","cpp"],
            "requires_capabilities":["files"],"implementation":"language-syntax",
            "defaults":{"enabled":true,"required":false,"severity":"warning","parameters":{"languages":["c","cpp"]}},
            "standard_refs":[{"source_id":"example","controls":["fields"]}],
            "lifecycle_inputs":["example-input"]
        });
        let valid = |doc: &Value| {
            let settings = serde_json::from_value(doc["defaults"].clone()).unwrap();
            crate::rule_catalog::builtin_validation::validate_with_scope(
                id,
                "language-syntax",
                &builtin.language,
                None,
                &settings,
            )
            .is_ok()
        };
        assert!(!valid(&definition));
        assert!(!validator.is_valid(&definition));
        let parameters = &mut definition["defaults"]["parameters"];
        apply(
            parameters,
            &[format!(r#"{key}=["X","_value2"]"#)],
            "language-syntax",
            id,
        )
        .unwrap();
        assert!(
            apply(
                parameters,
                &[format!(r#"{other}=["other"]"#)],
                "language-syntax",
                id
            )
            .is_err()
        );
        assert!(
            apply(
                parameters,
                &vec!["paths=[]".into(); 129],
                "language-syntax",
                id
            )
            .is_err()
        );
        assert!(valid(&definition));
        assert!(validator.is_valid(&definition));
        for names in [
            json!(null),
            json!(["x", "x"]),
            json!([]),
            json!(["q!"]),
            json!([1]),
        ] {
            definition["defaults"]["parameters"][key] = names;
            assert!(!valid(&definition));
            assert!(!validator.is_valid(&definition));
        }
    }
    let yaml = catalog.entries["yaml-numeric-semicolon"]
        .builtin
        .as_ref()
        .unwrap();
    let params = describe_builtin(yaml).unwrap();
    assert_eq!(params.len(), 2);
    assert_eq!(params[1]["schema"]["const"], json!(["yaml"]));
}

#[test]
fn enabled_import_boundary_schema_matches_policy_parameter_validation() {
    let document = import_boundary_schema().unwrap();
    let validator = jsonschema::draft202012::new(&document).unwrap();
    let catalog = crate::config::catalog::Catalog::load(&Default::default(), []).unwrap();
    let builtin = catalog.entries["import-boundary"].builtin.as_ref().unwrap();
    assert_eq!(builtin.version, 2);
    assert!(!builtin.defaults.enabled);
    let descriptors = describe_builtin(builtin).unwrap();
    for parameter in descriptors {
        let name = parameter["name"].as_str().unwrap();
        let mut schema = parameter["schema"].clone();
        schema["description"] = parameter["description"].clone();
        assert_eq!(document["properties"][name], schema, "{name}");
    }
    for (candidate, expected) in [
        (
            json!({"declared_imports":{"rust":["^crate::allowed"]}}),
            true,
        ),
        (json!({"forbidden_imports":{"shell":["legacy"]}}), true),
        (
            json!({"declared_imports":{"all":["allowed"]},"forbidden_imports":{"rust":["legacy"]},"undeclared":"report"}),
            true,
        ),
        (
            json!({"declared_imports":{"typescript":["allowed"]},"undeclared":"incomplete"}),
            true,
        ),
        (
            json!({"declared_imports":{"java":["allowed"]},"undeclared":"off"}),
            true,
        ),
        (json!({}), false),
        (json!({"undeclared":"off"}), false),
        (json!({"declared_imports":{}}), false),
        (json!({"declared_imports":{"rust":[]}}), false),
        (json!({"declared_imports":{"shell":["allowed"]}}), false),
        (
            json!({"declared_imports":{"rust":["allowed"]},"undeclared":"warn"}),
            false,
        ),
        (
            json!({"declared_imports":{"rust":["allowed"]},"undeclared":false}),
            false,
        ),
    ] {
        assert_eq!(validator.is_valid(&candidate), expected, "{candidate}");
        let mut setting = builtin.defaults.clone();
        setting.enabled = true;
        setting.parameters = serde_json::from_value(candidate.clone()).unwrap();
        assert_eq!(
            crate::rule_catalog::builtin_validation::validate_with_scope(
                &builtin.id,
                &builtin.implementation,
                &builtin.language,
                builtin.language_scope,
                &setting,
            )
            .is_ok(),
            expected,
            "{candidate}"
        );
    }
    let mut invalid_regex = builtin.defaults.clone();
    invalid_regex.enabled = true;
    invalid_regex.parameters =
        serde_json::from_value(json!({"declared_imports":{"rust":["["]}})).unwrap();
    assert!(
        crate::rule_catalog::builtin_validation::validate_with_scope(
            &builtin.id,
            &builtin.implementation,
            &builtin.language,
            builtin.language_scope,
            &invalid_regex,
        )
        .is_err()
    );
}

#[test]
fn shipped_source_rule_schemas_and_validation_share_language_contracts() {
    let config = crate::config::Config {
        rulesets: crate::config::RULESETS
            .iter()
            .map(|name| (*name).into())
            .collect(),
        ..Default::default()
    };
    let catalog = crate::rule_catalog::catalog::Catalog::load(&config, []).unwrap();
    for entry in catalog.entries.values() {
        let builtin = entry.builtin.as_ref().unwrap();
        if builtin.implementation != "source-pattern" && builtin.id != "python-test-naming" {
            continue;
        }
        let descriptors = describe_builtin(builtin).unwrap();
        let mut setting = builtin.defaults.clone();
        if !builtin.language.is_empty() {
            setting
                .parameters
                .entry("languages".into())
                .or_insert_with(|| json!(builtin.language));
        }
        for descriptor in &descriptors {
            let name = descriptor["name"].as_str().unwrap();
            if let Some(value) = setting.parameters.get(name) {
                let schema = jsonschema::draft202012::new(&descriptor["schema"]).unwrap();
                assert!(schema.is_valid(value), "{}.{name}: {value}", builtin.id);
            }
        }
        let schema = &descriptors
            .iter()
            .find(|item| item["name"] == "languages")
            .unwrap()["schema"];
        let validator = jsonschema::draft202012::new(schema).unwrap();
        for candidate in [
            json!([]),
            json!(["java"]),
            json!(["rust"]),
            json!(["c", "cpp"]),
            json!(["cpp", "c"]),
            json!(["unknown"]),
            json!([true]),
        ] {
            let mut candidate_setting = setting.clone();
            candidate_setting
                .parameters
                .insert("languages".into(), candidate.clone());
            let accepted = crate::rule_catalog::builtin_validation::validate_with_scope(
                &builtin.id,
                &builtin.implementation,
                &builtin.language,
                builtin.language_scope,
                &candidate_setting,
            )
            .is_ok();
            assert_eq!(
                validator.is_valid(&candidate),
                accepted,
                "{} languages {candidate}",
                builtin.id
            );
        }
        // Identity is provenance, not an implicit source of scope semantics.
        let mut renamed = builtin.clone();
        renamed.id = "review-renamed".into();
        assert_eq!(describe_builtin(&renamed).unwrap(), descriptors);
        crate::rule_catalog::builtin_validation::validate_with_scope(
            &renamed.id,
            &renamed.implementation,
            &renamed.language,
            renamed.language_scope,
            &setting,
        )
        .unwrap();
    }
}

#[test]
fn parameter_edits_collect_distinct_roots_and_allow_sibling_prefixes() {
    let edits = [
        r#"patterns.rust="^unit_""#.into(),
        r#"patterns.rustdoc="^doc_""#.into(),
        r#"paths=["tests/**"]"#.into(),
    ];
    let mut parameters = json!({"languages": ["rust"]});
    let edited = apply(&mut parameters, &edits, "test-naming", "test-naming").unwrap();
    assert_eq!(edited, BTreeSet::from(["patterns", "paths"]));
    assert_eq!(
        parameters["patterns"],
        json!({"rust": "^unit_", "rustdoc": "^doc_"})
    );
    assert_eq!(parameters["languages"], json!(["rust"]));
}

#[test]
fn dotted_edits_preserve_siblings_and_reject_ambiguous_or_unbounded_updates() {
    let original = json!({"patterns":{"rust":"^test_","python":"^test_"}});
    let mut changed = original.clone();
    apply(
        &mut changed,
        &[r#"patterns.rust="^scenario_""#.into()],
        "test-naming",
        "test-naming",
    )
    .unwrap();
    assert_eq!(changed["patterns"]["rust"], "^scenario_");
    assert_eq!(changed["patterns"]["python"], "^test_");
    for edits in [
        vec!["patterns.rust=1".into(), "patterns={}".into()],
        vec!["patterns={}".into(), "patterns.rust=1".into()],
        vec!["paths=[]".into(), "paths=[]".into()],
        vec!["unknown=true".into()],
        vec!["patterns..rust=1".into()],
        vec!["pattern".into()],
        vec!["paths=not-json".into()],
        vec!["paths=[]".into(); 129],
        vec![format!("{}=1", "patterns.".repeat(17))],
        vec![format!(
            "paths=\"{}\"",
            "x".repeat(crate::config::MAX_CONFIG_BYTES)
        )],
    ] {
        assert!(apply(&mut original.clone(), &edits, "test-naming", "test-naming").is_err());
    }
    assert!(
        apply(
            &mut json!({"patterns":[]}),
            &["patterns.rust=1".into()],
            "test-naming",
            "test-naming"
        )
        .is_err()
    );
    assert!(
        apply(
            &mut json!([]),
            &["paths=[]".into()],
            "test-naming",
            "test-naming"
        )
        .is_err()
    );
    let mut created = json!({});
    apply(
        &mut created,
        &["patterns.rust=\"test\"".into()],
        "test-naming",
        "test-naming",
    )
    .unwrap();
    assert_eq!(created, json!({"patterns":{"rust":"test"}}));
}
#[test]
fn discoverable_contracts_expose_types_defaults_and_fixed_scopes() {
    for implementation in [
        "line-ending",
        "artifact-hygiene",
        "dependency-graph",
        "commit-message",
        "diff-size",
        "test-naming",
        "test-naming-strict",
        "test-annotation-dependency",
        "file-pattern",
        "file-syntax",
        "language-syntax",
        "native-syntax",
        "shell-shebang",
        "shell-commented-code",
        "parameterized-tests",
        "comment-language",
        "ai-code-traceability",
        "source-pattern",
        "import-boundary",
        "used-undeclared",
        "module-boundary",
    ] {
        let descriptions = describe(
            implementation,
            &json!({"languages":["java"],"max_added_lines":42}),
        )
        .unwrap();
        assert_eq!(descriptions.len(), names(implementation).unwrap().len());
        for item in descriptions {
            assert!(item["description"].as_str().unwrap().len() > 10);
            assert!(item["schema"].is_object());
            assert_eq!(item["type"], item["schema"]["type"]);
        }
    }
    assert!(describe("unknown", &json!({})).is_err());
    let sizes = describe("diff-size", &json!({"max_added_lines":42})).unwrap();
    assert_eq!(sizes[0]["default"], 42);
    assert_eq!(sizes[0]["has_default"], true);
}

#[test]
fn descriptor_names_defaults_and_schema_properties_stay_in_sync() {
    let defaults = json!({"paths": null, "languages": ["java"]});
    for (implementation, schema) in [
        ("import-boundary", import_boundary_schema().unwrap()),
        ("dependency-graph", dependency_graph_schema().unwrap()),
    ] {
        let descriptors = describe(implementation, &defaults).unwrap();
        let names = names(implementation).unwrap();
        assert_eq!(descriptors.len(), names.len());
        let properties = schema["properties"].as_object().unwrap();
        assert_eq!(properties.len(), names.len());
        for (&name, descriptor) in names.iter().zip(descriptors) {
            assert_eq!(descriptor["name"], name);
            assert_eq!(descriptor["has_default"], defaults.get(name).is_some());
            assert_eq!(descriptor["default"], defaults[name]);
            let mut expected = descriptor["schema"].clone();
            expected["description"] = descriptor["description"].clone();
            assert_eq!(properties[name], expected);
        }
    }
}
