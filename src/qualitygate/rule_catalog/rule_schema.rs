//! The Skill's shipped JSON Schema is the executable project-rule contract.

use super::custom_validation::{self, RuleBody, RuleProgram, Selector, SubjectPatterns};
use crate::config::CustomRule;
use crate::domain::language::SyntaxDeclarationError;
use crate::domain::{RuleIssue, SemanticError};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::{
    borrow::Cow,
    sync::{Arc, OnceLock},
};

pub const SCHEMA_ID: &str = "urn:qualitygate:project-rule:1";
pub const SCHEMA_PATH: &str = "references/schemas/project-rule.schema.json";
pub const SCHEMA: &str =
    include_str!("../../../skills/qualitygate-cli/references/schemas/project-rule.schema.json");
pub const OPERATOR_SCHEMA_ID: &str = "urn:qualitygate:project-rule:2";
pub const FAMILY_SCHEMA_ID: &str = "urn:qualitygate:project-rule-family:1";
const OPERATOR_SCHEMA: &str =
    include_str!("../../../skills/qualitygate-cli/references/schemas/operator-rule.schema.json");

const V3_SCHEMA: &str =
    include_str!("../../../skills/qualitygate-cli/references/schemas/operator-rule-v3.schema.json");
pub const V3_SCHEMA_ID: &str = "urn:qualitygate:project-rule:3";
const V4_SCHEMA: &str =
    include_str!("../../../skills/qualitygate-cli/references/schemas/operator-rule-v4.schema.json");
pub const V4_SCHEMA_ID: &str = "urn:qualitygate:project-rule:4";

/// A checked declaration owns its input when parsed alone and borrows it when
/// selected from a catalog. It cannot be deserialized or edited in place.
#[derive(Debug)]
pub struct ValidatedRule<'a> {
    definition: Cow<'a, CustomRule>,
    program: Arc<RuleProgram>,
}

impl<'a> ValidatedRule<'a> {
    fn from_schema(definition: Cow<'a, CustomRule>) -> Result<Self> {
        let program = Arc::new(custom_validation::validate(&definition)?);
        Ok(Self {
            definition,
            program,
        })
    }

    /// Return an editable declaration. Changes require a new validation.
    pub fn into_definition(self) -> CustomRule {
        self.definition.into_owned()
    }

    // Only select from an immutable execution catalog validated on load.
    pub(crate) fn selected(
        definition: &'a CustomRule,
        program: Option<&Arc<RuleProgram>>,
    ) -> Result<Self> {
        let program = program
            .filter(|program| program.matches(definition))
            .with_context(|| {
                format!(
                    "Inconsistent prepared V{} expression for rule: {}",
                    definition.schema_version, definition.id
                )
            })?;
        Ok(Self {
            definition: Cow::Borrowed(definition),
            program: Arc::clone(program),
        })
    }

    pub(crate) fn program(&self) -> Arc<RuleProgram> {
        Arc::clone(&self.program)
    }

    /// Borrow the original checked declaration without exposing executable state.
    pub fn definition(&self) -> &CustomRule {
        &self.definition
    }
}

// These accessors are private to the rule implementation in the Cargo library.
// The independently compiled Bazel adapter uses the same checked views.
impl RuleBody {
    pub fn from_validated<'a>(rule: &'a ValidatedRule<'_>) -> &'a Self {
        &rule.program.body
    }
}

impl SubjectPatterns {
    pub fn from_validated<'a>(rule: &'a ValidatedRule<'_>) -> &'a Self {
        &rule.program.patterns
    }
}

impl<'a> Selector<'a> {
    pub fn validated_primary(rule: &'a ValidatedRule<'_>) -> Self {
        rule.program.primary(&rule.definition)
    }
    pub fn validated_named(rule: &'a ValidatedRule<'_>, name: &str) -> Result<Self> {
        rule.program.named(&rule.definition, name)
    }
}

struct PinnedSchema {
    version: u32,
    id: &'static str,
    source: &'static str,
    label: &'static str,
    validator: OnceLock<Result<jsonschema::Validator, String>>,
}

static SCHEMAS: [PinnedSchema; 4] = [
    PinnedSchema::new(1, SCHEMA_ID, SCHEMA, "project rule"),
    PinnedSchema::new(2, OPERATOR_SCHEMA_ID, OPERATOR_SCHEMA, "operator"),
    PinnedSchema::new(3, V3_SCHEMA_ID, V3_SCHEMA, "v3"),
    PinnedSchema::new(4, V4_SCHEMA_ID, V4_SCHEMA, "v4"),
];

impl PinnedSchema {
    const fn new(
        version: u32,
        id: &'static str,
        source: &'static str,
        label: &'static str,
    ) -> Self {
        Self {
            version,
            id,
            source,
            label,
            validator: OnceLock::new(),
        }
    }

    fn validator(&self) -> Result<&jsonschema::Validator> {
        // Compile only the bundled bytes. Candidates cannot supply a schema or retriever.
        self.validator
            .get_or_init(|| {
                let schema: Value = serde_json::from_str(self.source).map_err(|e| e.to_string())?;
                jsonschema::draft202012::options()
                    .build(&schema)
                    .map_err(|e| e.to_string())
            })
            .as_ref()
            .map_err(|e| {
                anyhow::anyhow!("Bundled {} schema could not be compiled: {e}", self.label)
            })
    }

    fn document(&self) -> Result<Value> {
        self.validator()?;
        Ok(serde_json::from_str(self.source)?)
    }
}

fn find_schema(version: u64) -> Option<&'static PinnedSchema> {
    SCHEMAS
        .iter()
        .find(|schema| u64::from(schema.version) == version)
}

fn pinned(version: u32) -> Result<&'static PinnedSchema> {
    find_schema(u64::from(version))
        .with_context(|| format!("Unsupported project-rule schema version: {version}"))
}

pub fn digest() -> String {
    crate::domain::digest::sha256(SCHEMA.as_bytes())
}

pub fn document() -> Result<Value> {
    document_version(1)
}

pub fn document_version(version: u32) -> Result<Value> {
    pinned(version)?.document()
}

pub fn schema_identity(version: u32) -> Result<(&'static str, String)> {
    let schema = pinned(version)?;
    Ok((
        schema.id,
        crate::domain::digest::sha256(schema.source.as_bytes()),
    ))
}

/// Resolve local references independently inside each version of the family.
pub fn family_document() -> Result<Value> {
    fn relocate(value: &mut Value, prefix: &str) {
        match value {
            Value::Object(map) => {
                if let Some(Value::String(reference)) = map.get_mut("$ref")
                    && let Some(local) = reference.strip_prefix("#/")
                {
                    *reference = format!("#/$defs/{prefix}/{local}");
                }
                for child in map.values_mut() {
                    relocate(child, prefix);
                }
            }
            Value::Array(values) => {
                for child in values {
                    relocate(child, prefix);
                }
            }
            _ => {}
        }
    }
    let mut definitions = serde_json::Map::new();
    let mut alternatives = Vec::new();
    for schema in &SCHEMAS {
        let name = format!("v{}", schema.version);
        let mut value = schema.document()?;
        value
            .as_object_mut()
            .context("Bundled schema must be an object")?
            .remove("$id");
        alternatives.push(serde_json::json!({"$ref":format!("#/$defs/{name}")}));
        relocate(&mut value, &name);
        definitions.insert(name, value);
    }
    let document = serde_json::json!({"$schema":"https://json-schema.org/draft/2020-12/schema","$id":FAMILY_SCHEMA_ID,
        "$defs":definitions,"oneOf":alternatives});
    jsonschema::draft202012::new(&document)?;
    Ok(document)
}

pub fn family_digest() -> Result<String> {
    Ok(crate::domain::digest::sha256(&serde_json::to_vec(
        &family_document()?,
    )?))
}

fn yaml_shape(value: &serde_norway::Value, depth: usize, nodes: &mut usize) -> Result<()> {
    *nodes += 1;
    if depth > 64 || *nodes > 50_000 {
        bail!("Project rule exceeds YAML depth/node budget");
    }
    match value {
        serde_norway::Value::Mapping(mapping) => {
            for (key, value) in mapping {
                if !matches!(key, serde_norway::Value::String(_)) {
                    bail!("Project rule YAML mappings require string keys");
                }
                yaml_shape(value, depth + 1, nodes)?;
            }
        }
        serde_norway::Value::Sequence(sequence) => {
            for value in sequence {
                yaml_shape(value, depth + 1, nodes)?;
            }
        }
        serde_norway::Value::Tagged(_) => bail!("Project rule YAML tags are unsupported"),
        serde_norway::Value::Number(number)
            if number.as_f64().is_some_and(|number| !number.is_finite()) =>
        {
            bail!("Project rule YAML numbers must be finite");
        }
        _ => {}
    }
    Ok(())
}

pub fn inspect(bytes: &[u8]) -> Result<(Option<CustomRule>, Vec<RuleIssue>)> {
    let (_, rule, issues) = inspect_versioned(bytes)?;
    Ok((rule, issues))
}

pub fn inspect_versioned(bytes: &[u8]) -> Result<(u32, Option<CustomRule>, Vec<RuleIssue>)> {
    let (version, inspection) = inspect_rule(bytes)?;
    Ok(match inspection {
        Ok(rule) => (version, Some(rule.into_definition()), Vec::new()),
        Err(rejection) => (version, None, rejection.into_issues()),
    })
}

enum RuleRejection {
    Document(Vec<RuleIssue>),
    Semantic(anyhow::Error),
}

impl RuleRejection {
    fn into_issues(self) -> Vec<RuleIssue> {
        match self {
            Self::Document(issues) => issues,
            Self::Semantic(error) => vec![match error.downcast_ref::<SemanticError>() {
                Some(located) => located.issue(),
                None => RuleIssue::new("semantic", format!("{error:#}")),
            }],
        }
    }
}

/// A frozen declaration is already normalized by serde. Check its current
/// typed projection against the same pinned schema before planning execution.
pub(crate) fn prepare_frozen(rule: &CustomRule) -> Result<ValidatedRule<'_>> {
    let validator = pinned(rule.schema_version)?.validator()?;
    // Bound the expression before recursively projecting a caller-built catalog.
    let program = custom_validation::validate(rule)?;
    let value = serde_json::to_value(rule)?;
    if let Err(error) = validator.validate(&value) {
        bail!("Invalid project rule at {}: {error}", error.instance_path());
    }
    Ok(ValidatedRule {
        definition: Cow::Borrowed(rule),
        program: Arc::new(program),
    })
}

type Inspection = std::result::Result<ValidatedRule<'static>, RuleRejection>;

fn inspect_rule(bytes: &[u8]) -> Result<(u32, Inspection)> {
    if bytes.len() > crate::config::MAX_CONFIG_BYTES {
        return Ok((
            1,
            Err(RuleRejection::Document(vec![RuleIssue::new(
                "input",
                "Project rule exceeds 1 MiB",
            )])),
        ));
    }
    let parsed = (|| -> Result<Value> {
        // Value rejects duplicate keys before typed maps or JSON conversion.
        let yaml = crate::config::yaml_budget::value(bytes)?;
        yaml_shape(&yaml, 0, &mut 0)?;
        Ok(serde_json::to_value(yaml)?)
    })();
    let value = match parsed {
        Ok(value) => value,
        Err(error) => {
            return Ok((
                1,
                Err(RuleRejection::Document(vec![RuleIssue::new(
                    "yaml",
                    format!("{error:#}"),
                )])),
            ));
        }
    };
    // V1 accepts an omitted version and diagnoses an unsupported explicit version.
    // Preserve that diagnostic and its schema identity for authoring reports.
    let schema = value
        .get("schema_version")
        .and_then(Value::as_u64)
        .and_then(find_schema)
        .unwrap_or(pinned(1)?);
    let version = schema.version;
    let validator = schema.validator()?;
    let issues: Vec<_> = validator
        .iter_errors(&value)
        .take(16)
        .map(|error| RuleIssue {
            instance_path: error.instance_path().as_str().chars().take(512).collect(),
            schema_path: Some(error.schema_path().as_str().into()),
            ..RuleIssue::new("schema", error.to_string())
        })
        .collect();
    if !issues.is_empty() {
        return Ok((version, Err(RuleRejection::Document(issues))));
    }
    let rule = serde_json::from_value(value)
        .context("Invalid typed rule")
        .and_then(|rule| ValidatedRule::from_schema(Cow::Owned(rule)));
    Ok((version, rule.map_err(RuleRejection::Semantic)))
}

/// Return an editable declaration for existing callers and rule authoring.
pub fn parse(bytes: &[u8]) -> Result<CustomRule> {
    parse_validated(bytes).map(ValidatedRule::into_definition)
}

/// Validate a rule once for repeated evaluation over independent snapshots.
pub fn parse_validated(bytes: &[u8]) -> Result<ValidatedRule<'static>> {
    let (_, inspection) = inspect_rule(bytes)?;
    match inspection {
        Ok(rule) => Ok(rule),
        Err(RuleRejection::Semantic(error)) if error.is::<SyntaxDeclarationError>() => {
            // Keep the adapter error downcastable without repeating its message.
            let path = error
                .downcast_ref::<SemanticError>()
                .map(|issue| issue.instance_path.as_str())
                .unwrap_or_default();
            let message =
                format!("Project rule schema/semantic validation failed: semantic at {path}");
            Err(anyhow::Error::new(error.downcast::<SyntaxDeclarationError>()?).context(message))
        }
        Err(rejection) => bail!(
            "Project rule schema/semantic validation failed: {}",
            rejection
                .into_issues()
                .into_iter()
                .map(|issue| format!(
                    "{} at {}: {}",
                    issue.stage, issue.instance_path, issue.message
                ))
                .collect::<Vec<_>>()
                .join("; ")
        ),
    }
}

#[cfg(test)]
mod scenario_tests {
    use super::*;

    #[test]
    fn published_family_resolves_each_pinned_schema_and_rejects_unsupported_versions() {
        let family = family_document().unwrap();
        assert_eq!(family["$id"], FAMILY_SCHEMA_ID);
        let validator = jsonschema::draft202012::new(&family).unwrap();
        assert!(!validator.is_valid(&serde_json::json!({"schema_version":99})));
        assert_eq!(family["oneOf"].as_array().unwrap().len(), 4);
        for (version, raw) in [
            (1, SCHEMA),
            (2, OPERATOR_SCHEMA),
            (3, V3_SCHEMA),
            (4, V4_SCHEMA),
        ] {
            let (id, digest) = schema_identity(version).unwrap();
            assert_eq!(digest, crate::domain::digest::sha256(raw.as_bytes()));
            assert_eq!(
                document_version(version).unwrap(),
                serde_json::from_str::<Value>(raw).unwrap()
            );
            let reference = format!("#/$defs/v{version}");
            assert_eq!(family["oneOf"][version as usize - 1]["$ref"], reference);
            assert_eq!(document_version(version).unwrap()["$id"], id);
            assert_eq!(digest.len(), 71);
        }
        assert_eq!(family_digest().unwrap(), family_digest().unwrap());
        assert!(schema_identity(5).is_err());
        assert!(document_version(0).is_err());
    }

    #[test]
    fn malformed_author_input_has_bounded_diagnostics_instead_of_executable_rule() {
        for bytes in [
            b"1: value".as_slice(),
            b"rule: !Unknown tagged",
            b"number: .inf",
            b"schema_version: 4",
            b"[invalid",
            b"schema_version: 1\nschema_version: 2",
        ] {
            let (rule, issues) = inspect(bytes).unwrap();
            assert!(rule.is_none());
            assert!(!issues.is_empty());
        }
        let (rule, issues) = inspect(&vec![b' '; crate::config::MAX_CONFIG_BYTES + 1]).unwrap();
        assert!(rule.is_none());
        assert_eq!(issues.len(), 1);
        let nested = serde_norway::Value::Sequence(vec![serde_norway::Value::Null]);
        assert!(yaml_shape(&nested, 64, &mut 0).is_err());
        assert!(yaml_shape(&nested, 0, &mut 50_000).is_err());
    }
}
