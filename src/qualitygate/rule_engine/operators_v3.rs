//! Bounded lexical evaluation over complete, snapshot-owned named collections.
use super::expression_walk::{self, Language};
use super::scalar_collections::{self, Atom, Text};
pub use super::scalar_collections::{MissingItem, MissingItems};
use crate::domain::{Range, operator::*, operator_v3::Expr};
use crate::rule_engine::operators_v2::Entity;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

pub struct Collection<'a> {
    pub entities: Vec<Entity<'a>>,
    pub complete: bool,
}
pub type Outcome = scalar_collections::Outcome<Location>;
pub type Observation = scalar_collections::Observation<Location>;

#[derive(Debug, Serialize)]
pub struct Location {
    pub source: String,
    pub entity_index: usize,
    pub file: Option<String>,
    pub file_truncated: bool,
    pub range: Option<Range>,
}

struct Fact<'a> {
    entity: &'a Entity<'a>,
    source: &'a str,
    index: usize,
}

pub fn evaluate(
    expression: &Expr,
    collections: &BTreeMap<String, Collection<'_>>,
) -> Result<Outcome> {
    evaluate_since(expression, collections, Instant::now())
}
fn evaluate_since(
    expression: &Expr,
    collections: &BTreeMap<String, Collection<'_>>,
    started: Instant,
) -> Result<Outcome> {
    ensure!(
        collections.contains_key("entities"),
        "Missing primary entity collection"
    );
    let names = collections.keys().filter(|name| *name != "entities");
    let checked = expression.validate_fields(names, |_, _| Ok(()))?;
    evaluate_checked(expression, &checked, collections, started.elapsed())
}

pub(crate) fn evaluate_checked(
    expression: &Expr,
    checked: &crate::domain::operator_v3::Validated,
    collections: &BTreeMap<String, Collection<'_>>,
    preparation: Duration,
) -> Result<Outcome> {
    let deadline = Instant::now() + Duration::from_secs(MAX_SECONDS).saturating_sub(preparation);
    let expired = || Instant::now() >= deadline;
    let mut facts = Vec::new();
    let mut sources = BTreeMap::new();
    let mut bytes = 0usize;
    for (name, collection) in collections {
        ensure!(collection.complete, "Source {name} is incomplete");
        let start = facts.len();
        for (index, entity) in collection.entities.iter().enumerate() {
            ensure!(!expired(), "Expression exceeded its 30-second deadline");
            ensure!(
                !checked.path_sources.contains(name) || entity.path.is_some(),
                "Required path fact unavailable in source {name}"
            );
            bytes = bytes
                .saturating_add(entity.name.len())
                .saturating_add(entity.text.len())
                .saturating_add(entity.path.map_or(0, str::len));
            ensure!(
                bytes <= MAX_FACT_BYTES && facts.len() < MAX_ENTITIES,
                "Expression sources exceed 50000 entities or 32 MiB facts"
            );
            facts.push(Fact {
                entity,
                source: name,
                index,
            });
        }
        sources.insert(name.as_str(), start..facts.len());
    }
    expression_walk::evaluate::<V3>(expression, facts, sources, &checked.patterns, &expired)
}

struct V3;
impl<'a> Language<'a> for V3 {
    type Expr = Expr;
    type Number = i64;
    type Scalar = Scalar;
    type Field = crate::domain::operator::Field;
    type Fact = Fact<'a>;
    type Location = Location;

    #[inline]
    fn field(fact: &Fact<'a>, name: Self::Field) -> Result<Atom<'a, Self::Number>> {
        use crate::domain::operator::Field;
        let entity = fact.entity;
        Ok(Atom::Text(match name {
            Field::Name => Text::Input(entity.name),
            Field::Text => Text::Input(entity.text),
            Field::Path => Text::Path(entity.path.context("Missing path fact")?),
        }))
    }

    fn location(fact: &Fact<'a>) -> Location {
        let file = fact.entity.path.map(|p| p.chars().take(1024).collect());
        Location {
            source: fact.source.into(),
            entity_index: fact.index,
            file,
            file_truncated: fact
                .entity
                .path
                .is_some_and(|p| p.chars().nth(1024).is_some()),
            range: fact.entity.range.cloned(),
        }
    }
}

#[cfg(test)]
#[path = "operators_v3_tests.rs"]
mod tests;
