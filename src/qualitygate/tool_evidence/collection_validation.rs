//! Structural integrity of bounded tool collections, shared by report ingestion
//! and public rule evaluation. The caller binds the snapshot and producer.

use super::{contracts::*, decimal::Decimal, inventory::Scan};
use crate::source_analysis::syntax::Cache;
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

/// Unique, nonempty ranges make inclusive line counts safe in all record checks.
pub(crate) struct CheckedInventory<'a> {
    files: BTreeMap<&'a str, Vec<&'a InventoryEntry>>,
    locations: BTreeSet<&'a Location>,
    deadline: Instant,
}

impl<'a> CheckedInventory<'a> {
    pub(crate) fn new(inventory: &'a Inventory, deadline: Instant) -> Result<Self> {
        ensure!(
            !inventory.files.is_empty()
                && inventory.files.len() <= MAX_RECORDS
                && inventory.entities.len() <= MAX_RECORDS,
            "Inventory exceeds bound or has no files"
        );
        let mut files = BTreeMap::new();
        for path in &inventory.files {
            ensure!(
                Instant::now() < deadline,
                "Inventory validation deadline exceeded"
            );
            validate_path(path)?;
            ensure!(
                files.insert(path.as_str(), Vec::new()).is_none(),
                "Repeated tool source path"
            );
        }
        let mut names = BTreeSet::new();
        let mut locations = BTreeSet::new();
        let mut text_bytes = 0usize;
        for entry in &inventory.entities {
            ensure!(
                Instant::now() < deadline,
                "Inventory validation deadline exceeded"
            );
            text_bytes = text_bytes
                .checked_add(
                    entry.namespace.len()
                        + entry.name.len()
                        + entry.location.file.len()
                        + entry.location.symbol.len(),
                )
                .context("Inventory byte count overflow")?;
            ensure!(
                text_bytes <= MAX_FACT_BYTES,
                "Inventory text exceeds fact budget"
            );
            validate_text(&entry.namespace)?;
            validate_text(&entry.name)?;
            validate_location(&entry.location)?;
            files
                .get_mut(entry.location.file.as_str())
                .context("Entity belongs to an uncaptured file")?
                .push(entry);
            ensure!(
                names.insert((&entry.namespace, &entry.name)) && locations.insert(&entry.location),
                "Ambiguous function identity or location"
            );
        }
        for claims in files.values_mut() {
            claims.sort_unstable_by(|a, b| a.location.cmp(&b.location));
        }
        Ok(Self {
            files,
            locations,
            deadline,
        })
    }

    /// Claims may agree with their records and still omit an entire function.
    /// Recheck the declared files against the snapshot, including empty claims.
    pub(crate) fn validate_files<'s>(
        &self,
        cache: Option<&Cache>,
        read: impl Fn(&str) -> Option<&'s [u8]>,
    ) -> Result<()> {
        let mut scan = Scan::new(self.deadline)?;
        for (&path, claims) in &self.files {
            scan.check_deadline()?;
            let bytes = read(path)
                .with_context(|| format!("Tool inventory file missing from snapshot: {path}"))?;
            scan.verify(path, bytes, cache, claims)?;
        }
        Ok(())
    }

    /// All records, including those excluded by the consumer's filter, must
    /// originate in the validated inventory and satisfy the producer's contract.
    pub(crate) fn validate_records(&self, facts: &ToolFacts) -> Result<()> {
        let deadline = self.deadline;
        ensure!(
            facts.records.len() <= MAX_RECORDS,
            "Normalized record count exceeds bound"
        );
        validate_acquisition_bounds(facts.minimum_lines, &facts.similarity_floor)?;
        validate_metric_definitions(&facts.metric_definitions)?;
        match facts.schema {
            FactSchema::FunctionMetric => {
                ensure!(
                    !facts.metric_definitions.is_empty() && facts.clone_measurement.is_none(),
                    "Metric facts require a measurement inventory"
                );
            }
            FactSchema::ClonePair => {
                validate_text(
                    facts
                        .clone_measurement
                        .as_deref()
                        .context("Missing clone measurement")?,
                )?;
            }
        }
        let locations = &self.locations;
        let definitions: BTreeMap<_, _> = facts
            .metric_definitions
            .iter()
            .map(|d| (&d.metric, (&d.unit, &d.measurement)))
            .collect();
        let mut ids = BTreeSet::new();
        let mut observations = BTreeSet::new();
        let mut pairs = BTreeSet::new();
        for record in &facts.records {
            ensure!(
                Instant::now() < deadline,
                "Fact record validation deadline exceeded"
            );
            let id = match record {
                FactRecord::Metric(metric) => {
                    ensure!(
                        facts.schema == FactSchema::FunctionMetric
                            && locations.contains(&metric.location),
                        "Metric location/schema is outside independent inventory"
                    );
                    metric.value.validate()?;
                    ensure!(
                        definitions.get(&metric.metric)
                            == Some(&(&metric.unit, &metric.measurement)),
                        "Unknown metric measurement or unit"
                    );
                    if metric.unit == "count" {
                        ensure!(
                            metric.value.as_i64()? >= 0,
                            "Count must be a nonnegative i64"
                        );
                    }
                    ensure!(
                        observations.insert((&metric.location, &metric.metric)),
                        "Duplicate metric observation"
                    );
                    &metric.id
                }
                FactRecord::ClonePair(pair) => {
                    ensure!(
                        facts.schema == FactSchema::ClonePair
                            && locations.contains(&pair.left)
                            && locations.contains(&pair.right),
                        "Clone location/schema is outside independent inventory"
                    );
                    ensure!(
                        pair.left < pair.right && pairs.insert((&pair.left, &pair.right)),
                        "Clone pair is self-referential, repeated or noncanonical"
                    );
                    pair.similarity.validate()?;
                    ensure!(
                        pair.similarity >= facts.similarity_floor
                            && pair.similarity <= Decimal::from_i64(1),
                        "Clone similarity outside acquired range"
                    );
                    ensure!(
                        pair.unit == "ratio"
                            && Some(&pair.measurement) == facts.clone_measurement.as_ref(),
                        "Unknown clone measurement or unit"
                    );
                    ensure!(
                        pair.meets_node_minimum(facts.minimum_nodes),
                        "Clone node count outside acquired scope"
                    );
                    ensure!(
                        pair.meets_line_minimum(facts.minimum_lines),
                        "Clone size outside acquired scope"
                    );
                    &pair.id
                }
            };
            validate_text(id)?;
            ensure!(ids.insert(id), "Duplicate fact identity");
        }
        if facts.schema == FactSchema::FunctionMetric {
            let expected = locations
                .len()
                .checked_mul(definitions.len())
                .context("Metric inventory overflow")?;
            ensure!(
                observations.len() == expected,
                "Metric report does not cover every entity and declared metric"
            );
        } else if facts.minimum_nodes == 0 && facts.similarity_floor == Decimal::from_i64(0) {
            let count = locations
                .iter()
                .filter(|location| location.spans_at_least(facts.minimum_lines))
                .count();
            let expected = count
                .checked_mul(count.saturating_sub(1))
                .context("Clone inventory overflow")?
                / 2;
            ensure!(
                pairs.len() == expected,
                "Unfiltered clone facts omit independently expected pairs"
            );
        }
        ensure!(
            Instant::now() < deadline,
            "Fact record validation deadline exceeded"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, time::Duration};

    #[test]
    fn snapshot_checks_the_last_referenced_line_once_per_file() {
        let entries = [("second", 2), ("first", 1)].map(|(name, line)| InventoryEntry {
            namespace: "app".into(),
            name: name.into(),
            location: Location {
                file: "lib.rs".into(),
                symbol: format!("app::{name}"),
                start_line: line,
                end_line: line,
            },
        });
        let inventory = Inventory {
            files: vec!["lib.rs".into()],
            entities: entries.into(),
        };
        let checked =
            CheckedInventory::new(&inventory, Instant::now() + Duration::from_secs(30)).unwrap();
        for (bytes, accepted) in [
            ("fn first() {}\nfn second() {}", true),
            ("fn first() {}\r\nfn second() {}\r\n", true),
            ("fn first() {}\nfn second() {}\n", true),
            ("fn first() {}\n", false),
            ("fn first() {}\r\n", false),
            ("", false),
        ] {
            let reads = Cell::new(0);
            let result = checked.validate_files(None, |name| {
                assert_eq!(name, "lib.rs");
                reads.set(reads.get() + 1);
                Some(bytes.as_bytes())
            });
            assert_eq!(result.is_ok(), accepted, "{bytes:?}");
            assert_eq!(reads.get(), 1);
        }
    }

    #[test]
    fn empty_inventory_still_charges_all_source_bytes_and_checks_the_deadline() {
        let inventory = Inventory {
            files: vec!["a.rs".into(), "b.rs".into()],
            entities: vec![],
        };
        let mut checked =
            CheckedInventory::new(&inventory, Instant::now() + Duration::from_secs(30)).unwrap();
        let bytes = vec![b' '; MAX_SOURCE_BYTES / 2 + 1];
        let half = &bytes[..MAX_SOURCE_BYTES / 2];
        checked.validate_files(None, |_| Some(half)).unwrap();
        let exceeded = checked
            .validate_files(None, |path| {
                Some(if path == "a.rs" { half } else { &bytes })
            })
            .unwrap_err();
        assert!(exceeded.to_string().contains("32 MiB"));
        checked.deadline = Instant::now();
        assert!(
            checked
                .validate_files(None, |_| panic!("read after deadline"))
                .is_err()
        );
    }
}
