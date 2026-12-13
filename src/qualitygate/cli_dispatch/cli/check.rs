//! Check command execution and rendering have a separate poll frame from dispatch.
use super::{CheckArgs, Format, decision_json};
use crate::interfaces::doctor;
use crate::interfaces::render;
use crate::{
    application::{self, CheckOptions},
    config,
    snapshot::Selection,
};
use anyhow::{Result, bail};
use std::path::PathBuf;

pub(crate) async fn run(
    root: PathBuf,
    config: String,
    args: CheckArgs,
    format: Format,
    envelope: bool,
) -> Result<(String, u8)> {
    if envelope && format != Format::Json {
        bail!("--envelope requires --format json");
    }
    let root = application::repository_root::resolve(root).await?;
    let selection = if let Some(url) = args.mr {
        Selection::MergeRequest {
            url,
            api_base: args.mr_api_base,
        }
    } else if let Some(diff) = args.diff {
        doctor::diff_selection(&diff)?
    } else if args.staged {
        Selection::Staged
    } else if args.worktree {
        Selection::Worktree {
            base: args.base.unwrap_or_else(|| "HEAD".into()),
        }
    } else if let Some(path) = &args.path {
        Selection::Path {
            path: path.clone(),
            base: args.base.unwrap_or_else(|| "HEAD".into()),
        }
    } else {
        Selection::Worktree {
            base: args.base.unwrap_or_else(|| "HEAD".into()),
        }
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
