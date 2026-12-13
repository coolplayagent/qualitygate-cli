use crate::report_evidence::report_sources::Sources;
use crate::{
    adapters::{reports::Data, rules::diagnostic},
    config::{IncrementMode, ReportSpec},
    domain::{CheckResult, coverage::below_threshold},
    paths,
    snapshot::Snapshot,
};
use anyhow::{Context, Result, bail};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub(crate) fn apply(
    result: &mut CheckResult,
    spec: &ReportSpec,
    data: &Data,
    snapshot: &Snapshot,
    workspace: &Path,
    sources: &mut Sources<'_>,
) -> Result<IncrementMode> {
    let mut spec = spec.clone();
    if snapshot.delivery() {
        spec.mode = IncrementMode::ChangedLines;
    }
    if spec.coverage_paths.is_empty() {
        bail!("Coverage requires explicit coverage_paths");
    }
    if ![IncrementMode::Full, IncrementMode::ChangedLines].contains(&spec.mode) {
        bail!("Coverage supports full or changed_lines mode");
    }
    if spec.require_branch_coverage && !data.branch_coverage {
        bail!("Required branch coverage evidence is missing");
    }
    let mut builder = globset::GlobSetBuilder::new();
    for path in &spec.coverage_paths {
        builder.add(globset::Glob::new(path)?);
    }
    let matcher = builder.build()?;
    let scope = snapshot.scope_index();
    let expected: BTreeSet<_> = snapshot
        .files
        .keys()
        .filter(|path| {
            matcher.is_match(path)
                && scope.includes(path)
                && (spec.mode == IncrementMode::Full
                    || snapshot
                        .changes
                        .get(*path)
                        .is_some_and(|change| !change.added_lines.is_empty()))
        })
        .cloned()
        .collect();
    let mut mapped = BTreeMap::new();
    for file in data
        .coverage_files
        .iter()
        .chain(data.coverage.iter().map(|record| &record.file))
    {
        if !mapped.contains_key(file) {
            mapped.insert(
                file.clone(),
                map_source(file, data, snapshot, workspace, sources)?,
            );
        }
    }
    let mut inventory = BTreeSet::new();
    let mut budget = 16 * 1024 * 1024usize;
    for file in data
        .coverage_files
        .iter()
        .chain(data.coverage.iter().map(|record| &record.file))
    {
        budget = budget
            .checked_sub(mapped[file].len() * 6 + 256)
            .ok_or_else(|| anyhow::anyhow!("Mapped coverage exceeds its 16 MiB budget"))?;
    }
    for file in &data.coverage_files {
        inventory.insert(mapped[file].clone());
    }
    let mut records = BTreeMap::new();
    let mut counts = BTreeMap::new();
    for record in &data.coverage {
        let file = mapped[&record.file].clone();
        let lines = *counts.entry(file.clone()).or_insert_with(|| {
            snapshot.files[&file]
                .bytes
                .split_inclusive(|byte| *byte == b'\n')
                .count()
        });
        if record.line == 0
            || record.line > lines
            || record.branches_hit > record.branches_found
            || (record.excluded && (record.hits > 0 || record.branches_found > 0))
        {
            bail!(
                "Coverage record is outside checked source or has invalid counters: {file}:{}",
                record.line
            );
        }
        if records
            .insert((file.clone(), record.line), record)
            .is_some()
        {
            bail!(
                "Duplicate coverage record after source mapping: {file}:{}",
                record.line
            );
        }
        inventory.insert(file);
    }
    let missing: Vec<_> = expected.difference(&inventory).collect();
    if !missing.is_empty() {
        bail!(
            "Coverage report omitted sources in its configured scope: {}",
            missing.into_iter().cloned().collect::<Vec<_>>().join(", ")
        );
    }
    let mut total = 0usize;
    let mut hit = 0usize;
    let mut branches = 0usize;
    let mut branches_hit = 0usize;
    let mut excluded_lines = 0usize;
    for ((file, line), record) in records {
        if !expected.contains(&file) {
            continue;
        }
        if spec.mode == IncrementMode::ChangedLines
            && !snapshot.changes[&file].added_lines.contains(&line)
        {
            continue;
        }
        if record.excluded {
            excluded_lines += 1;
            continue;
        }
        total += 1;
        hit += usize::from(record.hits > 0);
        branches = branches
            .checked_add(record.branches_found)
            .ok_or_else(|| anyhow::anyhow!("Branch count overflow"))?;
        branches_hit = branches_hit
            .checked_add(record.branches_hit)
            .ok_or_else(|| anyhow::anyhow!("Branch count overflow"))?;
    }
    let percentage =
        |hit: usize, total: usize| (total > 0).then(|| hit as f64 * 100.0 / total as f64);
    let line_percent = percentage(hit, total);
    let branch_percent = percentage(branches_hit, branches);
    let floor = spec.minimum_coverage.unwrap_or(100.0);
    let target = spec.target_coverage.unwrap_or(floor);
    let below = |threshold| -> Result<bool> {
        Ok(below_threshold(hit, total, threshold)?
            || spec.require_branch_coverage && below_threshold(branches_hit, branches, threshold)?)
    };
    let (status, threshold) = if below(floor)? {
        ("below_floor", floor)
    } else if target > floor && below(target)? {
        ("below_target", target)
    } else {
        ("meets_target", target)
    };
    result.matched_entities = result
        .matched_entities
        .checked_add(total)
        .context("Matched entity count overflow while aggregating coverage reports")?;
    let evidence = serde_json::json!({"coverage_paths":spec.coverage_paths,"source_files":expected,"lines":total,"lines_hit":hit,"line_percent":line_percent,"branches":branches,"branches_hit":branches_hit,"branch_percent":branch_percent,"require_branch_coverage":spec.require_branch_coverage,"threshold":floor,"floor":floor,"target":target,"status":status,"no_executable_lines_selected":total == 0,"excluded_lines":excluded_lines,"branch_measurement":data.branch_coverage,"producer":data.coverage_producer,"report_source_roots":data.coverage_roots});
    result
        .metadata
        .insert(format!("{}:coverage", spec.path), evidence.clone());
    if status != "meets_target" {
        let identity = spec
            .target_coverage
            .map(|_| format!("coverage-threshold:{}", spec.path));
        let mut finding = diagnostic(
            &result.id,
            None,
            None,
            format!(
                "Coverage below {threshold}%: lines {hit}/{total} ({line_percent:?}), branches {branches_hit}/{branches} ({branch_percent:?})"
            ),
            evidence,
            "Add tests for the uncovered behavior and branches",
            identity.as_deref().unwrap_or("coverage-threshold"),
        );
        if spec.target_coverage.is_some() {
            finding.severity = Some(if status == "below_target" {
                crate::domain::Severity::Warning
            } else {
                crate::domain::Severity::Error
            });
        }
        result.diagnostics.push(finding);
    }
    Ok(spec.mode)
}

pub(crate) fn map_source(
    file: &str,
    data: &Data,
    snapshot: &Snapshot,
    workspace: &Path,
    sources: &mut Sources<'_>,
) -> Result<String> {
    if data.coverage_roots.is_empty() || Path::new(file).is_absolute() {
        return sources.map(file, false).map(str::to_owned);
    }
    let mut candidates = BTreeSet::new();
    for root in &data.coverage_roots {
        let candidate = Path::new(root).join(file);
        // On Windows a leading slash has a root but no drive prefix, so it is
        // not `is_absolute()`. Always try the known execution roots first;
        // only a genuinely relative candidate may bypass that confinement.
        let relative = candidate
            .strip_prefix(workspace)
            .or_else(|_| candidate.strip_prefix(&snapshot.root))
            .ok()
            .or_else(|| (!candidate.has_root()).then_some(candidate.as_path()));
        if let Some(relative) = relative
            && let Ok(path) = paths::from_native(relative)
            && snapshot.files.contains_key(&path)
        {
            candidates.insert(path);
        }
    }
    match candidates.len() {
        1 => Ok(candidates.into_iter().next().unwrap()),
        _ => bail!(
            "Coverage source roots cannot map a file uniquely to the checked snapshot: {file}"
        ),
    }
}
