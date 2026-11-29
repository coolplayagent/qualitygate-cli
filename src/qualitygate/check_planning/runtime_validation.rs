//! YAML shape, explicit runtime requirements, then strict typed decoding.

use crate::domain::runtime::{CAPABILITIES, ConfigurationError, Requirements};
use anyhow::{Result, bail};
use serde::Deserialize;

pub fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    let _: serde_norway::Value = crate::check_planning::yaml_budget::value(bytes)
        .map_err(|error| parser_error(error, "config.syntax"))?;
    Ok(serde_norway::from_slice(bytes).map_err(|error| parser_error(error, "config.type"))?)
}

/// Compare only the architecture model selectors and the graph rule's effective
/// selection and parameters. Other edits cannot make a pre-existing graph issue
/// a finding on the configuration file.
pub fn graph_configuration_changed(base: &[u8], target: &[u8], id: &str, profile: &str) -> bool {
    use crate::domain::{rule_lifecycle::RuleState, rule_parameters::DependencyGraphParameters};
    let projection = |bytes: &[u8]| -> Result<_> {
        anyhow::ensure!(
            bytes.len() <= crate::config::MAX_CONFIG_BYTES,
            "Graph configuration exceeds budget"
        );
        let config: crate::config::Config = decode(bytes)?;
        let plan = crate::config::Plan::build(&config, None, profile)?;
        let retired = config
            .rule_lifecycle
            .get(id)
            .is_some_and(|entry| matches!(entry.state, RuleState::Retired | RuleState::Revoked));
        let parameters = plan
            .rules
            .get(id)
            .filter(|_| !retired)
            .map(|rule| DependencyGraphParameters::from_parameters(&rule.parameters))
            .transpose()?;
        Ok((config.architecture, parameters))
    };
    // A malformed historical policy cannot establish attribution to this edit.
    matches!((projection(base), projection(target)), (Ok(old), Ok(new)) if old != new)
}

/// Decode the strict policy after requirements checked YAML budgets and duplicate keys.
pub(crate) fn policy(bytes: &[u8]) -> Result<crate::config::Config> {
    serde_norway::from_slice(bytes).map_err(|error| {
        // Isolate an ill-typed architecture section from unrelated legacy configuration errors.
        // This second typed read is only needed if strict policy decoding failed.
        #[derive(Deserialize)]
        struct ArchitectureSection {
            #[serde(rename = "architecture")]
            _architecture: Option<crate::architecture_model::model::Settings>,
        }
        if let Err(cause) = serde_norway::from_slice::<ArchitectureSection>(bytes) {
            let mut errors = crate::architecture_model::model::ValidationErrors::single(
                "architecture.invalid_inventory",
                "architecture",
                cause.to_string(),
            );
            if let Some(location) = cause.location() {
                errors.diagnostics[0].line = Some(location.line());
                errors.diagnostics[0].column = Some(location.column());
            }
            errors.into()
        } else {
            parser_error(error, "config.type").into()
        }
    })
}

pub(crate) fn requirements(bytes: &[u8]) -> Result<()> {
    // Deserialize the envelope from the original bytes to retain line/column.
    // Unknown ordinary fields are handled by the subsequent strict Config parse.
    #[derive(Deserialize)]
    struct Envelope {
        #[serde(default)]
        requires: Requirements,
    }
    let envelope: Envelope = decode(bytes)?;
    validate(&envelope.requires)
}

pub fn validate(requirements: &Requirements) -> Result<()> {
    if let Some(minimum) = &requirements.min_cli_version {
        let version = semver::Version::parse(minimum).map_err(|error| ConfigurationError {
            code: "config.type".into(),
            message: format!("requires.min_cli_version requires a semantic version: {error}"),
            field: Some("requires.min_cli_version".into()),
            line: None,
            column: None,
        })?;
        if semver::Version::parse(env!("CARGO_PKG_VERSION"))? < version {
            return Err(ConfigurationError {
                code: "runtime.version_too_old".into(),
                message: format!(
                    "Policy requires CLI >= {minimum}; current CLI is {}",
                    env!("CARGO_PKG_VERSION")
                ),
                field: Some("requires.min_cli_version".into()),
                line: None,
                column: None,
            }
            .into());
        }
    }
    if requirements.capabilities.len() > 128 {
        bail!("requires.capabilities exceeds 128 identifiers");
    }
    let mut seen = std::collections::BTreeSet::new();
    for capability in &requirements.capabilities {
        if capability.is_empty() || capability.len() > 128 || !seen.insert(capability) {
            bail!("requires.capabilities needs distinct nonempty identifiers of at most 128 bytes");
        }
    }
    let missing: Vec<_> = requirements
        .capabilities
        .iter()
        .filter(|id| !CAPABILITIES.contains(&id.as_str()))
        .cloned()
        .collect();
    if !missing.is_empty() {
        return Err(ConfigurationError {
            code: "runtime.capability_missing".into(),
            message: format!(
                "Runtime lacks required capabilities: {}",
                missing.join(", ")
            ),
            field: Some("requires.capabilities".into()),
            line: None,
            column: None,
        }
        .into());
    }
    Ok(())
}

fn parser_error(
    error: impl Into<crate::check_planning::yaml_budget::Error>,
    fallback: &str,
) -> ConfigurationError {
    let error = error.into();
    let message = error.to_string();
    let field = message
        .split_once("unknown field `")
        .and_then(|(_, rest)| rest.split_once('`'))
        .map(|(field, _)| field.to_owned());
    let location = error.location();
    ConfigurationError {
        code: if field.is_some() {
            "config.unknown_field"
        } else {
            fallback
        }
        .into(),
        field,
        message,
        line: location.map(|(line, _)| line),
        column: location.map(|(_, column)| column),
    }
}

pub(crate) fn validate_env(names: &[String]) -> Result<()> {
    let mut seen = std::collections::BTreeSet::new();
    if names.len() > 128 {
        bail!("required_env exceeds 128 names");
    }
    for name in names {
        if name.is_empty()
            || name.len() > 128
            || !seen.insert(name)
            || !name.bytes().enumerate().all(|(index, byte)| {
                byte == b'_' || byte.is_ascii_alphabetic() || (index > 0 && byte.is_ascii_digit())
            })
        {
            bail!("required_env needs distinct portable environment names: {name:?}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_configuration_attribution_compares_model_selection_and_effective_graph_parameters() {
        let graph = "schema_version: 1\narchitecture: {path: model.yaml, source_paths: ['src/**']}\nrules: {dependency-graph: {}}\n";
        let changed = |new: &str| {
            graph_configuration_changed(
                graph.as_bytes(),
                new.as_bytes(),
                "dependency-graph",
                "full",
            )
        };
        assert!(!changed(&format!(
            "{graph}# unrelated note\nchecks: [{{id: docs, argv: [git]}}]\n"
        )));
        assert!(!changed(&graph.replace(
            "dependency-graph: {}",
            "dependency-graph: {parameters: {undeclared: report}}"
        )));
        assert!(changed(&graph.replace("src/**", "lib/**")));
        assert!(changed(&graph.replace(
            "dependency-graph: {}",
            "dependency-graph: {enabled: false}"
        )));
        assert!(changed(&graph.replace(
            "dependency-graph: {}",
            "dependency-graph: {parameters: {undeclared: incomplete}}"
        )));
        assert!(graph_configuration_changed(
            graph.as_bytes(),
            format!("{graph}profiles: {{quick: {{include: []}}}}\n").as_bytes(),
            "dependency-graph",
            "quick",
        ));
        assert!(!graph_configuration_changed(
            b"invalid: [",
            graph.as_bytes(),
            "dependency-graph",
            "full"
        ));
    }

    #[test]
    fn runtime_and_environment_declarations_are_bounded_and_strict() {
        for capabilities in [
            vec!["".into()],
            vec!["x".repeat(129)],
            vec!["doctor.static.v1".into(); 2],
            vec!["x".into(); 129],
        ] {
            assert!(
                validate(&Requirements {
                    capabilities,
                    ..Default::default()
                })
                .is_err()
            );
        }
        validate_env(&["_TOOL_123".into(), "lowercase".into()]).unwrap();
        for names in [
            vec!["".into()],
            vec!["1NAME".into()],
            vec!["HAS=VALUE".into()],
            vec!["HAS SPACE".into()],
            vec!["名字".into()],
            vec!["X".repeat(129)],
            vec!["X".into(); 2],
            vec!["X".into(); 129],
        ] {
            assert!(validate_env(&names).is_err());
        }
        for requires in ["{min_cli_version: []}", "{capabilites: []}", "[]", "null"] {
            assert!(
                crate::config::parse(
                    format!("schema_version: 1\nrequires: {requires}\n").as_bytes()
                )
                .is_err()
            );
        }
        let config = crate::config::parse(b"schema_version: 1\nrequires: {}\n").unwrap();
        assert!(
            serde_json::to_value(config)
                .unwrap()
                .get("requires")
                .is_none()
        );
        assert!(
            crate::config::parse(
                b"schema_version: 1\nchecks: [{id: manual, kind: manual, required_env: [X]}]\n"
            )
            .is_err()
        );
    }
}

#[cfg(test)]
mod compatibility_scenarios {
    use super::*;

    #[test]
    fn policy_reports_upgrade_requirements_separately_from_invalid_version_syntax() {
        for (version, code) in [
            ("not-semver", "config.type"),
            ("999.0.0", "runtime.version_too_old"),
        ] {
            let error = validate(&Requirements {
                min_cli_version: Some(version.into()),
                ..Default::default()
            })
            .unwrap_err();
            let diagnostic = error.downcast_ref::<ConfigurationError>().unwrap();
            assert_eq!(diagnostic.code, code);
            assert_eq!(
                diagnostic.field.as_deref(),
                Some("requires.min_cli_version")
            );
        }
        validate(&Requirements {
            min_cli_version: Some(env!("CARGO_PKG_VERSION").into()),
            capabilities: vec![CAPABILITIES[0].into()],
        })
        .unwrap();
        let error = validate(&Requirements {
            capabilities: vec!["future.capability.v99".into()],
            ..Default::default()
        })
        .unwrap_err();
        assert_eq!(
            error.downcast_ref::<ConfigurationError>().unwrap().code,
            "runtime.capability_missing"
        );
    }
}
