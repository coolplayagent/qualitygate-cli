//! Bounded read-only aggregation of retained check reports.

use crate::domain::{CheckResult, Report, Summary, Verdict};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::Path,
    time::{Duration, Instant},
};

const MAX_REPORTS: usize = 256;
const MAX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Default, Serialize)]
struct Row {
    rule: String,
    runs: usize,
    pass: usize,
    fail: usize,
    incomplete: usize,
    diagnostics: usize,
    suppressed: Option<usize>,
    matched_entities: usize,
    first_seen: Option<u64>,
    last_seen: Option<u64>,
    unmatched_suppressions: u64,
}

impl Row {
    fn observe(&mut self, check: &CheckResult) -> Result<()> {
        self.runs += 1;
        match check.verdict {
            Some(Verdict::Pass) => self.pass += 1,
            Some(Verdict::Fail) => self.fail += 1,
            None => self.incomplete += 1,
            Some(Verdict::Skipped) => (),
        }
        self.diagnostics += check.diagnostics.len();
        self.suppressed = self
            .suppressed
            .zip(check.suppressed_diagnostics.as_ref())
            .map(|(count, items)| count + items.len());
        self.matched_entities = self
            .matched_entities
            .checked_add(check.matched_entities)
            .context("matched_entities count overflow")?;
        if let Some(unmatched) = check.metadata.get("unmatched_suppressions") {
            let count = unmatched
                .as_u64()
                .context("Invalid unmatched_suppressions count")?;
            self.unmatched_suppressions = self
                .unmatched_suppressions
                .checked_add(count)
                .context("unmatched_suppressions count overflow")?;
        }
        for time in [check.execution.started_at_ms, check.execution.ended_at_ms]
            .into_iter()
            .flatten()
        {
            self.first_seen = Some(self.first_seen.map_or(time, |old| old.min(time)));
            self.last_seen = Some(self.last_seen.map_or(time, |old| old.max(time)));
        }
        Ok(())
    }
}

pub fn schema() -> Result<Value> {
    Ok(serde_json::from_str(include_str!(
        "../../../skills/qualitygate-cli/references/schemas/rule-health.schema.json"
    ))?)
}

pub fn collect(root: &Path, directory: &Path) -> Result<Value> {
    collect_before(root, directory, Instant::now() + Duration::from_secs(30))
}

fn check_time(deadline: Instant) -> Result<()> {
    ensure!(
        Instant::now() < deadline,
        "Rule health exceeded its deadline"
    );
    Ok(())
}

fn collect_before(root: &Path, directory: &Path, deadline: Instant) -> Result<Value> {
    let directory = crate::paths::confined(root, directory)?;
    let mut files = Vec::new();
    for item in fs::read_dir(&directory)
        .with_context(|| format!("Cannot open report directory {}", directory.display()))?
    {
        check_time(deadline)?;
        let item = item?;
        let path = item.path();
        let file = if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            path
        } else if item.file_name().to_string_lossy().starts_with("run-") {
            path.join("report.json")
        } else {
            continue;
        };
        ensure!(
            files.len() < MAX_REPORTS,
            "Rule health exceeds 256 report files"
        );
        files.push(file);
    }
    ensure!(
        !files.is_empty(),
        "No check reports in {}",
        directory.display()
    );
    files.sort();
    let mut runs = BTreeMap::new();
    let mut rows = BTreeMap::new();
    for file in files {
        check_time(deadline)?;
        observe_file(root, &file, &mut runs, &mut rows)
            .with_context(|| format!("Invalid check report {}", file.display()))?;
    }
    let output = json!({"schema_version": 1, "complete":true, "rules":rows.into_values().collect::<Vec<_>>()});
    check_time(deadline)?;
    Ok(output)
}

fn observe_file(
    root: &Path,
    file: &Path,
    runs: &mut BTreeMap<String, String>,
    rows: &mut BTreeMap<String, Row>,
) -> Result<()> {
    let relative = crate::paths::from_native(file.strip_prefix(root)?)?;
    let path = crate::paths::confined(root, Path::new(&relative))?;
    let metadata = fs::symlink_metadata(&path)?;
    ensure!(
        metadata.is_file() && metadata.len() <= MAX_BYTES,
        "Expected a regular report file of at most 16 MiB"
    );
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Keep the selected report immutable until its bounded read finishes.
        options.share_mode(1); // FILE_SHARE_READ
    }
    let mut input = options.open(&path)?;
    let opened = input.metadata()?;
    ensure!(
        opened.is_file() && opened.len() == metadata.len(),
        "Report changed before opening"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            (metadata.dev(), metadata.ino()) == (opened.dev(), opened.ino()),
            "Report identity changed before opening"
        );
    }
    let mut bytes = Vec::new();
    (&mut input).take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == opened.len()
            && opened.modified().ok() == input.metadata()?.modified().ok(),
        "Report changed while reading"
    );
    let report: Report = serde_json::from_slice(&bytes)?;
    ensure!(
        report.schema_version == 1 && !report.run_id.trim().is_empty(),
        "Unknown report version or missing run_id"
    );
    ensure!(
        report.summary.diagnostics_filtered == 0,
        "Expected an unfiltered retained report"
    );
    ensure!(
        report.summary == Summary::from_checks(&report.checks),
        "Report summary disagrees with retained checks"
    );
    let digest = crate::domain::digest::sha256(&bytes);
    if let Some(prior) = runs.insert(report.run_id.clone(), digest.clone()) {
        ensure!(
            prior == digest,
            "Conflicting reports for run_id {}",
            report.run_id
        );
        return Ok(());
    }
    let mut seen = BTreeSet::new();
    for check in &report.checks {
        ensure!(
            !check.id.trim().is_empty() && seen.insert(&check.id),
            "Empty or duplicate check id {}",
            check.id
        );
        rows.entry(check.id.clone())
            .or_insert_with(|| Row {
                rule: check.id.clone(),
                suppressed: Some(0),
                ..Row::default()
            })
            .observe(check)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "rule_health_tests.rs"]
mod tests;
