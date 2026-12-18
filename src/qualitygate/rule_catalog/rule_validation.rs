//! Serializable rule-authoring outcomes, with invalid inputs distinct from I/O gaps.

use crate::domain::Decision;
use serde::{Deserialize, Serialize};

/// Points at the offending input in a versioned rule. Segments are added
/// only on failure and are schema keys, validated identifiers or bounded indices.
#[derive(Debug)]
pub struct SemanticError {
    pub instance_path: String,
    pub message: String,
}

impl SemanticError {
    pub fn new(instance_path: impl Into<String>, message: impl ToString) -> Self {
        Self {
            instance_path: instance_path.into(),
            message: message.to_string(),
        }
    }

    pub fn issue(&self) -> RuleIssue {
        let mut issue = RuleIssue::new("semantic", &self.message);
        issue.instance_path = self.instance_path.chars().take(512).collect();
        issue
    }
}

impl std::fmt::Display for SemanticError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SemanticError {}

impl From<String> for SemanticError {
    fn from(message: String) -> Self {
        Self {
            instance_path: String::new(),
            message,
        }
    }
}

impl From<&str> for SemanticError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

pub(crate) trait At<T> {
    fn at(self, segment: impl std::fmt::Display) -> Result<T, SemanticError>;
}

impl<T, E: Into<SemanticError>> At<T> for Result<T, E> {
    fn at(self, segment: impl std::fmt::Display) -> Result<T, SemanticError> {
        self.map_err(|error| {
            let mut error = error.into();
            error.instance_path = format!("/{segment}{}", error.instance_path);
            error
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleIssue {
    pub stage: String,
    pub instance_path: String,
    pub schema_path: Option<String>,
    pub message: String,
}

impl RuleIssue {
    pub fn new(stage: &str, message: impl AsRef<str>) -> Self {
        Self {
            stage: stage.into(),
            instance_path: String::new(),
            schema_path: None,
            message: message.as_ref().chars().take(1024).collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleFileValidation {
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_digest: Option<String>,
    pub rule_id: Option<String>,
    pub valid: bool,
    pub issues: Vec<RuleIssue>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RuleValidationReport {
    pub schema_version: u32,
    pub schema_id: String,
    pub schema_digest: String,
    pub complete: bool,
    pub decision: Decision,
    pub files: Vec<RuleFileValidation>,
    pub issues: Vec<RuleIssue>,
    pub review_trust: String,
}
