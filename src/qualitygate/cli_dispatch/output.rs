//! Common metadata rendering and validation of decision envelopes.
use crate::{
    config,
    domain::decision_envelope::{CommandKind, DecisionEnvelope},
    interfaces::render::{self, Format},
};
use anyhow::Result;
use serde_json::Value;

#[derive(Clone, Copy)]
pub(crate) struct Output {
    pub format: Format,
    pub envelope: bool,
}

impl Output {
    pub(crate) fn render_metadata(self, value: &Value, code: u8) -> Result<(String, u8)> {
        Ok((render::metadata(value, self.format)?, code))
    }

    pub(crate) fn decision(
        self,
        kind: CommandKind,
        (value, code): (Value, u8),
    ) -> Result<(String, u8)> {
        if self.envelope {
            let envelope = DecisionEnvelope::from_metadata(kind, value, code)?;
            Ok((decision_json(&envelope)?, code))
        } else {
            self.render_metadata(&value, code)
        }
    }
}

pub(crate) fn decision_json(envelope: &DecisionEnvelope) -> Result<String> {
    let value = serde_json::to_value(envelope)?;
    config::decision_schema::validate_decision(&value)?;
    Ok(serde_json::to_string_pretty(&value)?)
}
