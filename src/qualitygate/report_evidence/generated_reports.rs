//! Fresh report collection and independently executed baseline analysis.

use crate::{
    adapters::reports::{self, Data},
    config::CommandCheck,
    domain::CheckResult,
    paths, runner,
    snapshot::{self, Snapshot},
};
use anyhow::{Context, Result, bail};
use std::{collections::BTreeMap, path::Path, sync::Arc, time::Duration};

#[cfg(test)]
#[path = "generated_reports_tests.rs"]
mod tests;

pub(crate) fn validate_outputs(
    check: &CommandCheck,
    files: &BTreeMap<String, snapshot::File>,
    baseline: bool,
) -> Result<()> {
    for name in check.file_outputs(baseline).chain(
        check
            .tool_facts
            .iter()
            .filter_map(|spec| spec.context_path.as_deref()),
    ) {
        let normalized = paths::relative(Path::new(name))?;
        if files.contains_key(&normalized) {
            bail!("Report output would overwrite a checked input: {name}");
        }
    }
    Ok(())
}

pub(crate) async fn prepare(
    check: &CommandCheck,
    workspace: &Path,
    files: &BTreeMap<String, snapshot::File>,
    baseline: bool,
) -> Result<()> {
    // Validate the entire inventory before creating directories or deleting files.
    validate_outputs(check, files, baseline)?;
    for project in &check.projects {
        if let crate::config::ProjectSpec::Python(project) = project {
            let target = paths::confined(workspace, Path::new(&project.install_target))?;
            match tokio::fs::symlink_metadata(target).await {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
                Ok(_) => {
                    bail!("Python installation target must be fresh and absent before the command")
                }
            }
            let report = paths::confined(workspace, Path::new(&project.install_report))?;
            tokio::fs::create_dir_all(
                report
                    .parent()
                    .context("Python report has no parent directory")?,
            )
            .await?;
        }
    }
    for name in check.file_outputs(baseline) {
        let path = paths::confined(workspace, Path::new(name))?;
        match tokio::fs::remove_file(&path).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("Cannot clear stale report: {name}"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) async fn collect(
    check: &CommandCheck,
    workspace: &Path,
    artifacts: &Path,
    snapshot: &Arc<Snapshot>,
    result: &mut CheckResult,
    stdout: &[u8],
) -> Result<bool> {
    Ok(
        collect_with_evidence(check, workspace, artifacts, snapshot, result, stdout)
            .await?
            .findings,
    )
}

#[derive(Default)]
pub(crate) struct CollectedReports {
    pub findings: bool,
    pub expected_case_gap: Option<String>,
    pub coverage: Option<crate::tool_evidence::contracts::CoverageEvidence>,
}

// One blocking worker owns one report and returns only its additions. Coverage
// availability is independent of the ordinary report gate's verdict.
struct ReportDelta {
    result: CheckResult,
    findings: bool,
    coverage: Result<Option<crate::tool_evidence::contracts::CoverageEvidence>>,
    gap: Option<String>,
    tests: Option<reports::Tests>,
    output_error: Option<anyhow::Error>,
    inventory: Option<Vec<u8>>,
}

pub(crate) async fn collect_with_evidence(
    check: &CommandCheck,
    workspace: &Path,
    artifacts: &Path,
    snapshot: &Arc<Snapshot>,
    result: &mut CheckResult,
    stdout: &[u8],
) -> Result<CollectedReports> {
    let mut baseline = if check
        .reports
        .iter()
        .any(|report| report.mode.needs_baseline())
    {
        baseline(check, artifacts, snapshot, result).await
    } else {
        Ok(BTreeMap::new())
    };
    let current = collect_current(
        check,
        workspace,
        artifacts,
        snapshot,
        result,
        stdout,
        &mut baseline,
    )
    .await;
    match (baseline, current) {
        (Err(baseline), Err(current)) => Err(baseline.context(format!(
            "Current report collection also failed: {current:#}"
        ))),
        (Err(baseline), Ok(_)) => Err(baseline),
        (Ok(_), current) => current,
    }
}

async fn collect_current(
    check: &CommandCheck,
    workspace: &Path,
    artifacts: &Path,
    snapshot: &Arc<Snapshot>,
    result: &mut CheckResult,
    stdout: &[u8],
    baseline: &mut Result<BTreeMap<usize, Data>>,
) -> Result<CollectedReports> {
    let mut collected = CollectedReports::default();
    let mut totals = reports::Tests::default();
    let mut budget = crate::adapters::diagnostic_budget::ReportBudget::default();
    if !check.reports.is_empty()
        && let Err(error) = budget.charge_batch(result)
    {
        budget.mark_incomplete(result);
        return Err(error);
    }
    let mut coverage_ambiguous = false;
    let mut coverage_bytes = 0usize;
    for (index, spec) in check.reports.iter().enumerate() {
        let bytes = if spec.from_stdout {
            bounded_stdout(stdout)?
        } else {
            read_report(workspace, &spec.path).await?
        };
        persist(artifacts, &format!("report-{index}"), &bytes, result).await?;
        // Retain current evidence even when the independent baseline failed.
        // The caller propagates that failure; no comparison uses an empty base.
        let Ok(baseline) = baseline else {
            continue;
        };
        let previous = baseline.remove(&index);
        let effectiveness = check.test_effectiveness.is_some();
        let configured_severity = check.severity;
        let spec = spec.clone();
        // Commit this report's additions only after validation succeeds. Keep
        // already retained artifacts and diagnostics out of the blocking task.
        let mut next = CheckResult::pending(&result.id, result.required, result.severity);
        next.matched_entities = result.matched_entities;
        next.execution.cwd.clone_from(&result.execution.cwd);
        let snapshot = Arc::clone(snapshot);
        let workspace = workspace.to_owned();
        let (delta, updated_budget) = tokio::task::spawn_blocking(move || -> Result<_> {
            if effectiveness {
                let cases = reports::test_cases::parse(&bytes, &snapshot, &workspace)?;
                let executed = cases
                    .iter()
                    .filter(|case| {
                        !matches!(
                            case.outcome,
                            crate::domain::test_effectiveness::TestOutcome::Skipped
                        )
                    })
                    .count();
                if executed < spec.minimum_tests.unwrap_or(1) {
                    anyhow::bail!("Test effectiveness report has insufficient executed tests");
                }
                let found = cases.iter().any(|case| {
                    matches!(
                        case.outcome,
                        crate::domain::test_effectiveness::TestOutcome::Failure { .. }
                            | crate::domain::test_effectiveness::TestOutcome::Error
                    )
                });
                next.matched_entities = executed;
                next.metadata
                    .insert("test_cases".into(), serde_json::to_value(&cases)?);
                return Ok((
                    ReportDelta {
                        result: next,
                        findings: found,
                        coverage: Ok(None),
                        gap: None,
                        tests: None,
                        output_error: None,
                        inventory: None,
                    },
                    budget,
                ));
            }
            let mut gap = None;
            let mut inventory = None;
            let data = if let Some(settings) = &spec.inventory {
                let report = reports::test_inventory::collect(
                    &bytes,
                    settings,
                    &snapshot,
                    &workspace,
                    next.execution.cwd.as_deref().unwrap_or("."),
                    &next.id,
                )?;
                gap = report.gap;
                next.metadata
                    .insert(format!("{}:inventory", spec.path), report.metadata);
                inventory = Some(report.artifact);
                report.data
            } else {
                let (data, cases) =
                    reports::parse_with_expected_cases(spec.format, &bytes, &spec.expected_cases)?;
                if !spec.expected_cases.is_empty() {
                    let (evidence, unresolved) = cases.evidence(&spec.path);
                    next.metadata
                        .insert(format!("{}:expected_cases", spec.path), evidence);
                    gap = unresolved;
                }
                data
            };
            let found = data.has_findings();
            let observed = data.tests.clone();
            let coverage = if coverage_ambiguous {
                Ok(None)
            } else {
                crate::report_evidence::coverage_observation::collect(
                    &data, &spec, &snapshot, &workspace, &next.id, &bytes,
                )
            };
            let output_error = match crate::report_evidence::report_gate::apply_with_budget(
                &mut next,
                &spec,
                data,
                previous,
                &snapshot,
                &workspace,
                &mut budget,
            ) {
                Err(error) if budget.exhausted() => Some(error),
                Err(error) => return Err(error),
                Ok(()) => None,
            };
            if let Some(configured) = configured_severity {
                for diagnostic in &mut next.diagnostics {
                    if diagnostic.severity == Some(crate::domain::Severity::Warning) {
                        diagnostic.severity = Some(configured);
                    }
                }
            }
            Ok((
                ReportDelta {
                    findings: found || !next.diagnostics.is_empty(),
                    result: next,
                    coverage,
                    gap,
                    tests: observed,
                    inventory,
                    output_error,
                },
                budget,
            ))
        })
        .await??;
        budget = updated_budget;
        let ReportDelta {
            result: next,
            findings,
            coverage,
            gap,
            tests,
            inventory,
            output_error,
        } = delta;
        if let Some(bytes) = inventory {
            persist(
                artifacts,
                &format!("report-{index}-inventory.json"),
                &bytes,
                result,
            )
            .await?;
        }
        if let Some(error) = output_error {
            // Preserve the bounded prefix and the raw artifact. Never commit
            // counters or a verdict for the unfinished report.
            result.diagnostics.extend(next.diagnostics);
            budget.mark_incomplete(result);
            return Err(error);
        }
        if let Some(observed) = tests {
            totals = sum_tests(totals, observed)?;
            result
                .metadata
                .insert("tests".into(), serde_json::to_value(&totals)?);
        }
        result.matched_entities = next.matched_entities;
        result.diagnostics.extend(next.diagnostics);
        result.metadata.extend(next.metadata);
        if collected.expected_case_gap.is_none() {
            collected.expected_case_gap = gap;
        }
        collected.findings |= findings;
        let coverage = coverage.and_then(|coverage| {
            if let Some(coverage) = coverage {
                coverage_bytes = coverage_bytes
                    .checked_add(serde_json::to_vec(&coverage)?.len())
                    .ok_or_else(|| anyhow::anyhow!("Typed coverage byte count overflow"))?;
                if coverage_bytes > 32 * 1024 * 1024 {
                    anyhow::bail!("Combined typed coverage exceeds 32 MiB");
                }
                crate::report_evidence::coverage_observation::merge(
                    &mut collected.coverage,
                    coverage,
                )?;
            }
            Ok(())
        });
        if let Err(error) = coverage {
            // Overlapping ordinary report gates retain their previous meaning.
            // They cannot furnish a single unambiguous coverage input to a
            // subsequent fact producer.
            coverage_ambiguous = true;
            collected.coverage = None;
            result.metadata.insert(
                "fact_coverage_unavailable".into(),
                format!("{error:#}").into(),
            );
        }
    }
    Ok(collected)
}

// Counts describe report records, not distinct identities across producers.
// Keep thresholds report-local and never partially commit an overflowing sum.
fn sum_tests(a: reports::Tests, b: reports::Tests) -> Result<reports::Tests> {
    let add = |x: usize, y| {
        x.checked_add(y)
            .context("Test counter overflow across reports")
    };
    Ok(reports::Tests {
        executed: add(a.executed, b.executed)?,
        skipped: add(a.skipped, b.skipped)?,
        failures: add(a.failures, b.failures)?,
        disabled: add(a.disabled, b.disabled)?,
        flaky: add(a.flaky, b.flaky)?,
    })
}

async fn baseline(
    check: &CommandCheck,
    artifacts: &Path,
    snapshot: &Arc<Snapshot>,
    result: &mut CheckResult,
) -> Result<BTreeMap<usize, Data>> {
    let base = Arc::new(snapshot::baseline(Arc::clone(snapshot)).await?);
    let workspace = snapshot::materialize_shared(Arc::clone(&base)).await?;
    let inputs = snapshot::InputGuard::for_snapshot(workspace.path(), Arc::clone(&base)).await?;
    result
        .metadata
        .insert("baseline_snapshot".into(), serde_json::json!(base.identity));
    let tools = crate::application::tool_evidence::collect(
        check,
        workspace.path(),
        artifacts,
        &base,
        result,
        true,
    )
    .await?;
    crate::application::tool_evidence::comparable(
        result
            .metadata
            .get("tools")
            .context("Current analyzer version evidence is missing")?,
        &tools,
    )?;
    prepare(check, workspace.path(), &base.files, true).await?;
    inputs
        .verify()
        .await
        .context("Baseline inputs changed during report preparation")?;
    let cwd = paths::confined(workspace.path(), Path::new(&check.cwd))?;
    let executable = runner::identity::executable(&check.argv[0], &cwd).await?;
    if result
        .metadata
        .get("command_executable")
        .and_then(|value| value.get("digest"))
        .and_then(serde_json::Value::as_str)
        != Some(executable.digest.as_str())
    {
        bail!("Baseline and current command executables differ");
    }
    let mut resolved_argv = check.argv.clone();
    resolved_argv[0] = executable.path.clone();
    let output = runner::capture(
        &resolved_argv,
        &cwd,
        None,
        Duration::from_secs(check.timeout_seconds),
    )
    .await?;
    persist(artifacts, "baseline-stdout", &output.stdout, result).await?;
    persist(artifacts, "baseline-stderr", &output.stderr, result).await?;
    result.metadata.insert("baseline_execution".into(), serde_json::json!({"argv":check.argv,"resolved_argv":resolved_argv,"executable":executable,"cwd":check.cwd,"snapshot":base.identity,"exit_code":output.exit_code,"started_at_ms":output.started_at_ms,"ended_at_ms":output.ended_at_ms,"duration_ms":output.duration_ms}));
    let after = runner::identity::executable(&check.argv[0], &cwd).await?;
    if after.path != executable.path || after.digest != executable.digest {
        bail!("Baseline command executable changed during execution");
    }
    crate::application::tool_evidence::verify(check, workspace.path(), &tools).await?;
    if let Err(error) = inputs.verify().await {
        result.metadata.insert("baseline_input_integrity".into(), serde_json::json!({"snapshot_digest":inputs.digest,"status":"invalid","reason":format!("{error:#}")}));
        bail!("Baseline command changed its checked inputs: {error:#}");
    }
    result.metadata.insert(
        "baseline_input_integrity".into(),
        serde_json::json!({"snapshot_digest":inputs.digest,"status":"verified"}),
    );
    if output.timed_out || output.exit_code.is_none() || output.capture_error.is_some() {
        bail!("Baseline analysis did not complete");
    }
    if output.exit_code != Some(check.expected_exit_code)
        && !output
            .exit_code
            .is_some_and(|code| check.findings_exit_codes.contains(&code))
    {
        bail!(
            "Baseline analyzer returned unexpected exit code {:?}",
            output.exit_code
        );
    }
    let mut reports = BTreeMap::new();
    let mut findings = false;
    for (index, spec) in check
        .reports
        .iter()
        .enumerate()
        .filter(|(_, report)| report.mode.needs_baseline())
    {
        let bytes = if spec.from_stdout {
            bounded_stdout(&output.stdout)?
        } else {
            read_report(
                workspace.path(),
                spec.baseline.as_deref().unwrap_or(&spec.path),
            )
            .await?
        };
        persist(
            artifacts,
            &format!("baseline-report-{index}"),
            &bytes,
            result,
        )
        .await?;
        let format = spec.format;
        let mut data =
            tokio::task::spawn_blocking(move || reports::parse(format, &bytes)).await??;
        findings |= data.has_findings();
        for issue in &mut data.issues {
            if let Some(file) = &issue.file
                && let Ok(relative) = Path::new(file).strip_prefix(workspace.path())
            {
                issue.file = Some(paths::from_native(relative)?);
            }
            for location in &mut issue.locations {
                if let Some(file) = &location.file
                    && let Ok(relative) = Path::new(file).strip_prefix(workspace.path())
                {
                    location.file = Some(paths::from_native(relative)?);
                }
            }
        }
        reports.insert(index, data);
    }
    if output
        .exit_code
        .is_some_and(|code| check.findings_exit_codes.contains(&code))
        && !findings
    {
        bail!("Baseline findings exit code is contradicted by reports without findings");
    }
    Ok(reports)
}

pub(crate) async fn read_report(workspace: &Path, name: &str) -> Result<Vec<u8>> {
    let path = paths::confined(workspace, Path::new(name))?;
    let metadata = tokio::fs::metadata(&path)
        .await
        .with_context(|| format!("Required report was not produced: {name}"))?;
    if !metadata.is_file() || metadata.len() > snapshot::MAX_FILE_BYTES as u64 {
        bail!("Report is not a bounded regular file: {name}");
    }
    use tokio::io::AsyncReadExt;
    let mut bytes = Vec::new();
    tokio::fs::File::open(path)
        .await?
        .take(snapshot::MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() > snapshot::MAX_FILE_BYTES {
        bail!("Report grew beyond its size budget: {name}");
    }
    Ok(bytes)
}

fn bounded_stdout(bytes: &[u8]) -> Result<Vec<u8>> {
    if bytes.len() > snapshot::MAX_FILE_BYTES {
        bail!("Stdout report exceeds its size budget");
    }
    Ok(bytes.to_vec())
}

async fn persist(
    directory: &Path,
    name: &str,
    bytes: &[u8],
    result: &mut CheckResult,
) -> Result<()> {
    let artifact =
        crate::application::evidence::persist(directory, &result.id, name, bytes).await?;
    result.execution.artifacts.push(artifact);
    Ok(())
}
