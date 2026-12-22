//! Parse the root command and dispatch each operation into its own poll frame.
#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;

use super::{
    check::{self, CheckArgs},
    output::{Output, decision_json},
    rule_commands::Rules,
    schema_commands::SchemaKind,
};
pub use crate::interfaces::render::Format;
use crate::{
    application::{self, repository_root::resolve},
    config,
    domain::{
        Severity,
        decision_envelope::{CommandKind, DecisionEnvelope},
    },
    interfaces::{policy, render},
    judgment_review::judgment_commands::Judgment,
};
use anyhow::{Result, bail};
use clap::{CommandFactory, Parser, Subcommand};
use std::{future::Future, path::PathBuf, pin::Pin};

type CommandFuture = Pin<Box<dyn Future<Output = Result<(String, u8)>> + Send>>;

#[derive(Debug, Parser)]
#[command(
    name = "qualitygate",
    version,
    about = "Snapshot-bound repository policy and task acceptance gates"
)]
pub struct Cli {
    #[arg(long, global = true, default_value = ".")]
    root: PathBuf,
    #[arg(long, global = true, default_value = config::CONFIG_FILE)]
    config: String,
    #[arg(long, global = true, value_enum, default_value = "table")]
    format: Format,
    /// Emit the versioned machine decision envelope for check, selfcheck, or rules validate.
    #[arg(long, global = true)]
    envelope: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Print the installed CLI version.
    Version,
    /// Offline runtime identity, supported protocols, capabilities and resource limits.
    Capabilities,
    /// Inspect snapshot and command prerequisites without running formal checks.
    Doctor(Box<crate::interfaces::doctor::DoctorArgs>),
    /// Run a bounded external warning assessment without changing a check gate.
    Judgment {
        #[command(subcommand)]
        command: Judgment,
    },
    /// Export a versioned machine-output JSON Schema.
    Schema {
        #[command(subcommand)]
        kind: SchemaKind,
    },
    /// Read-only pilot evidence and verification of externally signed start authorization.
    Pilot {
        #[command(subcommand)]
        command: crate::interfaces::pilot::Pilot,
    },
    /// Evidence retention, candidate revisions and immutable policy history.
    Policy {
        #[command(subcommand)]
        command: crate::interfaces::policy::Policy,
    },
    #[command(hide = true)]
    SelfcheckProbe {
        #[arg(value_parser = ["success", "failure", "timeout", "timeout-long", "overflow"])]
        mode: String,
    },
    /// Discover the repository and create a candidate policy without overwriting.
    Init {
        /// Include structurally complete command suggestions in a new candidate.
        #[arg(long)]
        with_checks: bool,
    },
    /// Execute policy and acceptance checks against a selected Git snapshot.
    Check(Box<CheckArgs>),
    /// Replay saved feedback offline. A match preserves the original gate exit code.
    VerifyFeedback {
        /// Exact compact check --feedback stdout, optionally with its final LF.
        #[arg(long)]
        feedback: PathBuf,
        /// Unfiltered persisted report.json. Embedded paths are never followed.
        #[arg(long)]
        report: PathBuf,
        /// Independently recorded sha256:... of the expected report bytes.
        #[arg(long)]
        expect_report_digest: Option<String>,
        /// Same display filter as the original check, if used.
        #[arg(long, value_parser = super::value_parsers::severity())]
        severity: Option<Severity>,
    },
    /// Project adopted behavior obligations for the consuming agent; runs no checks.
    AgentContract(Box<crate::interfaces::agent_contract::ProjectArgs>),
    /// Run a configured consuming agent with current Prompt injection and guarded delivery.
    AgentRun(Box<crate::interfaces::agent_run::AgentArgs>),
    /// Compare bundled minimal/typical/stress fixtures with independent goldens.
    Selfcheck {
        #[arg(long, value_parser = ["minimal", "typical", "stress"])]
        fixture: Option<String>,
        #[arg(long)]
        rule: Option<String>,
    },
    /// Discover rules and manage validated candidate configuration.
    Rules {
        #[command(subcommand)]
        command: Rules,
    },
    /// Display effective configuration and its source.
    Config {
        #[arg(long, required = true)]
        show: bool,
    },
}

impl Cli {
    pub fn validate_output(&self) -> Result<()> {
        if self.format == Format::Sarif {
            let Command::Check(args) = &self.command else {
                bail!("Only check supports SARIF");
            };
            args.validate_sarif(self.envelope)?;
        }
        Ok(())
    }

    pub fn output_format(&self) -> Format {
        if matches!(&self.command, Command::Check(args) if args.feedback) {
            // Feedback is a JSON protocol even when no --format was supplied.
            Format::Json
        } else {
            self.format
        }
    }

    pub fn failure_context(&self) -> application::policy_guidance::Context {
        let (selection, policy_ref) = match &self.command {
            Command::Check(args) => args.failure_scope(),
            _ => (None, false),
        };
        application::policy_guidance::Context {
            root: self.root.clone(),
            config: self.config.clone(),
            selection,
            policy_ref,
        }
    }

    /// Box only the selected command. Nested checks must fit on a small worker stack.
    pub fn run(self) -> CommandFuture {
        if let Err(error) = self.validate_output() {
            return Box::pin(std::future::ready(Err(error)));
        }
        let Self {
            root,
            config,
            format,
            envelope,
            command,
        } = self;
        let output = Output { format, envelope };
        match command {
            // These commands use independent protocols, including their error responses.
            Command::Version => Box::pin(async move {
                if envelope {
                    bail!("version does not produce a decision envelope");
                }
                let version = if format == Format::Json {
                    serde_json::json!({ "version": env!("CARGO_PKG_VERSION") }).to_string()
                } else {
                    Self::command().render_version().trim_end().to_owned()
                };
                Ok((version, 0))
            }),
            Command::VerifyFeedback {
                feedback,
                report,
                expect_report_digest,
                severity,
            } => Box::pin(async move {
                if envelope {
                    bail!(
                        "verify-feedback returns a verification receipt and does not issue a new decision envelope"
                    );
                }
                let receipt =
                    application::feedback::verify(feedback, report, expect_report_digest, severity)
                        .await?;
                let code = receipt.gate.decision.exit_code();
                output.render_metadata(&serde_json::to_value(receipt)?, code)
            }),
            Command::Capabilities => Box::pin(async move {
                if envelope {
                    bail!(
                        "Preflight uses its own protocol and does not produce a decision envelope"
                    );
                }
                let report = application::capabilities::report().await?;
                Ok((render::capabilities(&report, format)?, 0))
            }),
            Command::Doctor(args) => Box::pin(args.run(root, config, output)),
            _ if envelope && format != Format::Json => {
                Box::pin(async { bail!("--envelope requires --format json") })
            }
            Command::Check(args) => Box::pin(check::run(root, config, *args, output)),
            Command::Schema { kind } => Box::pin(kind.export()),
            Command::Rules { command } => Box::pin(command.run(root, config, output)),
            Command::SelfcheckProbe { mode } => {
                Box::pin(async move { Ok(application::selfcheck::probe(&mode).await) })
            }
            Command::Selfcheck { fixture, rule } => Box::pin(selfcheck(fixture, rule, output)),
            Command::Init { with_checks } => {
                Box::pin(initialize(root, config, with_checks, output))
            }
            Command::Config { .. } => Box::pin(async move {
                let value =
                    application::policy_active::configuration(resolve(root).await?, config).await?;
                output.render_metadata(&value, 0)
            }),
            Command::Judgment { command } => {
                Box::pin(async move { command.run(resolve(root).await?, output).await })
            }
            Command::Pilot { command } => {
                Box::pin(async move { command.run(resolve(root).await?, output).await })
            }
            Command::Policy { command } => Box::pin(async move {
                let root = resolve(root).await?;
                if envelope && !command.supports_envelope() {
                    bail!("--envelope is available for policy transitions only");
                }
                let result = policy::run(root, config, command).await?;
                output.decision(CommandKind::PolicyTransition, result)
            }),
            Command::AgentContract(args) => Box::pin(async move {
                let root = resolve(root).await?;
                if envelope {
                    bail!("Agent contract projection uses its own protocol");
                }
                let role = args.role.clone();
                let projection =
                    application::agent_contract::project(args.options(root, config)?, role).await?;
                let code = if projection.ready { 0 } else { 2 };
                output.render_metadata(&serde_json::to_value(projection)?, code)
            }),
            Command::AgentRun(args) => Box::pin(async move {
                let root = resolve(root).await?;
                if envelope {
                    bail!("Agent host uses its own lifecycle protocol");
                }
                let result = application::agent_host::run(args.options(root, config)).await?;
                let code = if result["complete"] == true { 0 } else { 2 };
                output.render_metadata(&result, code)
            }),
        }
    }
}

async fn selfcheck(
    fixture: Option<String>,
    rule: Option<String>,
    output: Output,
) -> Result<(String, u8)> {
    let report = application::selfcheck::run(fixture, rule).await;
    let code = report.decision.exit_code();
    if output.envelope {
        let envelope = DecisionEnvelope::from_selfcheck(&report)?;
        return Ok((decision_json(&envelope)?, code));
    }
    Ok((render::selfcheck(&report, output.format)?, code))
}

async fn initialize(
    root: PathBuf,
    config: String,
    with_checks: bool,
    output: Output,
) -> Result<(String, u8)> {
    let root = resolve(root).await?;
    let path = config.clone();
    let initialize_root = root.clone();
    let initialized = tokio::task::spawn_blocking(move || {
        config::initialize_at(&initialize_root, path.as_ref(), with_checks)
    })
    .await??;
    let snapshot_preflight = match application::initialization_preflight(
        &root,
        &initialized.config,
        &config,
    )
    .await
    {
        Ok(preflight) => serde_json::to_value(preflight)?,
        Err(error) => serde_json::json!({
            "complete": false,
            "reason": format!("{error:#}"),
            "next_steps": ["Snapshot preflight is incomplete; candidate creation does not establish check readiness. Run check after reviewing the acquisition error."]
        }),
    };

    output.render_metadata(&serde_json::json!({
        "schema_version":1,
        "source":config,
        "config":initialized.config,
        "discovery":initialized.discovery,
        "snapshot_preflight":snapshot_preflight,
        "created":initialized.created,
        "with_checks_applied":initialized.with_checks_applied,
        "status":"candidate",
        "message":"Review candidate checks, report requirements and capability gaps before enforcing this policy",
    }),0)
}
