//! Run one bounded command between two verified workspace boundaries.
use super::{
    command_output::{Exit, ProcessEvidence},
    execution_outcome::{ExecutionOutcome, ProducedEvidence},
    fact_execution, fact_revalidation, native_runtime,
    tool_evidence::{self, ToolEvidence},
};
use crate::{
    application::generated_reports,
    config::CommandCheck,
    domain::{Applicability, Artifact, CheckResult, ExecutionStatus},
    paths,
    report_evidence::report::diagnostic,
    runner, snapshot,
    tool_evidence::contracts::CoverageEvidence,
};
use anyhow::{Result, ensure};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;

pub(crate) async fn execute(
    check: &CommandCheck,
    workspace: &Path,
    artifacts: &Path,
    snapshot: &Arc<snapshot::Snapshot>,
    inputs: &snapshot::InputGuard,
) -> CheckResult {
    execute_until(check, workspace, artifacts, snapshot, inputs, None).await
}

pub(crate) async fn execute_until(
    check: &CommandCheck,
    workspace: &Path,
    artifacts: &Path,
    snapshot: &Arc<snapshot::Snapshot>,
    inputs: &snapshot::InputGuard,
    deadline: Option<Instant>,
) -> CheckResult {
    execute_outcome(
        check, workspace, artifacts, snapshot, inputs, deadline, None,
    )
    .await
    .check_result
}

pub(crate) async fn execute_outcome(
    check: &CommandCheck,
    workspace: &Path,
    artifacts: &Path,
    snapshot: &Arc<snapshot::Snapshot>,
    inputs: &snapshot::InputGuard,
    deadline: Option<Instant>,
    coverage: Option<&CoverageEvidence>,
) -> ExecutionOutcome {
    Sequence::new(inputs, workspace, snapshot)
        .run(check, artifacts, deadline, coverage)
        .await
}

/// A command's successful postcondition can be the starting boundary of
/// the immediately following command in the same sequential workspace.
/// Drop this object across any intervening operation or other workspace.
pub(crate) struct Sequence<'a> {
    guard: &'a snapshot::InputGuard,
    workspace: &'a Path,
    snapshot: &'a Arc<snapshot::Snapshot>,
    environment: tokio::sync::OnceCell<serde_json::Value>,
    verified: Option<snapshot::CommandBoundary>,
}

impl<'a> Sequence<'a> {
    pub(crate) fn new(
        guard: &'a snapshot::InputGuard,
        workspace: &'a Path,
        snapshot: &'a Arc<snapshot::Snapshot>,
    ) -> Self {
        Self {
            guard,
            workspace,
            snapshot,
            environment: tokio::sync::OnceCell::new(),
            verified: None,
        }
    }

    pub(crate) async fn run(
        &mut self,
        check: &CommandCheck,
        artifacts: &Path,
        deadline: Option<Instant>,
        coverage: Option<&CoverageEvidence>,
    ) -> ExecutionOutcome {
        let mut evidence = ProducedEvidence::default();
        let context = ExecutionInputs {
            check,
            workspace: self.workspace,
            artifacts,
            snapshot: self.snapshot,
            inputs: self.guard,
            environment: &self.environment,
            deadline,
            coverage,
        };
        let result = execute_guarded(context, &mut evidence, &mut self.verified).await;
        ExecutionOutcome::new(result, evidence)
    }
}

#[derive(Clone, Copy)]
struct ExecutionInputs<'a> {
    check: &'a CommandCheck,
    workspace: &'a Path,
    artifacts: &'a Path,
    snapshot: &'a Arc<snapshot::Snapshot>,
    inputs: &'a snapshot::InputGuard,
    environment: &'a tokio::sync::OnceCell<serde_json::Value>,
    deadline: Option<Instant>,
    coverage: Option<&'a CoverageEvidence>,
}

pub(crate) fn pending(check: &CommandCheck) -> CheckResult {
    CheckResult::pending(
        &check.id,
        check.required,
        check.severity.unwrap_or_default(),
    )
}

/// The scheduler checks before dispatch, and direct or paired runs check again
/// at the execution boundary. Never include environment values in a report.
pub(crate) fn missing_environment(check: &CommandCheck) -> Option<CheckResult> {
    let missing = crate::env::missing_required(&check.required_env);
    if missing.is_empty() {
        return None;
    }
    let mut result = pending(check);
    result.block(
        ExecutionStatus::Blocked,
        format!(
            "Required environment variables are missing or empty: {}",
            missing.join(", ")
        ),
    );
    result
        .metadata
        .insert("required_env_missing".into(), serde_json::json!(missing));
    Some(result)
}

async fn execute_guarded(
    context: ExecutionInputs<'_>,
    evidence: &mut ProducedEvidence,
    verified: &mut Option<snapshot::CommandBoundary>,
) -> CheckResult {
    let previous = verified.take();
    let ExecutionInputs { check, inputs, .. } = context;
    if let Some(spec) = &check.tool_facts
        && let Err(error) =
            crate::tool_evidence::normalization::validate_invocation(spec, &check.argv)
    {
        let mut result = pending(check);
        result.block(
            ExecutionStatus::Blocked,
            format!("Fact producer invocation is invalid: {error:#}"),
        );
        return result;
    }
    if let Some(result) = missing_environment(check) {
        return result;
    }
    if let Err(error) = inputs.before_command(previous).await {
        let mut result = pending(check);
        result.block(
            ExecutionStatus::Blocked,
            format!("Command was not executed: {error:#}"),
        );
        result.metadata.insert(
            "input_integrity".into(),
            serde_json::json!({
                "snapshot_digest": inputs.digest,
                "before": "invalid",
                "reason": format!("{error:#}"),
            }),
        );
        return result;
    }
    let mut result = pending(check);
    result.applicability = Applicability::Applicable;
    result.execution.argv = check.argv.clone();
    result.execution.cwd = Some(check.cwd.clone());
    if let Err(error) = context.execute_checked(&mut result, evidence).await {
        result.block(ExecutionStatus::ToolError, format!("{error:#}"));
    }
    // Even incomplete commands must pass the post-execution integrity check.
    match inputs.after_command().await {
        Ok(boundary) => {
            *verified = Some(boundary);
            result.metadata.insert(
                "input_integrity".into(),
                serde_json::json!({
                    "snapshot_digest": inputs.digest,
                    "before": "verified",
                    "after": "verified",
                }),
            );
        }
        Err(error) => {
            let previous = result
                .execution
                .reason
                .as_ref()
                .map(|reason| format!("; prior result: {reason}"))
                .unwrap_or_default();
            result.metadata.insert(
                "input_integrity".into(),
                serde_json::json!({
                    "snapshot_digest": inputs.digest,
                    "before": "verified",
                    "after": "invalid",
                    "prior_status": result.execution.status,
                    "prior_reason": result.execution.reason,
                    "reason": format!("{error:#}"),
                }),
            );
            result.block(
                ExecutionStatus::Blocked,
                format!("Command evidence is invalid: {error:#}{previous}"),
            );
        }
    }
    result
}

/// Dependency digests belong to this immutable snapshot. Executables, tool
/// probes and all mutable evidence are still checked for every invocation.
fn command_environment(snapshot: &snapshot::Snapshot) -> serde_json::Value {
    let (os, arch) = crate::env::platform();
    let dependency_inputs: BTreeMap<_, _> = snapshot
        .files
        .iter()
        .filter(|(name, _)| {
            Path::new(name).file_name().is_some_and(|name| {
                [
                    "Cargo.lock",
                    "Cargo.toml",
                    "pom.xml",
                    "pyproject.toml",
                    "requirements.txt",
                    "poetry.lock",
                    "uv.lock",
                    "Pipfile.lock",
                    "package.json",
                    "package-lock.json",
                    "yarn.lock",
                    "pnpm-lock.yaml",
                    "go.mod",
                    "go.sum",
                    "gradle.lockfile",
                ]
                .iter()
                .any(|known| name == *known)
            })
        })
        .map(|(name, file)| (name, snapshot::digest(&file.bytes)))
        .collect();
    serde_json::json!({
        "os": os,
        "architecture": arch,
        "qualitygate_version": env!("CARGO_PKG_VERSION"),
        "dependency_inputs": dependency_inputs,
    })
}

/// Keep the resolved executable and probe evidence together for both identity checks.
struct ProbedCommand {
    argv: Vec<String>,
    cwd: PathBuf,
    executable: Artifact,
    tools: Vec<ToolEvidence>,
}

impl ProbedCommand {
    async fn verify(&self, inputs: &ExecutionInputs<'_>, phase: &str) -> Result<()> {
        let current = runner::identity::executable(&inputs.check.argv[0], &self.cwd).await?;
        ensure!(
            current.path == self.executable.path && current.digest == self.executable.digest,
            "Command executable changed during {phase}"
        );
        tool_evidence::verify(inputs.check, inputs.workspace, &self.tools).await
    }
}

impl ExecutionInputs<'_> {
    async fn validate(&self, result: &mut CheckResult) -> Result<PathBuf> {
        let check = self.check;
        let cwd = paths::confined_async(self.workspace, Path::new(&check.cwd)).await?;
        for arg in &check.required_args {
            if !check.argv.contains(arg) {
                result.diagnostics.push(diagnostic(
                    &check.id,
                    None,
                    None,
                    format!("Required command argument is absent: {arg}"),
                    serde_json::json!({"argv":check.argv}),
                    "Restore the required build arguments",
                    arg,
                ));
            }
        }

        ensure!(
            result.diagnostics.is_empty(),
            "Command was not executed because required arguments are missing"
        );
        let produces_evidence =
            !check.reports.is_empty() || !check.projects.is_empty() || check.tool_facts.is_some();
        ensure!(
            !produces_evidence || !check.tools.is_empty(),
            "Report-producing commands require tools with executable version probes"
        );
        Ok(cwd)
    }

    async fn probe(&self, cwd: PathBuf, result: &mut CheckResult) -> Result<ProbedCommand> {
        let Self {
            check, snapshot, ..
        } = *self;
        let executable = runner::identity::executable(&check.argv[0], &cwd).await?;
        let mut resolved_argv = check.argv.clone();
        resolved_argv[0] = executable.path.clone();
        result
            .metadata
            .insert("resolved_argv".into(), serde_json::json!(resolved_argv));
        result
            .metadata
            .insert("command_executable".into(), serde_json::json!(executable));
        result.metadata.insert(
            "execution_snapshot".into(),
            serde_json::json!(snapshot.identity),
        );

        let metadata = self
            .environment
            .get_or_try_init(|| {
                let snapshot = Arc::clone(snapshot);
                tokio::task::spawn_blocking(move || command_environment(&snapshot))
            })
            .await
            .map_err(|error| anyhow::anyhow!("Cannot collect command environment: {error}"))?;
        result
            .metadata
            .insert("environment".into(), metadata.clone());
        let tools = tool_evidence::collect_until(
            check,
            self.workspace,
            self.artifacts,
            snapshot,
            result,
            false,
            self.deadline,
        )
        .await?;
        tool_evidence::validate_pins(check, &tools)?;
        let command = ProbedCommand {
            argv: resolved_argv,
            cwd,
            executable,
            tools,
        };
        command.verify(self, "version probing").await?;
        Ok(command)
    }

    async fn prepare_runtime(
        &self,
        result: &mut CheckResult,
    ) -> Result<Option<native_runtime::PreparedRuntime>> {
        let Some(spec) = &self.check.tool_facts else {
            return Ok(None);
        };
        let native_runtime =
            native_runtime::prepare(spec, self.snapshot, self.artifacts, &self.check.id).await?;
        if let Some(runtime) = &native_runtime {
            result.execution.artifacts.extend(runtime.artifacts.clone());
            result.metadata.insert(
                "native_runtime".into(),
                serde_json::json!({
                    "profile": "linux-x86_64-rust-v1",
                    "pack_version": crate::tool_evidence::contracts::LANGUAGE_PACK_VERSION,
                    "parser_digest": crate::tool_evidence::contracts::LINUX_RUST_PARSER_DIGEST,
                    "downloads": "disabled",
                    "artifacts": runtime.artifacts,
                }),
            );
        }

        Ok(native_runtime)
    }

    fn remaining(&self) -> Duration {
        let limit = Duration::from_secs(self.check.timeout_seconds);
        self.deadline.map_or(limit, |end| {
            end.saturating_duration_since(Instant::now()).min(limit)
        })
    }

    /// Only tool errors propagate to the caller. Timeouts and input gaps have distinct statuses.
    async fn execute_checked(
        &self,
        result: &mut CheckResult,
        evidence: &mut ProducedEvidence,
    ) -> Result<()> {
        let Self {
            check,
            workspace,
            artifacts,
            snapshot,
            inputs,
            coverage,
            ..
        } = *self;
        let cwd = match self.validate(result).await {
            Ok(cwd) => cwd,
            Err(error) => {
                result.block(ExecutionStatus::Blocked, error.to_string());
                return Ok(());
            }
        };
        let command = self.probe(cwd, result).await?;
        generated_reports::prepare(check, workspace, &snapshot.files, false).await?;
        if let Err(error) = inputs.verify().await {
            result.block(
                ExecutionStatus::Blocked,
                format!("Tool probes or report preparation changed checked inputs: {error:#}"),
            );
            return Ok(());
        }
        fact_revalidation::coverage_inputs(check, workspace, coverage).await?;
        let context =
            fact_execution::prepare_context(check, workspace, artifacts, snapshot, result).await?;
        let runtime = self.prepare_runtime(result).await?;
        let remaining = self.remaining();
        if remaining.is_zero() {
            result.block(
                ExecutionStatus::TimedOut,
                "Paired test execution exhausted its shared deadline",
            );
            return Ok(());
        }
        let no_overrides = BTreeMap::new();
        let output = runner::capture_with_env(
            &command.argv,
            &command.cwd,
            None,
            remaining,
            runtime
                .as_ref()
                .map_or(&no_overrides, |runtime| &runtime.env),
        )
        .await?;
        let captured = ProcessEvidence::retain(check, artifacts, output, result).await?;
        command.verify(self, "execution").await?;
        if captured.output.timed_out {
            result.block(
                ExecutionStatus::TimedOut,
                "Command exceeded its configured deadline",
            );
            return Ok(());
        }

        if check.tool_facts.is_some() {
            let exit_code = captured.exit_code()?;
            ensure!(
                Exit::classify(check, exit_code) != Exit::Unexpected,
                "Fact producer returned an undeclared exit code"
            );
            native_runtime::verify(runtime.as_ref()).await?;
            fact_execution::verify_context(context.as_ref()).await?;
            fact_revalidation::coverage_inputs(check, workspace, coverage).await?;
            let capture = fact_execution::Capture {
                stdout: &captured.output.stdout,
                stderr: &captured.output.stderr,
                exit_code,
                tools: &command.tools,
                coverage,
            };
            evidence.tool_facts = Some(
                fact_execution::collect(check, workspace, artifacts, snapshot, result, capture)
                    .await?,
            );
        } else if let Some(reason) = captured
            .collect_reports(check, workspace, artifacts, snapshot, result, evidence)
            .await?
        {
            result.block_with_findings(reason);
            return Ok(());
        }

        result.complete();
        if evidence.tool_facts.is_some()
            || evidence.coverage.is_some()
            || !evidence.projects.is_empty()
        {
            evidence.receipt = Some(fact_execution::Receipt::new(
                command.executable,
                command.tools,
                result,
            ));
        }
        Ok(())
    }
}
