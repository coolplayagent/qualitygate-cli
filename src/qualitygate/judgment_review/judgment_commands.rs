//! Command arguments and input paths for advisory judgments.
use crate::{
    application::judgment, cli_dispatch::output::Output, domain::decision_envelope::CommandKind,
};
use anyhow::{Result, bail};
use clap::Subcommand;
use std::path::PathBuf;

#[derive(Debug, Subcommand)]
pub(crate) enum Judgment {
    /// Compute the source digest for a versioned question YAML document.
    QuestionDigest {
        #[arg(long)]
        input: PathBuf,
    },
    Run {
        #[arg(long)]
        report: PathBuf,
        #[arg(long)]
        policy: PathBuf,
        #[arg(long)]
        output_dir: PathBuf,
        #[arg(long)]
        fingerprint: Option<String>,
    },
    /// Summarize retained warning triage runs against independent review labels.
    Pilot {
        #[arg(long)]
        runs: PathBuf,
        #[arg(long)]
        labels: PathBuf,
        #[arg(long)]
        audit_seed: String,
    },
}

impl Judgment {
    pub(crate) async fn run(self, root: PathBuf, output: Output) -> Result<(String, u8)> {
        if output.envelope && !matches!(&self, Self::Pilot { .. }) {
            bail!("Judgment run already emits its typed assessment report");
        }
        let result = match self {
            Self::QuestionDigest { input } => {
                (judgment::question_digest(root.join(input)).await?, 0)
            }
            Self::Run {
                report,
                policy,
                output_dir,
                fingerprint,
            } => {
                judgment::run(judgment::Options {
                    root: root.clone(),
                    report: root.join(report),
                    policy: root.join(policy),
                    output_dir: root.join(output_dir),
                    fingerprint,
                })
                .await?
            }
            Self::Pilot {
                runs,
                labels,
                audit_seed,
            } => {
                judgment::summarize(judgment::PilotOptions {
                    runs: root.join(runs),
                    labels: root.join(labels),
                    audit_seed,
                })
                .await?
            }
        };
        output.decision(CommandKind::Pilot, result)
    }
}
