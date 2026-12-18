//! Lexical typing for the finite V3 and V4 languages. Version-specific source
//! schemas resolve fields and numeric dimensions. No snapshot is inspected.

use super::expression_node::{Expression, Literal, Node, Predicate, SetOperation};
use super::operator::{
    ExpressionBudget, Relation, check_list, check_literal, check_pattern, identifier,
};
use super::operator_v4_types::Dimension;
use super::rule_validation::{At, SemanticError};
use regex::Regex;
use std::{collections::BTreeMap, fmt};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Numeric {
    Integer,
    Literal,
    Count,
    Measured(Box<Dimension>),
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Bool,
    Number(Numeric),
    String,
    Entity(String),
    Collection(Box<Kind>),
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool => f.write_str("Bool"),
            Self::String => f.write_str("String"),
            Self::Number(Numeric::Integer) => f.write_str("Number"),
            Self::Number(kind) => write!(f, "Number({kind:?})"),
            Self::Entity(source) => write!(f, "Entity({source:?})"),
            Self::Collection(element) => write!(f, "Collection({element})"),
        }
    }
}

type Result<T> = std::result::Result<T, SemanticError>;

impl Kind {
    fn collection(self) -> Self {
        Self::Collection(Box::new(self))
    }

    fn element(self) -> Result<Self> {
        match self {
            Self::Collection(kind) => Ok(*kind),
            _ => Err("Expected a collection".into()),
        }
    }

    fn scalar(self) -> Result<Self> {
        match self {
            Self::Bool | Self::Number(_) | Self::String => Ok(self),
            _ => Err("Expected a scalar".into()),
        }
    }

    pub(crate) fn expect(&self, expected: &Self) -> Result<()> {
        // A literal can state a threshold in the other operand's units.
        // A computed count and two different measurements stay distinct.
        let threshold = matches!(
            (self, expected),
            (Self::Number(Numeric::Literal), Self::Number(_))
                | (Self::Number(_), Self::Number(Numeric::Literal))
        );
        if self == expected || threshold {
            Ok(())
        } else {
            Err(format!("Expression type mismatch: expected {expected}, got {self}").into())
        }
    }
}

pub(crate) type Sources<'s, T> = BTreeMap<&'s str, &'s T>;

pub(crate) trait Types: Expression {
    type SourceDescriptor;
    type Checked: Default;
    const COUNT: Numeric;

    fn number(value: &Self::Number) -> Result<Numeric>;
    fn ordered(operand: &Kind) -> Result<()>;
    fn field(
        sources: &Sources<'_, Self::SourceDescriptor>,
        checked: &mut Self::Checked,
        source: &str,
        field: Self::Field,
    ) -> Result<Kind>;
    fn patterns(checked: &mut Self::Checked) -> &mut BTreeMap<String, Regex>;
}

pub(crate) fn validate<E: Types>(
    expression: &E,
    sources: &Sources<'_, E::SourceDescriptor>,
    available: impl Fn(&str, E::Field) -> std::result::Result<(), String>,
) -> Result<E::Checked> {
    let mut checker = Checker::<E> {
        sources,
        available: &available,
        checked: E::Checked::default(),
        variables: Vec::new(),
        budget: ExpressionBudget::default(),
    };
    checker
        .kind(expression, 0, None)
        .and_then(|root| root.expect(&Kind::Bool))
        .at(E::ROOT)?;
    Ok(checker.checked)
}

type Availability<'a, F> = &'a dyn Fn(&str, F) -> std::result::Result<(), String>;
struct Checker<'a, E: Types> {
    sources: &'a Sources<'a, E::SourceDescriptor>,
    available: Availability<'a, E::Field>,
    checked: E::Checked,
    variables: Vec<(&'a str, Kind)>,
    budget: ExpressionBudget,
}

impl<'a, E: Types> Checker<'a, E> {
    fn literal(value: Literal<'_, E::Number>) -> Result<Kind> {
        Ok(match value {
            Literal::Bool(_) => Kind::Bool,
            Literal::Text(text) => {
                check_literal(text)?;
                Kind::String
            }
            Literal::Number(number) => Kind::Number(E::number(&number)?),
        })
    }

    fn bound(
        &mut self,
        binding: Option<&'a str>,
        element: &Kind,
        body: &'a E,
        depth: usize,
        key: &str,
    ) -> Result<Kind> {
        if let Some(name) = binding {
            identifier(name).at("as")?;
            if self.variables.iter().any(|(key, _)| *key == name) {
                return Err(format!("Variable shadowing is forbidden: {name}")).at("as");
            }
            self.variables.push((name, element.clone()));
        }
        let result = self.kind(body, depth, Some(element)).at(key);
        if binding.is_some() {
            self.variables.pop();
        }
        result
    }
    fn kind(&mut self, expr: &'a E, depth: usize, current: Option<&Kind>) -> Result<Kind> {
        self.budget.visit(depth)?;
        let next = depth + 1;
        let mut child = |e| self.kind(e, next, current);
        let node = expr.node();
        match node {
            Node::Literal(value) => Self::literal(value).at("value"),
            Node::Entities => Ok(Kind::Entity("entities".into()).collection()),
            Node::Source(name) => {
                identifier(name).at("name")?;
                if !self.sources.contains_key(name) {
                    return Err(format!("Undeclared source: {name}")).at("name");
                }
                Ok(Kind::Entity(name.into()).collection())
            }
            Node::Variable(name) => {
                identifier(name).at("name")?;
                self.variables
                    .iter()
                    .rev()
                    .find(|(key, _)| *key == name)
                    .map(|(_, kind)| kind.clone())
                    .ok_or_else(|| format!("Unbound variable: {name}"))
                    .at("name")
            }
            Node::Field(field, of) => {
                let target = match of {
                    Some(expr) => child(expr).at("of")?,
                    None => current
                        .cloned()
                        .ok_or("Entity field requires a predicate binding")?,
                };
                let Kind::Entity(source) = target else {
                    if of.is_some() {
                        return Err("Fields require an entity").at("of");
                    }
                    return Err("Fields require an entity".into());
                };
                let kind = E::field(self.sources, &mut self.checked, &source, field).at("name")?;
                (self.available)(&source, field).at("name")?;
                Ok(kind)
            }
            Node::Logic(_, args) | Node::Concat(args) => {
                check_list(args.len()).at("args")?;
                let kind = if matches!(node, Node::Concat(_)) {
                    Kind::String
                } else {
                    Kind::Bool
                };
                for (index, arg) in args.iter().enumerate() {
                    child(arg)
                        .and_then(|value| value.expect(&kind))
                        .at(format_args!("args/{index}"))?;
                }
                Ok(kind)
            }
            Node::Not(arg) => {
                child(arg)
                    .and_then(|value| value.expect(&Kind::Bool))
                    .at("arg")?;
                Ok(Kind::Bool)
            }
            Node::Predicate {
                op,
                input,
                binding,
                predicate,
            } => {
                let element = child(input).and_then(Kind::element).at("input")?;
                let result = self.bound(binding, &element, predicate, next, "predicate")?;
                result.expect(&Kind::Bool).at("predicate")?;
                Ok(if matches!(op, Predicate::Filter) {
                    element.collection()
                } else {
                    Kind::Bool
                })
            }
            Node::Map {
                input,
                binding,
                body,
            } => {
                let element = child(input).and_then(Kind::element).at("input")?;
                let result = self.bound(Some(binding), &element, body, next, "body")?;
                Ok(result.scalar().at("body")?.collection())
            }
            Node::Count(input) => {
                child(input).and_then(Kind::element).at("input")?;
                Ok(Kind::Number(E::COUNT))
            }
            Node::Distinct(input) => {
                let element = child(input)
                    .and_then(Kind::element)
                    .and_then(Kind::scalar)
                    .at("input")?;
                Ok(element.collection())
            }
            Node::Contains { input, value } => {
                let element = child(input)
                    .and_then(Kind::element)
                    .and_then(Kind::scalar)
                    .at("input")?;
                child(value)
                    .and_then(|value| value.expect(&element))
                    .at("value")?;
                Ok(Kind::Bool)
            }
            Node::Set(op, left, right) => {
                let element = child(left)
                    .and_then(Kind::element)
                    .and_then(Kind::scalar)
                    .at("left")?;
                child(right)
                    .and_then(Kind::element)
                    .and_then(|r| r.expect(&element))
                    .at("right")?;
                Ok(match op {
                    SetOperation::Difference => element.collection(),
                    SetOperation::Subset => Kind::Bool,
                })
            }
            Node::Compare(left, relation, right) => {
                let kind = child(left).and_then(Kind::scalar).at("left")?;
                child(right)
                    .and_then(|value| value.expect(&kind))
                    .at("right")?;
                if !matches!(relation, Relation::Eq | Relation::Ne) {
                    E::ordered(&kind).at("relation")?;
                }
                Ok(Kind::Bool)
            }
            Node::In(value, set) => {
                let kind = child(value).and_then(Kind::scalar).at("value")?;
                check_list(set.len()).at("set")?;
                for (index, item) in set.iter().enumerate() {
                    let actual =
                        Self::literal(E::literal(item)).at(format_args!("set/{index}/value"))?;
                    actual.expect(&kind).at(format_args!("set/{index}"))?;
                }
                Ok(Kind::Bool)
            }
            Node::Matches(value, pattern) => {
                child(value)
                    .and_then(|value| value.expect(&Kind::String))
                    .at("value")?;
                check_pattern(E::patterns(&mut self.checked), pattern).at("pattern")?;
                Ok(Kind::Bool)
            }
            Node::Replace {
                value, from, to, ..
            } => {
                child(value)
                    .and_then(|value| value.expect(&Kind::String))
                    .at("value")?;
                check_literal(from).at("from")?;
                check_literal(to).at("to")?;
                if from.is_empty() {
                    return Err("Replacement from must be nonempty").at("from");
                }
                Ok(Kind::String)
            }
        }
    }
}
