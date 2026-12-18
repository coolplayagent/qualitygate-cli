//! Serializable catalog definitions shared by discovery, planning and replay.

use crate::config::{CustomRule, RuleSetting, StandardReference};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Builtin {
    pub id: String,
    pub version: u32,
    pub description: String,
    /// Absent only in historical frozen catalogs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<String>,
    pub implementation: String,
    #[serde(default)]
    pub language: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language_scope: Option<crate::domain::rule_parameters::LanguageScope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<crate::domain::rule_guidance::Diagnostic>,
    pub requires_capabilities: Vec<String>,
    pub defaults: RuleSetting,
    #[serde(default)]
    pub standard_refs: Vec<StandardReference>,
    #[serde(default)]
    pub lifecycle_inputs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub origin: String,
    pub package: String,
    pub builtin: Option<Builtin>,
    pub custom: Option<CustomRule>,
}

impl Entry {
    pub(crate) fn project(origin: String, rule: CustomRule) -> Self {
        Self {
            origin,
            package: "custom".into(),
            builtin: None,
            custom: Some(rule),
        }
    }

    // Raw catalogs can also come from a historical package or a library caller.
    // Reject ambiguous or missing declarations before accessing their defaults.
    pub(crate) fn check_identity(&self, id: &str) -> Result<()> {
        match (&self.builtin, &self.custom) {
            (Some(builtin), None) if builtin.id == id => Ok(()),
            (None, Some(rule)) if rule.id == id => Ok(()),
            _ => bail!("Inconsistent rule definition for catalog entry: {id}"),
        }
    }

    pub fn defaults(&self) -> RuleSetting {
        if let Some(builtin) = &self.builtin {
            builtin.defaults.clone()
        } else {
            let rule = self
                .custom
                .as_ref()
                .expect("catalog entry has a definition");
            RuleSetting {
                required: rule.required,
                severity: rule.severity,
                source: Some(rule.source.clone()),
                ..RuleSetting::default()
            }
        }
    }

    pub fn version(&self) -> u32 {
        self.builtin
            .as_ref()
            .map(|rule| rule.version)
            .or_else(|| self.custom.as_ref().map(|rule| rule.version))
            .expect("catalog entry has a definition")
    }
}
