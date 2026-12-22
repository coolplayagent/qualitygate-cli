//! Discoverable parameter contracts shared by CLI edits and policy validation.

use crate::domain::rule_parameters::{
    self, ArtifactHygieneParameters, LanguageContract, PatternLanguages, UndeclaredImports,
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::BTreeSet;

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
    let mut descriptors = Vec::new();
    for &name in names_for(implementation, id)? {
        let (description, schema) = definition(implementation, name, contract)?;
        let kind = schema["type"].as_str().with_context(|| {
            format!("Missing schema type for {implementation} parameter: {name}")
        })?;
        let mut descriptor = json!({
            "name": name,
            "type": kind,
            "description": description,
            "default": defaults[name],
            "has_default": defaults.get(name).is_some(),
            "schema": schema,
        });
        match name {
            "languages" => descriptor["required"] = json!(contract.requires_languages()),
            "shared_structs" | "protocol_fields" => descriptor["required"] = json!(true),
            _ => {}
        }
        descriptors.push(descriptor);
    }
    Ok(descriptors)
}

/// CLI descriptions and exported schemas use the same description and constraints.
fn definition(
    implementation: &str,
    name: &str,
    contract: &LanguageContract<'_>,
) -> Result<(&'static str, Value)> {
    Ok(match name {
        "pattern" => {
            let text = if implementation == "file-syntax" {
                "Optional line regex. Supplying it explicitly selects text matching instead of \
                 the default added-file syntax check."
            } else {
                "Regular expression matched against the selected commit subject, test name or \
                 source line."
            };
            (
                text,
                json!({"type": "string", "minLength": 1, "maxLength": 512}),
            )
        }
        "annotation" => (
            "Simple Java annotation name selecting test methods.",
            json!({
                "type": "string", "minLength": 1, "maxLength": 128,
                "pattern": "^[A-Za-z_$][A-Za-z0-9_$]*$"
            }),
        ),
        "group" | "artifact" => (
            "Required Maven dependency coordinate component.",
            json!({
                "type": "string", "minLength": 1, "maxLength": 128,
                "pattern": "^[A-Za-z0-9_.-]+$"
            }),
        ),
        "patterns" => (
            "Language names mapped to test-name regular expressions.",
            json!({"type": "object", "additionalProperties": {"type": "string"}}),
        ),
        "prohibited_patterns" => (
            "Declared language scope mapped to 1..32 distinct regular expressions, each 1..512 \
             UTF-8 bytes; semantic validation enforces the byte limit and regex syntax.",
            contract.pattern_schema(),
        ),
        "forbidden_imports" => (
            "Supported syntax languages (or all) mapped to 1..32 distinct regular expressions, \
             each 1..512 UTF-8 bytes; semantic validation enforces the byte limit and regex \
             syntax.",
            rule_parameters::pattern_schema(PatternLanguages::Syntax),
        ),
        "declared_imports" => (
            "Import-capable languages (or all) mapped to 1..32 distinct allowed regular \
             expressions, each 1..512 UTF-8 bytes. Rust matches the use argument; other \
             languages match the parsed import text.",
            rule_parameters::pattern_schema(PatternLanguages::Imports),
        ),
        "layers" => (
            "Architecture element IDs grouped from lower to higher layers. Each element can \
             appear once.",
            layers_schema(),
        ),
        "max_unresolved_percent" => (
            "Maximum unresolved import percentage allowed before the dependency graph is \
             incomplete.",
            json!({"type": "integer", "minimum": 0, "maximum": 100}),
        ),
        "undeclared" if implementation == "dependency-graph" => (
            "Whether an undeclared dependency is a violation or makes the graph check \
             incomplete.",
            json!({"type": "string", "enum": ["report", "incomplete"]}),
        ),
        "undeclared" => (
            "Action for an import that matches no pattern in a configured boundary. When \
             omitted, report applies where an allow list is configured and off applies to \
             forbidden-only boundaries.",
            json!({"type": "string", "enum": UndeclaredImports::VALUES}),
        ),
        "paths" => (
            "Repository-relative glob patterns selecting source files.",
            strings(),
        ),
        "shared_structs" => (
            "Struct tags or typedef names shared across processes. Configure at least one before \
             enabling.",
            identifiers(),
        ),
        "protocol_fields" => (
            "Field names whose protocol requires case-insensitive comparison.",
            identifiers(),
        ),
        "languages" => (
            "Language scope from this built-in's definition; fixed lists and selectable subsets \
             are expressed by the schema.",
            contract.language_schema(),
        ),
        "exempt_patterns" => (
            "Regular expressions exempting matching comments.",
            strings(),
        ),
        "modules" => (
            "1..256 unique normalized repository module roots.",
            json!({
                "type": "array", "minItems": 1, "maxItems": 256, "uniqueItems": true,
                "items": {"type": "string"}
            }),
        ),
        "max_added_lines" => (
            "Maximum added lines in the selected diff (at least one).",
            json!({"type": "integer", "minimum": 1}),
        ),
        "binary_extensions" => (
            "Disallowed final file suffixes, including the dot. Semantic validation checks ASCII \
             case-insensitive uniqueness.",
            binary_extensions_schema(),
        ),
        "max_added_bytes" => (
            "Maximum bytes per added file. Set below the active snapshot capture limit to report \
             oversized files.",
            json!({
                "type": "integer", "minimum": 1,
                "maximum": crate::domain::snapshot_budget::MAX_FILE_BYTES
            }),
        ),
        "allow_paths" => (
            "Repository-relative globs exempting captured paths from this rule.",
            allow_paths_schema(),
        ),
        "scan_content" => (
            "Inspect a bounded file prefix for NUL bytes or invalid UTF-8.",
            json!({"type": "boolean"}),
        ),
        "minimum_similar" => (
            "Minimum similar tests before requiring parameterization (at least two).",
            json!({"type": "integer", "minimum": 2}),
        ),
        "language" => (
            "Required comment language.",
            json!({"type": "string", "enum": ["chinese", "english", "bilingual"]}),
        ),
        "provenance_scope" => (
            "Whether all additions or only verified agent-participating additions require \
             markers.",
            json!({"type": "string", "enum": ["all_added_tests", "ai_only"]}),
        ),
        "dependency_kind" => (
            "Whether module directions use declared or resolved dependencies.",
            json!({"type": "string", "enum": ["declared", "resolved"]}),
        ),
        "marker" => (
            "Required annotation, comment, or Git trailer marker with name and optional field \
             names.",
            marker_schema(),
        ),
        "forbidden" => (
            "1..256 forbidden Maven dependency directions; from/to are group:artifact globs, \
             scopes are optional.",
            forbidden_schema(),
        ),
        _ => bail!("Missing schema for {implementation} parameter: {name}"),
    })
}

fn layers_schema() -> Value {
    json!({
        "type": "array", "maxItems": 256,
        "items": {
            "type": "array", "minItems": 1, "maxItems": 256, "uniqueItems": true,
            "items": {
                "type": "string", "minLength": 1, "maxLength": 128,
                "pattern": "^[A-Za-z0-9_.-]+$"
            }
        }
    })
}

fn binary_extensions_schema() -> Value {
    json!({
        "type": "array",
        "maxItems": ArtifactHygieneParameters::MAX_EXTENSIONS,
        "uniqueItems": true,
        "items": {
            "type": "string",
            "minLength": 2,
            "maxLength": ArtifactHygieneParameters::MAX_EXTENSION_BYTES,
            "pattern": "^\\.[A-Za-z0-9_-]+$"
        }
    })
}

fn allow_paths_schema() -> Value {
    json!({
        "type": "array",
        "maxItems": ArtifactHygieneParameters::MAX_ALLOW_PATHS,
        "items": {
            "type": "string", "minLength": 1,
            "maxLength": ArtifactHygieneParameters::MAX_GLOB_BYTES
        }
    })
}

fn marker_schema() -> Value {
    json!({
        "type": "object",
        "required": ["type", "name"],
        "additionalProperties": false,
        "properties": {
            "type": {"enum": ["annotation", "comment", "git_trailer"]},
            "name": {"type": "string", "minLength": 1},
            "fields": strings()
        }
    })
}

fn forbidden_schema() -> Value {
    json!({
        "type": "array", "minItems": 1, "maxItems": 256,
        "items": {
            "type": "object",
            "required": ["from", "to"],
            "additionalProperties": false,
            "properties": {
                "from": {"type": "string"},
                "to": {"type": "string"},
                "scopes": strings()
            }
        }
    })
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
    let text = json!({"type": "string", "minLength": 1, "maxLength": 4096, "pattern": "\\S"});
    let names = json!({"type": "array", "minItems": 1, "uniqueItems": true, "items": text});
    let parameters = json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["languages"],
        "properties": {
            "languages": {"type": "array"},
            "paths": strings(),
            "shared_structs": identifiers(),
            "protocol_fields": identifiers()
        }
    });
    let review_fields = [
        ("shared_structs", "c-shared-struct-layout"),
        ("protocol_fields", "c-protocol-case-sensitive"),
    ];
    Ok(json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "$id": "urn:qualitygate:builtin-rule:language-syntax:1",
        "title": "Built-in language-syntax definition",
        "type": "object",
        "additionalProperties": false,
        "required": [
            "id", "version", "description", "spec", "implementation", "language",
            "requires_capabilities", "defaults", "standard_refs", "lifecycle_inputs"
        ],
        "properties": {
            "id": {"type": "string", "pattern": "^[a-z][a-z0-9-]{0,127}$"},
            "version": {"type": "integer", "minimum": 1},
            "description": text,
            "spec": text,
            "implementation": {"const": "language-syntax"},
            "language": {"type": "array"},
            "requires_capabilities": {"const": ["files"]},
            "diagnostic": {
                "type": "object",
                "required": ["message", "fix"],
                "additionalProperties": false,
                "properties": {"message": text, "fix": text}
            },
            "defaults": {
                "type": "object",
                "required": ["required", "severity", "parameters"],
                "additionalProperties": false,
                "properties": {
                    "enabled": {"type": "boolean"},
                    "required": {"type": "boolean"},
                    "severity": {"enum": ["info", "warning", "error"]},
                    "parameters": parameters
                }
            },
            "standard_refs": {
                "type": "array",
                "minItems": 1,
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["source_id", "controls"],
                    "properties": {"source_id": text, "controls": names}
                }
            },
            "lifecycle_inputs": names
        },
        "oneOf": rule_parameters::REVIEW_LANGUAGES.map(syntax_language_scope),
        "allOf": review_fields.map(|(key, id)| identifier_requirement(key, id))
    }))
}

fn syntax_language_scope(language: &str) -> Value {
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
    json!({
        "properties": {
            "id": {"pattern": format!("^{prefix}-")},
            "language": {"const": scope},
            "defaults": {
                "properties": {"parameters": {"properties": {"languages": {"const": scope}}}}
            }
        }
    })
}

/// Only the owning rule may declare the field. It must supply it when enabled.
fn identifier_requirement(key: &str, id: &str) -> Value {
    let parameters = |constraint: Value| json!({"properties": {"defaults": {"properties": {"parameters": constraint}}}});
    let enabled = json!({
        "required": ["enabled"],
        "properties": {"enabled": {"const": true}}
    });
    json!({
        "if": {"properties": {"id": {"const": id}}},
        "then": {
            "if": {"properties": {"defaults": enabled}},
            "then": parameters(json!({"required": [key]}))
        },
        "else": parameters(json!({"not": {"required": [key]}}))
    })
}

fn builtin_schema(implementation: &str, version: u32) -> Result<Value> {
    let contract = LanguageContract::builtin(implementation, &[], None)?;
    let mut properties = serde_json::Map::new();
    for &name in names(implementation)? {
        let (description, mut schema) = definition(implementation, name, &contract)?;
        schema["description"] = description.into();
        properties.insert(name.to_owned(), schema);
    }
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
    json!({"type": "array", "items": {"type": "string"}})
}

fn identifiers() -> Value {
    json!({
        "type": "array", "minItems": 1, "maxItems": 128, "uniqueItems": true,
        "items": {"type": "string", "pattern": "^[A-Za-z_][A-Za-z0-9_]{0,127}$"}
    })
}

/// Dotted parameter paths edit one JSON member while retaining its siblings.
/// Return the edited top-level names so callers can leave other defaults inherited.
pub(crate) fn apply<'a>(
    parameters: &mut Value,
    edits: &'a [String],
    implementation: &str,
    id: &str,
) -> Result<BTreeSet<&'a str>> {
    if edits.len() > 128 {
        bail!("At most 128 parameter edits are allowed");
    }
    if edits.iter().map(String::len).sum::<usize>() > crate::config::MAX_CONFIG_BYTES {
        bail!("Parameter edits exceed 1 MiB");
    }
    let mut paths = Vec::<Vec<&str>>::new();
    let mut edited = BTreeSet::new();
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
        if paths
            .iter()
            .any(|previous| previous.starts_with(&parts) || parts.starts_with(previous))
        {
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
        edited.insert(parts[0]);
        paths.push(parts);
    }
    Ok(edited)
}

#[cfg(test)]
#[path = "parameters_tests.rs"]
mod tests;
