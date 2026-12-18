//! Version 3 typed lambdas. Lexical variables and explicit, finite fact sources.
use super::expression_node::{
    Expression, Literal, Logic, Node, Predicate, Replacement, SetOperation,
};
use super::expression_types::{self, Kind, Numeric, Sources, Types};
use super::operator::{self, ExpressionBudget, source_map};
pub use super::operator::{MAX_SOURCES, identifier};
use super::rule_validation::{At, SemanticError};
use crate::rule_catalog::operator::Field;
use crate::rule_catalog::operator::Relation;
use crate::rule_catalog::operator::Scalar;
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
    Subset {
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Difference {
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
    pub path_sources: BTreeSet<String>,
}

impl Expr {
    /// Convert the bounded V2 subset, retaining the original wire shapes.
    pub fn legacy(&self) -> Result<operator::Expr, String> {
        operator::Expr::try_from(self).map_err(|error| error.message)
    }
    pub fn validate(&self, sources: &BTreeSet<String>) -> Result<Validated, String> {
        self.validate_fields(sources, |_, _| Ok(()))
            .map_err(|err| err.message)
    }

    /// Check the static field availability of a declaration, even on empty inputs.
    pub fn validate_fields<'s>(
        &self,
        sources: impl IntoIterator<Item = &'s String>,
        available: impl Fn(&str, Field) -> Result<(), String>,
    ) -> Result<Validated, SemanticError> {
        let sources = source_map(sources.into_iter().map(|name| (name, &())))?;
        expression_types::validate(self, &sources, available)
    }
}

/// Convert only V2 syntax. Check bounds before descent, vector allocation and
/// string copies, including when a caller built the model without a parser.
impl TryFrom<&Expr> for operator::Expr {
    type Error = SemanticError;

    fn try_from(expr: &Expr) -> Result<Self, Self::Error> {
        lower_v2(expr, 0, &mut ExpressionBudget::default()).at("expression")
    }
}

fn lower_v2(
    expr: &Expr,
    depth: usize,
    budget: &mut ExpressionBudget,
) -> Result<operator::Expr, SemanticError> {
    use operator::Expr as V2;
    budget.visit(depth)?;
    let mut child = |item: &Expr| lower_v2(item, depth + 1, budget).map(Box::new);
    let unsupported =
        |name: &str| Err(format!("unknown variant `{name}` in project-rule v2")).at("op");
    Ok(match expr {
        Expr::Bool { value } => V2::Bool { value: *value },
        Expr::Number { value } => V2::Number { value: *value },
        Expr::String { value } => {
            operator::literal(value).at("value")?;
            V2::String {
                value: value.clone(),
            }
        }
        Expr::Field { name, of } => {
            if of.is_some() {
                return Err("unknown field `of` in project-rule v2").at("of");
            }
            V2::Field { name: *name }
        }
        Expr::Entities => V2::Entities,
        Expr::And { args } | Expr::Or { args } => {
            operator::check_logic(args.len()).at("args")?;
            let args = args
                .iter()
                .enumerate()
                .map(|(i, arg)| lower_v2(arg, depth + 1, budget).at(format_args!("args/{i}")))
                .collect::<Result<_, _>>()?;
            if matches!(expr, Expr::And { .. }) {
                V2::And { args }
            } else {
                V2::Or { args }
            }
        }
        Expr::Not { arg } => V2::Not {
            arg: child(arg).at("arg")?,
        },
        Expr::All {
            input,
            binding,
            predicate,
        }
        | Expr::Any {
            input,
            binding,
            predicate,
        }
        | Expr::Filter {
            input,
            binding,
            predicate,
        } => {
            if binding.is_some() {
                return Err("unknown field `as` in project-rule v2").at("as");
            }
            let input = child(input).at("input")?;
            let predicate = child(predicate).at("predicate")?;
            match expr {
                Expr::All { .. } => V2::All { input, predicate },
                Expr::Any { .. } => V2::Any { input, predicate },
                _ => V2::Filter { input, predicate },
            }
        }
        Expr::Count { input } => V2::Count {
            input: child(input).at("input")?,
        },
        Expr::Compare {
            left,
            relation,
            right,
        } => V2::Compare {
            left: child(left).at("left")?,
            relation: *relation,
            right: child(right).at("right")?,
        },
        Expr::In { value, set } => {
            let value = child(value).at("value")?;
            operator::check_membership(set.len()).at("set")?;
            for (i, item) in set.iter().enumerate() {
                if let Scalar::String(s) = item {
                    operator::literal(s).at(format_args!("set/{i}/value"))?;
                }
            }
            V2::In {
                value,
                set: set.clone(),
            }
        }
        Expr::Matches { value, pattern } => {
            let value = child(value).at("value")?;
            operator::check_pattern_length(pattern).at("pattern")?;
            V2::Matches {
                value,
                pattern: pattern.clone(),
            }
        }
        Expr::Source { .. } => return unsupported("source"),
        Expr::Var { .. } => return unsupported("var"),
        Expr::Map { .. } => return unsupported("map"),
        Expr::Distinct { .. } => return unsupported("distinct"),
        Expr::Contains { .. } => return unsupported("contains"),
        Expr::Subset { .. } => return unsupported("subset"),
        Expr::Difference { .. } => return unsupported("difference"),
        Expr::Concat { .. } => return unsupported("concat"),
        Expr::Replace { .. } => return unsupported("replace"),
        Expr::ReplacePrefix { .. } => return unsupported("replace_prefix"),
        Expr::ReplaceSuffix { .. } => return unsupported("replace_suffix"),
    })
}

impl Types for Expr {
    type SourceDescriptor = ();
    type Checked = Validated;
    const COUNT: Numeric = Numeric::Integer;

    fn number(_: &i64) -> Result<Numeric, SemanticError> {
        Ok(Numeric::Integer)
    }
    fn ordered(operand: &Kind) -> Result<(), SemanticError> {
        operand.expect(&Kind::Number(Numeric::Integer))
    }
    fn field(
        _: &Sources<'_, Self::SourceDescriptor>,
        checked: &mut Validated,
        source: &str,
        field: Field,
    ) -> Result<Kind, SemanticError> {
        if matches!(field, Field::Path) {
            checked.path_sources.insert(source.into());
        }
        Ok(Kind::String)
    }
    fn patterns(checked: &mut Validated) -> &mut BTreeMap<String, Regex> {
        &mut checked.patterns
    }
}

impl Expression for Expr {
    type Field = Field;
    type Number = i64;
    type Scalar = Scalar;
    const ROOT: &'static str = "expression";
    fn integer(value: i64) -> i64 {
        value
    }
    fn literal(item: &Scalar) -> Literal<'_, i64> {
        match item {
            Scalar::Bool(v) => Literal::Bool(*v),
            Scalar::Number(v) => Literal::Number(Cow::Owned(Self::integer(*v))),
            Scalar::String(v) => Literal::Text(v),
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
#[path = "operator_v3_tests.rs"]
mod tests;
