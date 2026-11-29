//! Declarative, repository-local architecture inventory and validation diagnostics.
use crate::domain::runtime::ConfigurationError;
use serde::{Deserialize, Serialize};

pub const CHECK_ID: &str = "architecture-coverage";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub path: String,
    pub source_paths: Vec<String>,
    #[serde(default = "require_mapping")]
    pub require_mapping: bool,
}

fn require_mapping() -> bool {
    true
}

impl Settings {
    pub fn missing(&self) -> ValidationErrors {
        ValidationErrors::single(
            "architecture.model_unavailable",
            "architecture.path",
            format!(
                "Selected policy has no architecture inventory at {}",
                self.path
            ),
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    pub schema_version: u32,
    pub elements: Vec<Element>,
    #[serde(default)]
    pub interfaces: Vec<Interface>,
    #[serde(default)]
    pub edges: Vec<Edge>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Element {
    pub id: String,
    pub kind: String,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interface {
    pub id: String,
    pub direction: Direction,
    pub element: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Provided,
    Required,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub kind: String,
}

#[derive(Debug, Clone, Default)]
pub struct ValidationErrors {
    pub diagnostics: Vec<ConfigurationError>,
}

impl ValidationErrors {
    pub fn single(code: &str, field: &str, message: impl AsRef<str>) -> Self {
        let mut errors = Self::default();
        errors.push(code, field, message);
        errors
    }

    pub fn push(&mut self, code: &str, field: &str, message: impl AsRef<str>) {
        const LIMIT: usize = 100;
        let (code, field, message) = match self.diagnostics.len() {
            0..LIMIT => (code, field, message.as_ref()),
            LIMIT => (
                "architecture.diagnostics_truncated",
                "architecture",
                "Additional inventory diagnostics omitted after 100 errors",
            ),
            _ => return,
        };
        self.diagnostics.push(ConfigurationError {
            code: code.into(),
            message: message.chars().take(512).collect(),
            field: Some(field.chars().take(256).collect()),
            line: None,
            column: None,
        });
    }

    pub fn finish(self) -> Result<(), Self> {
        if self.diagnostics.is_empty() {
            Ok(())
        } else {
            Err(self)
        }
    }
}

impl std::fmt::Display for ValidationErrors {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "Invalid architecture model ({} diagnostics)",
            self.diagnostics.len()
        )?;
        if let Some(first) = self.diagnostics.first() {
            write!(formatter, ": {first}")?;
        }
        Ok(())
    }
}

impl std::error::Error for ValidationErrors {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_details_are_bounded_without_losing_failure_or_truncation() {
        assert!(ValidationErrors::default().finish().is_ok());
        let mut errors = ValidationErrors::default();
        for _ in 0..103 {
            errors.push(
                "architecture.path_escape",
                "字".repeat(300).as_str(),
                "bad".repeat(300),
            );
        }
        let errors = errors.finish().unwrap_err();
        assert_eq!(errors.diagnostics.len(), 101);
        assert_eq!(
            errors.diagnostics[0]
                .field
                .as_ref()
                .unwrap()
                .chars()
                .count(),
            256
        );
        assert_eq!(errors.diagnostics[0].message.len(), 512);
        assert_eq!(
            errors.diagnostics.last().unwrap().code,
            "architecture.diagnostics_truncated"
        );
        assert!(errors.to_string().contains("architecture.path_escape"));
    }
}
