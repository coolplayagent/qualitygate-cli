//! Deterministic repository rules over immutable snapshots.

#[cfg(test)]
#[path = "builtin_limits_tests.rs"]
mod builtin_limits_tests;

use crate::{config::RuleSetting, domain::*, snapshot::Snapshot};
use anyhow::{Context, Result, bail};
use globset::{Glob, GlobSet, GlobSetBuilder};
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};

pub use crate::report_evidence::report::diagnostic;

pub fn evaluate(id: &str, setting: &RuleSetting, snapshot: &Snapshot) -> CheckResult {
    evaluate_as(id, id, setting, snapshot)
}

pub fn evaluate_as(
    id: &str,
    implementation: &str,
    setting: &RuleSetting,
    snapshot: &Snapshot,
) -> CheckResult {
    evaluate_with_projects(id, implementation, setting, snapshot, &[])
}

pub fn evaluate_with_projects(
    id: &str,
    implementation: &str,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    projects: &[ProjectFacts],
) -> CheckResult {
    evaluate_with_facts(id, implementation, setting, snapshot, projects, None)
}

pub fn evaluate_with_facts(
    id: &str,
    implementation: &str,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    projects: &[ProjectFacts],
    provenance: Option<&crate::adapters::provenance::ProvenanceFacts>,
) -> CheckResult {
    evaluate_with_context(
        id,
        implementation,
        setting,
        snapshot,
        &crate::rule_engine::evaluation_facts::RuleFacts {
            projects,
            provenance,
            git_trailers: None,
            syntax: None,
            tool_facts: None,
        },
    )
}

pub fn evaluate_with_context(
    id: &str,
    implementation: &str,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    facts: &crate::rule_engine::evaluation_facts::RuleFacts<'_>,
) -> CheckResult {
    evaluate_with_guidance(id, implementation, setting, snapshot, facts, None)
}

/// Evaluate with literal presentation owned by the selected builtin definition.
pub fn evaluate_with_guidance(
    id: &str,
    implementation: &str,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    facts: &crate::rule_engine::evaluation_facts::RuleFacts<'_>,
    guidance: Option<&crate::domain::rule_guidance::Diagnostic>,
) -> CheckResult {
    facts.with_borrowed_projects(|borrowed| {
        evaluate_borrowed(id, implementation, setting, snapshot, borrowed, guidance)
    })
}

pub fn evaluate_borrowed(
    id: &str,
    implementation: &str,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    facts: &crate::rule_engine::evaluation_facts::BorrowedRuleFacts<'_>,
    guidance: Option<&crate::domain::rule_guidance::Diagnostic>,
) -> CheckResult {
    evaluate_bound(id, implementation, setting, snapshot, facts, guidance, None)
}

pub fn evaluate_bound(
    id: &str,
    implementation: &str,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    facts: &crate::rule_engine::evaluation_facts::BorrowedRuleFacts<'_>,
    guidance: Option<&crate::domain::rule_guidance::Diagnostic>,
    architecture: Option<&crate::rule_engine::evaluation_facts::ArchitectureFacts>,
) -> CheckResult {
    let (projects, provenance) = (facts.projects, facts.provenance);
    let mut result = crate::adapters::diagnostic_budget::BuiltinResult::new(CheckResult::pending(
        id,
        setting.required,
        setting.severity,
    ));
    let evaluation = (|| -> Result<()> {
        if let Some(guidance) = guidance {
            anyhow::ensure!(
                implementation == "source-pattern",
                "Builtin diagnostic presentation is supported only by source-pattern"
            );
            guidance.validate()?;
        }
        if let Some(facts) = provenance {
            facts.ensure_binding(snapshot, id)?;
        }
        if setting.provenance.is_some() && provenance.is_none() {
            bail!("Configured provenance evidence is unavailable");
        }
        if let Some(git) = facts.git_trailers {
            git.ensure_binding(snapshot)?;
            result
                .metadata
                .insert("git_trailers".into(), git.evidence().clone());
        }
        match implementation {
            "dependency-graph" => {
                let architecture =
                    architecture.context("dependency-graph requires an architecture inventory")?;
                let params =
                    crate::domain::rule_parameters::DependencyGraphParameters::from_parameters(
                        &setting.parameters,
                    )?;
                params.validate_elements(
                    architecture
                        .model
                        .inventory()
                        .elements
                        .iter()
                        .map(|e| e.id.as_str()),
                )?;
                crate::builtin_rules::dependency_graph::evaluate(
                    &mut result,
                    snapshot,
                    &architecture.model,
                    architecture.changed_policy_path(snapshot, id),
                    &params,
                )
            }
            "artifact-hygiene" => {
                crate::builtin_rules::artifact_hygiene::evaluate(&mut result, setting, snapshot)
            }
            "line-ending" => line_endings(&mut result, snapshot),
            "commit-message" => commits(&mut result, setting, snapshot),
            "test-annotation-dependency" => {
                crate::builtin_rules::builtin_conventions::annotation_dependency(
                    &mut result,
                    setting,
                    snapshot,
                    projects,
                    facts.syntax,
                )
            }
            "file-pattern" | "file-syntax" => {
                crate::builtin_rules::builtin_conventions::file_pattern(
                    &mut result,
                    setting,
                    snapshot,
                    implementation == "file-syntax",
                    facts.syntax,
                )
            }
            "shell-shebang" | "shell-commented-code" => {
                crate::builtin_rules::shell_conventions::evaluate(
                    implementation,
                    &mut result,
                    setting,
                    snapshot,
                )
            }
            "diff-size" => diff_size(&mut result, setting, snapshot),
            "module-boundary" => crate::builtin_rules::project_checks::module_boundary(
                &mut result,
                setting,
                snapshot,
                projects,
            ),
            "used-undeclared" => crate::builtin_rules::project_checks::used_undeclared(
                &mut result,
                setting,
                snapshot,
                projects,
            ),
            "language-syntax" => crate::builtin_rules::language_syntax::evaluate(
                &mut result,
                setting,
                snapshot,
                facts.syntax,
            ),
            "native-syntax" => crate::builtin_rules::native_syntax::evaluate(
                &mut result,
                setting,
                snapshot,
                facts.syntax,
            ),
            "source-pattern" => source_patterns(&mut result, setting, snapshot, guidance),
            "test-naming"
            | "test-naming-strict"
            | "parameterized-tests"
            | "comment-language"
            | "ai-code-traceability"
            | "import-boundary" => crate::builtin_rules::structure_rules::evaluate_with_provenance(
                implementation,
                &mut result,
                setting,
                snapshot,
                facts,
            ),
            _ => Err(anyhow::anyhow!("Unknown or unavailable rule: {id}")),
        }
    })()
    .and_then(|()| result.check_deadline());
    match evaluation {
        Ok(()) if result.execution.status == ExecutionStatus::Blocked => {}
        Ok(()) if result.verdict != Some(Verdict::Skipped) => result.complete(),
        Ok(()) => {}
        Err(error) => {
            if implementation == "dependency-graph" {
                result.diagnostics.clear();
            }
            result.block(ExecutionStatus::Blocked, error.to_string());
        }
    }
    result.finish()
}

fn line_endings(
    result: &mut crate::adapters::diagnostic_budget::BuiltinResult,
    snapshot: &Snapshot,
) -> Result<()> {
    for (path, change) in &snapshot.changes {
        result.check_deadline()?;
        if !snapshot.includes(path) {
            continue;
        }
        let Some(file) = change.current_file(path, &snapshot.files)? else {
            continue;
        };
        if file.bytes.contains(&0) {
            continue;
        }
        let expected = change
            .previous_file(path, &snapshot.base_files)?
            .map_or("lf", |(_, file)| eol(&file.bytes));
        let actual = eol(&file.bytes);
        result.matched_entities += 1;
        if actual != "none" && expected != "none" && actual != expected {
            result.push(diagnostic(
                &result.id,
                Some(path),
                None,
                format!("Line endings changed from {expected} to {actual}"),
                serde_json::json!({"expected": expected, "actual": actual}),
                "Restore the original line endings; use LF for a new file",
                "line-ending",
            ))?;
        }
    }
    Ok(())
}

fn eol(bytes: &[u8]) -> &'static str {
    let mut crlf = false;
    let mut lf = false;
    for (index, byte) in bytes.iter().enumerate() {
        if *byte == b'\n' {
            if index > 0 && bytes[index - 1] == b'\r' {
                crlf = true;
            } else {
                lf = true;
            }
        }
    }
    match (crlf, lf) {
        (true, true) => "mixed",
        (true, false) => "crlf",
        (false, true) => "lf",
        _ => "none",
    }
}

fn commits(
    result: &mut crate::adapters::diagnostic_budget::BuiltinResult,
    setting: &RuleSetting,
    snapshot: &Snapshot,
) -> Result<()> {
    let pattern = setting
        .parameters
        .get("pattern")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(r"^\[[^\]]+\](feat|fix|docs|test|refactor|build|ci|chore): .+");
    let pattern = Regex::new(pattern)?;
    if snapshot.commits.is_empty() {
        result.skip("The selected comparison contains no new commits");
        return Ok(());
    }
    for (oid, message) in &snapshot.commits {
        result.check_deadline()?;
        result.matched_entities += 1;
        let subject = message.lines().next().unwrap_or_default();
        if !pattern.is_match(subject) {
            result.push(diagnostic(
                &result.id,
                None,
                None,
                "Commit subject does not match the configured pattern".into(),
                serde_json::json!({"commit":oid,"subject":subject,"pattern":pattern.as_str()}),
                "Update the commit subject to the team convention",
                oid,
            ))?;
        }
    }
    Ok(())
}

fn diff_size(
    result: &mut crate::adapters::diagnostic_budget::BuiltinResult,
    setting: &RuleSetting,
    snapshot: &Snapshot,
) -> Result<()> {
    let maximum = setting
        .parameters
        .get("max_added_lines")
        .map(|value| {
            value
                .as_u64()
                .ok_or_else(|| anyhow::anyhow!("max_added_lines must be a positive integer"))
        })
        .transpose()?
        .unwrap_or(500);
    if maximum == 0 {
        bail!("max_added_lines must be positive");
    }
    let lines: usize = snapshot
        .changes
        .iter()
        .filter(|(path, _)| snapshot.includes(path))
        .map(|(_, change)| change.added_lines.len())
        .sum();
    result.matched_entities = lines;
    if lines as u64 > maximum {
        result.push(diagnostic(
            &result.id,
            None,
            None,
            format!("Change adds {lines} lines; limit is {maximum}"),
            serde_json::json!({"added_lines":lines,"limit":maximum}),
            "Split independently reviewable changes when practical",
            "added-lines",
        ))?;
    }
    Ok(())
}

/// Checks explicit, bounded review patterns on added source lines. This is a
/// review signal: a matching API or marker is evidence for inspection, not a
/// proof of exploitability, incomplete work, or policy noncompliance.
fn source_patterns(
    result: &mut crate::adapters::diagnostic_budget::BuiltinResult,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    guidance: Option<&crate::domain::rule_guidance::Diagnostic>,
) -> Result<()> {
    let deadline = result.deadline();
    let patterns = compiled_patterns(setting, "prohibited_patterns")?;
    let paths = path_filter(setting)?;
    let languages = string_parameter(setting, "languages")?;
    let mut by_language = BTreeMap::new();
    for (path, change) in &snapshot.changes {
        result.check_deadline()?;
        if !snapshot.includes(path) || !paths.as_ref().is_none_or(|filter| filter.is_match(path)) {
            continue;
        }
        let Some(file) = change.current_file(path, &snapshot.files)? else {
            continue;
        };
        let Some(language) = crate::domain::language::for_text_source(path, &file.bytes) else {
            continue;
        };
        if !languages.is_empty() && !languages.iter().any(|value| value == language) {
            continue;
        }
        let text = std::str::from_utf8(&file.bytes)
            .map_err(|_| anyhow::anyhow!("Changed source file is not UTF-8: {path}"))?;
        let selected = by_language.entry(language).or_insert_with(|| {
            let mut active = BTreeSet::new();
            patterns
                .get("all")
                .into_iter()
                .chain(patterns.get(language))
                .flatten()
                .filter(|(pattern, _)| active.insert(pattern.as_str()))
                .collect::<Vec<_>>()
        });
        if selected.is_empty() {
            continue;
        }
        // The change set is ordered. Advance one cursor and stop at the last
        // addition without testing every retained line for set membership.
        let mut lines = text.lines();
        let mut previous = 0;
        for (index, &line_number) in change.added_lines.iter().enumerate() {
            if index.is_multiple_of(256) && std::time::Instant::now() >= deadline {
                bail!("Source pattern analysis exceeded 30 seconds");
            }
            let line = line_number
                .checked_sub(previous + 1)
                .and_then(|skip| lines.nth(skip))
                .with_context(|| {
                    format!("Added line {line_number} is absent from source: {path}")
                })?;
            previous = line_number;
            result.matched_entities += 1;
            if result.matched_entities > 1_000_000 {
                bail!("Source pattern scope exceeds 1000000 added lines");
            }
            for (pattern, regex) in selected.iter() {
                if regex.is_match(line) {
                    let (message, fix) = source_pattern_guidance(guidance, pattern);
                    result.push(diagnostic(
                        &result.id,
                        Some(path),
                        Some(Range {
                            start_line: line_number,
                            end_line: line_number,
                        }),
                        message,
                        serde_json::json!({"language": language, "pattern": pattern}),
                        fix,
                        &format!("{path}:{line_number}:{pattern}"),
                    ))?;
                }
            }
        }
    }
    if std::time::Instant::now() >= deadline {
        bail!("Source pattern analysis exceeded 30 seconds");
    }
    Ok(())
}

fn source_pattern_guidance<'a>(
    guidance: Option<&'a crate::domain::rule_guidance::Diagnostic>,
    pattern: &str,
) -> (String, &'a str) {
    match guidance {
        Some(guidance) => (
            format!("{}; matched pattern {pattern:?}", guidance.message),
            &guidance.fix,
        ),
        None => (
            format!("Changed source line matches configured review pattern {pattern:?}"),
            "Review the changed API or marker against the repository's security and quality policy",
        ),
    }
}

fn compiled_patterns(
    setting: &RuleSetting,
    key: &str,
) -> Result<crate::domain::rule_parameters::CompiledPatterns> {
    use crate::domain::rule_parameters::{PatternLanguages, compile_patterns};
    let value = setting
        .parameters
        .get(key)
        .with_context(|| format!("{key} requires language-keyed regex arrays"))?;
    compile_patterns(key, value, PatternLanguages::Text)
}

pub(crate) fn string_parameter(setting: &RuleSetting, key: &str) -> Result<Vec<String>> {
    setting
        .parameters
        .get(key)
        .map(|value| serde_json::from_value(value.clone()).map_err(Into::into))
        .transpose()
        .map(Option::unwrap_or_default)
}

pub(crate) fn path_filter(setting: &RuleSetting) -> Result<Option<GlobSet>> {
    let paths = string_parameter(setting, "paths")?;
    if paths.is_empty() {
        return Ok(None);
    }
    let mut builder = GlobSetBuilder::new();
    for path in paths {
        builder.add(Glob::new(&path)?);
    }
    Ok(Some(builder.build()?))
}

#[cfg(test)]
#[path = "builtin_rules_tests.rs"]
mod tests;
