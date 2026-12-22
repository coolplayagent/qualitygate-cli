//! Persist process logs before deciding if a command produced usable evidence.
use super::execution_outcome::ProducedEvidence;
use crate::{
    application::{evidence, generated_reports, project_reports, test_counts},
    config::CommandCheck,
    domain::CheckResult,
    report_evidence::report::diagnostic,
    runner::Output,
    snapshot::Snapshot,
};
use anyhow::{Context as _, Result, bail, ensure};
use std::{path::Path, sync::Arc};

/// An undeclared exit is a finding for a plain command, but invalidates a producer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Exit {
    Expected,
    Findings,
    Unexpected,
}

impl Exit {
    pub(crate) fn classify(check: &CommandCheck, code: i32) -> Self {
        if check.findings_exit_codes.contains(&code) {
            Self::Findings
        } else if code == check.expected_exit_code {
            Self::Expected
        } else {
            Self::Unexpected
        }
    }
}

pub(crate) struct ProcessEvidence {
    pub output: Arc<Output>,
    counts: Result<Option<test_counts::CargoCounts>>,
}

impl ProcessEvidence {
    pub(crate) async fn retain(
        check: &CommandCheck,
        artifacts: &Path,
        output: Output,
        result: &mut CheckResult,
    ) -> Result<Self> {
        result.execution.started_at_ms = Some(output.started_at_ms);
        result.execution.ended_at_ms = Some(output.ended_at_ms);
        result.execution.duration_ms = Some(output.duration_ms);
        result.execution.exit_code = output.exit_code;
        // Delay count errors until after log persistence, identity checks and timeouts.
        let (output, counts) = test_counts::from_capture(check, output).await;
        for (suffix, bytes) in [
            ("stdout.log", &output.stdout),
            ("stderr.log", &output.stderr),
        ] {
            let log = evidence::persist(artifacts, &check.id, suffix, bytes)
                .await
                .map_err(|error| anyhow::anyhow!("Cannot persist process evidence: {error}"))?;
            result.execution.artifacts.push(log);
        }
        Ok(Self { output, counts })
    }

    pub(crate) fn exit_code(&self) -> Result<i32> {
        if let Some(error) = &self.output.capture_error {
            bail!("{error}");
        }
        self.output
            .exit_code
            .context("Command terminated without an exit code")
    }

    /// A missing expected case leaves independently classified findings intact.
    pub(crate) async fn collect_reports(
        self,
        check: &CommandCheck,
        workspace: &Path,
        artifacts: &Path,
        snapshot: &Arc<Snapshot>,
        result: &mut CheckResult,
        evidence: &mut ProducedEvidence,
    ) -> Result<Option<String>> {
        let exit_code = self.exit_code()?;
        let exit = Exit::classify(check, exit_code);
        let Self { output, counts } = self;
        if let Some(tests) = counts.map_err(|error| anyhow::anyhow!("{error}"))? {
            record_counts(check, result, tests);
        }
        if exit == Exit::Unexpected {
            result.diagnostics.push(diagnostic(
                &check.id,
                None,
                None,
                format!(
                    "Command exited {:?}; expected {}",
                    output.exit_code, check.expected_exit_code
                ),
                serde_json::json!({"argv":check.argv,"exit_code":output.exit_code}),
                "Inspect the attached logs, repair the failure and rerun this check",
                "exit-code",
            ));
        }
        let reports = generated_reports::collect_with_evidence(
            check,
            workspace,
            artifacts,
            snapshot,
            result,
            &output.stdout,
        )
        .await?;
        evidence.coverage = reports.coverage;
        match exit {
            Exit::Findings if !reports.findings => {
                bail!("Findings exit code is contradicted by reports without findings")
            }
            Exit::Unexpected if !check.reports.is_empty() => {
                bail!("Report-producing command returned an unexpected analyzer exit code")
            }
            _ => {}
        }
        if !check.projects.is_empty() {
            ensure!(exit_code == 0, "Project analysis did not succeed");
            evidence.projects = project_reports::collect(
                check,
                workspace,
                artifacts,
                snapshot,
                &output.stdout,
                result,
            )
            .await?;
        }
        Ok(reports.expected_case_gap)
    }
}

fn record_counts(check: &CommandCheck, result: &mut CheckResult, tests: test_counts::CargoCounts) {
    let counts = serde_json::json!(tests);
    // A diagnostics report can also supply test counts. Keep
    // libtest evidence separate if another producer can replace
    // the aggregate below. The two populations may overlap.
    if !check.reports.is_empty() {
        result.metadata.insert("cargo_tests".into(), counts.clone());
    }
    result.metadata.insert("tests".into(), counts);
    if tests.failures > 0 {
        result.diagnostics.push(diagnostic(
            &check.id,
            None,
            None,
            format!(
                "Cargo tests failed ({} of {} executed)",
                tests.failures, tests.executed
            ),
            serde_json::json!(tests),
            "Inspect the failing suite in stdout and rerun the selected tests",
            "cargo-test-failures",
        ));
    } else if tests.executed == 0 {
        result.diagnostics.push(diagnostic(
            &check.id,
            None,
            None,
            "No tests executed".into(),
            serde_json::json!({"executed":0}),
            "Ensure the intended tests are discovered and executed",
            "test-count",
        ));
    }
}
