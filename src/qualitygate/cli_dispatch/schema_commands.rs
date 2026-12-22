//! Export machine-readable schemas without resolving a repository or loading policy.
use crate::{application, config};
use anyhow::Result;
use clap::Subcommand;
use serde_json::Value;

#[derive(Debug, Subcommand)]
pub(crate) enum SchemaKind {
    RuleHealth,
    AgentObligation,
    OperatorRule,
    OperatorRuleV3,
    OperatorRuleV4,
    ToolFactsV1,
    ProjectRuleFamily,
    Constraint,
    Capabilities,
    Doctor,
    DoctorSummary,
    DoctorV2,
    DoctorSummaryV2,
    Decision,
    Feedback,
    FeedbackVerification,
    ProjectRule,
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub(crate) enum BuiltinSchemaKind {
    ImportBoundary,
    DependencyGraph,
    LanguageSyntax,
}

impl SchemaKind {
    pub(crate) async fn export(self) -> Result<(String, u8)> {
        export(move || match self {
            SchemaKind::RuleHealth => application::rule_health::schema(),
            SchemaKind::AgentObligation => config::agent_contract::schema(),
            SchemaKind::OperatorRule => config::rule_schema::document_version(2),
            SchemaKind::OperatorRuleV3 => config::rule_schema::document_version(3),
            SchemaKind::OperatorRuleV4 => config::rule_schema::document_version(4),
            SchemaKind::ToolFactsV1 => Ok(crate::tool_evidence::schema::document()),
            SchemaKind::ProjectRuleFamily => config::rule_schema::family_document(),
            SchemaKind::Constraint => config::constraint_inventory::schema(),
            SchemaKind::Decision => config::decision_schema::document(),
            SchemaKind::Feedback => config::decision_schema::feedback_document(),
            SchemaKind::FeedbackVerification => {
                config::decision_schema::feedback_verification_document()
            }
            SchemaKind::ProjectRule => config::rule_schema::document(),
            SchemaKind::Capabilities => config::preflight_schema::capabilities_document(),
            SchemaKind::Doctor => config::preflight_schema::doctor_document(),
            SchemaKind::DoctorSummary => config::preflight_schema::doctor_summary_document(),
            SchemaKind::DoctorV2 => config::preflight_schema::doctor_v2_document(),
            SchemaKind::DoctorSummaryV2 => config::preflight_schema::doctor_summary_v2_document(),
        })
        .await
    }
}

pub(crate) async fn rule_schema(builtin: Option<BuiltinSchemaKind>) -> Result<(String, u8)> {
    let document: fn() -> anyhow::Result<serde_json::Value> = match builtin {
        Some(BuiltinSchemaKind::LanguageSyntax) => config::parameters::language_syntax_schema,
        Some(BuiltinSchemaKind::DependencyGraph) => config::parameters::dependency_graph_schema,
        Some(BuiltinSchemaKind::ImportBoundary) => config::parameters::import_boundary_schema,
        None => config::rule_schema::document,
    };
    export(document).await
}

async fn export(document: impl FnOnce() -> Result<Value> + Send + 'static) -> Result<(String, u8)> {
    let json = tokio::task::spawn_blocking(move || -> Result<String> {
        Ok(serde_json::to_string_pretty(&document()?)?)
    })
    .await??;
    Ok((json, 0))
}
