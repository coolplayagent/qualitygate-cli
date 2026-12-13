//! Pinned machine-output schemas; no remote schema resolution or runtime fallback.

use anyhow::{Result, anyhow};
use serde_json::Value;
use std::sync::LazyLock;

const DECISION: &str =
    include_str!("../../../skills/qualitygate-cli/references/schemas/decision.schema.json");
const FEEDBACK: &str =
    include_str!("../../../skills/qualitygate-cli/references/schemas/feedback.schema.json");
const FEEDBACK_VERIFICATION: &str = include_str!(
    "../../../skills/qualitygate-cli/references/schemas/feedback-verification.schema.json"
);

static DECISION_VALIDATOR: LazyLock<Result<jsonschema::Validator, String>> =
    LazyLock::new(|| compile(DECISION));
static FEEDBACK_VALIDATOR: LazyLock<Result<jsonschema::Validator, String>> =
    LazyLock::new(|| compile(FEEDBACK));

fn compile(source: &str) -> Result<jsonschema::Validator, String> {
    let schema: Value = serde_json::from_str(source).map_err(|error| error.to_string())?;
    jsonschema::draft202012::options()
        .build(&schema)
        .map_err(|error| error.to_string())
}

pub fn document() -> Result<Value> {
    DECISION_VALIDATOR
        .as_ref()
        .map_err(|error| anyhow!("Bundled decision schema is invalid: {error}"))?;
    Ok(serde_json::from_str(DECISION)?)
}

pub fn feedback_document() -> Result<Value> {
    FEEDBACK_VALIDATOR
        .as_ref()
        .map_err(|error| anyhow!("Bundled feedback schema is invalid: {error}"))?;
    Ok(serde_json::from_str(FEEDBACK)?)
}

pub fn feedback_verification_document() -> Result<Value> {
    let document = serde_json::from_str(FEEDBACK_VERIFICATION)?;
    jsonschema::draft202012::new(&document)?;
    Ok(document)
}

pub fn validate_decision(value: &Value) -> Result<()> {
    let validator = DECISION_VALIDATOR
        .as_ref()
        .map_err(|error| anyhow!("Bundled decision schema is invalid: {error}"))?;
    let errors: Vec<_> = validator
        .iter_errors(value)
        .take(8)
        .map(|error| error.to_string())
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(anyhow!(
            "Decision envelope violates schema: {}",
            errors.join("; ")
        ))
    }
}

pub fn validate_feedback(value: &Value) -> Result<()> {
    let validator = FEEDBACK_VALIDATOR
        .as_ref()
        .map_err(|error| anyhow!("Bundled feedback schema is invalid: {error}"))?;
    let errors: Vec<_> = validator
        .iter_errors(value)
        .take(8)
        .map(|error| error.to_string())
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(anyhow!("Feedback violates schema: {}", errors.join("; ")))
    }
}

#[cfg(test)]
mod validation_tests {
    use super::*;
    #[test]
    fn incomplete_or_mistyped_protocol_documents_cannot_pass_as_valid_decisions_or_feedback() {
        for value in [
            serde_json::json!({}),
            serde_json::json!({"schema_version":99,"decision":"pass"}),
            serde_json::json!([]),
            serde_json::Value::Null,
        ] {
            let error = validate_decision(&value).unwrap_err().to_string();
            assert!(error.contains("Decision envelope violates schema"));
            let error = validate_feedback(&value).unwrap_err().to_string();
            assert!(error.contains("Feedback violates schema"));
            assert!(error.len() < 16_384);
        }
    }
}
