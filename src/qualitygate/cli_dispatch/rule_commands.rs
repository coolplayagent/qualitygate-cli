//! CLI operations on the selected rule catalog, candidate and review history.
use super::{
    output::{Output, decision_json},
    schema_commands::{self, BuiltinSchemaKind},
};
use crate::{
    application,
    config::{self, rule_management::Mutation, rule_query},
    domain::{
        Decision, Gate, Severity, decision_envelope::DecisionEnvelope,
        language::SyntaxDeclarationError, rule_lifecycle::RuleState,
    },
    interfaces::{render, rule_lifecycle},
};
use anyhow::{Result, bail};
use clap::Subcommand;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Debug, Subcommand)]
pub(crate) enum Rules {
    /// Aggregate check-level observations from a directory of retained reports.
    Health {
        #[arg(long)]
        reports: PathBuf,
    },
    #[command(alias = "evidence")]
    History {
        rule_id: String,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long, default_value_t = 32, value_parser = clap::value_parser!(u16).range(1..=256))]
        limit: u16,
    },
    /// Prepare a fresh candidate for protected revalidation; approval is still required.
    Revalidate(rule_lifecycle::Change),
    Demote(rule_lifecycle::Change),
    Deprecate(rule_lifecycle::Change),
    Retire(rule_lifecycle::Change),
    Revoke(rule_lifecycle::Change),
    /// Load selected categories together with all mandatory policy constraints.
    Context {
        /// Show compact developer specs for built-ins alongside project constraints.
        #[arg(long)]
        specs: bool,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        policy_ref: Option<String>,
    },
    /// Inventory all available rule packages, without enabling them.
    List {
        #[arg(long)]
        language: Option<String>,
        #[arg(long, default_value = "all", value_parser = ["all", "builtin", "project"])]
        source: String,
        #[arg(long)]
        category: Option<String>,
    },
    Enable {
        rule_id: String,
    },
    Disable {
        rule_id: String,
    },
    Describe {
        rule_id: String,
    },
    Assign {
        rule_id: String,
        #[arg(long)]
        category: String,
    },
    Unassign {
        rule_id: String,
        #[arg(long)]
        category: String,
    },
    Configure {
        rule_id: String,
        /// JSON values, for example --param 'patterns.rust="^test_"'.
        #[arg(long = "param")]
        parameters: Vec<String>,
        #[arg(long, value_parser = super::value_parsers::severity())]
        severity: Option<Severity>,
        #[arg(long, action = clap::ArgAction::Set)]
        required: Option<bool>,
    },
    Categories {
        #[command(subcommand)]
        command: Option<Categories>,
    },
    /// Export a project rule, built-in parameters or language-syntax definition schema.
    Schema {
        #[arg(long, value_enum)]
        builtin: Option<BuiltinSchemaKind>,
    },
    /// Validate YAML/JSON rules, DSL semantics and current source bindings.
    Validate {
        #[arg(default_value = config::catalog::PROJECT_RULES_DIR)]
        path: String,
    },
    /// Compute a source binding from one exact normative ATX section.
    Source {
        #[arg(long)]
        document: String,
        #[arg(long)]
        section: String,
    },
    /// Validate and save a candidate in qualitygate/rules as a YAML file named after its rule ID.
    Generate {
        #[arg(long)]
        input: String,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum Categories {
    List,
    Create {
        name: String,
        #[arg(long, default_value = "")]
        description: String,
    },
    Rename {
        name: String,
        new_name: String,
    },
    Delete {
        name: String,
        #[arg(long)]
        force: bool,
    },
}

impl Rules {
    pub(crate) async fn run(
        self,
        root: PathBuf,
        path: String,
        output: Output,
    ) -> Result<(String, u8)> {
        let mut repository = Repository { root, path };
        // Schema export has no repository inputs.
        if !matches!(self, Self::Schema { .. }) {
            repository.root = application::repository_root::resolve(repository.root).await?;
            if output.envelope && !matches!(self, Self::Validate { .. }) {
                bail!("--envelope is available for rules validate only");
            }
        }
        let checks_syntax = matches!(self, Self::List { .. } | Self::Generate { .. });
        match self.dispatch(repository, output).await {
            Err(error) if checks_syntax && error.is::<SyntaxDeclarationError>() => {
                let gate = Gate {
                    complete: true,
                    decision: Decision::Fail,
                    blockers: vec![format!("{error:#}")],
                };
                output.render_metadata(
                    &json!({"schema_version":1,"gate":gate}),
                    Decision::Fail.exit_code(),
                )
            }
            result => result,
        }
    }

    async fn dispatch(self, repository: Repository, output: Output) -> Result<(String, u8)> {
        let value = match self {
            Self::Schema { builtin } => return schema_commands::rule_schema(builtin).await,
            Self::Health { reports } => {
                let root = repository.root;
                let report = tokio::task::spawn_blocking(move || {
                    application::rule_health::collect(&root, &reports)
                })
                .await??;
                return Ok((render::rule_health(&report, output.format)?, 0));
            }
            Self::Context {
                specs,
                category,
                policy_ref,
            } => {
                let Repository { root, path } = repository;
                let mut value =
                    application::rule_context::read(root, path, category, policy_ref).await?;
                if specs {
                    rule_query::compact_specs(&mut value);
                }
                value
            }
            Self::Revalidate(change) => {
                repository.transition(change, RuleState::Revalidate).await?
            }
            Self::Demote(change) => repository.transition(change, RuleState::Demoted).await?,
            Self::Deprecate(change) => repository.transition(change, RuleState::Deprecated).await?,
            Self::Retire(change) => repository.transition(change, RuleState::Retired).await?,
            Self::Revoke(change) => repository.transition(change, RuleState::Revoked).await?,
            Self::Validate { path } => return repository.validate(path, output).await,
            Self::History {
                rule_id,
                offset,
                limit,
            } => {
                repository
                    .with_policy(move |root, _| {
                        config::policy_effectiveness::rule_history(
                            root,
                            &rule_id,
                            offset,
                            limit.into(),
                        )
                    })
                    .await?
            }
            Self::List {
                language,
                source,
                category,
            } => {
                repository
                    .with_policy(move |root, path| {
                        rule_query::list_filtered(
                            root,
                            path,
                            language.as_deref(),
                            &source,
                            category.as_deref(),
                        )
                    })
                    .await?
            }
            Self::Describe { rule_id } => {
                repository
                    .with_policy(move |root, path| rule_query::describe(root, path, &rule_id))
                    .await?
            }
            Self::Enable { rule_id } => {
                let mut result = repository.update(Mutation::Enable(rule_id.clone())).await?;
                result["enabled"] = json!(rule_id);
                result
            }
            Self::Disable { rule_id } => repository.update(Mutation::Disable(rule_id)).await?,
            Self::Assign {
                rule_id: id,
                category,
            } => repository.update(Mutation::Assign { id, category }).await?,
            Self::Unassign {
                rule_id: id,
                category,
            } => {
                repository
                    .update(Mutation::Unassign { id, category })
                    .await?
            }
            Self::Configure {
                rule_id: id,
                parameters,
                severity,
                required,
            } => {
                repository
                    .update(Mutation::Configure {
                        id,
                        parameters,
                        severity,
                        required,
                    })
                    .await?
            }
            Self::Categories { command } => {
                repository
                    .categories(command.unwrap_or(Categories::List))
                    .await?
            }
            Self::Source { document, section } => {
                repository
                    .with_policy(move |root, _| {
                        Ok(json!({
                            "schema_version":1,
                            "source":config::rule_authoring::source(root,&document,&section)?,
                            "review_trust":"local_candidate"
                        }))
                    })
                    .await?
            }
            Self::Generate { input } => {
                repository
                    .with_policy(move |root, _| config::rule_authoring::generate(root, &input))
                    .await?
            }
        };
        output.render_metadata(&value, 0)
    }
}

struct Repository {
    root: PathBuf,
    path: String,
}

impl Repository {
    async fn transition(self, change: rule_lifecycle::Change, state: RuleState) -> Result<Value> {
        rule_lifecycle::run(self.root, change, state).await
    }

    async fn categories(self, command: Categories) -> Result<Value> {
        let mutation = match command {
            Categories::List => return self.with_policy(rule_query::categories).await,
            Categories::Create { name, description } => Mutation::Create { name, description },
            Categories::Rename { name, new_name } => Mutation::Rename { name, new_name },
            Categories::Delete { name, force } => Mutation::Delete { name, force },
        };
        self.update(mutation).await
    }

    async fn update(self, mutation: Mutation) -> Result<Value> {
        self.with_policy(move |root, path| {
            config::rule_management::update(root, path.as_ref(), mutation)
        })
        .await
    }

    async fn with_policy(
        self,
        operation: impl FnOnce(&Path, &str) -> Result<Value> + Send + 'static,
    ) -> Result<Value> {
        let signed = application::policy_active::load(self.root.clone())
            .await?
            .is_some();
        let mut value =
            tokio::task::spawn_blocking(move || operation(&self.root, &self.path)).await??;
        if signed && value.get("review_trust").is_some() {
            value["review_trust"] = json!("signed_active_policy");
        }
        Ok(value)
    }

    async fn validate(self, path: String, output: Output) -> Result<(String, u8)> {
        let signed = application::policy_active::load(self.root.clone())
            .await?
            .is_some();
        tokio::task::spawn_blocking(move || {
            let mut report = config::rule_authoring::validate(&self.root, &path)?;
            if signed {
                report.review_trust = "signed_active_policy".into();
            }
            let code = report.decision.exit_code();
            if output.envelope {
                let decision = DecisionEnvelope::from_rule_validation(&report)?;
                return Ok((decision_json(&decision)?, code));
            }
            output.render_metadata(&serde_json::to_value(report)?, code)
        })
        .await?
    }
}
