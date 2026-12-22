//! Typed coverage observations retained only after the normal report gate validates them.
use crate::{
    config::{IncrementMode, ReportSpec},
    report_evidence::{json_budget::Budget, report_sources::Sources, tool_reports::Data},
    snapshot::Snapshot,
    tool_evidence::contracts::CoverageEvidence,
};
use anyhow::{Result, bail, ensure};
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};

const MAX_COVERAGE_BYTES: usize = 32 * 1024 * 1024;

/// Count each report's encoded bytes before merging. Overlapping observations
/// or a failed charge invalidate the entire batch for subsequent producers.
pub(crate) struct Batch {
    bytes: Budget,
    pub(crate) evidence: Option<CoverageEvidence>,
}

impl Default for Batch {
    fn default() -> Self {
        Self {
            bytes: Budget::with_message(
                MAX_COVERAGE_BYTES,
                "Combined typed coverage exceeds 32 MiB",
            ),
            evidence: None,
        }
    }
}

impl Batch {
    pub(crate) fn observe(
        &mut self,
        data: &Data,
        spec: &ReportSpec,
        snapshot: &Snapshot,
        workspace: &Path,
        producer: &str,
        bytes: &[u8],
    ) -> Result<()> {
        if let Some(next) = collect(data, spec, snapshot, workspace, producer, bytes)? {
            self.append(next)?;
        }
        Ok(())
    }

    fn append(&mut self, next: CoverageEvidence) -> Result<()> {
        self.bytes.charge(&next)?;
        merge(&mut self.evidence, next)
    }
}

fn collect(
    data: &Data,
    spec: &ReportSpec,
    snapshot: &Snapshot,
    workspace: &Path,
    producer: &str,
    bytes: &[u8],
) -> Result<Option<CoverageEvidence>> {
    if spec.coverage_paths.is_empty() || spec.mode != IncrementMode::Full {
        return Ok(None);
    }
    let mut sources = Sources::new(snapshot, workspace);
    let mut lines: BTreeMap<String, BTreeMap<usize, u64>> = BTreeMap::new();
    let started = Instant::now();
    let mut remaining = MAX_COVERAGE_BYTES;
    ensure!(
        data.coverage.len() <= 50_000,
        "Typed coverage inventory exceeds 50000 records"
    );
    for record in &data.coverage {
        ensure!(
            started.elapsed() < Duration::from_secs(30),
            "Typed coverage normalization exceeded 30 seconds"
        );
        if record.excluded {
            continue;
        }
        let file = crate::report_evidence::coverage_gate::map_source(
            &record.file,
            data,
            snapshot,
            workspace,
            &mut sources,
        )?;
        remaining = remaining
            .checked_sub(file.len().saturating_mul(6).saturating_add(128))
            .ok_or_else(|| anyhow::anyhow!("Typed coverage exceeds 32 MiB"))?;
        if lines
            .entry(file)
            .or_default()
            .insert(record.line, record.hits)
            .is_some()
        {
            bail!("Duplicate typed coverage line");
        }
    }
    let digest = crate::snapshot::digest(bytes);
    Ok(Some(CoverageEvidence {
        producer: producer.into(),
        snapshot_digest: snapshot.identity.content_digest.clone(),
        artifact_digests: vec![digest.clone()],
        inputs: if spec.from_stdout {
            BTreeMap::new()
        } else {
            BTreeMap::from([(spec.path.clone(), digest)])
        },
        lines,
    }))
}

fn merge(target: &mut Option<CoverageEvidence>, next: CoverageEvidence) -> Result<()> {
    let Some(current) = target else {
        *target = Some(next);
        return Ok(());
    };
    for (file, lines) in next.lines {
        let destination = current.lines.entry(file).or_default();
        for (line, hits) in lines {
            if destination.insert(line, hits).is_some() {
                bail!("Coverage producers cannot repeat a line across reports");
            }
        }
    }
    current.artifact_digests.extend(next.artifact_digests);
    current.inputs.extend(next.inputs);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report_evidence::tool_reports::CoverageLine;

    #[test]
    fn combined_coverage_enforces_the_real_thirty_two_mib_limit() {
        let mut batch = Batch::default();
        // Two JSON quotation marks complete each 32 KiB chunk.
        let chunk = "x".repeat(32 * 1024 - 2);
        for _ in 0..1024 {
            batch.bytes.charge(&chunk).unwrap();
        }
        let error = batch.bytes.charge(&0).unwrap_err();
        assert_eq!(error.to_string(), "Combined typed coverage exceeds 32 MiB");
    }

    #[test]
    fn combined_coverage_counts_escaped_bytes_before_merging_each_report() {
        let observation = |line| CoverageEvidence {
            producer: "analysis".into(),
            snapshot_digest: "snapshot".into(),
            artifact_digests: vec![format!("report-{line}")],
            inputs: BTreeMap::new(),
            lines: BTreeMap::from([("src/escaped\".rs".into(), BTreeMap::from([(line, 1)]))]),
        };
        let first = observation(1);
        let second = observation(2);
        let exact =
            serde_json::to_vec(&first).unwrap().len() + serde_json::to_vec(&second).unwrap().len();
        let bounded = |limit| Batch {
            bytes: Budget::with_message(limit, "coverage exhausted"),
            evidence: None,
        };
        let mut short = bounded(exact - 1);
        short.append(first.clone()).unwrap();
        assert!(
            short
                .append(second.clone())
                .unwrap_err()
                .to_string()
                .contains("coverage exhausted")
        );
        assert_eq!(short.evidence.unwrap().lines, first.lines);

        let mut fits = bounded(exact);
        fits.append(first).unwrap();
        fits.append(second).unwrap();
        let combined = fits.evidence.unwrap();
        assert_eq!(combined.lines["src/escaped\".rs"].len(), 2);
        assert_eq!(combined.artifact_digests, ["report-1", "report-2"]);
    }

    #[test]
    fn typed_coverage_keeps_zero_hits_separate_from_missing_and_preserves_input_identity() {
        let root = tempfile::tempdir().unwrap();
        let mut snapshot = crate::application::test_support::snapshot(root.path());
        snapshot.files.insert(
            "lib.rs".into(),
            crate::snapshot::File {
                bytes: b"fn a() {}\n".to_vec(),
                executable: false,
            },
        );
        let mut spec:ReportSpec = serde_json::from_value(serde_json::json!({"path":"coverage/lcov.info","format":"lcov","coverage_paths":["*.rs"],"minimum_coverage":0})).unwrap();
        let data = Data {
            coverage: vec![CoverageLine {
                file: "lib.rs".into(),
                line: 1,
                hits: 0,
                branches_found: 0,
                branches_hit: 0,
                excluded: false,
            }],
            ..Default::default()
        };
        let observed = collect(&data, &spec, &snapshot, root.path(), "coverage", b"raw")
            .unwrap()
            .unwrap();
        assert_eq!(observed.lines["lib.rs"][&1], 0);
        assert!(!observed.lines["lib.rs"].contains_key(&2));
        assert_eq!(
            observed.inputs["coverage/lcov.info"],
            crate::snapshot::digest(b"raw")
        );
        let mut merged = None;
        merge(&mut merged, observed.clone()).unwrap();
        assert!(merge(&mut merged, observed).is_err());
        spec.mode = IncrementMode::ChangedLines;
        assert!(
            collect(&data, &spec, &snapshot, root.path(), "coverage", b"raw")
                .unwrap()
                .is_none()
        );
    }
}
