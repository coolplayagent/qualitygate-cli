//! Check command execution and rendering have a separate poll frame from dispatch.
use super::output::{Output, decision_json};
use crate::interfaces::doctor;
use crate::interfaces::render;
use crate::{
    application::policy_guidance::SelectionKind, domain::Severity, interfaces::render::Format,
};
use crate::{
    application::{self, CheckOptions},
    config,
    snapshot::Selection,
};
use anyhow::{Result, bail};
use clap::Args;
use std::path::PathBuf;

#[derive(Debug, Args)]
#[group(skip)]
pub(crate) struct CheckArgs {
    /// Include full-delivery export eligibility in decision 1.2 for check or feedback.
    /// A quick or path-filtered pass is ineligible. Early failures can occur before a report exists.
    #[arg(long, requires = "envelope")]
    delivery_eligibility: bool,
    /// Emit bounded JSON feedback linked to the unfiltered persisted report.
    #[arg(long)]
    pub(crate) feedback: bool,
    /// Export a content-addressed ZIP of passing full checked inputs outside the repository.
    #[arg(long, conflicts_with_all = ["feedback", "envelope", "severity"])]
    export_delivery: Option<PathBuf>,
    /// Feedback byte limit including the trailing newline (4..=256 KiB).
    #[arg(long, requires = "feedback", value_parser = clap::value_parser!(u32).range(4096..=262144))]
    feedback_max_bytes: Option<u32>,
    #[arg(long, group = "selection")]
    diff: Option<String>,
    #[arg(long, group = "selection")]
    staged: bool,
    #[arg(long, group = "selection")]
    worktree: bool,
    /// Restrict feedback to a file or directory within the selected snapshot.
    #[arg(long)]
    path: Option<String>,
    #[arg(long, group = "selection")]
    mr: Option<String>,
    #[arg(long, requires = "mr")]
    mr_api_base: Option<String>,
    #[arg(long, conflicts_with_all = ["diff", "staged", "mr"])]
    base: Option<String>,
    /// Reject a replay if its captured base differs from this full commit ID.
    #[arg(long)]
    expect_base: Option<String>,
    /// Require the captured candidate to have this sha256:… content digest.
    #[arg(long)]
    expect_content_digest: Option<String>,
    #[arg(long, default_value = "full", value_parser = ["quick", "full"])]
    profile: String,
    #[arg(long)]
    task: Option<String>,
    #[arg(long)]
    policy_ref: Option<String>,
    #[arg(long)]
    output_dir: Option<PathBuf>,
    /// Caller-controlled JSON trust store outside the repository.
    #[arg(long, requires = "evidence_dir")]
    trust_store: Option<PathBuf>,
    /// Directory containing signed acceptance records, outside the repository.
    #[arg(long, requires = "trust_store")]
    evidence_dir: Option<PathBuf>,
    #[arg(long, value_parser = super::value_parsers::severity())]
    severity: Option<Severity>,
    #[command(flatten)]
    snapshot: crate::interfaces::doctor::SnapshotArgs,
}

impl CheckArgs {
    pub(crate) fn validate_sarif(&self, envelope: bool) -> Result<()> {
        if envelope || self.feedback || self.export_delivery.is_some() {
            bail!("--format sarif conflicts with --envelope, --feedback and --export-delivery");
        }
        Ok(())
    }

    pub(crate) fn failure_scope(&self) -> (Option<SelectionKind>, bool) {
        let selection = if self.mr.is_some() {
            SelectionKind::MergeRequest
        } else if self.diff.is_some() {
            SelectionKind::Diff
        } else if self.staged {
            SelectionKind::Staged
        } else if self.path.is_some() && !self.worktree {
            SelectionKind::Path
        } else {
            SelectionKind::Worktree
        };

        (Some(selection), self.policy_ref.is_some())
    }
}

pub(crate) async fn run(
    root: PathBuf,
    config: String,
    args: CheckArgs,
    output: Output,
) -> Result<(String, u8)> {
    let Output { format, envelope } = output;
    let root = application::repository_root::resolve(root).await?;
    let base = args.base.unwrap_or_else(|| "HEAD".into());
    let selection = if let Some(url) = args.mr {
        Selection::MergeRequest {
            url,
            api_base: args.mr_api_base,
        }
    } else if let Some(diff) = args.diff {
        doctor::diff_selection(&diff)?
    } else if args.staged {
        Selection::Staged
    } else if let Some(path) = args.path.as_ref().filter(|_| !args.worktree) {
        Selection::Path {
            path: path.clone(),
            base,
        }
    } else {
        Selection::Worktree { base }
    };
    let path_filter = if matches!(selection, Selection::Path { .. }) {
        None
    } else {
        args.path
    };
    let persist_sarif = format == Format::Sarif && args.output_dir.is_some();
    let options = CheckOptions {
        root,
        config,
        selection,
        snapshot_options: crate::snapshot::CaptureOptions {
            path_filter,
            ..args.snapshot.options()
        },
        profile: args.profile,
        task: args.task,
        policy_ref: args.policy_ref,
        output_dir: args.output_dir,
        trust_store: args.trust_store,
        evidence_dir: args.evidence_dir,
    };
    let base = args.expect_base.as_deref();
    let content = args.expect_content_digest.as_deref();
    if let Some(destination) = args.export_delivery {
        let export =
            application::delivery::check_with_expected_content(options, base, content, destination)
                .await?;
        let code = export.report.gate.decision.exit_code();
        let output = tokio::task::spawn_blocking(move || {
            render::metadata(&serde_json::to_value(export)?, format)
        })
        .await??;
        return Ok((output, code));
    }
    if args.feedback {
        let max_bytes = args.feedback_max_bytes.unwrap_or(32768) as usize;
        let (report, feedback) =
            application::feedback::check(options, base, content, max_bytes, args.severity).await?;
        let code = report.gate.decision.exit_code();
        if !envelope {
            return Ok((feedback, code));
        }
        let output = tokio::task::spawn_blocking(move || -> Result<String> {
            let payload: serde_json::Value = serde_json::from_str(&feedback)?;
            config::decision_schema::validate_feedback(&payload)?;
            let mut envelope =
                crate::domain::decision_envelope::DecisionEnvelope::from_feedback_with_eligibility(
                    &report,
                    payload,
                    args.delivery_eligibility,
                )?;
            let output = envelope.bounded_feedback_json(max_bytes)?;
            config::decision_schema::validate_feedback(&envelope.payload)?;
            config::decision_schema::validate_decision(&serde_json::to_value(&envelope)?)?;
            Ok(output)
        })
        .await??;
        return Ok((output, code));
    }
    let application::PersistedCheck { report, json } =
        application::check_persisted(options, base, content).await?;
    let code = report.gate.decision.exit_code();
    if format == Format::Json && !envelope && args.severity.is_none() {
        return Ok((json, code));
    }
    drop(json);
    if envelope {
        let output = tokio::task::spawn_blocking(move || {
            let envelope =
                crate::domain::decision_envelope::DecisionEnvelope::from_check_with_eligibility(
                    &report,
                    args.delivery_eligibility,
                )?;
            decision_json(&envelope)
        })
        .await??;
        return Ok((output, code));
    }
    let destination = if persist_sarif {
        Some(
            PathBuf::from(
                &report
                    .context
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("Missing report location"))?
                    .report_path,
            )
            .with_file_name("report.sarif"),
        )
    } else {
        None
    };
    let severity = args.severity;
    let output =
        tokio::task::spawn_blocking(move || render::report(report, format, severity)).await??;
    if let Some(path) = destination {
        application::persist_sarif(&path, &output).await?;
    }
    Ok((output, code))
}
