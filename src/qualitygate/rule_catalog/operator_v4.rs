//! Version-four finite expressions over typed source and producer records.
use super::expression_node::{
    Expression, Literal, Logic, Node, Predicate, Replacement, SetOperation,
};
use super::expression_types::{self, Kind, Numeric, Sources, Types};
use super::operator::source_map;
pub use super::operator::{MAX_SOURCES, identifier};
pub use super::operator_v4_types::*;
use super::rule_validation::SemanticError;
use crate::rule_catalog::operator::Relation;
use crate::tool_evidence::decimal::Decimal;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Expr {
    Bool {
        value: bool,
    },
    Number {
        value: i64,
    },
    String {
        value: String,
    },
    Decimal {
        value: Decimal,
    },
    Field {
        name: Field,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<Box<Expr>>,
    },
    Entities,
    Source {
        name: String,
    },
    Var {
        name: String,
    },
    And {
        args: Vec<Expr>,
    },
    Or {
        args: Vec<Expr>,
    },
    Not {
        arg: Box<Expr>,
    },
    All {
        input: Box<Expr>,
        #[serde(default, rename = "as", skip_serializing_if = "Option::is_none")]
        binding: Option<String>,
        predicate: Box<Expr>,
    },
    Any {
        input: Box<Expr>,
        #[serde(default, rename = "as", skip_serializing_if = "Option::is_none")]
        binding: Option<String>,
        predicate: Box<Expr>,
    },
    Filter {
        input: Box<Expr>,
        #[serde(default, rename = "as", skip_serializing_if = "Option::is_none")]
        binding: Option<String>,
        predicate: Box<Expr>,
    },
    Map {
        input: Box<Expr>,
        #[serde(rename = "as")]
        binding: String,
        body: Box<Expr>,
    },
    Count {
        input: Box<Expr>,
    },
    Distinct {
        input: Box<Expr>,
    },
    Contains {
        input: Box<Expr>,
        value: Box<Expr>,
    },
    Difference {
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Subset {
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Compare {
        left: Box<Expr>,
        relation: Relation,
        right: Box<Expr>,
    },
    In {
        value: Box<Expr>,
        set: Vec<Scalar>,
    },
    Matches {
        value: Box<Expr>,
        pattern: String,
    },
    Concat {
        args: Vec<Expr>,
    },
    ReplacePrefix {
        value: Box<Expr>,
        from: String,
        to: String,
    },
    ReplaceSuffix {
        value: Box<Expr>,
        from: String,
        to: String,
    },
    Replace {
        value: Box<Expr>,
        from: String,
        to: String,
    },
}

#[derive(Debug, Default)]
pub struct Validated {
    pub patterns: BTreeMap<String, Regex>,
    pub required_fields: BTreeMap<String, BTreeSet<Field>>,
}

impl Expr {
    pub fn validate(&self, sources: &BTreeMap<String, SourceType>) -> Result<Validated, String> {
        self.validate_fields(sources, |_, _| Ok(()))
            .map_err(|err| err.message)
    }

    /// Check the static field availability of a declaration, even on empty inputs.
    pub fn validate_fields<'s>(
        &self,
        sources: impl IntoIterator<Item = (&'s String, &'s SourceType)>,
        available: impl Fn(&str, Field) -> Result<(), String>,
    ) -> Result<Validated, SemanticError> {
        let sources = source_map(sources)?;
        for source_type in sources.values() {
            source_type.validate()?;
        }
        expression_types::validate(self, &sources, available)
    }
}

impl Types for Expr {
    type SourceDescriptor = SourceType;
    type Checked = Validated;
    const COUNT: Numeric = Numeric::Count;

    fn number(value: &Decimal) -> Result<Numeric, SemanticError> {
        value.validate().map_err(|e| e.to_string())?;
        Ok(Numeric::Literal)
    }
    fn ordered(operand: &Kind) -> Result<(), SemanticError> {
        if matches!(operand, Kind::Number(_)) {
            Ok(())
        } else {
            Err("Ordered comparison requires numbers".into())
        }
    }
    fn field(
        sources: &Sources<'_, Self::SourceDescriptor>,
        checked: &mut Validated,
        source: &str,
        field: Field,
    ) -> Result<Kind, SemanticError> {
        let source_type = if source == "entities" {
            &SourceType::Syntax
        } else {
            sources
                .get(source)
                .copied()
                .ok_or("Undeclared typed source")?
        };
        let kind = match source_type.field(field)? {
            ScalarType::Bool => Kind::Bool,
            ScalarType::Number(dimension) => Kind::Number(Numeric::Measured(Box::new(dimension))),
            ScalarType::String => Kind::String,
        };
        checked
            .required_fields
            .entry(source.into())
            .or_default()
            .insert(field);
        Ok(kind)
    }
    fn patterns(checked: &mut Validated) -> &mut BTreeMap<String, Regex> {
        &mut checked.patterns
    }
}

impl Expression for Expr {
    type Field = Field;
    type Number = Decimal;
    type Scalar = Scalar;
    const ROOT: &'static str = "assertion";
    fn integer(value: i64) -> Decimal {
        Decimal::from_i64(value)
    }
    fn literal(item: &Scalar) -> Literal<'_, Decimal> {
        match item {
            Scalar::Bool(v) => Literal::Bool(*v),
            Scalar::Number(v) => Literal::Number(Cow::Owned(Self::integer(*v))),
            Scalar::String(v) => Literal::Text(v),
            Scalar::Decimal(v) => Literal::Number(Cow::Borrowed(v)),
        }
    }
    #[inline(always)]
    fn node(&self) -> Node<'_, Self> {
        match self {
            Self::Bool { value } => Node::Literal(Literal::Bool(*value)),
            Self::Number { value } => {
                Node::Literal(Literal::Number(Cow::Owned(Self::integer(*value))))
            }
            Self::String { value } => Node::Literal(Literal::Text(value)),
            Self::Decimal { value } => Node::Literal(Literal::Number(Cow::Borrowed(value))),
            Self::Entities => Node::Entities,
            Self::Source { name } => Node::Source(name),
            Self::Var { name } => Node::Variable(name),
            Self::Field { name, of } => Node::Field(*name, of.as_deref()),
            Self::And { args } => Node::Logic(Logic::And, args),
            Self::Or { args } => Node::Logic(Logic::Or, args),
            Self::Not { arg } => Node::Not(arg),
            Self::All {
                input,
                binding,
                predicate,
            } => Node::Predicate {
                op: Predicate::All,
                input,
                binding: binding.as_deref(),
                predicate,
            },
            Self::Any {
                input,
                binding,
                predicate,
            } => Node::Predicate {
                op: Predicate::Any,
                input,
                binding: binding.as_deref(),
                predicate,
            },
            Self::Filter {
                input,
                binding,
                predicate,
            } => Node::Predicate {
                op: Predicate::Filter,
                input,
                binding: binding.as_deref(),
                predicate,
            },
            Self::Map {
                input,
                binding,
                body,
            } => Node::Map {
                input,
                binding,
                body,
            },
            Self::Count { input } => Node::Count(input),
            Self::Distinct { input } => Node::Distinct(input),
            Self::Contains { input, value } => Node::Contains { input, value },
            Self::Subset { left, right } => Node::Set(SetOperation::Subset, left, right),
            Self::Difference { left, right } => Node::Set(SetOperation::Difference, left, right),
            Self::Compare {
                left,
                relation,
                right,
            } => Node::Compare(left, *relation, right),
            Self::In { value, set } => Node::In(value, set),
            Self::Matches { value, pattern } => Node::Matches(value, pattern),
            Self::Concat { args } => Node::Concat(args),
            Self::Replace { value, from, to } => Node::Replace {
                mode: Replacement::All,
                value,
                from,
                to,
            },
            Self::ReplacePrefix { value, from, to } => Node::Replace {
                mode: Replacement::Prefix,
                value,
                from,
                to,
            },
            Self::ReplaceSuffix { value, from, to } => Node::Replace {
                mode: Replacement::Suffix,
                value,
                from,
                to,
            },
        }
    }
}

#[cfg(test)]
#[path = "operator_v4_tests.rs"]
mod tests;
