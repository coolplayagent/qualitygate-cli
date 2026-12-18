//! Acquires only declared, completed producer collections before V4 evaluation.
use super::*;
use crate::rule_catalog::operator_v4::{FactSchema, FactSource, SourceType};
use crate::rule_engine::operators_v4::{self, Collection, Record};
use crate::tool_evidence::collection_validation::CheckedInventory;
use crate::tool_evidence::contracts::{FactRecord, ToolFacts, validate_text};
use anyhow::{Context, ensure};
use std::collections::BTreeSet;

pub(super) fn evaluate(
    inputs: &mut Inputs<'_>,
    primary: &[Subject],
    checked: &crate::rule_catalog::operator_v4::Validated,
    preparation: std::time::Duration,
) -> Result<operators_v4::Outcome> {
    let rule = inputs.declaration.definition();
    let assertion = rule.assertion.as_ref().context("Missing V4 assertion")?;
    inputs.budget.check()?;
    let mut collections = BTreeMap::from([(
        "entities".into(),
        syntax_collection(primary, &mut inputs.budget)?,
    )]);
    for name in rule.sources.keys() {
        let subjects = inputs.named(name)?;
        collections.insert(
            name.clone(),
            syntax_collection(&subjects, &mut inputs.budget)?,
        );
    }
    let mut verified = BTreeSet::new();
    for (name, source) in &rule.fact_sources {
        let collection = tool_collection(inputs, source, &mut verified)?;
        collections.insert(name.clone(), collection);
    }
    inputs.budget.check()?;
    operators_v4::evaluate_checked(assertion, checked, &collections, preparation)
}

fn tool_collection<'a>(
    inputs: &mut Inputs<'_>,
    source: &'a FactSource,
    verified: &mut BTreeSet<&'a str>,
) -> Result<Collection> {
    let budget = &mut inputs.budget;
    budget.check()?;
    let facts = inputs
        .facts
        .tool_facts
        .and_then(|facts| facts.get(&source.producer))
        .context("Declared tool fact producer is unavailable")?;
    ensure!(
        facts.complete
            && facts.protocol_version == 1
            && facts.schema_version == source.schema_version,
        "Tool fact source is incomplete or unsupported"
    );
    facts.scope.validate()?;
    reserve_envelope(facts, budget)?;
    ensure!(
        facts.producer == source.producer
            && facts.snapshot_digest == inputs.snapshot.identity.content_digest,
        "Tool fact source producer/snapshot binding differs"
    );
    // Charge all incoming observations before building the validation indexes.
    // Public library callers can supply a ToolFacts value without a normalizer.
    for record in &facts.records {
        budget.reserve(0, Record::tool_bytes(record, &facts.scope), 0)?;
    }
    // Producer entries are immutable within this call. Charge every source
    // separately and still check its own scope and thresholds.
    if !verified.contains(source.producer.as_str()) {
        verify_producer(inputs, facts)?;
        verified.insert(&source.producer);
    }
    check_coverage(source, facts)?;

    let budget = &mut inputs.budget;
    let mut records = Vec::new();
    for record in &facts.records {
        budget.check()?;
        if selects_record(source, record) {
            budget.reserve_bytes(Record::tool_bytes(record, &facts.scope))?;
            records.push(Record::tool(record, &facts.scope));
        }
    }
    Ok(Collection {
        records,
        complete: true,
        source_type: source.source_type(),
    })
}

fn verify_producer(inputs: &Inputs<'_>, facts: &ToolFacts) -> Result<()> {
    validate_text(&facts.tool_id)?;
    validate_text(&facts.tool_version)?;
    ensure!(
        crate::domain::digest::is_sha256(&facts.artifact_digest)
            && crate::domain::digest::is_sha256(&facts.snapshot_digest),
        "Tool facts require snapshot and report digests"
    );
    let inventory = CheckedInventory::new(&facts.inventory, inputs.budget.deadline())?;
    inventory.validate_records(facts)?;
    inventory.validate_files(inputs.facts.syntax, |path| {
        inputs
            .snapshot
            .files
            .get(path)
            .map(|file| file.bytes.as_slice())
    })?;
    Ok(())
}

/// A completed producer can still cover a narrower scope than the assertion requests.
fn check_coverage(source: &FactSource, facts: &ToolFacts) -> Result<()> {
    ensure!(
        source.matches_scope(facts.schema, &facts.scope),
        "Tool fact source schema/scope differs"
    );
    match source.schema {
        FactSchema::FunctionMetric => {
            ensure!(
                facts
                    .metric_definitions
                    .iter()
                    .any(|metric| source.matches_metric(metric)),
                "Required metric contract is unavailable"
            );
        }
        FactSchema::ClonePair => {
            ensure!(
                facts.clone_measurement.as_ref() == Some(&source.measurement),
                "Clone measurement contract is unavailable"
            );
            ensure!(
                source.clone_bounds_covered_by(
                    facts.minimum_lines,
                    facts.minimum_nodes,
                    &facts.similarity_floor
                )?,
                "Clone source requests a broader universe than acquired, including serialized-score boundaries"
            );
        }
    }
    Ok(())
}

/// After checking the entire collection, apply the consumer's narrower selector.
fn selects_record(source: &FactSource, record: &FactRecord) -> bool {
    match record {
        FactRecord::Metric(metric) => source.metric.as_ref() == Some(&metric.metric),
        FactRecord::ClonePair(pair) => {
            pair.similarity >= source.similarity_floor
                && pair.meets_line_minimum(source.minimum_lines)
                && pair.meets_node_minimum(source.minimum_nodes)
        }
    }
}

// The input is shared, but each rule pays for every consumed envelope and record
// before retaining projections. Filtered-out records still consume input budget.
fn reserve_envelope(collection: &ToolFacts, budget: &mut selection::Budget) -> Result<()> {
    use crate::domain::operator::MAX_ENTITIES;
    ensure!(
        collection.records.len() <= MAX_ENTITIES
            && collection.metric_definitions.len() <= 64
            && collection.inventory.files.len() <= MAX_ENTITIES
            && collection.inventory.entities.len() <= MAX_ENTITIES,
        "Tool fact collection exceeds input inventory budget"
    );
    budget.reserve_bytes(std::mem::size_of::<ToolFacts>())?;
    for value in [
        &collection.producer,
        &collection.snapshot_digest,
        &collection.tool_id,
        &collection.tool_version,
        &collection.artifact_digest,
        &collection.scope.project,
        &collection.similarity_floor.coefficient,
    ]
    .into_iter()
    .chain(collection.scope.target.iter())
    .chain(collection.scope.configuration.iter())
    .chain(collection.clone_measurement.iter())
    {
        budget.reserve_bytes(value.len())?;
    }
    for metric in &collection.metric_definitions {
        budget.reserve_bytes(
            96usize
                .saturating_add(metric.metric.len())
                .saturating_add(metric.unit.len())
                .saturating_add(metric.measurement.len()),
        )?;
    }
    for path in &collection.inventory.files {
        budget.reserve_bytes(32usize.saturating_add(path.len()))?;
    }
    for entity in &collection.inventory.entities {
        budget.reserve_bytes(
            128usize
                .saturating_add(entity.namespace.len())
                .saturating_add(entity.name.len())
                .saturating_add(entity.location.file.len())
                .saturating_add(entity.location.symbol.len()),
        )?;
    }
    Ok(())
}
fn syntax_collection(subjects: &[Subject], budget: &mut selection::Budget) -> Result<Collection> {
    let mut records = Vec::new();
    for subject in subjects.iter().filter(|subject| subject.triggered) {
        // Subjects remain alive while evaluating their owned typed projection.
        // Include field-map overhead and the possible duplicate location strings.
        let bytes = 1024usize
            .saturating_add(subject.name.len().saturating_mul(2))
            .saturating_add(subject.text.len())
            .saturating_add(
                subject
                    .file
                    .as_ref()
                    .map_or(0, String::len)
                    .saturating_mul(2),
            );
        budget.reserve_bytes(bytes)?;
        records.push(Record::syntax(
            &subject.name,
            &subject.text,
            subject.file.as_deref(),
            subject.range.as_ref(),
        ));
    }
    Ok(Collection {
        records,
        complete: true,
        source_type: SourceType::Syntax,
    })
}

#[cfg(test)]
#[path = "expression_v4_tests.rs"]
mod tests;
