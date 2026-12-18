//! Timed adapter entry point for V4 assertions over captured collections.

pub use super::assertion_v4::{
    Collection, Location, MissingItem, MissingItems, Observation, Outcome, Record,
};
use crate::{domain::operator::MAX_SECONDS, rule_catalog::operator_v4::Expr};
use anyhow::Result;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

pub fn evaluate(expression: &Expr, collections: &BTreeMap<String, Collection>) -> Result<Outcome> {
    evaluate_since(expression, collections, Instant::now())
}

fn evaluate_since(
    expression: &Expr,
    collections: &BTreeMap<String, Collection>,
    started: Instant,
) -> Result<Outcome> {
    let deadline = started + Duration::from_secs(MAX_SECONDS);
    super::assertion_v4::evaluate_with_budget(expression, collections, &|| {
        Instant::now() >= deadline
    })
}

pub(crate) fn evaluate_checked(
    expression: &Expr,
    checked: &crate::rule_catalog::operator_v4::Validated,
    collections: &BTreeMap<String, Collection>,
    preparation: Duration,
) -> Result<Outcome> {
    let deadline = Instant::now() + Duration::from_secs(MAX_SECONDS).saturating_sub(preparation);
    super::assertion_v4::evaluate_checked(expression, checked, collections, &|| {
        Instant::now() >= deadline
    })
}

#[cfg(test)]
#[path = "operators_v4_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "operators_v4_regression_tests.rs"]
mod regression_tests;
