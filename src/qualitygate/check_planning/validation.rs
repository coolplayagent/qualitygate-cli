//! Validate policy structure before planning. Preserve declaration order for diagnostics.
use super::{dependencies, python, runtime_validation, tool_facts, trigger_selection};
use crate::{
    config::{
        CheckKind, CommandCheck, Config, ExpectedJUnitCase, IncrementMode, InventoryRunner,
        RULESETS, ReportFormat, ReportSpec, constraints,
    },
    paths,
    snapshot_scope::exclusions,
};
use anyhow::{Result, bail};
use std::{collections::BTreeSet, path::Path};

pub(crate) fn validate(config: &Config) -> Result<()> {
    layout(config, true)
}

pub(crate) fn layout(config: &Config, resolved: bool) -> Result<()> {
    validate_reserved_checks(config)?;
    crate::config::ledger::validate(&config.rules, &config.suppressions, &config.exceptions)?;
    crate::config::constraint_inventory::validate(config)?;
    crate::config::agent_contract::validate(config)?;
    runtime_validation::validate(&config.requires)?;
    exclusions::matcher(&config.exclude)?;
    exclusions::matcher(&config.unstructured_documents.retain)
        .map_err(|error| anyhow::anyhow!("unstructured_documents.retain: {error}"))?;
    crate::config::categories::validate(config)?;
    validate_rules(config)?;
    let ids = validate_checks(config)?;
    validate_profiles(config, &ids, resolved)?;
    validate_dependencies(config)?;
    if let Some(path) = &config.custom_rules {
        let normalized = paths::relative(Path::new(path))?;
        if normalized == "." || normalized.is_empty() || normalized != path.trim_end_matches('/') {
            bail!("custom_rules must be a normalized repository subdirectory");
        }
    }
    for path in &config.verification_assets {
        globset::Glob::new(path)?;
    }
    Ok(())
}

fn validate_reserved_checks(config: &Config) -> Result<()> {
    if let Some(settings) = &config.architecture {
        let id = crate::architecture_model::model::CHECK_ID;
        if config.rules.contains_key(id) || config.checks.iter().any(|check| check.id == id) {
            return Err(crate::architecture_model::model::ValidationErrors::single(
                "architecture.invalid_inventory",
                id,
                format!("Check ID {id} is reserved for configured architecture coverage"),
            )
            .into());
        }
        crate::architecture_model::inventory::validate_settings(settings)?;
    }
    let mut languages = BTreeSet::new();
    for name in &config.languages {
        crate::domain::language::require_syntax_capabilities(name, &[])?;
        if !languages.insert(name) {
            bail!("Duplicate language in languages: {name}");
        }
    }
    let id = crate::domain::language::ALLOW_LIST_CHECK;
    if !languages.is_empty()
        && (config.rules.contains_key(id) || config.checks.iter().any(|check| check.id == id))
    {
        bail!("Check ID {id} is reserved for the configured language allowlist");
    }
    Ok(())
}

fn validate_rules(config: &Config) -> Result<()> {
    if config.rule_lifecycle.len() > 512 {
        bail!("Rule lifecycle inventory exceeds 512 records");
    }
    for (id, lifecycle) in &config.rule_lifecycle {
        validate_id(id)?;
        lifecycle.validate().map_err(anyhow::Error::msg)?;
        if !config.rules.contains_key(id) {
            bail!("Rule lifecycle requires an explicit rule setting: {id}");
        }
    }
    if config.schema_version != 1 {
        bail!(
            "Unsupported configuration schema_version: {}",
            config.schema_version
        );
    }
    if config.source_reviews.len() > 1024 {
        bail!("Source review inventory exceeds 1024 records");
    }
    let mut review_ids = BTreeSet::new();
    for (id, review) in &config.source_reviews {
        validate_id(id)?;
        review.validate().map_err(anyhow::Error::msg)?;
        if !config.rules.contains_key(id) || !review_ids.insert(&review.id) {
            bail!("Source reviews require configured rule keys and distinct review IDs");
        }
    }
    let mut packages = BTreeSet::new();
    for package in &config.rulesets {
        if !RULESETS.contains(&package.as_str()) || !packages.insert(package) {
            bail!("Unknown or duplicate ruleset: {package}");
        }
    }
    for (id, rule) in &config.rules {
        validate_id(id)?;
        if let Some(provenance) = &rule.provenance {
            let path = &provenance.evidence_file;
            if path.is_empty() || paths::relative(Path::new(path))? != *path {
                bail!("Provenance evidence_file requires a normalized relative file path");
            }
        }
        if let Some(source) = &rule.source {
            constraints::source(source)?;
        }
    }
    Ok(())
}

fn validate_checks(config: &Config) -> Result<BTreeSet<&str>> {
    let mut ids: BTreeSet<&str> = config.rules.keys().map(String::as_str).collect();
    for check in &config.checks {
        trigger_selection::validate(check)?;
        runtime_validation::validate_env(&check.required_env)?;
        validate_id(&check.id)?;
        crate::config::compatibility::validate(check)?;
        crate::config::test_effectiveness::validate(check)?;
        tool_facts::validate(check, config)?;
        if !ids.insert(&check.id) {
            bail!("Duplicate check id: {}", check.id);
        }
        validate_execution_fields(check)?;
        let outputs = validate_projects(check)?;
        validate_tools(check)?;
        validate_reports(check, outputs)?;
    }
    Ok(ids)
}

fn has_program(argv: &[String]) -> bool {
    argv.first()
        .is_some_and(|program| !program.trim().is_empty())
}

fn validate_execution_fields(check: &CommandCheck) -> Result<()> {
    if check.kind == CheckKind::Command && !has_program(&check.argv) {
        bail!("Command {} needs nonempty argv", check.id);
    }
    if let Some(path) = &check.evidence_file
        && (check.kind != CheckKind::Manual
            || path.is_empty()
            || paths::relative(Path::new(path))? != *path)
    {
        bail!("evidence_file requires a manual check and a normalized relative file path");
    }
    if check.kind == CheckKind::Manual
        && (!check.argv.is_empty()
            || !check.required_env.is_empty()
            || !check.tools.is_empty()
            || !check.reports.is_empty()
            || !check.projects.is_empty()
            || !check.required_args.is_empty()
            || !check.findings_exit_codes.is_empty()
            || check.expected_exit_code != 0
            || check.cwd != ".")
    {
        bail!("Manual checks consume signed records, not command execution fields");
    }
    if check.timeout_seconds == 0 || check.timeout_seconds > 86_400 {
        bail!("Check {} timeout_seconds must be 1..86400", check.id);
    }
    paths::relative(Path::new(&check.cwd))?;
    Ok(())
}

/// Project and report paths occupy the same workspace for a given command.
fn validate_projects(check: &CommandCheck) -> Result<BTreeSet<String>> {
    let mut outputs = BTreeSet::new();
    let mut roots = BTreeSet::new();
    for project in &check.projects {
        let root = paths::relative(Path::new(project.root()))?;
        if project.root().is_empty()
            || (project.root() != "." && root != project.root())
            || !roots.insert(root)
        {
            bail!("Project roots must be unique and normalized");
        }
        for path in project.outputs() {
            let normalized = paths::relative(Path::new(path))?;
            if normalized.is_empty() || normalized != path || !outputs.insert(normalized) {
                bail!("Project output paths must be distinct normalized files");
            }
        }
    }
    if !check.projects.is_empty()
        && (check.kind != CheckKind::Command
            || check.expected_exit_code != 0
            || !check.findings_exit_codes.is_empty()
            || check
                .reports
                .iter()
                .any(|report| report.mode != IncrementMode::Full))
    {
        bail!("Project facts require successful commands and full reports");
    }
    crate::config::project_rules::validate_usage_command(check)?;
    python::validate(check)?;
    Ok(outputs)
}

fn validate_tools(check: &CommandCheck) -> Result<()> {
    let mut tools = BTreeSet::new();
    for tool in &check.tools {
        validate_id(&tool.id)?;
        if !(1..=60).contains(&tool.timeout_seconds) {
            bail!("Tool version timeout_seconds must be 1..60: {}", tool.id);
        }
        if !tools.insert(&tool.id) || !has_program(&tool.argv) {
            bail!(
                "Tool version probes need unique IDs and nonempty argv: {}",
                check.id
            );
        }
        for path in &tool.inputs {
            paths::relative(Path::new(path))?;
        }
    }
    Ok(())
}

fn validate_reports(check: &CommandCheck, mut outputs: BTreeSet<String>) -> Result<()> {
    let mut findings = BTreeSet::new();
    for code in &check.findings_exit_codes {
        if (check.reports.is_empty() && check.tool_facts.is_none())
            || *code == check.expected_exit_code
            || !findings.insert(code)
        {
            bail!(
                "findings_exit_codes needs reports and distinct non-success codes: {}",
                check.id
            );
        }
    }
    if check
        .reports
        .iter()
        .filter(|report| report.from_stdout)
        .count()
        > 1
    {
        bail!("A command may declare only one stdout report");
    }
    for report in &check.reports {
        let normalized = paths::relative(Path::new(&report.path))?;
        if !outputs.insert(normalized.clone()) {
            bail!("Check output paths must be distinct after normalization: {normalized}");
        }
        validate_report(check, report)?;
    }
    if check
        .reports
        .iter()
        .any(|report| report.mode.needs_baseline())
    {
        // Baseline execution has its own workspace, but every file output
        // within that execution must still have a distinct identity.
        let mut baseline_outputs = BTreeSet::new();
        for path in check.file_outputs(true) {
            let normalized = paths::relative(Path::new(path))?;
            if !baseline_outputs.insert(normalized.clone()) {
                bail!("Baseline output paths must be distinct after normalization: {normalized}");
            }
        }
    }
    Ok(())
}

fn validate_report(check: &CommandCheck, report: &ReportSpec) -> Result<()> {
    if report.format == ReportFormat::TestInventory || report.inventory.is_some() {
        validate_test_inventory(check, report)?;
    }
    if report.format == ReportFormat::CargoClippy && !report.from_stdout {
        bail!("cargo_clippy reports require from_stdout: true");
    }
    if report.format == ReportFormat::Javac && report.from_stdout {
        bail!("javac reports require a fresh file produced by javac -Xstdout");
    }
    if let Some(baseline) = &report.baseline {
        paths::relative(Path::new(baseline))?;
    }
    if !report.expected_cases.is_empty() || report.maximum_flaky_tests.is_some() {
        validate_expected_cases(report, check)?;
    }
    if report.minimum_tests == Some(0) {
        bail!("minimum_tests must be at least one");
    }
    validate_coverage(report)?;
    if report.mode.needs_baseline() && report.baseline.is_none() {
        bail!("new_diagnostics and ratchet require a baseline report");
    }
    if report.mode == IncrementMode::Ratchet
        && (report.format == ReportFormat::Junit || report.minimum_tests.is_some())
    {
        bail!("ratchet requires diagnostic counts, not test statistics");
    }
    if report.mode == IncrementMode::Project
        && (report.format == ReportFormat::Junit
            || report.minimum_tests.is_some()
            || report.baseline.is_some())
    {
        bail!("project mode requires diagnostic reports without a baseline");
    }
    Ok(())
}

fn validate_coverage(report: &ReportSpec) -> Result<()> {
    if [
        ReportFormat::Lcov,
        ReportFormat::Cobertura,
        ReportFormat::CoveragePy,
        ReportFormat::Jacoco,
    ]
    .contains(&report.format)
        || report.minimum_coverage.is_some()
        || !report.coverage_paths.is_empty()
    {
        if report.coverage_paths.is_empty() {
            bail!("Coverage requires explicit coverage_paths for its source inventory");
        }
        for path in &report.coverage_paths {
            globset::Glob::new(path)?;
        }
        if ![IncrementMode::Full, IncrementMode::ChangedLines].contains(&report.mode) {
            bail!("Coverage supports full or changed_lines mode");
        }
    }
    if report
        .minimum_coverage
        .is_some_and(|number| !number.is_finite() || !(0.0..=100.0).contains(&number))
    {
        bail!("Coverage threshold must be finite and within 0..100");
    }
    if let Some(target) = report.target_coverage
        && !report
            .minimum_coverage
            .is_some_and(|floor| (floor..=100.0).contains(&target))
    {
        bail!("target_coverage requires minimum_coverage <= target_coverage <= 100");
    }
    Ok(())
}

fn validate_profiles(config: &Config, ids: &BTreeSet<&str>, resolved: bool) -> Result<()> {
    for (name, profile) in &config.profiles {
        if !["quick", "full"].contains(&name.as_str()) {
            bail!("Unknown profile: {name}");
        }
        let mut included = BTreeSet::new();
        for id in &profile.include {
            if !ids.contains(id.as_str()) || !included.insert(id) {
                bail!("Unknown or repeated check {id} in profile {name}");
            }
        }
        if name == "full" && resolved {
            for (id, required) in config
                .rules
                .iter()
                .map(|(id, rule)| (id, rule.enabled && rule.required))
                .chain(
                    config
                        .checks
                        .iter()
                        .map(|check| (&check.id, check.required)),
                )
            {
                if required && !included.contains(id) {
                    bail!("full profile omits required check: {id}");
                }
            }
        }
    }
    Ok(())
}

fn validate_dependencies(config: &Config) -> Result<()> {
    dependencies::Graph::new(
        config
            .rules
            .iter()
            .map(|(id, rule)| (id.as_str(), rule.depends_on.as_slice()))
            .chain(
                config
                    .checks
                    .iter()
                    .map(|check| (check.id.as_str(), check.depends_on.as_slice())),
            ),
    )?
    .order()?;
    Ok(())
}

fn validate_expected_cases(report: &ReportSpec, check: &CommandCheck) -> Result<()> {
    if report.format != ReportFormat::Junit
        || report.mode != IncrementMode::Full
        || check.test_effectiveness.is_some()
    {
        bail!("expected_cases and maximum_flaky_tests require an ordinary full JUnit report");
    }
    ExpectedJUnitCase::validate_set(&report.expected_cases)
}

impl ExpectedJUnitCase {
    /// Validate the same bounded identity set for policy and direct adapter callers.
    pub fn validate_set(cases: &[Self]) -> Result<()> {
        use crate::domain::test_effectiveness::valid_case_field;

        if cases.len() > 256 {
            bail!("expected_cases exceeds 256 selectors per report");
        }
        let mut identities = BTreeSet::new();
        for case in cases {
            if !valid_case_field(&case.classname) || !valid_case_field(&case.name) {
                bail!(
                    "expected_cases needs nonempty exact classname and name strings of at most 1024 bytes without control characters or surrounding whitespace"
                );
            }
            if !identities.insert((&case.classname, &case.name)) {
                bail!(
                    "Duplicate expected_cases selector: {}#{}",
                    case.classname,
                    case.name
                );
            }
        }
        Ok(())
    }
}

pub(crate) fn validate_id(id: &str) -> Result<()> {
    constraints::id(id)
}

#[cfg(test)]
#[path = "validation_scenario_tests.rs"]
mod scenario_tests;

fn validate_test_inventory(check: &CommandCheck, report: &ReportSpec) -> Result<()> {
    let Some(spec) = &report.inventory else {
        bail!("test_inventory requires inventory settings");
    };
    if report.format != ReportFormat::TestInventory
        || check.kind != CheckKind::Command
        || check.expected_exit_code != 0
        || report.mode != IncrementMode::Full
        || report.baseline.is_some()
        || report.minimum_coverage.is_some()
        || report.target_coverage.is_some()
        || !report.coverage_paths.is_empty()
        || !report.expected_cases.is_empty()
        || report.maximum_flaky_tests.is_some()
        || check.test_effectiveness.is_some()
    {
        bail!(
            "inventory requires a full test_inventory command report without other report contracts"
        );
    }
    if spec.runner == InventoryRunner::GoogleTest && report.minimum_tests.is_some() {
        bail!("GoogleTest listing cannot prove minimum_tests execution");
    }
    if !check.tools.iter().any(|tool| tool.id == spec.tool_id)
        || spec.tool_version.trim().is_empty()
        || spec.tool_version.trim() != spec.tool_version
        || spec.tool_version.len() > 4096
    {
        bail!("Test inventory requires a declared tool_id and exact tool_version");
    }
    if !(1..=128).contains(&spec.paths.len()) {
        bail!("Test inventory requires 1..128 source paths");
    }
    for path in &spec.paths {
        if path.trim().is_empty() || path.len() > 1024 || paths::relative(Path::new(path))? != *path
        {
            bail!("Invalid test inventory path");
        }
        globset::Glob::new(path)?;
    }
    if !(1..=50_000).contains(&spec.minimum_instances.unwrap_or(1))
        || spec.required_instances.len() > 4096
    {
        bail!(
            "Test inventory allows 1..50000 minimum_instances and at most 4096 required_instances"
        );
    }
    let mut seen = BTreeSet::new();
    for id in &spec.required_instances {
        if id.trim().is_empty()
            || id.len() > 4096
            || id.contains(['\n', '\r', '\0'])
            || !seen.insert(id)
        {
            bail!("Test inventory required_instances must be distinct bounded identities");
        }
    }
    spec.names()?;
    Ok(())
}
