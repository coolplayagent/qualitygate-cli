//! Preserves both endpoints and the declared acquisition window of dryer pairs.

use super::{
    contracts::*,
    decimal::Decimal,
    edn::{self, Value, take},
    normalization::NormalizeContext,
};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;
use std::time::Instant;

type Endpoints<'a> = BTreeMap<(&'a str, usize, usize), Option<&'a Location>>;

pub(crate) fn parse(
    raw: &[u8],
    context: &NormalizeContext,
    deadline: Instant,
) -> Result<Vec<FactRecord>> {
    let mut root = edn::parse(raw)?.map()?;
    let candidates = take(&mut root, "candidates")?.list()?;
    ensure!(root.is_empty(), "Unknown dryer root field");
    // Dryer identifies endpoints by file and inclusive lines alone. Preserve
    // collisions so a candidate cannot inherit the last function on a line.
    let mut locations = Endpoints::new();
    for entry in &context.inventory.entities {
        let location = &entry.location;
        locations
            .entry((
                location.file.as_str(),
                location.start_line,
                location.end_line,
            ))
            .and_modify(|unique| *unique = None)
            .or_insert(Some(location));
    }
    let mut records = Vec::new();
    let mut budget = super::normalization::RecordBudget::new(deadline, context)?;
    for candidate in candidates {
        let mut candidate = candidate.map()?;
        ensure!(
            take(&mut candidate, "language")?.string()? == "rust",
            "Native dryer adapter supports Rust only"
        );
        let score = Decimal::parse(&take(&mut candidate, "score")?.number()?)?;
        ensure!(
            score.scale <= 12,
            "Dryer precision exceeds audited serialization profile"
        );
        let mut left = location(take(&mut candidate, "left")?, &locations)?;
        let mut right = location(take(&mut candidate, "right")?, &locations)?;
        let mut left_nodes =
            Decimal::parse(&take(&mut candidate, "left-nodes")?.number()?)?.as_i64()?;
        let mut right_nodes =
            Decimal::parse(&take(&mut candidate, "right-nodes")?.number()?)?.as_i64()?;
        ensure!(candidate.is_empty(), "Unknown dryer candidate field");
        if left > right {
            std::mem::swap(&mut left, &mut right);
            std::mem::swap(&mut left_nodes, &mut right_nodes);
        }
        let id = crate::content_digest::sha256(&serde_json::to_vec(&(&left, &right))?);
        budget.retain(
            &mut records,
            FactRecord::ClonePair(ClonePairFact {
                id,
                left,
                right,
                similarity: score,
                unit: "ratio".into(),
                measurement: context.spec.clone_measurement(),
                left_nodes,
                right_nodes,
            }),
        )?;
    }
    // The shared collection check verifies uniqueness, bounds and completeness
    // for native and protocol records after normalization.
    Ok(records)
}

fn location(value: Value, inventory: &Endpoints<'_>) -> Result<Location> {
    let mut map = value.map()?;
    let file = take(&mut map, "file")?.string()?;
    let start =
        usize::try_from(Decimal::parse(&take(&mut map, "start-line")?.number()?)?.as_i64()?)?;
    let end = usize::try_from(Decimal::parse(&take(&mut map, "end-line")?.number()?)?.as_i64()?)?;
    ensure!(map.is_empty(), "Unknown dryer location field");
    let location = inventory
        .get(&(file.as_str(), start, end))
        .context("Clone endpoint is absent from independent inventory")?
        .context("Clone endpoint is ambiguous in independent inventory")?;
    Ok(location.clone())
}
