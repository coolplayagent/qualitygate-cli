//! Two bounded executions with counterexamples per changed file and requested case.

use crate::{
    config::CommandCheck,
    domain::{
        test_effectiveness::{self as decision, TestCase},
        *,
    },
    snapshot::{self, Snapshot},
};
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

struct Selection {
    files: BTreeSet<String>,
    allowed: Vec<String>,
    required: Vec<decision::RequiredCounterexample>,
}

struct Observation {
    cases: Vec<TestCase>,
    tools: Option<Value>,
    executable_digest: Option<String>,
    exit_code: Option<i32>,
}

pub(crate) async fn execute(
    check: &CommandCheck,
    artifacts: &Path,
    snapshot: &Arc<Snapshot>,
    protected_paths: &[String],
    max_bytes: usize,
    max_file_bytes: usize,
) -> CheckResult {
    let mut result = CheckResult::pending(
        &check.id,
        check.required,
        check.severity.unwrap_or_default(),
    );
    if let Err(error) = run(
        check,
        artifacts,
        snapshot,
        protected_paths,
        max_bytes,
        max_file_bytes,
        &mut result,
    )
    .await
    {
        result.block(ExecutionStatus::Blocked, format!("{error:#}"));
    }
    result
}

async fn run(
    check: &CommandCheck,
    artifacts: &Path,
    snapshot: &Arc<Snapshot>,
    protected_paths: &[String],
    max_bytes: usize,
    max_file_bytes: usize,
    result: &mut CheckResult,
) -> Result<()> {
    let spec = check
        .test_effectiveness
        .as_ref()
        .context("Missing test effectiveness configuration")?;
    let (input, selectors, protected) =
        (Arc::clone(snapshot), spec.clone(), protected_paths.to_vec());
    let (prepared, selection_evidence, selectors) = tokio::task::spawn_blocking(move || {
        let prepared = snapshot::test_overlay::prepare(
            &input,
            &selectors.source_paths,
            &selectors.test_paths,
            &selectors.support_paths,
            &protected,
            max_bytes,
            max_file_bytes,
        )?;
        let mut evidence = json!({
            "source_changed":prepared.source_changed, "selected_test_files":prepared.tests,
            "overlay":prepared.overlay, "current_snapshot":input.identity,
            "baseline_snapshot":prepared.baseline.identity,
        });
        if !selectors.required_counterexamples.is_empty() {
            evidence["required_counterexamples"] =
                serde_json::to_value(&selectors.required_counterexamples)?;
        }
        Ok::<_, anyhow::Error>((prepared, evidence, selectors))
    })
    .await??;
    result
        .metadata
        .insert("test_effectiveness".into(), selection_evidence);
    if !prepared.source_changed {
        if !selectors.required_counterexamples.is_empty() {
            bail!("Required counterexamples need a production change in the selected source scope");
        }
        result.skip("No production files changed in the declared source scope");
        return Ok(());
    }
    if prepared.tests.is_empty() {
        violation(
            result,
            None,
            "Production changes have no added or content-modified independent test file",
            "missing-tests",
        );
        if selectors.required_counterexamples.is_empty() {
            result.complete();
        } else {
            result.block_with_findings("No changed tests can provide the required counterexamples");
        }
        return Ok(());
    }
    if let Some(target) = selectors
        .required_counterexamples
        .iter()
        .find(|target| !prepared.tests.contains(&target.file))
    {
        bail!(
            "Required counterexample needs an added or content-modified test file: {}",
            target.file
        );
    }
    if snapshot.files.contains_key(&check.reports[0].path)
        || prepared.baseline.files.contains_key(&check.reports[0].path)
    {
        bail!("Test report output would overwrite a captured input");
    }
    let baseline = Arc::new(prepared.baseline);
    let workspace = snapshot::materialize_shared(Arc::clone(snapshot)).await?;
    let current_inputs =
        snapshot::InputGuard::for_snapshot(workspace.path(), Arc::clone(snapshot)).await?;
    let deadline = Instant::now() + Duration::from_secs(check.timeout_seconds);
    let current = crate::application::commands::execute_until(
        check,
        workspace.path(),
        artifacts,
        snapshot,
        &current_inputs,
        Some(deadline),
    )
    .await;
    let current = retain(result, "current", current).await?;
    let selected = Selection {
        files: prepared.tests,
        allowed: selectors.assertion_failure_types,
        required: selectors.required_counterexamples,
    };
    let (passes, current, selected) = tokio::task::spawn_blocking(move || {
        let passes = decision::current_passes_with_required(
            &current.cases,
            &selected.files,
            &selected.allowed,
            &selected.required,
        )
        .map_err(anyhow::Error::msg)?;
        Ok::<_, anyhow::Error>((passes, current, selected))
    })
    .await??;
    if !passes {
        violation(
            result,
            None,
            "Tests fail on the current code",
            "current-failure",
        );
        result.complete();
        return Ok(());
    }
    if current.exit_code != Some(0) {
        bail!("Current tests did not exit successfully");
    }
    // Release the current materialization before acquiring another full workspace.
    drop(current_inputs);
    drop(workspace);
    let workspace = snapshot::materialize_shared(Arc::clone(&baseline)).await?;
    let base_inputs =
        snapshot::InputGuard::for_snapshot(workspace.path(), Arc::clone(&baseline)).await?;
    // Evidence uses the existing hashed check naming scheme with a separate directory.
    let base_artifacts = artifacts.join(format!(
        "effectiveness-{}",
        snapshot::digest(check.id.as_bytes()).trim_start_matches("sha256:")
    ));
    tokio::fs::create_dir(&base_artifacts).await?;
    let previous = crate::application::commands::execute_until(
        check,
        workspace.path(),
        &base_artifacts,
        &baseline,
        &base_inputs,
        Some(deadline),
    )
    .await;
    let previous = retain(result, "baseline", previous).await?;
    let exits = check.findings_exit_codes.clone();
    let mut budget = crate::adapters::diagnostic_budget::ReportBudget::default();
    if let Err(error) = budget.charge_batch(result) {
        budget.mark_incomplete(result);
        return Err(error);
    }
    let details = CheckResult::pending(&result.id, result.required, result.severity);
    let mut details = tokio::task::spawn_blocking(move || {
        crate::application::tool_evidence::comparable(
            current
                .tools
                .as_ref()
                .context("Missing current tool evidence")?,
            &Vec::<crate::application::tool_evidence::ToolEvidence>::deserialize(
                previous.tools.context("Missing baseline tool evidence")?,
            )?,
        )?;
        if current.executable_digest.is_none()
            || current.executable_digest != previous.executable_digest
        {
            bail!("Current and baseline command executable identities are missing or differ");
        }
        let proof = decision::compare_with_required(
            &current.cases,
            &previous.cases,
            &selected.files,
            &selected.allowed,
            &selected.required,
        )
        .map_err(anyhow::Error::msg)?;
        if previous
            .cases
            .iter()
            .any(|case| matches!(case.outcome, decision::TestOutcome::Failure { .. }))
            && !previous.exit_code.is_some_and(|code| exits.contains(&code))
        {
            bail!("Baseline assertion failures contradict its successful exit code");
        }
        proof_details(details, proof, budget)
    })
    .await??;
    result.metadata.append(&mut details.metadata);
    result.diagnostics.append(&mut details.diagnostics);
    if let Some(error) = details.execution.reason {
        bail!("{error}");
    }
    result.matched_entities = details.matched_entities;
    result.complete();
    Ok(())
}

fn proof_details(
    mut result: CheckResult,
    proof: decision::Comparison,
    mut budget: crate::adapters::diagnostic_budget::ReportBudget,
) -> Result<CheckResult> {
    result.metadata.insert(
        "test_effectiveness_files".into(),
        serde_json::to_value(&proof.files)?,
    );
    if !proof.cases.is_empty() {
        result.metadata.insert(
            "required_counterexamples".into(),
            serde_json::to_value(&proof.cases)?,
        );
    }
    let proof_id = result.id.clone();
    let mut record = |finding| {
        if let Err(error) = budget.push(&mut result, finding) {
            budget.mark_incomplete(&mut result);
            result.block(ExecutionStatus::Blocked, error.to_string());
            return false;
        }
        true
    };
    for file in proof.files.iter().filter(|file| file.counterexamples == 0) {
        if !record(file_violation(
            &proof_id,
            Some(&file.file),
            "Changed test file has no assertion counterexample on the old code",
            "missing-counterexample",
        )) {
            return Ok(result);
        }
    }
    for case in proof.cases.iter().filter(|proof| !proof.counterexample) {
        let target = &case.target;
        let key = snapshot::digest(&serde_json::to_vec(target)?);
        if !record(crate::report_evidence::report::diagnostic(
            &proof_id,
            Some(&target.file),
            None,
            format!(
                "Required case {}#{} also passed on the old code",
                target.classname, target.name
            ),
            json!({"assertion":"missing-required-counterexample","case":case}),
            "Check the old behavior and assert the intended effect in this specific case",
            &format!("required-counterexample:{key}"),
        )) {
            return Ok(result);
        }
    }
    result.matched_entities = proof.files.iter().map(|file| file.executed).sum();
    result.complete();
    Ok(result)
}

async fn retain(
    result: &mut CheckResult,
    side: &str,
    execution: CheckResult,
) -> Result<Observation> {
    result
        .execution
        .artifacts
        .extend(execution.execution.artifacts.clone());
    if side == "current" {
        result.execution.argv = execution.execution.argv.clone();
        result.execution.cwd = execution.execution.cwd.clone();
        result.execution.started_at_ms = execution.execution.started_at_ms;
    }
    result.execution.ended_at_ms = execution.execution.ended_at_ms;
    result.execution.duration_ms = result
        .execution
        .duration_ms
        .unwrap_or(0)
        .checked_add(execution.execution.duration_ms.unwrap_or(0));
    let (observed, evidence, diagnostics) = tokio::task::spawn_blocking(move || {
        let observed = cases(&execution).map(|cases| Observation {
            cases,
            tools: execution.metadata.get("tools").cloned(),
            executable_digest: execution
                .metadata
                .get("command_executable")
                .and_then(|tool| tool.get("digest")?.as_str())
                .map(str::to_owned),
            exit_code: execution.execution.exit_code,
        });
        let mut evidence = json!({
            "execution":execution.execution, "diagnostics":execution.diagnostics,
            "matched_entities":execution.matched_entities
        });
        // Move the full case inventory into the retained report even on a gap.
        evidence["metadata"] = Value::Object(execution.metadata.into_iter().collect());
        (observed, evidence, execution.diagnostics)
    })
    .await?;
    result
        .metadata
        .insert(format!("{side}_test_execution"), evidence);
    result.diagnostics.extend(diagnostics);
    observed
}

fn cases(result: &CheckResult) -> Result<Vec<TestCase>> {
    if result.execution.status != ExecutionStatus::Completed {
        bail!(
            "Test execution is incomplete: {}",
            result
                .execution
                .reason
                .as_deref()
                .unwrap_or("execution did not complete")
        );
    }
    Ok(Vec::<TestCase>::deserialize(
        result
            .metadata
            .get("test_cases")
            .context("Missing test case evidence")?,
    )?)
}

fn violation(result: &mut CheckResult, file: Option<&str>, message: &str, kind: &str) {
    result
        .diagnostics
        .push(file_violation(&result.id, file, message, kind));
}

fn file_violation(id: &str, file: Option<&str>, message: &str, kind: &str) -> Diagnostic {
    crate::report_evidence::report::diagnostic(
        id,
        file,
        None,
        message.into(),
        json!({"assertion":kind}),
        "Add or repair a test that passes on the current code and asserts the changed behavior on the old code",
        &format!("{kind}:{}", file.unwrap_or("")),
    )
}

#[cfg(test)]
#[path = "paired_execution_tests.rs"]
mod tests;
