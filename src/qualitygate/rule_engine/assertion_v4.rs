//! Bounded version-four evaluation over complete, typed named collections.
pub use super::operators_v4_facts::{Collection, Record};
use super::scalar_collections::{self, Atom, Replacement, SetOperation, Work};
pub use super::scalar_collections::{MissingItem, MissingItems};
use crate::domain::{Range, operator::*};
use crate::rule_catalog::operator_v4::Scalar;
use crate::rule_catalog::operator_v4::{Expr, Validated};
use crate::tool_evidence::decimal::Decimal as ExactDecimal;
use anyhow::{Result, bail, ensure};
use serde::Serialize;
use std::{collections::BTreeMap, sync::Arc};

type Item = scalar_collections::Item<ExactDecimal>;
type Value = scalar_collections::Value<ExactDecimal>;

#[derive(Debug, Serialize)]
pub struct Outcome {
    pub passed: bool,
    pub operations: usize,
    pub scanned_bytes: usize,
    pub materialized_bytes: usize,
    pub entities: usize,
    pub sources: BTreeMap<String, usize>,
    pub false_observations: Vec<Observation>,
    pub omitted_observations: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing_items: Option<MissingItems<Location>>,
}
#[derive(Debug, Serialize)]
pub struct Location {
    pub source: String,
    pub entity_index: usize,
    pub file: Option<String>,
    pub file_truncated: bool,
    pub range: Option<Range>,
    pub related: Vec<crate::tool_evidence::contracts::Location>,
}
#[derive(Debug, Serialize)]
pub struct Observation {
    pub expression_path: String,
    pub current: Option<Location>,
    pub bindings: BTreeMap<String, Location>,
}
struct Fact<'a> {
    record: &'a Record,
    source: &'a str,
    index: usize,
}
struct Engine<'a> {
    facts: Vec<Fact<'a>>,
    sources: BTreeMap<String, Vec<usize>>,
    checked: Validated,
    variables: BTreeMap<String, Item>,
    work: Work<'a, Location>,
    observations: Vec<Observation>,
    omitted: usize,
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
    let checked = expression
        .validate(
            &collections
                .iter()
                .filter(|(s, _)| *s != "entities")
                .map(|(name, collection)| (name.clone(), collection.source_type.clone()))
                .collect(),
        )
        .map_err(anyhow::Error::msg)?;
    let mut facts = Vec::new();
    let mut sources = BTreeMap::new();
    let mut bytes = 0usize;
    for (name, collection) in collections {
        ensure!(collection.complete, "Source {name} is incomplete");
        let mut indices = Vec::new();
        for (index, record) in collection.records.iter().enumerate() {
            ensure!(!expired(), "Expression exceeded its 30-second deadline");
            record.validate(&collection.source_type, checked.required_fields.get(name))?;
            bytes = bytes.saturating_add(record.bytes());
            ensure!(
                bytes <= MAX_FACT_BYTES && facts.len() < MAX_ENTITIES,
                "Expression sources exceed 50000 entities or 32 MiB facts"
            );
            indices.push(facts.len());
            facts.push(Fact {
                record,
                source: name,
                index,
            });
        }
        sources.insert(name.clone(), indices);
    }
    let counts = sources
        .iter()
        .map(|(name, values)| (name.clone(), values.len()))
        .collect();
    let mut engine = Engine {
        facts,
        sources,
        checked,
        variables: BTreeMap::new(),
        work: Work::new(expired),
        observations: Vec::new(),
        omitted: 0,
    };
    let passed = engine.eval(expression, None, "/assertion")?.boolean()?;
    engine.work.deadline()?;
    Ok(Outcome {
        passed,
        operations: engine.work.operations,
        scanned_bytes: engine.work.scanned_bytes,
        materialized_bytes: engine.work.materialized_bytes,
        missing_items: engine.work.missing_items,
        entities: engine.facts.len(),
        sources: counts,
        false_observations: engine.observations,
        omitted_observations: engine.omitted,
    })
}
impl Engine<'_> {
    fn string(&mut self, text: &str, current: Option<&Item>) -> Result<Value> {
        self.work.allocate(text.len())?;
        Ok(Value::scalar(Atom::String(Arc::from(text)), current))
    }
    fn scalar(&mut self, scalar: &Scalar, current: Option<&Item>) -> Result<Value> {
        Ok(match scalar {
            Scalar::Bool(v) => Value::scalar(Atom::Bool(*v), current),
            Scalar::Number(v) => Value::scalar(Atom::Number(ExactDecimal::from_i64(*v)), current),
            Scalar::Decimal(v) => Value::scalar(Atom::Number(v.clone()), current),
            Scalar::String(v) => self.string(v, current)?,
        })
    }
    fn source(&mut self, name: &str) -> Result<Value> {
        let len = self
            .sources
            .get(name)
            .ok_or_else(|| anyhow::anyhow!("Unavailable source: {name}"))?
            .len();
        self.work.step(len)?;
        self.work
            .allocate(len.saturating_mul(std::mem::size_of::<Item>()))?;
        Ok(Value::Collection(
            self.sources[name]
                .iter()
                .map(|i| Item {
                    atom: Atom::Entity(*i),
                    origin: Some(*i),
                })
                .collect(),
        ))
    }
    fn location(facts: &[Fact<'_>], index: usize) -> Location {
        let fact = &facts[index];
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

    fn observe(&mut self, pointer: &str, current: Option<&Item>) {
        if self.observations.len() >= 64 {
            self.omitted += 1;
            return;
        }
        self.observations.push(Observation {
            expression_path: pointer.into(),
            current: current
                .and_then(|v| v.origin)
                .map(|i| Self::location(&self.facts, i)),
            bindings: self
                .variables
                .iter()
                .filter_map(|(name, item)| {
                    item.origin
                        .map(|i| (name.clone(), Self::location(&self.facts, i)))
                })
                .collect(),
        });
    }
    fn eval(&mut self, expression: &Expr, current: Option<&Item>, pointer: &str) -> Result<Value> {
        self.work.step(1)?;
        use Expr::*;
        let value = match expression {
            Bool { value } => Value::scalar(Atom::Bool(*value), current),
            Number { value } => {
                Value::scalar(Atom::Number(ExactDecimal::from_i64(*value)), current)
            }
            Decimal { value } => Value::scalar(Atom::Number(value.clone()), current),
            String { value } => self.string(value, current)?,
            Entities => self.source("entities")?,
            Source { name } => self.source(name)?,
            Var { name } => Value::Item(
                self.variables
                    .get(name)
                    .ok_or_else(|| anyhow::anyhow!("Unbound variable: {name}"))?
                    .clone(),
            ),
            Field { name, of } => {
                let item = if let Some(of) = of {
                    self.eval(of, current, &format!("{pointer}/of"))?.item()?
                } else {
                    current
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("Missing entity binding"))?
                };
                let Atom::Entity(index) = item.atom else {
                    bail!("Field target must be an entity");
                };
                let scalar = self.facts[index]
                    .record
                    .fields
                    .get(name)
                    .ok_or_else(|| anyhow::anyhow!("Required typed field unavailable: {name:?}"))?
                    .clone();
                let value = self.scalar(&scalar, Some(&item))?;
                use crate::rule_catalog::operator_v4::Field;
                if matches!(name, Field::Path | Field::LeftPath | Field::RightPath) {
                    value.path()?
                } else {
                    value
                }
            }
            And { args } | Or { args } => {
                let all = matches!(expression, And { .. });
                let mut result = all;
                for (index, arg) in args.iter().enumerate() {
                    let v = self
                        .eval(arg, current, &format!("{pointer}/args/{index}"))?
                        .boolean()?;
                    if all {
                        result &= v;
                    } else {
                        result |= v;
                    }
                }
                Value::scalar(Atom::Bool(result), current)
            }
            Not { arg } => {
                let value = self
                    .eval(arg, current, &format!("{pointer}/arg"))?
                    .boolean()?;
                Value::scalar(Atom::Bool(!value), current)
            }
            All {
                input,
                binding,
                predicate,
            }
            | Any {
                input,
                binding,
                predicate,
            }
            | Filter {
                input,
                binding,
                predicate,
            } => {
                let items = self
                    .eval(input, current, &format!("{pointer}/input"))?
                    .collection()?;
                let mut result = matches!(expression, All { .. });
                let mut output = Vec::new();
                for item in items {
                    self.work.step(1)?;
                    if let Some(name) = binding {
                        self.variables.insert(name.clone(), item.clone());
                    }
                    let outcome =
                        self.eval(predicate, Some(&item), &format!("{pointer}/predicate"));
                    if let Some(name) = binding {
                        self.variables.remove(name);
                    }
                    let passed = outcome?.boolean()?;
                    match expression {
                        All { .. } => result &= passed,
                        Any { .. } => result |= passed,
                        _ => {
                            if passed {
                                self.work.push(&mut output, item)?;
                            }
                        }
                    }
                }
                if matches!(expression, Filter { .. }) {
                    Value::Collection(output)
                } else {
                    Value::scalar(Atom::Bool(result), current)
                }
            }
            Map {
                input,
                binding,
                body,
            } => {
                let items = self
                    .eval(input, current, &format!("{pointer}/input"))?
                    .collection()?;
                let mut output = Vec::new();
                for item in items {
                    self.work.step(1)?;
                    self.variables.insert(binding.clone(), item.clone());
                    let outcome = self.eval(body, Some(&item), &format!("{pointer}/body"));
                    self.variables.remove(binding);
                    self.work.push(&mut output, outcome?.item()?)?;
                }
                Value::Collection(output)
            }
            Count { input } => {
                let items = self
                    .eval(input, current, &format!("{pointer}/input"))?
                    .collection()?;
                Value::scalar(
                    Atom::Number(ExactDecimal::from_i64(items.len() as i64)),
                    current,
                )
            }
            Distinct { input } => {
                let items = self
                    .eval(input, current, &format!("{pointer}/input"))?
                    .collection()?;
                Value::Collection(self.work.distinct(items)?)
            }
            Contains { input, value } => {
                let items = self
                    .eval(input, current, &format!("{pointer}/input"))?
                    .collection()?;
                let value = self
                    .eval(value, current, &format!("{pointer}/value"))?
                    .item()?;
                Value::scalar(Atom::Bool(self.work.contains(&items, &value)?), current)
            }
            Subset { left, right } | Difference { left, right } => {
                let left = self
                    .eval(left, current, &format!("{pointer}/left"))?
                    .collection()?;
                let right = self
                    .eval(right, current, &format!("{pointer}/right"))?
                    .collection()?;
                let mode = if matches!(expression, Subset { .. }) {
                    SetOperation::Subset
                } else {
                    SetOperation::Difference
                };
                self.work
                    .set_operation(left, &right, mode, current, pointer, |i| {
                        Self::location(&self.facts, i)
                    })?
            }
            Compare {
                left,
                relation,
                right,
            } => {
                let left = self
                    .eval(left, current, &format!("{pointer}/left"))?
                    .item()?;
                let right = self
                    .eval(right, current, &format!("{pointer}/right"))?
                    .item()?;
                Value::scalar(
                    Atom::Bool(self.work.compare(&left, *relation, &right)?),
                    current,
                )
            }
            In { value, set } => {
                let value = self
                    .eval(value, current, &format!("{pointer}/value"))?
                    .item()?;
                let mut found = false;
                for scalar in set {
                    let item = self.scalar(scalar, current)?.item()?;
                    found |= self.work.compare(&value, Relation::Eq, &item)?;
                }
                Value::scalar(Atom::Bool(found), current)
            }
            Matches { value, pattern } => {
                let value = self
                    .eval(value, current, &format!("{pointer}/value"))?
                    .string()?;
                self.work.scan(value.len())?;
                Value::scalar(
                    Atom::Bool(self.checked.patterns[pattern].is_match(&value)),
                    current,
                )
            }
            Concat { args } => {
                let mut output = std::string::String::new();
                for (index, arg) in args.iter().enumerate() {
                    let value = self
                        .eval(arg, current, &format!("{pointer}/args/{index}"))?
                        .string()?;
                    self.work.scan(value.len())?;
                    self.work.allocate(value.len())?;
                    output.push_str(&value);
                }
                self.string(&output, current)?
            }
            Replace { value, from, to }
            | ReplacePrefix { value, from, to }
            | ReplaceSuffix { value, from, to } => {
                let value = self
                    .eval(value, current, &format!("{pointer}/value"))?
                    .item()?;
                let mode = match expression {
                    ReplacePrefix { .. } => Replacement::Prefix,
                    ReplaceSuffix { .. } => Replacement::Suffix,
                    _ => Replacement::All,
                };
                self.work.replace(value, from, to, mode)?
            }
        };
        if matches!(
            &value,
            Value::Item(Item {
                atom: Atom::Bool(false),
                ..
            })
        ) {
            self.observe(pointer, current);
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
