//! Named sources reuse the existing selector adapters without top-level path clipping.
use super::{Inputs, Subject, triggered_entities};
use crate::rule_engine::operators_v3::{self, Collection, Outcome};
use anyhow::{Context, Result};
use std::collections::BTreeMap;

pub(super) fn evaluate(
    inputs: &mut Inputs<'_>,
    primary: &[Subject],
    checked: &crate::rule_catalog::operator_v3::Validated,
    preparation: std::time::Duration,
) -> Result<Outcome> {
    let rule = inputs.declaration.definition();
    let expression = rule.expression.as_ref().context("Missing V3 expression")?;
    let sources = &rule.sources;
    // V3 entities borrow the selected text for the lifetime of the evaluator.
    let mut owned = Vec::with_capacity(sources.len());
    for name in sources.keys() {
        owned.push((name, inputs.named(name)?));
    }
    let mut collections = BTreeMap::from([("entities".into(), collection(primary))]);
    for (name, subjects) in &owned {
        collections.insert((*name).clone(), collection(subjects));
    }
    inputs.budget.check()?;
    operators_v3::evaluate_checked(expression, checked, &collections, preparation)
}

fn collection(subjects: &[Subject]) -> Collection<'_> {
    Collection {
        complete: true,
        entities: triggered_entities(subjects),
    }
}
