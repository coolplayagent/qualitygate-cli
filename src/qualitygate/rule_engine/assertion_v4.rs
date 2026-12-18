//! Bounded version-four evaluation over complete, typed named collections.
use super::expression_walk::{self, Language};
pub use super::operators_v4_facts::{Collection, Record};
use super::scalar_collections::{self, Atom};
pub use super::scalar_collections::{MissingItem, MissingItems};
use crate::domain::{Range, operator::*};
use crate::rule_catalog::expression_node::Expression;
use crate::rule_catalog::operator_v4::Expr;
use crate::rule_catalog::operator_v4::Scalar;
use crate::tool_evidence::decimal::Decimal as ExactDecimal;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::collections::BTreeMap;

pub type Outcome = scalar_collections::Outcome<Location>;
pub type Observation = scalar_collections::Observation<Location>;

#[derive(Debug, Serialize)]
pub struct Location {
    pub source: String,
    pub entity_index: usize,
    pub file: Option<String>,
    pub file_truncated: bool,
    pub range: Option<Range>,
    pub related: Vec<crate::tool_evidence::contracts::Location>,
}

struct Fact<'a> {
    record: &'a Record,
    source: &'a str,
    index: usize,
}

pub fn evaluate_with_budget(
    expression: &Expr,
    collections: &BTreeMap<String, Collection>,
    expired: &dyn Fn() -> bool,
) -> Result<Outcome> {
    ensure!(
        collections.contains_key("entities"),
        "Missing primary entity collection"
    );
    ensure!(
        collections["entities"].source_type == crate::rule_catalog::operator_v4::SourceType::Syntax,
        "Primary entities require syntax records"
    );
    let sources = collections
        .iter()
        .filter(|(name, _)| *name != "entities")
        .map(|(name, collection)| (name, &collection.source_type));
    let checked = expression.validate_fields(sources, |_, _| Ok(()))?;
    evaluate_checked(expression, &checked, collections, expired)
}

/// The project loader supplies a checked expression. Collection records and
/// source completeness must still be checked for this invocation.
pub fn evaluate_checked(
    expression: &Expr,
    checked: &crate::rule_catalog::operator_v4::Validated,
    collections: &BTreeMap<String, Collection>,
    expired: &dyn Fn() -> bool,
) -> Result<Outcome> {
    let mut facts = Vec::new();
    let mut sources = BTreeMap::new();
    let mut bytes = 0usize;
    for (name, collection) in collections {
        ensure!(collection.complete, "Source {name} is incomplete");
        let start = facts.len();
        for (index, record) in collection.records.iter().enumerate() {
            ensure!(!expired(), "Expression exceeded its 30-second deadline");
            record.validate(&collection.source_type, checked.required_fields.get(name))?;
            bytes = bytes.saturating_add(record.bytes());
            ensure!(
                bytes <= MAX_FACT_BYTES && facts.len() < MAX_ENTITIES,
                "Expression sources exceed 50000 entities or 32 MiB facts"
            );
            facts.push(Fact {
                record,
                source: name,
                index,
            });
        }
        sources.insert(name.as_str(), start..facts.len());
    }
    expression_walk::evaluate::<V4>(expression, facts, sources, &checked.patterns, expired)
}

struct V4;
impl<'a> Language<'a> for V4 {
    type Expr = Expr;
    type Number = ExactDecimal;
    type Scalar = Scalar;
    type Field = crate::rule_catalog::operator_v4::Field;
    type Fact = Fact<'a>;
    type Location = Location;

    #[inline]
    fn field(fact: &Fact<'a>, name: Self::Field) -> Result<Atom<'a, Self::Number>> {
        use crate::rule_catalog::operator_v4::Field;
        let value = fact
            .record
            .fields
            .get(&name)
            .with_context(|| format!("Required typed field unavailable: {name:?}"))?;
        let atom = expression_walk::atom(Expr::literal(value));
        if matches!(name, Field::Path | Field::LeftPath | Field::RightPath) {
            atom.path()
        } else {
            Ok(atom)
        }
    }

    fn location(fact: &Fact<'a>) -> Location {
        let first = fact.record.locations.first();
        let path = first.map(|location| location.file.as_str()).or_else(|| {
            match fact
                .record
                .fields
                .get(&crate::rule_catalog::operator_v4::Field::Path)
            {
                Some(Scalar::String(path)) => Some(path.as_str()),
                _ => None,
            }
        });
        Location {
            source: fact.source.into(),
            entity_index: fact.index,
            file: path.map(|path| path.chars().take(1024).collect()),
            file_truncated: path.is_some_and(|path| path.chars().nth(1024).is_some()),
            range: first.map(|location| Range {
                start_line: location.start_line,
                end_line: location.end_line,
            }),
            related: fact
                .record
                .locations
                .iter()
                .take(2)
                .map(|location| crate::tool_evidence::contracts::Location {
                    file: location.file.chars().take(1024).collect(),
                    symbol: location.symbol.chars().take(1024).collect(),
                    start_line: location.start_line,
                    end_line: location.end_line,
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_bindings_keep_both_origins_and_an_injected_deadline_stops_the_walk() {
        use std::cell::Cell;
        let expression: Expr = serde_json::from_value(serde_json::json!({
            "op":"all","input":{"op":"entities"},"as":"outer",
            "predicate":{"op":"any","input":{"op":"entities"},"as":"inner",
                "predicate":{"op":"compare","relation":"eq",
                    "left":{"op":"field","name":"path","of":{"op":"var","name":"outer"}},
                    "right":{"op":"field","name":"path"}
                }
            }
        }))
        .unwrap();
        let inputs = BTreeMap::from([(
            "entities".into(),
            Collection {
                complete: true,
                records: ["甲.rs", "乙.rs"]
                    .map(|path| Record::syntax(path, "", Some(path), None))
                    .into(),
                source_type: crate::rule_catalog::operator_v4::SourceType::Syntax,
            },
        )]);
        let calls = Cell::new(0);
        let run = |until| {
            calls.set(0);
            evaluate_with_budget(&expression, &inputs, &|| {
                calls.set(calls.get() + 1);
                calls.get() >= until
            })
        };
        let outcome = run(usize::MAX).unwrap();
        assert!(outcome.passed);
        assert_eq!(outcome.false_observations.len(), 2);
        for (outer, observation) in outcome.false_observations.iter().enumerate() {
            assert_eq!(
                observation.expression_path,
                "/assertion/predicate/predicate"
            );
            assert_eq!(observation.bindings["outer"].entity_index, outer);
            assert_eq!(observation.bindings["inner"].entity_index, 1 - outer);
            assert_eq!(
                observation.current.as_ref().unwrap().entity_index,
                1 - outer
            );
        }
        let halfway = calls.get() / 2;
        assert!(halfway > 2);
        assert!(run(halfway).unwrap_err().to_string().contains("deadline"));
        assert_eq!(
            serde_json::to_value(run(usize::MAX).unwrap()).unwrap(),
            serde_json::to_value(outcome).unwrap()
        );
    }

    #[test]
    fn complete_empty_collection_is_evaluable_but_missing_and_expired_inputs_block() {
        let mut inputs = BTreeMap::new();
        let expr = Expr::Bool { value: false };
        assert!(evaluate_with_budget(&expr, &inputs, &|| false).is_err());
        inputs.insert(
            "entities".into(),
            Collection {
                complete: true,
                records: vec![],
                source_type: crate::rule_catalog::operator_v4::SourceType::Syntax,
            },
        );
        let outcome = evaluate_with_budget(&expr, &inputs, &|| false).unwrap();
        assert!(!outcome.passed);
        assert_eq!(outcome.entities, 0);
        assert!(
            evaluate_with_budget(&expr, &inputs, &|| true)
                .unwrap_err()
                .to_string()
                .contains("deadline")
        );
        inputs.get_mut("entities").unwrap().complete = false;
        assert!(evaluate_with_budget(&expr, &inputs, &|| false).is_err());
    }
}
