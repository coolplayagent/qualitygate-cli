//! Execute declared version probes; never accept a configured version string.

use crate::{
    config::CommandCheck,
    domain::{Artifact, CheckResult},
    paths, runner,
    snapshot::{self, Snapshot},
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path, time::Duration};

#[cfg(test)]
#[path = "tool_evidence_tests.rs"]
mod tests;

#[derive(Debug)]
pub(crate) struct ProbeError {
    pub code: &'static str,
    message: String,
}
impl std::fmt::Display for ProbeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ProbeError {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ToolEvidence {
    pub(crate) id: String,
    argv: Vec<String>,
    resolved_argv: Vec<String>,
    cwd: String,
    executable: Artifact,
    pub(crate) version: String,
    inputs: BTreeMap<String, String>,
    started_at_ms: u64,
    ended_at_ms: u64,
    duration_ms: u64,
    exit_code: Option<i32>,
    timed_out: bool,
    stdout: Artifact,
    stderr: Artifact,
    snapshot_digest: String,
}

impl ToolEvidence {
    pub(crate) fn artifacts(&self) -> [&Artifact; 2] {
        [&self.stdout, &self.stderr]
    }
}

pub(crate) async fn collect(
    check: &CommandCheck,
    workspace: &Path,
    directory: &Path,
    snapshot: &Snapshot,
    result: &mut CheckResult,
    baseline: bool,
) -> Result<Vec<ToolEvidence>> {
    collect_until(
        check, workspace, directory, snapshot, result, baseline, None,
    )
    .await
}

pub(crate) async fn collect_until(
    check: &CommandCheck,
    workspace: &Path,
    directory: &Path,
    snapshot: &Snapshot,
    result: &mut CheckResult,
    baseline: bool,
    deadline: Option<std::time::Instant>,
) -> Result<Vec<ToolEvidence>> {
    let cwd = paths::confined_async(workspace, Path::new(&check.cwd)).await?;
    let mut evidence = Vec::with_capacity(check.tools.len());
    let key = if baseline { "baseline_tools" } else { "tools" };
    for (index, tool) in check.tools.iter().enumerate() {
        let mut inputs = BTreeMap::new();
        for path in &tool.inputs {
            let file = snapshot
                .files
                .get(path)
                .with_context(|| format!("Tool input missing from checked snapshot: {path}"))?;
            inputs.insert(path.clone(), snapshot::digest(&file.bytes));
        }
        let executable = runner::identity::executable(&tool.argv[0], &cwd).await?;
        let mut resolved_argv = tool.argv.clone();
        resolved_argv[0] = executable.path.clone();
        let remaining = deadline
            .map(|end| end.saturating_duration_since(std::time::Instant::now()))
            .unwrap_or(Duration::from_secs(tool.timeout_seconds));
        if remaining.is_zero() {
            return Err(ProbeError {
                code: "probe.budget_exhausted",
                message: "Tool probing exhausted its shared deadline".into(),
            }
            .into());
        }
        let output = runner::capture(
            &resolved_argv,
            &cwd,
            None,
            remaining.min(Duration::from_secs(tool.timeout_seconds)),
        )
        .await?;
        let prefix = format!("{}tool-{}", if baseline { "baseline-" } else { "" }, index);
        let stdout = crate::application::evidence::persist(
            directory,
            &check.id,
            &format!("{prefix}-stdout.log"),
            &output.stdout,
        )
        .await?;
        let stderr = crate::application::evidence::persist(
            directory,
            &check.id,
            &format!("{prefix}-stderr.log"),
            &output.stderr,
        )
        .await?;
        let version = if output.stdout.len() + output.stderr.len() <= 65_536 {
            std::str::from_utf8(&output.stdout)
                .ok()
                .zip(std::str::from_utf8(&output.stderr).ok())
                .map(|(stdout, stderr)| format!("{stdout}{stderr}").trim().to_owned())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let observed = ToolEvidence {
            id: tool.id.clone(),
            argv: tool.argv.clone(),
            resolved_argv,
            cwd: check.cwd.clone(),
            executable,
            version: version.clone(),
            inputs,
            started_at_ms: output.started_at_ms,
            ended_at_ms: output.ended_at_ms,
            duration_ms: output.duration_ms,
            exit_code: output.exit_code,
            timed_out: output.timed_out,
            stdout,
            stderr,
            snapshot_digest: snapshot.identity.content_digest.clone(),
        };
        // Publish each completed attempt immediately. A later failure must
        // retain earlier probes without serializing the entire prefix again.
        let value = serde_json::to_value(&observed)?;
        if index == 0 {
            result
                .metadata
                .insert(key.into(), serde_json::Value::Array(vec![value]));
        } else {
            result
                .metadata
                .get_mut(key)
                .and_then(serde_json::Value::as_array_mut)
                .context("Missing prior tool probe evidence")?
                .push(value);
        }
        evidence.push(observed);
        result.metadata.insert(
            "tool_capture_error".into(),
            serde_json::json!(output.capture_error),
        );
        if output.timed_out
            || output.capture_error.is_some()
            || output.exit_code != Some(0)
            || version.is_empty()
            || version.contains('\0')
        {
            let code = if output.timed_out {
                "probe.timeout"
            } else if output.capture_error.is_some()
                || output.stdout.len() + output.stderr.len() > 65_536
            {
                "probe.output_limit"
            } else if output.exit_code != Some(0) {
                "probe.exit_code"
            } else {
                "probe.version_invalid"
            };
            return Err(ProbeError {
                code,
                message: format!(
                    "Tool version probe {} did not produce a successful bounded version response",
                    tool.id
                ),
            }
            .into());
        }
        let after = runner::identity::executable(&tool.argv[0], &cwd).await?;
        if after.digest != evidence.last().unwrap().executable.digest
            || after.path != evidence.last().unwrap().executable.path
        {
            return Err(ProbeError {
                code: "probe.executable_changed",
                message: format!(
                    "Tool executable changed during version probing: {}",
                    tool.id
                ),
            }
            .into());
        }
    }
    Ok(evidence)
}

/// Match observed versions against each contract before executing the producer.
pub(crate) fn validate_pins(check: &CommandCheck, tools: &[ToolEvidence]) -> Result<()> {
    use crate::tool_evidence::contracts::{LANGUAGE_PACK_VERSION, ToolFormat};
    let matches = |id: &str, version: &str| {
        tools
            .iter()
            .any(|tool| tool.id == id && tool.version == version)
    };
    for inventory in check
        .reports
        .iter()
        .filter_map(|report| report.inventory.as_ref())
    {
        if !matches(&inventory.tool_id, &inventory.tool_version) {
            bail!("Tool version probe does not match the pinned test inventory contract");
        }
    }
    if let Some(spec) = &check.tool_facts {
        if !matches(&spec.tool_id, &spec.tool_version) {
            bail!("Tool version probe does not match the pinned fact output contract");
        }
        if spec.adapter != ToolFormat::ToolFacts
            && !matches("tree-sitter-language-pack", LANGUAGE_PACK_VERSION)
        {
            bail!("Native language-pack version probe does not match the audited runtime");
        }
    }
    Ok(())
}

/// One fresh read per program spelling in this working directory at this
/// boundary. Nothing survives the call. Each individual version probe still
/// resolves and hashes its executable immediately before and after it runs.
pub(crate) async fn verify(
    check: &CommandCheck,
    workspace: &Path,
    command: &Artifact,
    evidence: &[ToolEvidence],
    changed: &str,
) -> Result<()> {
    let cwd = paths::confined_async(workspace, Path::new(&check.cwd)).await?;
    let program = check.argv.first().context("Missing command executable")?;
    let tools = async {
        let mut expected = BTreeMap::from([(program, command)]);
        for tool in evidence {
            let name = tool.argv.first().context("Missing tool executable")?;
            if tool.cwd != check.cwd {
                bail!(
                    "Tool working directory changed during command execution: {}",
                    tool.id
                );
            }
            let matches = if let Some(prior) = expected.get(name) {
                **prior == tool.executable
            } else {
                let current = runner::identity::executable(name, &cwd).await?;
                expected.insert(name, &tool.executable);
                current == tool.executable
            };
            if !matches {
                bail!(
                    "Tool executable changed during command execution: {}",
                    tool.id
                );
            }
        }
        Ok(())
    };
    // At most two blocking reads overlap. Check the command first even if
    // an independent tool finishes earlier or fails concurrently.
    let (current, tools) = tokio::join!(runner::identity::executable(program, &cwd), tools);
    if current? != *command {
        bail!("{changed}");
    }
    tools
}

pub(crate) fn comparable(current: &serde_json::Value, baseline: &[ToolEvidence]) -> Result<()> {
    let current: Vec<ToolEvidence> = serde_json::from_value(current.clone())?;
    if current.len() != baseline.len()
        || current.iter().zip(baseline).any(|(a, b)| {
            a.id != b.id
                || a.version != b.version
                || a.executable.digest != b.executable.digest
                || a.inputs != b.inputs
        })
    {
        bail!("Baseline and current analyzer versions or tool inputs differ");
    }
    Ok(())
}
