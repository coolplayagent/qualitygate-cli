//! Bundled, offline schemas for runtime identity and preflight output.

use anyhow::{Result, ensure};
use serde_json::Value;

const CAPABILITIES: &str =
    include_str!("../../../skills/qualitygate-cli/references/schemas/capabilities.schema.json");
const DOCTOR: &str =
    include_str!("../../../skills/qualitygate-cli/references/schemas/doctor.schema.json");
const DOCTOR_SUMMARY: &str =
    include_str!("../../../skills/qualitygate-cli/references/schemas/doctor-summary.schema.json");

const DOCTOR_V2: &str =
    include_str!("../../../skills/qualitygate-cli/references/schemas/doctor-v2.schema.json");
const DOCTOR_SUMMARY_V2: &str = include_str!(
    "../../../skills/qualitygate-cli/references/schemas/doctor-summary-v2.schema.json"
);

pub fn doctor_v2_document() -> Result<Value> {
    document(DOCTOR_V2)
}

pub fn doctor_summary_v2_document() -> Result<Value> {
    document(DOCTOR_SUMMARY_V2)
}

pub fn capabilities_document() -> Result<Value> {
    document(CAPABILITIES)
}
pub fn doctor_document() -> Result<Value> {
    document(DOCTOR)
}
pub fn doctor_summary_document() -> Result<Value> {
    document(DOCTOR_SUMMARY)
}

fn document(source: &str) -> Result<Value> {
    let schema = serde_json::from_str(source)?;
    jsonschema::draft202012::new(&schema)?;
    Ok(schema)
}

pub fn validate_capabilities(value: &Value) -> Result<()> {
    validate(CAPABILITIES, value)
}
pub fn validate_doctor(value: &Value) -> Result<()> {
    validate(
        if value["schema_version"] == 2 {
            DOCTOR_V2
        } else {
            DOCTOR
        },
        value,
    )
}
pub fn validate_doctor_summary(value: &Value) -> Result<()> {
    validate(
        if value["schema_version"] == 2 {
            DOCTOR_SUMMARY_V2
        } else {
            DOCTOR_SUMMARY
        },
        value,
    )
}

fn validate(source: &str, value: &Value) -> Result<()> {
    let schema = serde_json::from_str(source)?;
    let validator = jsonschema::draft202012::new(&schema)?;
    let errors: Vec<_> = validator
        .iter_errors(value)
        .take(8)
        .map(|error| error.to_string())
        .collect();
    ensure!(
        errors.is_empty(),
        "Preflight output violates schema: {}",
        errors.join("; ")
    );
    Ok(())
}
