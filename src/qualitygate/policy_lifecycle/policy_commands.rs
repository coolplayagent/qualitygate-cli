//! Policy archive command arguments; storage and mutation remain configuration-owned.

use crate::{
    application,
    config::{policy_candidates, rule_management::Mutation},
    domain::{
        Severity,
        evolution::{Actor, ActorKind},
    },
};
use anyhow::Result;
use clap::{Args, Subcommand};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, Subcommand)]
pub(crate) enum Policy {
    /// Inspect the scoped rule exceptions in the selected policy.
    Exceptions {
        #[command(subcommand)]
        command: Exceptions,
    },
    RollbackSubject {
        #[arg(long)]
        to: String,
        #[arg(long)]
        trust_store: PathBuf,
        #[command(flatten)]
        attribution: Attribution,
    },
    Rollback {
        #[arg(long)]
        to: String,
        #[arg(long)]
        trust_store: PathBuf,
        #[arg(long)]
        approval: PathBuf,
    },
    /// Compare retained evaluations only within matched resource and evaluator groups.
    Effectiveness {
        #[arg(long)]
        policy_ref: Option<String>,
        #[command(flatten)]
        page: Page,
    },
    Record {
        reference: String,
        #[arg(long, value_parser = ["check_report", "validation_attempt", "policy_approval", "candidate", "blob"])]
        kind: String,
    },
    /// Identify this evaluator before an operator authorizes an acceptance epoch.
    Evaluator,
    Evaluation {
        reference: String,
    },
    /// Retain source evidence without treating claims as verified policy.
    Evidence {
        #[command(subcommand)]
        command: Evidence,
    },
    /// Propose isolated, immutable policy revisions.
    Candidate {
        #[command(subcommand)]
        command: Candidate,
    },
    /// Read an immutable policy version by digest.
    Show {
        digest: String,
    },
    /// Read retained policy transitions, newest first, with a bounded cursor.
    History {
        #[arg(long)]
        cursor: Option<String>,
        #[arg(long, default_value_t = 32, value_parser = clap::value_parser!(u16).range(1..=256))]
        limit: u16,
    },
}

#[derive(Debug, Args)]
pub(crate) struct Attribution {
    #[arg(long)]
    actor: String,
    #[arg(long, value_parser = crate::interfaces::value_parsers::actor_kind(), default_value = "agent")]
    actor_kind: ActorKind,
}
impl Attribution {
    fn into_actor(self) -> Actor {
        Actor {
            id: self.actor,
            kind: self.actor_kind,
        }
    }
}

#[derive(Debug, Args)]
pub(crate) struct Page {
    #[arg(long, default_value_t = 0)]
    offset: usize,
    #[arg(long, default_value_t = 32, value_parser = clap::value_parser!(u16).range(1..=256))]
    limit: u16,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Exceptions {
    List,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Evidence {
    Add {
        #[arg(long)]
        input: String,
        #[arg(long)]
        source: String,
    },
    Show {
        reference: String,
    },
    List(Page),
}

#[derive(Debug, Subcommand)]
pub(crate) enum Candidate {
    ApprovalSubject {
        id: String,
        #[arg(long)]
        trust_store: PathBuf,
    },
    Approve {
        id: String,
        #[arg(long)]
        approval: PathBuf,
        #[arg(long)]
        trust_store: PathBuf,
    },
    Promote {
        id: String,
    },
    Validate {
        id: String,
        #[arg(long)]
        baseline: String,
        #[arg(long)]
        task: PathBuf,
        #[arg(long)]
        trust_store: PathBuf,
        #[arg(long)]
        evidence_dir: PathBuf,
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=8))]
        jobs: Option<u16>,
        #[command(flatten)]
        attribution: Attribution,
    },
    Abandon {
        id: String,
        #[arg(long)]
        reason: String,
        #[command(flatten)]
        attribution: Attribution,
    },
    Create {
        #[arg(long)]
        from_policy_ref: String,
        #[arg(long, required = true)]
        evidence: Vec<String>,
        #[arg(long)]
        reason: String,
        #[command(flatten)]
        attribution: Attribution,
    },
    Show {
        id: String,
    },
    List(Page),
    Rules {
        #[command(subcommand)]
        command: CandidateRules,
    },
    Reject {
        id: String,
        #[arg(long)]
        reason: String,
        #[command(flatten)]
        attribution: Attribution,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum CandidateRules {
    Enable {
        candidate_id: String,
        rule_id: String,
        #[command(flatten)]
        attribution: Attribution,
    },
    Disable {
        candidate_id: String,
        rule_id: String,
        #[command(flatten)]
        attribution: Attribution,
    },
    Configure {
        candidate_id: String,
        rule_id: String,
        #[arg(long = "param")]
        parameters: Vec<String>,
        #[arg(long, value_parser = crate::interfaces::value_parsers::severity())]
        severity: Option<Severity>,
        #[arg(long, action = clap::ArgAction::Set)]
        required: Option<bool>,
        #[command(flatten)]
        attribution: Attribution,
    },
}

impl Policy {
    pub(crate) fn supports_envelope(&self) -> bool {
        matches!(
            self,
            Policy::Rollback { .. }
                | Policy::Candidate {
                    command: Candidate::Promote { .. }
                        | Candidate::Approve { .. }
                        | Candidate::Validate { .. }
                        | Candidate::Reject { .. }
                        | Candidate::Abandon { .. }
                        | Candidate::Create { .. }
                        | Candidate::Rules { .. }
                }
        )
    }
}

pub(crate) async fn run(
    root: PathBuf,
    config_path: String,
    command: Policy,
) -> Result<(Value, u8)> {
    let result = match command {
        Policy::Exceptions {
            command: Exceptions::List,
        } => application::ledger::list(root, config_path).await?,
        Policy::RollbackSubject {
            to,
            trust_store,
            attribution,
        } => {
            application::policy_rollback::subject(root, to, trust_store, attribution.into_actor())
                .await?
        }
        Policy::Rollback {
            to,
            trust_store,
            approval,
        } => application::policy_rollback::rollback(root, to, trust_store, approval).await?,
        Policy::Evaluator => application::policy_validation::evaluator().await?,
        Policy::Candidate { command } => return command.run(root, config_path).await,
        Policy::Effectiveness { policy_ref, page } => {
            with_archive(root, move |root| {
                crate::config::policy_effectiveness::report(
                    root,
                    policy_ref.as_deref(),
                    page.offset,
                    page.limit.into(),
                )
            })
            .await?
        }
        Policy::Record { reference, kind } => {
            with_archive(root, move |root| {
                crate::config::policy_effectiveness::record(root, &reference, &kind)
            })
            .await?
        }
        Policy::Evaluation { reference } => {
            with_archive(root, move |root| {
                crate::config::policy_validation::evaluation(root, &reference)
            })
            .await?
        }
        Policy::Evidence { command } => with_archive(root, move |root| command.run(root)).await?,
        Policy::Show { digest } => {
            with_archive(root, move |root| {
                policy_candidates::show(root, "policy", &digest)
            })
            .await?
        }
        Policy::History { cursor, limit } => {
            with_archive(root, move |root| {
                policy_candidates::history(root, cursor.as_deref(), limit.into())
            })
            .await?
        }
    };
    Ok((result, 0))
}

async fn with_archive(
    root: PathBuf,
    operation: impl FnOnce(&Path) -> Result<Value> + Send + 'static,
) -> Result<Value> {
    tokio::task::spawn_blocking(move || operation(&root)).await?
}

impl Evidence {
    fn run(self, root: &Path) -> Result<Value> {
        match self {
            Self::Add { input, source } => {
                policy_candidates::retain_from_files(root, &input, &source)
            }
            Self::Show { reference } => policy_candidates::show(root, "evidence", &reference),
            Self::List(page) => {
                policy_candidates::list(root, "evidence", page.offset, page.limit.into())
            }
        }
    }
}

impl Candidate {
    async fn run(self, root: PathBuf, config_path: String) -> Result<(Value, u8)> {
        let result = match self {
            Self::ApprovalSubject { id, trust_store } => {
                application::policy_promotion::subject(root, id, trust_store).await?
            }
            Self::Approve {
                id,
                approval,
                trust_store,
            } => {
                return application::policy_promotion::approve(root, id, approval, trust_store)
                    .await;
            }
            Self::Promote { id } => application::policy_promotion::promote(root, id).await?,
            Self::Validate {
                id,
                baseline,
                task,
                trust_store,
                evidence_dir,
                jobs,
                attribution,
            } => {
                return application::policy_validation::validate(
                    application::policy_validation::ValidateOptions {
                        root,
                        candidate_id: id,
                        baseline,
                        task,
                        trust_store,
                        evidence_dir,
                        jobs,
                        actor: attribution.into_actor(),
                    },
                )
                .await;
            }
            Self::Create {
                from_policy_ref,
                evidence,
                reason,
                attribution,
            } => {
                application::policy_candidates::create(
                    root,
                    config_path,
                    from_policy_ref,
                    policy_candidates::Proposal {
                        actor: attribution.into_actor(),
                        reason,
                        evidence,
                    },
                )
                .await?
            }
            Self::Abandon {
                id,
                reason,
                attribution,
            } => {
                with_archive(root, move |root| {
                    crate::config::policy_validation::abandon(
                        root,
                        &id,
                        attribution.into_actor(),
                        &reason,
                    )
                })
                .await?
            }
            Self::Reject {
                id,
                reason,
                attribution,
            } => {
                with_archive(root, move |root| {
                    policy_candidates::reject(root, &id, attribution.into_actor(), &reason)
                })
                .await?
            }
            Self::Show { id } => {
                with_archive(root, move |root| {
                    policy_candidates::show(root, "candidate", &id)
                })
                .await?
            }
            Self::List(page) => {
                with_archive(root, move |root| {
                    policy_candidates::list(root, "candidate", page.offset, page.limit.into())
                })
                .await?
            }
            Self::Rules { command } => with_archive(root, move |root| command.apply(root)).await?,
        };
        Ok((result, 0))
    }
}

impl CandidateRules {
    fn apply(self, root: &Path) -> Result<Value> {
        let (id, attribution, mutation) = match self {
            Self::Enable {
                candidate_id,
                rule_id,
                attribution,
            } => (candidate_id, attribution, Mutation::Enable(rule_id)),
            Self::Disable {
                candidate_id,
                rule_id,
                attribution,
            } => (candidate_id, attribution, Mutation::Disable(rule_id)),
            Self::Configure {
                candidate_id,
                rule_id,
                parameters,
                severity,
                required,
                attribution,
            } => (
                candidate_id,
                attribution,
                Mutation::Configure {
                    id: rule_id,
                    parameters,
                    severity,
                    required,
                },
            ),
        };
        policy_candidates::mutate(root, &id, attribution.into_actor(), mutation)
    }
}

#[cfg(test)]
#[path = "policy_commands_tests.rs"]
mod tests;
