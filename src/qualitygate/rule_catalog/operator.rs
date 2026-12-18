//! Typed, finite expression contracts. No user code, dynamic field access or I/O.
#[cfg(test)]
#[path = "operator_tests.rs"]
mod tests;
use super::rule_validation::{At, SemanticError};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_NODES: usize = 256;
pub const MAX_DEPTH: usize = 16;
pub const MAX_ENTITIES: usize = 50_000;
pub const MAX_FACT_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_STEPS: usize = 100_000;
pub const MAX_SCAN_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_SECONDS: u64 = 30;
pub const MAX_SOURCES: usize = 16;

#[derive(Default)]
pub(crate) struct ExpressionBudget {
    nodes: usize,
}

impl ExpressionBudget {
    pub(crate) fn visit(&mut self, depth: usize) -> Result<(), SemanticError> {
        self.nodes += 1;
        if depth > MAX_DEPTH || self.nodes > MAX_NODES {
            return Err("Expression exceeds depth 16 or 256 nodes".into());
        }
        Ok(())
    }
}

pub fn identifier(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 64
        || !name.as_bytes()[0].is_ascii_alphabetic()
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(
            "Names require 1..64 ASCII letters, digits or underscores, starting with a letter"
                .into(),
        );
    }
    Ok(())
}

/// Validate the V3/V4 namespace before adding the implicit primary collection.
pub fn validate_source_names<'a>(
    names: impl IntoIterator<Item = &'a String>,
) -> Result<(), String> {
    source_map(names.into_iter().map(|name| (name, ()))).map(drop)
}

/// Validate before retaining each name. Low-level callers need not materialize
/// a separate owned set of source names or copy measurement descriptors.
pub(crate) fn source_map<'a, T>(
    declarations: impl IntoIterator<Item = (&'a String, T)>,
) -> Result<BTreeMap<&'a str, T>, String> {
    let mut unique = BTreeMap::new();
    for (name, value) in declarations {
        if unique.len() >= MAX_SOURCES {
            return Err("Expression exceeds 16 sources".into());
        }
        identifier(name)?;
        if name == "entities" {
            return Err("Source name entities is reserved".into());
        }
        if unique.insert(name.as_str(), value).is_some() {
            return Err(format!("Repeated source name: {name}"));
        }
    }
    Ok(unique)
}

pub(crate) fn check_literal(value: &str) -> Result<(), String> {
    if value.len() <= 4096 {
        Ok(())
    } else {
        Err("Expression literal exceeds 4096 UTF-8 bytes".into())
    }
}

pub(crate) fn check_list(len: usize) -> Result<(), String> {
    if (1..=64).contains(&len) {
        Ok(())
    } else {
        Err("Expression list requires 1..64 operands".into())
    }
}

pub(crate) fn check_logic(len: usize) -> Result<(), String> {
    check_list(len).map_err(|_| "and/or require 1..64 operands".into())
}
pub(crate) fn check_membership(len: usize) -> Result<(), String> {
    check_list(len).map_err(|_| "Membership requires 1..64 scalar values".into())
}
pub(crate) fn check_pattern_length(pattern: &str) -> Result<(), String> {
    if pattern.len() > 1024 {
        return Err("Expression regex exceeds 1024 bytes".into());
    }
    Ok(())
}

pub(crate) fn check_pattern(
    patterns: &mut BTreeMap<String, Regex>,
    pattern: &str,
) -> Result<(), String> {
    check_pattern_length(pattern)?;
    if !patterns.contains_key(pattern) {
        let regex = RegexBuilder::new(pattern)
            .size_limit(65_536)
            .dfa_size_limit(262_144)
            .build()
            .map_err(|e| format!("Invalid bounded regex: {e}"))?;
        patterns.insert(pattern.to_owned(), regex);
    }
    Ok(())
}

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
    },
    Entities,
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
        predicate: Box<Expr>,
    },
    Any {
        input: Box<Expr>,
        predicate: Box<Expr>,
    },
    Filter {
        input: Box<Expr>,
        predicate: Box<Expr>,
    },
    Count {
        input: Box<Expr>,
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
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Name,
    Text,
    Path,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Scalar {
    Bool(bool),
    Number(i64),
    String(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Bool,
    Number,
    String,
    Collection,
}

#[derive(Debug)]
pub struct Validated {
    pub patterns: BTreeMap<String, Regex>,
    pub requires_path: bool,
}

impl Expr {
    pub fn validate(&self) -> Result<Validated, String> {
        self.validate_fields(|_| Ok(())).map_err(|err| err.message)
    }

    /// The declaration can rule out a field even when there are no records.
    pub fn validate_fields(
        &self,
        field: impl Fn(Field) -> Result<(), String>,
    ) -> Result<Validated, SemanticError> {
        let mut checker = Checker {
            budget: ExpressionBudget::default(),
            field: &field,
            checked: Validated {
                patterns: BTreeMap::new(),
                requires_path: false,
            },
        };
        checker
            .expect(self, 0, false, Kind::Bool)
            .at("expression")?;
        Ok(checker.checked)
    }
}

struct Checker<'a> {
    field: &'a dyn Fn(Field) -> Result<(), String>,
    budget: ExpressionBudget,
    checked: Validated,
}

impl Checker<'_> {
    fn expect(
        &mut self,
        expr: &Expr,
        depth: usize,
        bound: bool,
        expected: Kind,
    ) -> Result<(), SemanticError> {
        expect(self.kind(expr, depth, bound)?, expected)
    }

    fn kind(&mut self, expr: &Expr, depth: usize, bound: bool) -> Result<Kind, SemanticError> {
        self.budget.visit(depth)?;
        let next = depth + 1;
        match expr {
            Expr::Bool { .. } => Ok(Kind::Bool),
            Expr::Number { .. } => Ok(Kind::Number),
            Expr::String { value } => {
                literal(value).at("value")?;
                Ok(Kind::String)
            }
            Expr::Field { name } => {
                if !bound {
                    return Err("Entity fields require an all, any or filter predicate".into());
                }
                (self.field)(*name).at("name")?;
                self.checked.requires_path |= matches!(name, Field::Path);
                Ok(Kind::String)
            }
            Expr::Entities => Ok(Kind::Collection),
            Expr::And { args } | Expr::Or { args } => {
                check_logic(args.len()).at("args")?;
                for (index, arg) in args.iter().enumerate() {
                    self.expect(arg, next, bound, Kind::Bool)
                        .at(format_args!("args/{index}"))?;
                }
                Ok(Kind::Bool)
            }
            Expr::Not { arg } => {
                self.expect(arg, next, bound, Kind::Bool).at("arg")?;
                Ok(Kind::Bool)
            }
            Expr::All { input, predicate }
            | Expr::Any { input, predicate }
            | Expr::Filter { input, predicate } => {
                self.expect(input, next, bound, Kind::Collection)
                    .at("input")?;
                self.expect(predicate, next, true, Kind::Bool)
                    .at("predicate")?;
                Ok(if matches!(expr, Expr::Filter { .. }) {
                    Kind::Collection
                } else {
                    Kind::Bool
                })
            }
            Expr::Count { input } => {
                self.expect(input, next, bound, Kind::Collection)
                    .at("input")?;
                Ok(Kind::Number)
            }
            Expr::Compare {
                left,
                relation,
                right,
            } => {
                let kind = self.kind(left, next, bound).at("left")?;
                self.expect(right, next, bound, kind).at("right")?;
                if kind == Kind::Collection
                    || (!matches!(relation, Relation::Eq | Relation::Ne) && kind != Kind::Number)
                {
                    return Err("Equality requires scalars; ordering requires integers")
                        .at("relation");
                }
                Ok(Kind::Bool)
            }
            Expr::In { value, set } => {
                let kind = self.kind(value, next, bound).at("value")?;
                check_membership(set.len()).at("set")?;
                for (index, item) in set.iter().enumerate() {
                    let item_kind = match item {
                        Scalar::Bool(_) => Kind::Bool,
                        Scalar::Number(_) => Kind::Number,
                        Scalar::String(s) => {
                            literal(s).at(format_args!("set/{index}/value"))?;
                            Kind::String
                        }
                    };
                    expect(item_kind, kind).at(format_args!("set/{index}"))?;
                }
                Ok(Kind::Bool)
            }
            Expr::Matches { value, pattern } => {
                self.expect(value, next, bound, Kind::String).at("value")?;
                check_pattern(&mut self.checked.patterns, pattern).at("pattern")?;
                Ok(Kind::Bool)
            }
        }
    }
}
fn expect(actual: Kind, expected: Kind) -> Result<(), SemanticError> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!("Expression type mismatch: expected {expected:?}, got {actual:?}").into())
    }
}
pub(crate) fn literal(value: &str) -> Result<(), String> {
    check_literal(value).map_err(|_| "Expression literal exceeds 4096 bytes".into())
}
