//! Check each built-in rule in declaration, parameter, scope and cross-field order.

use crate::{
    config::{Marker, RuleSetting},
    domain::rule_parameters::{
        self, ArtifactHygieneParameters, LanguageContract, LanguageScope, PatternLanguages,
        UndeclaredImports,
    },
    rule_catalog::{parameters, project_rules},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;

pub(crate) fn validate_with_scope(
    builtin_id: &str,
    implementation: &str,
    builtin_languages: &[String],
    language_scope: Option<LanguageScope>,
    rule: &RuleSetting,
) -> Result<()> {
    // These implementations validate the entire settings map in their own parser.
    match implementation {
        "dependency-graph" => {
            return rule_parameters::DependencyGraphParameters::from_parameters(&rule.parameters)
                .map(|_| ());
        }
        "used-undeclared" => return project_rules::used_undeclared(rule).map(|_| ()),
        "module-boundary" => return project_rules::module_boundary(rule).map(|_| ()),
        "artifact-hygiene" => {
            let options = ArtifactHygieneParameters::from_parameters(&rule.parameters)?;
            ensure!(
                !rule.enabled || options.has_detector(),
                "artifact-hygiene requires at least one enabled detector"
            );
            return Ok(());
        }
        "file-syntax" => validate_syntax_languages(builtin_id, builtin_languages)?,
        _ => {}
    }

    validate_parameters(builtin_id, implementation, rule)?;
    // A missing pattern map precedes errors about the language keys in that map.
    if implementation == "source-pattern" && !rule.parameters.contains_key("prohibited_patterns") {
        bail!("source-pattern requires prohibited_patterns");
    }
    LanguageContract::builtin(implementation, builtin_languages, language_scope)?
        .validate(builtin_id, &rule.parameters)?;
    validate_required_combinations(builtin_id, implementation, rule)
}

fn validate_syntax_languages(builtin_id: &str, languages: &[String]) -> Result<()> {
    let expected: &[&str] = match builtin_id {
        "no-test-sleep" => &[],
        "no-print" | "no-os-path" | "no-bare-except" => &["python"],
        _ => bail!("Unsupported added-file syntax rule: {builtin_id}"),
    };
    ensure!(
        languages == expected,
        "{builtin_id} requires languages: {expected:?}"
    );
    Ok(())
}

fn validate_parameters(builtin_id: &str, implementation: &str, rule: &RuleSetting) -> Result<()> {
    let allowed = parameters::names_for(implementation, builtin_id)?;
    for key in ["shared_structs", "protocol_fields"] {
        if rule.enabled && allowed.contains(&key) && !rule.parameters.contains_key(key) {
            bail!("{builtin_id} requires {key} when enabled");
        }
    }
    for (key, value) in &rule.parameters {
        ensure!(
            allowed.contains(&key.as_str()),
            "Unsupported {implementation} parameter: {key}"
        );
        validate_value(implementation, key, value)?;
    }
    Ok(())
}

fn validate_value(implementation: &str, key: &str, value: &Value) -> Result<()> {
    match key {
        "shared_structs" | "protocol_fields" => {
            rule_parameters::review_identifiers(key, value)?;
        }
        "pattern" => {
            let pattern = value.as_str().context("pattern must be a string")?;
            if pattern.is_empty() || pattern.len() > 512 {
                bail!("pattern must contain 1..512 bytes");
            }
            regex::Regex::new(pattern)?;
        }
        "annotation" => validate_annotation(value)?,
        "group" | "artifact" => validate_coordinate(key, value)?,
        "patterns" => {
            for value in value
                .as_object()
                .context("patterns must map languages to regex strings")?
                .values()
            {
                regex::Regex::new(value.as_str().context("patterns values must be strings")?)?;
            }
        }
        "prohibited_patterns" | "forbidden_imports" => {
            rule_parameters::compile_patterns(
                key,
                value,
                PatternLanguages::for_implementation(implementation),
            )?;
        }
        "declared_imports" => {
            rule_parameters::compile_patterns(key, value, PatternLanguages::Imports)?;
        }
        "undeclared" => {
            UndeclaredImports::parse(value)?;
        }
        "paths" => validate_items(key, value, |glob| {
            ensure!(!glob.is_empty(), "paths values must be nonempty globs");
            globset::Glob::new(glob)?;
            Ok(())
        })?,
        "exempt_patterns" => validate_items(key, value, |pattern| {
            regex::Regex::new(pattern)?;
            Ok(())
        })?,
        "languages" => {
            let supported = PatternLanguages::for_implementation(implementation);
            validate_items(key, value, |language| {
                ensure!(
                    supported.supports(language),
                    "Unsupported rule language: {language}"
                );
                Ok(())
            })?;
        }
        "max_added_lines" | "minimum_similar" => {
            let minimum = if key == "minimum_similar" { 2 } else { 1 };
            if value.as_u64().is_none_or(|number| number < minimum) {
                bail!("{key} must be an integer >= {minimum}");
            }
        }
        "language" => {
            if value
                .as_str()
                .is_none_or(|value| !["chinese", "english", "bilingual"].contains(&value))
            {
                bail!("comment-language requires chinese, english or bilingual");
            }
        }
        "provenance_scope" => {
            if value
                .as_str()
                .is_none_or(|value| !["all_added_tests", "ai_only"].contains(&value))
            {
                bail!("provenance_scope requires all_added_tests or ai_only");
            }
        }
        "marker" => validate_marker(value)?,
        _ => bail!("Missing validator for {implementation} parameter: {key}"),
    }
    Ok(())
}

fn validate_annotation(value: &Value) -> Result<()> {
    let name = value.as_str().context("annotation must be a string")?;
    if name.is_empty()
        || name.len() > 128
        || !name
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_' || byte == b'$')
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$')
    {
        bail!("annotation must be a simple Java annotation name of 1..128 bytes");
    }
    Ok(())
}

fn validate_coordinate(key: &str, value: &Value) -> Result<()> {
    let text = value
        .as_str()
        .context("Maven coordinate must be a string")?;
    if text.is_empty()
        || text.len() > 128
        || !text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        bail!("{key} must be a Maven coordinate component of 1..128 bytes");
    }
    Ok(())
}

fn validate_items(key: &str, value: &Value, validate: impl Fn(&str) -> Result<()>) -> Result<()> {
    let items = value
        .as_array()
        .with_context(|| format!("{key} must be an array"))?;
    for item in items {
        let text = item
            .as_str()
            .with_context(|| format!("{key} values must be strings"))?;
        validate(text)?;
    }
    Ok(())
}

fn validate_marker(value: &Value) -> Result<()> {
    let marker: Marker = serde_json::from_value(value.clone())?;
    if !["annotation", "comment", "git_trailer"].contains(&marker.kind.as_str())
        || marker.name.trim().is_empty()
    {
        bail!("Invalid marker binding");
    }
    for field in &marker.fields {
        crate::config::constraints::id(field)?;
    }
    Ok(())
}

fn validate_required_combinations(
    builtin_id: &str,
    implementation: &str,
    rule: &RuleSetting,
) -> Result<()> {
    if builtin_id == "no-test-sleep"
        && rule
            .parameters
            .get("paths")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty)
    {
        bail!("no-test-sleep requires at least one test path glob");
    }
    if implementation == "test-annotation-dependency"
        && ["annotation", "group", "artifact"]
            .iter()
            .any(|key| !rule.parameters.contains_key(*key))
    {
        bail!("test-annotation-dependency requires annotation, group and artifact");
    }
    if implementation == "file-pattern" && !rule.parameters.contains_key("pattern") {
        bail!("file-pattern requires pattern");
    }
    if implementation == "import-boundary"
        && rule.enabled
        && !parameters::IMPORT_BOUNDARY_MAPS
            .iter()
            .any(|key| rule.parameters.contains_key(*key))
    {
        bail!("import-boundary requires declared_imports or forbidden_imports when enabled");
    }
    Ok(())
}

#[cfg(test)]
fn validate(
    builtin_id: &str,
    implementation: &str,
    builtin_languages: &[String],
    rule: &RuleSetting,
) -> Result<()> {
    validate_with_scope(builtin_id, implementation, builtin_languages, None, rule)
}

#[cfg(test)]
fn pattern_map(key: &str, value: &Value, text_source: bool) -> Result<()> {
    rule_parameters::compile_patterns(
        key,
        value,
        if text_source {
            PatternLanguages::Text
        } else {
            PatternLanguages::Syntax
        },
    )
    .map(|_| ())
}

#[cfg(test)]
#[path = "builtin_validation_tests.rs"]
mod tests;
