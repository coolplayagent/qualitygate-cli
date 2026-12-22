//! Applies explicit incremental policies to parsed tool results.

use crate::report_evidence::report_sources::Sources;
use crate::{
    adapters::{
        reports::{Data, Issue, IssueLocation},
        rules::diagnostic,
    },
    config::{IncrementMode, ReportFormat, ReportSpec},
    domain::{CheckResult, Diagnostic, Range, ratchet},
    snapshot::{self, ScopeIndex, Snapshot},
};
use anyhow::{Context, Result, bail};
use std::{
    cell::{LazyCell, OnceCell},
    collections::{BTreeMap, BTreeSet, HashSet},
    path::Path,
};

#[cfg(test)]
fn apply(
    result: &mut CheckResult,
    spec: &ReportSpec,
    data: Data,
    baseline: Option<Data>,
    snapshot: &Snapshot,
    workspace: &Path,
) -> Result<()> {
    apply_with_budget(
        result,
        spec,
        data,
        baseline,
        snapshot,
        workspace,
        &mut Default::default(),
    )
}

pub(crate) fn apply_with_budget(
    result: &mut CheckResult,
    spec: &ReportSpec,
    mut data: Data,
    baseline: Option<Data>,
    snapshot: &Snapshot,
    workspace: &Path,
    budget: &mut crate::adapters::diagnostic_budget::ReportBudget,
) -> Result<()> {
    if spec.mode == IncrementMode::Project {
        require_diagnostics(&data, "project")?;
    }
    let failure_summary = record_report_totals(result, spec, &data)?;
    let mut sources = Sources::new(snapshot, workspace);
    if spec.format == ReportFormat::Javac {
        sources = sources.with_exact_cwd(result.execution.cwd.as_deref().unwrap_or("."));
    }
    let effective_mode = apply_coverage(result, spec, &data, snapshot, workspace, &mut sources)?;
    budget.charge_batch(result)?;

    let mut filter =
        IssueFilter::prepare(spec, &mut data, baseline, snapshot, &mut sources, result)?;
    let mut filtered = 0;
    for issue in data.issues {
        if let Some(diagnostic) = filter.diagnostic(&result.id, &issue)? {
            budget.push(result, diagnostic)?;
        } else {
            filtered += 1;
        }
    }
    // The first retained repair should describe a concrete failure when available.
    if let Some(summary) = failure_summary {
        budget.push(result, summary)?;
    }
    result.metadata.insert(
        format!("{}:mode", spec.path),
        serde_json::to_value(effective_mode)?,
    );
    result
        .metadata
        .insert(format!("{}:filtered", spec.path), filtered.into());
    Ok(())
}

fn record_report_totals(
    result: &mut CheckResult,
    spec: &ReportSpec,
    data: &Data,
) -> Result<Option<Diagnostic>> {
    if !data.sarif_runs.is_empty() {
        result.metadata.insert(
            format!("{}:sarif_runs", spec.path),
            serde_json::to_value(&data.sarif_runs)?,
        );
    }
    let mut failure_summary = None;
    if let Some(retries) = &data.junit_retries {
        result.metadata.insert(
            format!("{}:junit_retries", spec.path),
            serde_json::to_value(retries)?,
        );
    }
    if let Some(tests) = &data.tests {
        let minimum = spec.minimum_tests.unwrap_or(1);
        result
            .metadata
            .insert(format!("{}:tests", spec.path), serde_json::to_value(tests)?);
        result.matched_entities = result
            .matched_entities
            .checked_add(tests.executed)
            .context("Matched entity count overflow while aggregating test reports")?;
        if tests.executed < minimum {
            result.diagnostics.push(diagnostic(
                &result.id,
                None,
                None,
                format!(
                    "Only {} tests executed; at least {minimum} required",
                    tests.executed
                ),
                test_evidence(tests, &spec.path)?,
                "Ensure the intended test suite executes and does not only skip tests",
                &format!("test-count:{}", spec.path),
            ));
        }
        if let Some(limit) = spec.maximum_flaky_tests
            && tests.flaky > limit
        {
            result.diagnostics.push(diagnostic(
                &result.id,
                None,
                None,
                format!("{} tests passed only after retry in {} (maximum {limit})", tests.flaky, spec.path),
                serde_json::json!({"report":spec.path, "flaky":tests.flaky, "maximum_flaky_tests":limit}),
                "Inspect the failed attempts in the JUnit artifact and rerun the affected tests",
                &format!("flaky-tests:{}", spec.path),
            ));
        }
        if tests.failures > 0 {
            failure_summary = Some(diagnostic(
                &result.id,
                None,
                None,
                format!("{} executed tests failed", tests.failures),
                test_evidence(tests, &spec.path)?,
                "Repair the failing test behavior and rerun the suite",
                &format!("test-failures:{}", spec.path),
            ));
        }
    } else if spec.minimum_tests.is_some() {
        bail!("Configured minimum_tests requires a test-count report");
    }
    Ok(failure_summary)
}

fn apply_coverage(
    result: &mut CheckResult,
    spec: &ReportSpec,
    data: &Data,
    snapshot: &Snapshot,
    workspace: &Path,
    sources: &mut Sources<'_>,
) -> Result<IncrementMode> {
    let mut effective_mode = spec.mode;
    if !data.coverage.is_empty() || !data.coverage_files.is_empty() {
        effective_mode = crate::report_evidence::coverage_gate::apply(
            result, spec, data, snapshot, workspace, sources,
        )?;
        result.metadata.insert(
            format!("{}:configured_mode", spec.path),
            serde_json::to_value(spec.mode)?,
        );
    } else if spec.minimum_coverage.is_some() || !spec.coverage_paths.is_empty() {
        bail!("Configured coverage gate requires a source inventory and coverage records");
    }
    Ok(effective_mode)
}

/// All locations must be normalized before any filtering. Baseline multiplicity
/// and ratchet counts are local to one report, even across shared workspaces.
struct IssueFilter<'a> {
    snapshot: &'a Snapshot,
    mode: IncrementMode,
    delivery_lines: bool,
    scope: OnceCell<ScopeIndex<'a>>,
    previous: BTreeMap<String, usize>,
    increased: BTreeSet<ratchet::Key>,
    affected: HashSet<&'a str>,
}

impl<'a> IssueFilter<'a> {
    fn prepare(
        spec: &ReportSpec,
        data: &mut Data,
        baseline: Option<Data>,
        snapshot: &'a Snapshot,
        sources: &mut Sources<'a>,
        result: &mut CheckResult,
    ) -> Result<Self> {
        let mut filter = Self {
            snapshot,
            mode: spec.mode,
            delivery_lines: snapshot.delivery() && spec.mode != IncrementMode::Project,
            scope: OnceCell::new(),
            previous: BTreeMap::new(),
            increased: BTreeSet::new(),
            affected: HashSet::new(),
        };
        let baseline_counts = filter.baseline(baseline, data, sources)?;
        for issue in &mut data.issues {
            normalize_issue(issue, sources, false)?;
        }
        if filter.delivery_lines {
            filter.retain_delivery(&mut data.issues, spec, result);
        }
        if spec.mode == IncrementMode::Ratchet {
            filter.compare_counts(&data.issues, &baseline_counts, spec, result)?;
        }
        if spec.mode == IncrementMode::AffectedScope {
            filter.affected = data
                .affected_files
                .as_ref()
                .context("Analyzer did not supply affected_files")?
                .iter()
                .map(|file| sources.map(file, false))
                .collect::<Result<_>>()?;
        }
        Ok(filter)
    }

    /// Empty and coverage-only reports need no rename index.
    fn scope(&self) -> &ScopeIndex<'a> {
        self.scope.get_or_init(|| self.snapshot.scope_index())
    }

    fn baseline(
        &mut self,
        baseline: Option<Data>,
        data: &Data,
        sources: &mut Sources<'_>,
    ) -> Result<BTreeMap<ratchet::Key, usize>> {
        let mut baseline_counts = BTreeMap::new();
        if !self.mode.needs_baseline() {
            return Ok(baseline_counts);
        }
        let is_ratchet = self.mode == IncrementMode::Ratchet;
        let baseline = baseline.context("Missing baseline analysis")?;
        if is_ratchet {
            require_diagnostics(&baseline, "ratchet")?;
            require_diagnostics(data, "ratchet")?;
        }
        for mut issue in baseline.issues {
            normalize_issue(&mut issue, sources, true)?;
            if self.delivery_lines {
                let scope = self.scope();
                let selected = if is_ratchet {
                    delivery_issue(&issue, self.snapshot, scope, true)
                } else if issue.locations.is_empty() {
                    scope.selects_diagnostic(issue.file.as_deref(), None)
                } else {
                    issue
                        .locations
                        .iter()
                        .any(|location| scope.selects_diagnostic(location.file.as_deref(), None))
                };
                if !selected {
                    continue;
                }
            }
            if is_ratchet {
                *baseline_counts.entry(count_key(&issue)).or_insert(0) += 1;
            } else {
                *self.previous.entry(fingerprint(&issue)).or_insert(0usize) += 1;
            }
        }

        Ok(baseline_counts)
    }

    fn retain_delivery(
        &mut self,
        issues: &mut Vec<Issue>,
        spec: &ReportSpec,
        result: &mut CheckResult,
    ) {
        // Retained historical occurrences must consume baseline credit before
        // filtering, regardless of producer order. Otherwise an identical new
        // occurrence can consume that credit and disappear from the delivery.
        let before = issues.len();
        issues.retain(|issue| {
            let selected = delivery_issue(issue, self.snapshot, self.scope(), false);
            if !selected
                && self.mode == IncrementMode::NewDiagnostics
                && let Some(count) = self.previous.get_mut(&fingerprint(issue))
            {
                *count = count.saturating_sub(1);
            }
            selected
        });
        result.metadata.insert(
            format!("{}:delivery_filtered", spec.path),
            (before - issues.len()).into(),
        );
    }

    fn compare_counts(
        &mut self,
        issues: &[Issue],
        baseline_counts: &BTreeMap<ratchet::Key, usize>,
        spec: &ReportSpec,
        result: &mut CheckResult,
    ) -> Result<()> {
        let mut current_counts = BTreeMap::new();
        for issue in issues {
            *current_counts.entry(count_key(issue)).or_insert(0) += 1;
        }
        let measurements = ratchet::compare(baseline_counts, &current_counts);
        self.increased.extend(
            measurements
                .iter()
                .filter(|value| value.increased())
                .map(|value| value.key.clone()),
        );
        result.metadata.insert(
            format!("{}:ratchet", spec.path),
            serde_json::to_value(measurements)?,
        );

        Ok(())
    }

    fn diagnostic(&mut self, check_id: &str, issue: &Issue) -> Result<Option<Diagnostic>> {
        let identity = LazyCell::new(|| fingerprint(issue));
        let mut displayed = issue
            .locations
            .first()
            .cloned()
            .unwrap_or_else(|| IssueLocation {
                file: issue.file.clone(),
                line: issue.line,
                end_line: None,
                symbol: issue.symbol.clone(),
            });
        if self.delivery_lines && !issue.locations.is_empty() {
            select_location(issue, &mut displayed, |location| {
                Ok(self.scope().selects_diagnostic(
                    location.file.as_deref(),
                    location
                        .line
                        .map(|line| Range {
                            start_line: line,
                            end_line: location.end_line.unwrap_or(line),
                        })
                        .as_ref(),
                ))
            })?;
        }
        let include = match self.mode {
            IncrementMode::Full => true,
            IncrementMode::Project => select_location(issue, &mut displayed, |location| {
                Ok(location
                    .file
                    .as_deref()
                    .is_none_or(|file| self.snapshot.feedback_includes(file)))
            })?,
            IncrementMode::ChangedLines if self.delivery_lines => true,
            IncrementMode::ChangedLines => select_location(issue, &mut displayed, |location| {
                let file = location
                    .file
                    .as_ref()
                    .context("Cannot map a location-free diagnostic to changed lines")?;
                let line = location
                    .line
                    .context("Cannot map a diagnostic without a line to changed lines")?;
                Ok(self.snapshot.changes.get(file).is_some_and(|change| {
                    change
                        .added_lines
                        .range(line..=location.end_line.unwrap_or(line))
                        .next()
                        .is_some()
                }))
            })?,
            IncrementMode::AffectedScope => select_location(issue, &mut displayed, |location| {
                let file = location
                    .file
                    .as_ref()
                    .context("Cannot map diagnostic to affected scope")?;
                Ok(self.affected.contains(file.as_str()))
            })?,
            IncrementMode::NewDiagnostics => match self.previous.get_mut(&*identity) {
                Some(count) if *count > 0 => {
                    *count -= 1;
                    false
                }
                _ => true,
            },
            IncrementMode::Ratchet => self.increased.contains(&count_key(issue)),
        };
        if !include {
            return Ok(None);
        }
        // Multi-location identity already includes the complete set of paths. Its
        // selected display location must not change the repair-feedback identity.
        let identity_file = if issue.tool.is_some() || !issue.locations.is_empty() {
            None
        } else {
            displayed.file.as_deref()
        };
        let mut normalized = diagnostic(
            check_id,
            identity_file,
            displayed.line.map(|line| Range {
                start_line: line,
                end_line: displayed.end_line.unwrap_or(line),
            }),
            issue.message.clone(),
            serde_json::to_value(issue)?,
            "Repair the reported issue and rerun the same analyzer",
            &identity,
        );
        normalized.file = displayed.file;

        Ok(Some(normalized))
    }
}

fn test_evidence(tests: &crate::adapters::reports::Tests, path: &str) -> Result<serde_json::Value> {
    let mut evidence = serde_json::to_value(tests)?;
    evidence["report"] = path.into();
    Ok(evidence)
}

fn delivery_issue(
    issue: &Issue,
    snapshot: &Snapshot,
    scope: &ScopeIndex<'_>,
    baseline: bool,
) -> bool {
    let selected = |file: Option<&str>, line: Option<usize>, end: Option<usize>| {
        if baseline {
            let Some(file) = file else {
                return true;
            };
            if !scope.includes(file) {
                return false;
            }
            let Some(change) = snapshot.changes.get(file) else {
                return false;
            };
            line.is_none_or(|line| {
                change
                    .removed_lines
                    .range(line..=end.unwrap_or(line))
                    .next()
                    .is_some()
            })
        } else {
            scope.selects_diagnostic(
                file,
                line.map(|line| Range {
                    start_line: line,
                    end_line: end.unwrap_or(line),
                })
                .as_ref(),
            )
        }
    };
    if issue.locations.is_empty() {
        selected(issue.file.as_deref(), issue.line, None)
    } else {
        issue
            .locations
            .iter()
            .any(|location| selected(location.file.as_deref(), location.line, location.end_line))
    }
}

fn count_key(issue: &Issue) -> ratchet::Key {
    ratchet::Key {
        tool: issue.tool.clone(),
        rule: issue.rule.clone(),
    }
}

fn require_diagnostics(data: &Data, mode: &str) -> Result<()> {
    if data.tests.is_some()
        || data.junit_retries.is_some()
        || !data.coverage.is_empty()
        || !data.coverage_files.is_empty()
        || !data.coverage_roots.is_empty()
        || data.coverage_producer.is_some()
        || data.branch_coverage
    {
        bail!("{mode} requires diagnostic counts, not tests or coverage");
    }
    Ok(())
}

#[cfg(test)]
#[path = "report_gate_tests.rs"]
mod tests;

fn fingerprint(issue: &Issue) -> String {
    if issue.tool.is_some() || !issue.locations.is_empty() {
        let mut locations: std::collections::BTreeSet<_> = issue
            .locations
            .iter()
            .map(|location| (&location.file, &location.symbol))
            .collect();
        if locations.is_empty() {
            locations.insert((&issue.file, &issue.symbol));
        }
        return snapshot::digest(
            serde_json::to_string(&(&issue.tool, &issue.rule, locations, &issue.message))
                .expect("serializable identity")
                .as_bytes(),
        );
    }
    let fields = [
        issue.rule.as_str(),
        issue.file.as_deref().unwrap_or(""),
        issue.symbol.as_deref().unwrap_or(""),
        issue.message.as_str(),
    ];
    // Preserve historical identities where NUL unambiguously separates
    // fields. JSON can also encode NUL inside a field. A JSON string array
    // has no raw NUL and cannot alias the location-set tuple above.
    if fields.iter().any(|field| field.contains('\0')) {
        return snapshot::digest(&serde_json::to_vec(&fields).expect("serializable fields"));
    }
    snapshot::digest(fields.join("\0").as_bytes())
}

fn normalize_issue(issue: &mut Issue, sources: &mut Sources<'_>, base: bool) -> Result<()> {
    for location in &mut issue.locations {
        sources.normalize_location(&mut location.file, location.line, location.end_line, base)?;
    }
    sources.normalize_location(&mut issue.file, issue.line, None, base)
}

fn select_location(
    issue: &Issue,
    displayed: &mut IssueLocation,
    matches: impl Fn(&IssueLocation) -> Result<bool>,
) -> Result<bool> {
    if issue.locations.is_empty() {
        return matches(displayed);
    }
    let mut unresolved = None;
    for location in &issue.locations {
        match matches(location) {
            Ok(true) => {
                *displayed = location.clone();
                return Ok(true);
            }
            Ok(false) => {}
            Err(error) => unresolved = Some(error),
        }
    }
    if let Some(error) = unresolved {
        return Err(error);
    }
    Ok(false)
}
