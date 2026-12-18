//! Versioned project rules over snapshot, Git and language facts.

use crate::adapters::diagnostic_budget;
use crate::adapters::syntax;
use crate::report_evidence::report::diagnostic;
use crate::rule_catalog::custom_validation::{
    self, FileCheck, RuleBody, Selector, SubjectPatterns,
};
use crate::rule_engine::markers;
use crate::rule_engine::{evaluation_facts::BorrowedRuleFacts, operators_v2};
use crate::{
    config::{CustomRule, RuleSetting, rule_schema::ValidatedRule},
    domain::*,
    snapshot::Snapshot,
};
use anyhow::{Context, Result, bail};
use serde_json::json;
use std::{collections::BTreeMap, time::Instant};

mod expression_v3;
mod expression_v4;
mod file_inventory;
mod selection;

struct Subject {
    file: Option<String>,
    range: Option<Range>,
    identity: String,
    name: String,
    text: String,
    declaration: Option<String>,
    triggered: bool,
}

impl Subject {
    fn entity(&self) -> operators_v2::Entity<'_> {
        operators_v2::Entity {
            name: &self.name,
            text: &self.text,
            path: self.file.as_deref(),
            range: self.range.as_ref(),
        }
    }
}

/// Primary and named sources consume the same per-rule acquisition budget.
struct Inputs<'a> {
    declaration: Declaration<'a>,
    snapshot: &'a Snapshot,
    facts: &'a BorrowedRuleFacts<'a>,
    budget: selection::Budget,
}

impl Inputs<'_> {
    fn named(&mut self, name: &str) -> Result<Vec<Subject>> {
        let selector = match self.declaration {
            Declaration::Direct(rule) => {
                Selector::named(rule.sources.get(name).context("Unknown named selector")?)
            }
            Declaration::Validated(rule) => Selector::validated_named(rule, name)?,
        };
        self.collect(selector)
    }

    fn collect(&mut self, selector: Selector<'_>) -> Result<Vec<Subject>> {
        selection::collect(selector, self.snapshot, self.facts, &mut self.budget)
    }
}

pub fn evaluate(rule: &CustomRule, setting: &RuleSetting, snapshot: &Snapshot) -> CheckResult {
    evaluate_with_projects(rule, setting, snapshot, &[])
}

pub fn evaluate_with_projects(
    rule: &CustomRule,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    projects: &[ProjectFacts],
) -> CheckResult {
    evaluate_with_facts(rule, setting, snapshot, projects, None)
}

pub fn evaluate_with_facts(
    rule: &CustomRule,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    projects: &[ProjectFacts],
    provenance: Option<&crate::adapters::provenance::ProvenanceFacts>,
) -> CheckResult {
    evaluate_with_context(
        rule,
        setting,
        snapshot,
        &crate::rule_engine::evaluation_facts::RuleFacts {
            projects,
            provenance,
            ..Default::default()
        },
    )
}

pub fn evaluate_with_context(
    rule: &CustomRule,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    facts: &crate::rule_engine::evaluation_facts::RuleFacts<'_>,
) -> CheckResult {
    facts.with_borrowed_projects(|borrowed| evaluate_borrowed(rule, setting, snapshot, borrowed))
}

pub fn evaluate_borrowed(
    rule: &CustomRule,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    facts: &BorrowedRuleFacts<'_>,
) -> CheckResult {
    evaluate_rule(Declaration::Direct(rule), setting, snapshot, facts)
}

/// Reuse the declaration's prepared expression, never its facts or verdict.
pub fn evaluate_validated(
    rule: &ValidatedRule<'_>,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    facts: &BorrowedRuleFacts<'_>,
) -> CheckResult {
    evaluate_rule(Declaration::Validated(rule), setting, snapshot, facts)
}

// Keep the declaration and its expression together until fixed assertions finish.
#[derive(Clone, Copy)]
enum Declaration<'a> {
    Direct(&'a CustomRule),
    Validated(&'a ValidatedRule<'a>),
}

impl<'a> Declaration<'a> {
    fn definition(self) -> &'a CustomRule {
        match self {
            Self::Direct(rule) => rule,
            Self::Validated(rule) => rule.definition(),
        }
    }

    fn primary(self) -> Selector<'a> {
        match self {
            Self::Direct(rule) => Selector::primary(rule),
            Self::Validated(rule) => Selector::validated_primary(rule),
        }
    }
}

fn evaluate_rule(
    declaration: Declaration<'_>,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    facts: &BorrowedRuleFacts<'_>,
) -> CheckResult {
    let rule = declaration.definition();
    let mut result = CheckResult::pending(&rule.id, setting.required, setting.severity);
    result.rule_version = rule.version;
    let evaluation = facts
        .bind_evidence(snapshot, setting, &mut result)
        .and_then(|()| run(declaration, snapshot, facts, &mut result));
    match evaluation {
        Ok(()) => result.complete(),
        Err(error) => result.block(ExecutionStatus::Blocked, format!("{error:#}")),
    }
    result
}

/// Every custom diagnostic carries the same rule identity and consumes one output budget.
struct Report<'a> {
    rule: &'a CustomRule,
    result: &'a mut CheckResult,
    output: diagnostic_budget::Budget,
}

impl<'a> Report<'a> {
    fn new(rule: &'a CustomRule, result: &'a mut CheckResult) -> Self {
        Self {
            rule,
            result,
            output: diagnostic_budget::Budget::default(),
        }
    }

    fn violation(
        &mut self,
        path: Option<&str>,
        range: Option<Range>,
        message: impl Into<String>,
        evidence: serde_json::Value,
        identity: &str,
    ) -> Result<()> {
        self.output.push(
            self.result,
            diagnostic(
                &self.rule.id,
                path,
                range,
                message.into(),
                evidence,
                &self.rule.fix,
                identity,
            ),
        )
    }

    fn record_selection(&mut self, selector: Selector<'_>, matched: usize, triggered: usize) {
        self.result.matched_entities = matched;
        let metadata = &mut self.result.metadata;
        metadata.insert(
            "retained_marker_entities".into(),
            json!(matched - triggered),
        );
        let mode = if selector.file_inventory() {
            "full_files"
        } else {
            "entity_changes"
        };
        metadata.insert("increment_mode".into(), json!(mode));
        metadata.insert("change".into(), json!(selector.change()));
        metadata.insert(
            "requires_capabilities".into(),
            json!(selector.requires_capabilities),
        );
    }

    fn expression(
        &mut self,
        passed: bool,
        outcome: impl serde::Serialize,
        message: &str,
    ) -> Result<()> {
        let outcome = serde_json::to_value(outcome)?;
        if !passed {
            self.violation(
                None,
                None,
                message,
                json!({"assertion":"expression","outcome":outcome}),
                "expression",
            )?;
        }
        self.result.metadata.insert("expression".into(), outcome);
        Ok(())
    }
}

fn run(
    declaration: Declaration<'_>,
    snapshot: &Snapshot,
    facts: &BorrowedRuleFacts<'_>,
    result: &mut CheckResult,
) -> Result<()> {
    let rule = declaration.definition();
    let mut report = Report::new(rule, result);
    let mut inputs = Inputs {
        declaration,
        snapshot,
        facts,
        budget: selection::Budget::new(),
    };
    let selector = declaration.primary();
    let subjects = inputs.collect(selector)?;
    let triggered = subjects.iter().filter(|subject| subject.triggered).count();
    report.record_selection(selector, subjects.len(), triggered);
    if let Declaration::Direct(rule) = declaration {
        custom_validation::validate_file_assertions(rule, FileCheck::Selected(subjects.len()))?;
    }
    if selector.file_inventory() {
        file_inventory::measure(snapshot, &subjects, inputs.budget.deadline(), &mut report)?;
    }
    check_subjects(&inputs, &subjects, &mut report)?;
    if let Some(required) = &rule.then.require_dependency {
        check_dependencies(&inputs, &subjects, required, &mut report)?;
    }
    check_counts(selector, triggered, &mut report)?;
    inputs.budget.check()?;

    // Retain fixed-assertion diagnostics even if a typed expression cannot finish.
    check_expression(&mut inputs, &subjects, &mut report)
}

fn triggered_entities(subjects: &[Subject]) -> Vec<operators_v2::Entity<'_>> {
    subjects
        .iter()
        .filter(|s| s.triggered)
        .map(Subject::entity)
        .collect()
}

fn check_expression(
    inputs: &mut Inputs<'_>,
    subjects: &[Subject],
    report: &mut Report<'_>,
) -> Result<()> {
    let rule = report.rule;
    // Direct calls pay for type checking and regex compilation. The source
    // acquisition budget is separate from expression evaluation.
    let started = Instant::now();
    let compiled;
    let body = match inputs.declaration {
        Declaration::Direct(rule) => {
            compiled = RuleBody::from_definition(rule)?;
            &compiled
        }
        Declaration::Validated(rule) => RuleBody::from_validated(rule),
    };
    match body {
        RuleBody::V1 => {}
        RuleBody::V2(expression) => {
            let outcome = operators_v2::evaluate_program(
                expression,
                operators_v2::Facts {
                    entities: &triggered_entities(subjects),
                    complete: true,
                },
                started,
            )?;
            report.expression(
                outcome.passed,
                outcome,
                "Typed expression did not hold for the complete selected entity collection",
            )?;
        }
        RuleBody::V3(checked) => {
            let outcome = expression_v3::evaluate(inputs, subjects, checked, started.elapsed())?;
            report.expression(
                outcome.passed,
                outcome,
                "Typed expression did not hold for the complete named collections",
            )?;
            report.result.metadata.insert(
                "expression_inputs".into(),
                json!({"snapshot":inputs.snapshot.identity, "sources":rule.sources, "complete":true}),
            );
        }
        RuleBody::V4(checked) => {
            let outcome = expression_v4::evaluate(inputs, subjects, checked, started.elapsed())?;
            if !outcome.passed {
                report.violation(
                    None,
                    None,
                    "Typed assertion did not hold for the complete declared collections",
                    json!({"assertion":"v4","outcome":outcome}),
                    "assertion",
                )?;
            }
            let metadata = &mut report.result.metadata;
            metadata.insert("assertion".into(), serde_json::to_value(outcome)?);
            metadata.insert("assertion_inputs".into(), json!({
                "snapshot":inputs.snapshot.identity,"sources":rule.sources,"fact_sources":rule.fact_sources,"complete":true
            }));
        }
    }
    Ok(())
}

fn check_subjects(
    inputs: &Inputs<'_>,
    subjects: &[Subject],
    report: &mut Report<'_>,
) -> Result<()> {
    let rule = report.rule;
    let marker = custom_validation::required_marker(rule)?;
    let compiled;
    let SubjectPatterns {
        name,
        forbid,
        require,
    } = match inputs.declaration {
        Declaration::Direct(rule) => {
            compiled = SubjectPatterns::compile(&rule.then)?;
            &compiled
        }
        Declaration::Validated(rule) => SubjectPatterns::from_validated(rule),
    };
    inputs.budget.check()?;
    for subject in subjects {
        inputs.budget.check()?;
        let mut violation = |kind: &str, message: String| {
            report.violation(
                subject.file.as_deref(),
                subject.range.clone(),
                message,
                json!({
                    "symbol":subject.identity, "assertion":kind, "entity":rule.when.entity,
                    "declaration_only":rule.then.require_marker
                }),
                &format!("{}:{kind}", subject.identity),
            )
        };
        if subject.triggered {
            if name
                .as_ref()
                .is_some_and(|pattern| !pattern.is_match(&subject.name))
            {
                violation(
                    "name_pattern",
                    format!(
                        "{} does not match the configured name pattern",
                        subject.name
                    ),
                )?;
            }
            if forbid
                .as_ref()
                .is_some_and(|pattern| pattern.is_match(&subject.text))
            {
                violation(
                    "forbid_pattern",
                    "Entity contains text forbidden by this rule".into(),
                )?;
            }
            if require
                .as_ref()
                .is_some_and(|pattern| !pattern.is_match(&subject.text))
            {
                violation(
                    "require_pattern",
                    "Entity lacks text required by this rule".into(),
                )?;
            }
        }
        if let Some(marker) = marker
            && let Some(missing) = markers::missing_fields(marker, subject.declaration.as_deref())
        {
            violation(
                "require_marker",
                format!(
                    "Missing {} declaration or nonempty fields: {}",
                    marker.name,
                    missing.join(", ")
                ),
            )?;
        }
    }
    Ok(())
}

fn check_counts(selector: Selector<'_>, triggered: usize, report: &mut Report<'_>) -> Result<()> {
    let rule = report.rule;
    if !selector.file_inventory()
        && let Some(minimum) = rule.then.min_count
        && triggered < minimum
    {
        report.violation(None, None,
            format!("{triggered} matching entities is below min_count {minimum}"),
            json!({"assertion":"min_count", "count":triggered,"limit":minimum,"entity":rule.when.entity}),
            "min_count")?;
    }
    if let Some(maximum) = rule.then.max_count
        && triggered > maximum
    {
        report.violation(
            None,
            None,
            format!("{triggered} matching entities exceeds max_count {maximum}"),
            json!({"count":triggered,"maximum":maximum,"entity":rule.when.entity}),
            "max_count",
        )?;
    }
    Ok(())
}

type DependencyScope = BTreeMap<(String, String), Option<Range>>;

fn dependency_scope(
    inputs: &Inputs<'_>,
    selector: Selector<'_>,
    subjects: &[Subject],
) -> Result<DependencyScope> {
    let mut selected: DependencyScope = subjects
        .iter()
        .filter_map(|subject| {
            let path = subject.file.as_ref()?;
            Some((
                (path.clone(), subject.identity.clone()),
                subject.range.clone(),
            ))
        })
        .collect();
    let Some(marker) = selector.marker else {
        return Ok(selected);
    };

    // An unchanged marked test still needs its dependency after a manifest-only edit.
    let filters = selection::FileFilter::new(selector)?;
    let scope = inputs.snapshot.scope_index();
    let sources = syntax::TestSources::new(&inputs.snapshot.files, inputs.facts.syntax);
    for (path, file) in &inputs.snapshot.files {
        inputs.budget.check()?;
        if !scope.includes(path) || !filters.matches(path) {
            continue;
        }
        let Some(view) = sources.parse(path, &file.bytes, inputs.budget.deadline())? else {
            continue;
        };
        for test in &view.tests {
            inputs.budget.check()?;
            if markers::bound_declaration(
                marker,
                test,
                &view,
                path,
                false,
                inputs.facts.git_trailers,
            )?
            .is_some()
            {
                selected.insert(
                    (path.clone(), test.symbol.clone()),
                    Some(test.range.clone()),
                );
                if selected.len() > crate::domain::operator::MAX_ENTITIES {
                    bail!("Dependency scope exceeds analysis budget");
                }
            }
        }
    }
    Ok(selected)
}

fn dependency_coordinate<'a>(
    required: &'a crate::config::Dependency,
    ecosystem: &str,
) -> Result<(&'a str, String)> {
    if ecosystem == "python" {
        if required
            .group
            .as_deref()
            .is_some_and(|group| group != "pypi")
        {
            bail!("Python distribution assertions use the pypi group or omit group");
        }
        let name = required.artifact.parse::<pep508_rs::PackageName>()?;
        return Ok(("pypi", name.to_string()));
    }
    let group = required
        .group
        .as_deref()
        .filter(|group| !group.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("Maven dependency assertions require group and artifact"))?;
    Ok((group, required.artifact.clone()))
}

fn check_dependencies(
    inputs: &Inputs<'_>,
    subjects: &[Subject],
    required: &crate::config::Dependency,
    report: &mut Report<'_>,
) -> Result<()> {
    let selector = inputs.declaration.primary();
    // A direct caller can request a dependency without the catalog's capability declaration.
    if !selector.requires("dependency_resolution") {
        selection::require_projects(inputs.facts, inputs.snapshot)?;
    }
    let projects = inputs.facts.projects;
    let selected = dependency_scope(inputs, selector, subjects)?;
    report.result.metadata.insert(
        "dependency_scope".into(),
        json!({
            "mode":"selected_and_retained_marked_tests", "tests":selected.len(),
            "producers":projects.iter().map(|project| &project.producer_check).collect::<Vec<_>>()
        }),
    );
    for ((path, symbol), range) in selected {
        inputs.budget.check()?;
        let language = syntax::language(&path);
        let owners: Vec<_> = projects
            .iter()
            .filter(|project| {
                project.owns_test(&path)
                    && matches!(
                        (project.ecosystem.as_str(), language),
                        ("maven", Some("java")) | ("python", Some("python"))
                    )
            })
            .collect();
        let [project] = owners.as_slice() else {
            bail!(
                "Expected one resolved test module for {path}, found {}",
                owners.len()
            );
        };
        let (group, artifact) = dependency_coordinate(required, &project.ecosystem)?;
        if !project.has_test_dependency(group, &artifact) {
            report.violation(Some(&path), range,
                format!("Required test dependency {group}:{artifact} is not declared and resolved in the test environment of {}", project.coordinate),
                json!({
                    "assertion":"require_dependency", "symbol":symbol, "project":project.coordinate,
                    "manifest":project.manifest, "producer":project.producer_check, "group":group,"artifact":required.artifact
                }),
                &format!("{symbol}:require_dependency"))?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "scenario_tests.rs"]
mod scenario_tests;
