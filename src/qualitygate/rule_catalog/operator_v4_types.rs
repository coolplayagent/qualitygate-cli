//! Closed source and scalar types for version-four tool-fact expressions.
use super::rule_validation::{At, SemanticError};
use crate::tool_evidence::contracts::{MetricDefinition, Scope, clone_floor_covers};
use crate::tool_evidence::decimal::Decimal;
use serde::{Deserialize, Serialize};

pub use crate::tool_evidence::contracts::FactSchema;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dimension {
    pub schema: FactSchema,
    pub unit: String,
    pub measurement: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactSource {
    pub producer: String,
    pub schema: FactSchema,
    pub schema_version: u32,
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configuration: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metric: Option<String>,
    pub unit: String,
    pub measurement: String,
    #[serde(default = "minimum_lines")]
    pub minimum_lines: u32,
    #[serde(default)]
    pub minimum_nodes: u32,
    #[serde(default = "zero")]
    pub similarity_floor: Decimal,
}
fn minimum_lines() -> u32 {
    1
}
fn zero() -> Decimal {
    Decimal::from_i64(0)
}
fn valid_identity(value: &str) -> bool {
    value.len() <= 1024 && !value.trim().is_empty() && !value.chars().any(char::is_control)
}

impl FactSource {
    pub fn validate(&self) -> Result<(), String> {
        self.validate_fields().map_err(|error| error.message)
    }

    pub fn validate_fields(&self) -> Result<(), SemanticError> {
        if self.schema_version != 1 {
            return Err("Unsupported tool fact schema version").at("schema_version");
        }
        for (field, value) in [
            ("producer", Some(&self.producer)),
            ("project", Some(&self.project)),
            ("unit", Some(&self.unit)),
            ("measurement", Some(&self.measurement)),
            ("target", self.target.as_ref()),
            ("configuration", self.configuration.as_ref()),
            ("metric", self.metric.as_ref()),
        ] {
            if value.is_some_and(|value| !valid_identity(value)) {
                return Err("Fact source identity requires 1..1024 non-control UTF-8 bytes")
                    .at(field);
            }
        }
        if self.configuration.is_some() && self.target.is_none() {
            return Err("Fact source configuration requires an explicit target")
                .at("configuration");
        }
        if (self.schema == FactSchema::FunctionMetric) != self.metric.is_some() {
            let field = if self.metric.is_some() {
                "metric"
            } else {
                "schema"
            };
            return Err("Metric sources require a metric selector; clone sources forbid it")
                .at(field);
        }
        if self.schema == FactSchema::ClonePair && self.unit != "ratio" {
            return Err("Clone similarity requires ratio units").at("unit");
        }
        self.similarity_floor
            .validate()
            .map_err(|error| error.to_string())
            .at("similarity_floor")?;
        if self.minimum_lines == 0 {
            return Err("Invalid clone source selection bounds").at("minimum_lines");
        }
        if self.similarity_floor < zero() || self.similarity_floor > Decimal::from_i64(1) {
            return Err("Invalid clone source selection bounds").at("similarity_floor");
        }
        if self.schema == FactSchema::FunctionMetric {
            for (field, changed) in [
                ("minimum_lines", self.minimum_lines != 1),
                ("minimum_nodes", self.minimum_nodes != 0),
                ("similarity_floor", self.similarity_floor != zero()),
            ] {
                if changed {
                    return Err("Metric sources cannot declare clone selection bounds").at(field);
                }
            }
        }
        Ok(())
    }
    /// Apply the same selection contract to a producer declaration and its captured facts.
    pub fn matches_scope(&self, schema: FactSchema, scope: &Scope) -> bool {
        self.schema == schema
            && self.project == scope.project
            && self.target == scope.target
            && self.configuration == scope.configuration
    }

    pub fn matches_metric(&self, definition: &MetricDefinition) -> bool {
        self.metric.as_ref() == Some(&definition.metric)
            && self.unit == definition.unit
            && self.measurement == definition.measurement
    }

    pub fn clone_bounds_covered_by(
        &self,
        minimum_lines: u32,
        minimum_nodes: u32,
        similarity_floor: &Decimal,
    ) -> anyhow::Result<bool> {
        Ok(self.minimum_lines >= minimum_lines
            && self.minimum_nodes >= minimum_nodes
            && clone_floor_covers(&self.measurement, similarity_floor, &self.similarity_floor)?)
    }

    pub fn source_type(&self) -> SourceType {
        let dimension = Dimension {
            schema: self.schema,
            unit: self.unit.clone(),
            measurement: self.measurement.clone(),
        };
        match self.schema {
            FactSchema::FunctionMetric => SourceType::Metric(dimension),
            FactSchema::ClonePair => SourceType::ClonePair(dimension),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Name,
    Text,
    Path,
    Id,
    Project,
    Target,
    Configuration,
    Metric,
    Value,
    Unit,
    Measurement,
    LeftPath,
    RightPath,
    LeftSymbol,
    RightSymbol,
    Similarity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceType {
    Syntax,
    Metric(Dimension),
    ClonePair(Dimension),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScalarType {
    Bool,
    Number(Dimension),
    String,
}
impl SourceType {
    /// This also applies to empty collections supplied by low-level callers.
    pub fn validate(&self) -> Result<(), String> {
        let (dimension, schema) = match self {
            Self::Syntax => return Ok(()),
            Self::Metric(value) => (value, FactSchema::FunctionMetric),
            Self::ClonePair(value) => (value, FactSchema::ClonePair),
        };
        if dimension.schema != schema {
            return Err("Numeric measurement schema differs from its source".into());
        }
        if !valid_identity(&dimension.unit) || !valid_identity(&dimension.measurement) {
            return Err("Invalid numeric measurement identity".into());
        }
        Ok(())
    }

    pub fn field(&self, field: Field) -> Result<ScalarType, String> {
        use Field::*;
        let result = match (self, field) {
            (Self::Syntax, Name | Text | Path) => ScalarType::String,
            (Self::Metric(dimension), Value) | (Self::ClonePair(dimension), Similarity) => {
                ScalarType::Number(dimension.clone())
            }
            (
                Self::Metric(_),
                Id | Project | Target | Configuration | Name | Path | Metric | Unit | Measurement,
            )
            | (
                Self::ClonePair(_),
                Id | Project | Target | Configuration | LeftPath | RightPath | LeftSymbol
                | RightSymbol | Unit | Measurement,
            ) => ScalarType::String,
            _ => return Err(format!("Field {field:?} is unavailable for {self:?}")),
        };
        Ok(result)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Scalar {
    Bool(bool),
    Number(i64),
    Decimal(Decimal),
    String(String),
}
