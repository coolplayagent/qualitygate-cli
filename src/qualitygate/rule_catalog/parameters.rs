//! Discoverable parameter contracts shared by CLI edits and policy validation.

use crate::domain::rule_parameters::{
    self, ArtifactHygieneParameters, LanguageContract, PatternLanguages, UndeclaredImports,
};
use anyhow::{Result, bail};
use serde_json::{Value, json};

pub(crate) const IMPORT_BOUNDARY_MAPS: [&str; 2] = ["declared_imports", "forbidden_imports"];

pub(crate) fn names_for(implementation: &str, id: &str) -> Result<&'static [&'static str]> {
    match (implementation, id) {
        ("language-syntax", "c-shared-struct-layout") => {
            Ok(&["paths", "languages", "shared_structs"])
        }
        ("language-syntax", "c-protocol-case-sensitive") => {
            Ok(&["paths", "languages", "protocol_fields"])
        }
        _ => names(implementation),
    }
}

pub(crate) fn names(implementation: &str) -> Result<&'static [&'static str]> {
    Ok(match implementation {
        "line-ending" => &[],
        "commit-message" => &["pattern"],
        "diff-size" => &["max_added_lines"],
        "artifact-hygiene" => ArtifactHygieneParameters::KEYS,
        "test-naming" => &["pattern", "patterns", "paths", "languages"],
        "test-naming-strict" => &["pattern", "paths", "languages"],
        "test-annotation-dependency" => &["annotation", "group", "artifact", "paths", "languages"],
        "file-pattern" | "file-syntax" => &["pattern", "paths", "languages"],
        "language-syntax" | "native-syntax" | "shell-shebang" | "shell-commented-code" => {
            &["paths", "languages"]
        }
        "parameterized-tests" => &["minimum_similar", "paths", "languages"],
        "comment-language" => &["language", "exempt_patterns", "paths", "languages"],
        "ai-code-traceability" => &["marker", "provenance_scope", "paths", "languages"],
        "source-pattern" => &["prohibited_patterns", "paths", "languages"],
        "import-boundary" => &[
            "forbidden_imports",
            "declared_imports",
            "undeclared",
            "paths",
            "languages",
        ],
        "used-undeclared" => &["modules"],
        "module-boundary" => &["modules", "forbidden", "dependency_kind"],
        "dependency-graph" => rule_parameters::DependencyGraphParameters::KEYS,
        _ => bail!("Unknown builtin implementation: {implementation}"),
    })
}

pub fn describe(implementation: &str, defaults: &Value) -> Result<Vec<Value>> {
    let declared: Vec<String> = defaults
        .get("languages")
        .map(|languages| serde_json::from_value(languages.clone()))
        .transpose()?
        .unwrap_or_default();
    let contract = LanguageContract::builtin(implementation, &declared, None)?;
    describe_contract(implementation, "", defaults, &contract)
}

pub fn describe_builtin(builtin: &crate::rule_catalog::catalog::Builtin) -> Result<Vec<Value>> {
    let contract = LanguageContract::builtin(
        &builtin.implementation,
        &builtin.language,
        builtin.effective_language_scope(),
    )?;
    describe_contract(
        &builtin.implementation,
        &builtin.id,
        &serde_json::to_value(&builtin.defaults.parameters)?,
        &contract,
    )
}

fn describe_contract(
    implementation: &str,
    id: &str,
    defaults: &Value,
    contract: &LanguageContract<'_>,
) -> Result<Vec<Value>> {
    names_for(implementation, id)?.iter().map(|name| {
        let (kind, description, schema) = match *name {
            "pattern" if implementation == "file-syntax" => ("string", "Optional line regex. Supplying it explicitly selects text matching instead of the default added-file syntax check.", json!({"type":"string","minLength":1,"maxLength":512})),
            "pattern" => ("string", "Regular expression matched against the selected commit subject, test name or source line.", json!({"type":"string","minLength":1,"maxLength":512})),
            "annotation" => ("string", "Simple Java annotation name selecting test methods.", json!({"type":"string","minLength":1,"maxLength":128,"pattern":"^[A-Za-z_$][A-Za-z0-9_$]*$"})),
            "group" | "artifact" => ("string", "Required Maven dependency coordinate component.", json!({"type":"string","minLength":1,"maxLength":128,"pattern":"^[A-Za-z0-9_.-]+$"})),
            "patterns" => ("object", "Language names mapped to test-name regular expressions.", json!({"type":"object","additionalProperties":{"type":"string"}})),
            "prohibited_patterns" => ("object", "Declared language scope mapped to 1..32 distinct regular expressions, each 1..512 UTF-8 bytes; semantic validation enforces the byte limit and regex syntax.", contract.pattern_schema()),
            "forbidden_imports" => ("object", "Supported syntax languages (or all) mapped to 1..32 distinct regular expressions, each 1..512 UTF-8 bytes; semantic validation enforces the byte limit and regex syntax.", rule_parameters::pattern_schema(PatternLanguages::Syntax)),
            "declared_imports" => ("object", "Import-capable languages (or all) mapped to 1..32 distinct allowed regular expressions, each 1..512 UTF-8 bytes. Rust matches the use argument; other languages match the parsed import text.", rule_parameters::pattern_schema(PatternLanguages::Imports)),
            "layers" => ("array", "Architecture element IDs grouped from lower to higher layers. Each element can appear once.", json!({"type":"array","maxItems":256,"items":{"type":"array","minItems":1,"maxItems":256,"uniqueItems":true,"items":{"type":"string","minLength":1,"maxLength":128,"pattern":"^[A-Za-z0-9_.-]+$"}}})),
            "max_unresolved_percent" => ("integer", "Maximum unresolved import percentage allowed before the dependency graph is incomplete.", json!({"type":"integer","minimum":0,"maximum":100})),
            "undeclared" if implementation == "dependency-graph" => ("string", "Whether an undeclared dependency is a violation or makes the graph check incomplete.", json!({"type":"string","enum":["report","incomplete"]})),
            "undeclared" => ("string", "Action for an import that matches no pattern in a configured boundary. When omitted, report applies where an allow list is configured and off applies to forbidden-only boundaries.", json!({"type":"string","enum":UndeclaredImports::VALUES})),
            "paths" => ("array", "Repository-relative glob patterns selecting source files.", strings()),
            "shared_structs" => ("array", "Struct tags or typedef names shared across processes. Configure at least one before enabling.", identifiers()),
            "protocol_fields" => ("array", "Field names whose protocol requires case-insensitive comparison.", identifiers()),
            "languages" => ("array", "Language scope from this built-in's definition; fixed lists and selectable subsets are expressed by the schema.", contract.language_schema()),
            "exempt_patterns" => ("array", "Regular expressions exempting matching comments.", strings()),
            "modules" => ("array", "1..256 unique normalized repository module roots.", json!({"type":"array","minItems":1,"maxItems":256,"uniqueItems":true,"items":{"type":"string"}})),
            "max_added_lines" => ("integer", "Maximum added lines in the selected diff (at least one).", json!({"type":"integer","minimum":1})),
            "binary_extensions" => ("array", "Disallowed final file suffixes, including the dot. Semantic validation checks ASCII case-insensitive uniqueness.", json!({"type":"array","maxItems":ArtifactHygieneParameters::MAX_EXTENSIONS,"uniqueItems":true,"items":{"type":"string","minLength":2,"maxLength":ArtifactHygieneParameters::MAX_EXTENSION_BYTES,"pattern":"^\\.[A-Za-z0-9_-]+$"}})),
            "max_added_bytes" => ("integer", "Maximum bytes per added file. Set below the active snapshot capture limit to report oversized files.", json!({"type":"integer","minimum":1,"maximum":crate::domain::snapshot_budget::MAX_FILE_BYTES})),
            "allow_paths" => ("array", "Repository-relative globs exempting captured paths from this rule.", json!({"type":"array","maxItems":ArtifactHygieneParameters::MAX_ALLOW_PATHS,"items":{"type":"string","minLength":1,"maxLength":ArtifactHygieneParameters::MAX_GLOB_BYTES}})),
            "scan_content" => ("boolean", "Inspect a bounded file prefix for NUL bytes or invalid UTF-8.", json!({"type":"boolean"})),
            "minimum_similar" => ("integer", "Minimum similar tests before requiring parameterization (at least two).", json!({"type":"integer","minimum":2})),
            "language" => ("string", "Required comment language.", json!({"type":"string","enum":["chinese","english","bilingual"]})),
            "provenance_scope" => ("string", "Whether all additions or only verified agent-participating additions require markers.", json!({"type":"string","enum":["all_added_tests","ai_only"]})),
            "dependency_kind" => ("string", "Whether module directions use declared or resolved dependencies.", json!({"type":"string","enum":["declared","resolved"]})),
            "marker" => ("object", "Required annotation, comment, or Git trailer marker with name and optional field names.", json!({"type":"object","required":["type","name"],"additionalProperties":false,"properties":{"type":{"enum":["annotation","comment","git_trailer"]},"name":{"type":"string","minLength":1},"fields":strings()}})),
            "forbidden" => ("array", "1..256 forbidden Maven dependency directions; from/to are group:artifact globs, scopes are optional.", json!({"type":"array","minItems":1,"maxItems":256,"items":{"type":"object","required":["from","to"],"additionalProperties":false,"properties":{"from":{"type":"string"},"to":{"type":"string"},"scopes":strings()}}})),
            _ => unreachable!("parameter inventory is closed"),
        };
        let mut descriptor = json!({"name":name,"type":kind,"description":description,"default":defaults[name],"has_default":defaults.get(name).is_some(),"schema":schema});
        if *name == "languages" {
            descriptor["required"] = json!(contract.requires_languages());
        }
        if matches!(*name, "shared_structs" | "protocol_fields") {
            descriptor["required"] = json!(true);
        }
        Ok(descriptor)
    }).collect()
}

/// The enabled built-in's parameter object, independent of repository policy.
pub fn import_boundary_schema() -> Result<Value> {
    let mut schema = builtin_schema("import-boundary", 2)?;
    schema["anyOf"] = json!(IMPORT_BOUNDARY_MAPS.map(|key| json!({"required":[key]})));
    Ok(schema)
}

pub fn dependency_graph_schema() -> Result<Value> {
    builtin_schema("dependency-graph", 1)
}

/// Definition schema for the shipped syntax packs. Project DSL schemas and
/// enabled-rule parameter schemas serve different inputs. The catalog also
/// verifies the exact archived controls and the mapped lifecycle input.
pub fn language_syntax_schema() -> Result<Value> {
    let text = json!({"type":"string","minLength":1,"maxLength":4096,"pattern":"\\S"});
    let names = json!({"type":"array","minItems":1,"uniqueItems":true,"items":text});
    let scopes = rule_parameters::REVIEW_LANGUAGES.map(|language| {
        let prefix = match language {
            "python" => "py",
            "typescript" => "ts",
            other => other,
        };
        let scope = if language == "c" {
            json!(["c", "cpp"])
        } else {
            json!([language])
        };
        json!({"properties":{
            "id":{"pattern":format!("^{prefix}-")},
            "language":{"const":scope},
            "defaults":{"properties":{"parameters":{"properties":{"languages":{"const":scope}}}}}
        }})
    });
    let special = [
        ("shared_structs", "c-shared-struct-layout"),
        ("protocol_fields", "c-protocol-case-sensitive"),
    ]
    .map(|(key, id)| {
        json!({
            "if":{"properties":{"id":{"const":id}}},
            "then":{
                "if":{"properties":{"defaults":{"required":["enabled"],"properties":{"enabled":{"const":true}}}}},
                "then":{"properties":{"defaults":{"properties":{"parameters":{"required":[key]}}}}}
            },
            "else":{"properties":{"defaults":{"properties":{"parameters":{"not":{"required":[key]}}}}}}
        })
    });
    Ok(json!({
        "$schema":"https://json-schema.org/draft/2020-12/schema",
        "$id":"urn:qualitygate:builtin-rule:language-syntax:1",
        "title":"Built-in language-syntax definition",
        "type":"object","additionalProperties":false,
        "required":["id","version","description","spec","implementation","language","requires_capabilities","defaults","standard_refs","lifecycle_inputs"],
        "properties":{
            "id":{"type":"string","pattern":"^[a-z][a-z0-9-]{0,127}$"},
            "version":{"type":"integer","minimum":1},
            "description":text,"spec":text,
            "implementation":{"const":"language-syntax"},
            "language":{"type":"array"},
            "requires_capabilities":{"const":["files"]},
            "diagnostic":{"type":"object","required":["message","fix"],"additionalProperties":false,
                "properties":{"message":text,"fix":text}},
            "defaults":{"type":"object","required":["required","severity","parameters"],"additionalProperties":false,
                "properties":{"enabled":{"type":"boolean"},"required":{"type":"boolean"},
                    "severity":{"enum":["info","warning","error"]},
                    "parameters":{"type":"object","additionalProperties":false,"required":["languages"],
                        "properties":{"languages":{"type":"array"},"paths":strings(),"shared_structs":identifiers(),"protocol_fields":identifiers()}}}},
            "standard_refs":{"type":"array","minItems":1,"items":{"type":"object","additionalProperties":false,
                "required":["source_id","controls"],"properties":{"source_id":text,"controls":names}}},
            "lifecycle_inputs":names
        },
        "oneOf":scopes, "allOf":special
    }))
}

fn builtin_schema(implementation: &str, version: u32) -> Result<Value> {
    let properties = describe(implementation, &json!({}))?
        .into_iter()
        .map(|mut descriptor| {
            let name = descriptor["name"]
                .as_str()
                .expect("parameter descriptor")
                .to_owned();
            let mut schema = descriptor["schema"].take();
            schema["description"] = descriptor["description"].take();
            (name, schema)
        })
        .collect::<serde_json::Map<_, _>>();
    Ok(json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": format!("urn:qualitygate:builtin-rule:{implementation}:parameters:{version}"),
        "title": format!("Enabled {implementation} parameters"),
        "type": "object",
        "additionalProperties": false,
        "properties": properties,
    }))
}

fn strings() -> Value {
    json!({"type":"array","items":{"type":"string"}})
}

fn identifiers() -> Value {
    json!({"type":"array","minItems":1,"maxItems":128,"uniqueItems":true,
        "items":{"type":"string","pattern":"^[A-Za-z_][A-Za-z0-9_]{0,127}$"}})
}

/// Dotted parameter paths edit one JSON member while retaining its siblings.
pub(crate) fn apply(
    parameters: &mut Value,
    edits: &[String],
    implementation: &str,
    id: &str,
) -> Result<()> {
    if edits.len() > 128 {
        bail!("At most 128 parameter edits are allowed");
    }
    if edits.iter().map(String::len).sum::<usize>() > crate::config::MAX_CONFIG_BYTES {
        bail!("Parameter edits exceed 1 MiB");
    }
    let mut paths = Vec::<String>::new();
    let names = names_for(implementation, id)?;
    for edit in edits {
        if edit.len() > crate::config::MAX_CONFIG_BYTES {
            bail!("Parameter edit exceeds 1 MiB");
        }
        let (key, value) = edit
            .split_once('=')
            .ok_or_else(|| anyhow::anyhow!("Expected --param key=JSON"))?;
        let parts: Vec<_> = key.split('.').collect();
        if parts.len() > 16
            || parts.iter().any(|part| part.is_empty())
            || !names.contains(&parts[0])
        {
            bail!("Unsupported {implementation} parameter: {key}");
        }
        if paths.iter().any(|previous| {
            previous == key
                || previous.starts_with(&format!("{key}."))
                || key.starts_with(&format!("{previous}."))
        }) {
            bail!("Repeated or overlapping parameter path: {key}");
        }
        let value: Value = serde_json::from_str(value)?;
        let mut target = &mut *parameters;
        for part in &parts[..parts.len() - 1] {
            target = target
                .as_object_mut()
                .ok_or_else(|| anyhow::anyhow!("Parameter path must address an object: {key}"))?
                .entry(*part)
                .or_insert_with(|| json!({}));
        }
        target
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("Parameter path must address an object: {key}"))?
            .insert(parts[parts.len() - 1].into(), value);
        paths.push(key.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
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
            }
        }
        assert!(describe("unknown", &json!({})).is_err());
        let sizes = describe("diff-size", &json!({"max_added_lines":42})).unwrap();
        assert_eq!(sizes[0]["default"], 42);
        assert_eq!(sizes[0]["has_default"], true);
    }
}
