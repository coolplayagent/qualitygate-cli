//! Borrow one node from a versioned expression. Type checking and execution
//! use the same child roles. No second tree or per-node input copy is needed.

use super::operator::Relation;
use std::borrow::Cow;

pub trait Expression: Sized {
    type Field: Copy;
    type Scalar;
    type Number: Clone + Ord;
    const ROOT: &'static str;

    /// Each implementation maps one enum variant to its operands. Inline that
    /// projection so callers can dispatch without materializing a second enum.
    fn node(&self) -> Node<'_, Self>;
    fn literal(value: &Self::Scalar) -> Literal<'_, Self::Number>;
    fn integer(n: i64) -> Self::Number;
}

pub enum Literal<'a, N: Clone> {
    Bool(bool),
    Number(Cow<'a, N>),
    Text(&'a str),
}

pub enum Logic {
    And,
    Or,
}
pub enum Predicate {
    All,
    Any,
    Filter,
}
pub enum Replacement {
    All,
    Prefix,
    Suffix,
}
pub enum SetOperation {
    Subset,
    Difference,
}

pub enum Node<'a, E: Expression> {
    Literal(Literal<'a, E::Number>),
    Entities,
    Source(&'a str),
    Variable(&'a str),
    Field(E::Field, Option<&'a E>),
    Logic(Logic, &'a [E]),
    Not(&'a E),
    Predicate {
        op: Predicate,
        input: &'a E,
        binding: Option<&'a str>,
        predicate: &'a E,
    },
    Map {
        input: &'a E,
        binding: &'a str,
        body: &'a E,
    },
    Count(&'a E),
    Distinct(&'a E),
    Contains {
        input: &'a E,
        value: &'a E,
    },
    Set(SetOperation, &'a E, &'a E),
    Compare(&'a E, Relation, &'a E),
    In(&'a E, &'a [E::Scalar]),
    Matches(&'a E, &'a str),
    Concat(&'a [E]),
    Replace {
        mode: Replacement,
        value: &'a E,
        from: &'a str,
        to: &'a str,
    },
}
