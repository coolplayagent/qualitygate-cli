//! Bazel-only entry point for the adapters capability boundary.

pub use qualitygate_config::config;
pub use qualitygate_domain::domain;
pub use qualitygate_paths::paths;
pub use qualitygate_snapshot::snapshot;

#[path = "../../src/qualitygate/adapters.rs"]
pub mod adapters;

#[path = "../../src/qualitygate/agent_runtime"]
pub mod agent_runtime {
    pub use qualitygate_config::agent_runtime::obligation_validation;
    pub use qualitygate_domain::agent_runtime::host_decisions;
    pub use qualitygate_domain::agent_runtime::obligation_contracts;
}

#[path = "../../src/qualitygate/architecture_model"]
pub mod architecture_model {
    pub use qualitygate_config::architecture_model::inventory;
    pub use qualitygate_domain::architecture_model::model;
}

#[path = "../../src/qualitygate/check_planning"]
pub mod check_planning {
    pub use qualitygate_config::check_planning::dependencies;
    pub use qualitygate_config::check_planning::discovery;
    pub use qualitygate_config::check_planning::initialization;
    pub use qualitygate_config::check_planning::loading;
    pub use qualitygate_config::check_planning::model;
    pub use qualitygate_config::check_planning::parallel;
    pub use qualitygate_config::check_planning::plan;
    pub use qualitygate_config::check_planning::project_inventory;
    pub use qualitygate_config::check_planning::python;
    pub use qualitygate_config::check_planning::runtime_validation;
    pub use qualitygate_config::check_planning::tool_facts;
    pub use qualitygate_config::check_planning::validation;
    pub use qualitygate_config::check_planning::yaml_budget;
    pub use qualitygate_config::check_planning::yaml_scalar_work;
    pub use qualitygate_domain::check_planning::project;
    pub use qualitygate_domain::check_planning::runtime_contracts;
}

#[path = "../../src/qualitygate/compatibility_verification"]
pub mod compatibility_verification {
    #[path = "verifier.rs"]
    pub mod verifier;
    pub use qualitygate_config::compatibility_verification::compatibility_spec;
}

#[path = "../../src/qualitygate/constraint_coverage"]
pub mod constraint_coverage {
    pub use qualitygate_config::constraint_coverage::constraint_inventory;
    pub use qualitygate_config::constraint_coverage::constraints;
    pub use qualitygate_domain::constraint_coverage::constraint;
}

pub use qualitygate_domain::content_digest;

#[path = "../../src/qualitygate/external_acceptance"]
pub mod external_acceptance {
    #[path = "provenance_verification.rs"]
    pub mod provenance_verification;
    #[path = "signature_verification.rs"]
    pub mod signature_verification;
    #[path = "trailer_analysis.rs"]
    pub mod trailer_analysis;
    pub use qualitygate_config::external_acceptance::lineage_validation;
    pub use qualitygate_config::external_acceptance::trust_store;
    pub use qualitygate_domain::external_acceptance::case_lineage;
    pub use qualitygate_domain::external_acceptance::manual_contracts;
    pub use qualitygate_domain::external_acceptance::provenance_contracts;
}

#[path = "../../src/qualitygate/gate_execution"]
pub mod gate_execution {
    pub use qualitygate_domain::gate_execution::check_scope;
    pub use qualitygate_domain::gate_execution::gate;
}

#[path = "../../src/qualitygate/judgment_review"]
pub mod judgment_review {
    pub use qualitygate_config::judgment_review::policy_loading;
    pub use qualitygate_domain::judgment_review::assessment_contracts;
}

#[path = "../../src/qualitygate/maven_analysis"]
pub mod maven_analysis {
    #[path = "dependency_usage.rs"]
    pub mod dependency_usage;
    #[path = "project_model.rs"]
    pub mod project_model;
}

#[path = "../../src/qualitygate/pilot_acceptance"]
pub mod pilot_acceptance {
    #[path = "acceptance.rs"]
    pub mod acceptance;
    #[path = "authorization.rs"]
    pub mod authorization;
    pub use qualitygate_config::pilot_acceptance::inventory_loading;
    pub use qualitygate_domain::pilot_acceptance::pilot_contracts;
}

#[path = "../../src/qualitygate/policy_lifecycle"]
pub mod policy_lifecycle {
    #[path = "approval.rs"]
    pub mod approval;
    #[path = "rollback.rs"]
    pub mod rollback;
    pub use qualitygate_config::policy_lifecycle::active_package;
    pub use qualitygate_config::policy_lifecycle::candidate_store;
    pub use qualitygate_config::policy_lifecycle::effectiveness_history;
    pub use qualitygate_config::policy_lifecycle::policy_acceptance;
    pub use qualitygate_config::policy_lifecycle::policy_artifacts;
    pub use qualitygate_config::policy_lifecycle::policy_store;
    pub use qualitygate_config::policy_lifecycle::promotion_store;
    pub use qualitygate_config::policy_lifecycle::rollback_store;
    pub use qualitygate_config::policy_lifecycle::source_reviews;
    pub use qualitygate_config::policy_lifecycle::validation_store;
    pub use qualitygate_domain::policy_lifecycle::effectiveness_measures;
    pub use qualitygate_domain::policy_lifecycle::evolution;
    pub use qualitygate_domain::policy_lifecycle::policy_approval;
    pub use qualitygate_domain::policy_lifecycle::policy_evaluation;
    pub use qualitygate_domain::policy_lifecycle::policy_input;
    pub use qualitygate_domain::policy_lifecycle::rollback_contracts;
    pub use qualitygate_domain::policy_lifecycle::source_review;
}

#[path = "../../src/qualitygate/python_analysis"]
pub mod python_analysis {
    #[path = "package_metadata.rs"]
    pub mod package_metadata;
    #[path = "project_model.rs"]
    pub mod project_model;
}

#[path = "../../src/qualitygate/repair_feedback"]
pub mod repair_feedback {
    pub use qualitygate_domain::repair_feedback::feedback_projection;
}

#[path = "../../src/qualitygate/report_evidence"]
pub mod report_evidence {
    #[path = "diagnostic_budget.rs"]
    pub mod diagnostic_budget;
    #[path = "json_budget.rs"]
    pub mod json_budget;
    #[path = "tool_reports/mod.rs"]
    pub mod tool_reports;
    pub use qualitygate_config::report_evidence::decision_schema;
    pub use qualitygate_domain::report_evidence::coverage;
    pub use qualitygate_domain::report_evidence::decision_envelope;
    pub use qualitygate_domain::report_evidence::ratchet;
    pub use qualitygate_domain::report_evidence::report;
    pub use qualitygate_domain::report_evidence::verification;
}

#[path = "../../src/qualitygate/rule_catalog"]
pub mod rule_catalog {
    pub use qualitygate_config::rule_catalog::builtin_compatibility;
    pub use qualitygate_config::rule_catalog::builtin_validation;
    pub use qualitygate_config::rule_catalog::catalog;
    pub use qualitygate_config::rule_catalog::catalog_assets;
    pub use qualitygate_config::rule_catalog::categories;
    pub use qualitygate_config::rule_catalog::custom_validation;
    pub use qualitygate_config::rule_catalog::parameters;
    pub use qualitygate_config::rule_catalog::project_rules;
    pub use qualitygate_config::rule_catalog::rule_authoring;
    pub use qualitygate_config::rule_catalog::rule_management;
    pub use qualitygate_config::rule_catalog::rule_query;
    pub use qualitygate_config::rule_catalog::rule_schema;
    pub use qualitygate_config::rule_catalog::tool_source_validation;
    pub use qualitygate_domain::rule_catalog::category;
    pub use qualitygate_domain::rule_catalog::expression_node;
    pub use qualitygate_domain::rule_catalog::language;
    pub use qualitygate_domain::rule_catalog::normative;
    pub use qualitygate_domain::rule_catalog::operator;
    pub use qualitygate_domain::rule_catalog::operator_v3;
    pub use qualitygate_domain::rule_catalog::operator_v4;
    pub use qualitygate_domain::rule_catalog::operator_v4_types;
    pub use qualitygate_domain::rule_catalog::rule_guidance;
    pub use qualitygate_domain::rule_catalog::rule_lifecycle;
    pub use qualitygate_domain::rule_catalog::rule_parameters;
    pub use qualitygate_domain::rule_catalog::rule_validation;
}

#[path = "../../src/qualitygate/builtin_rules"]
pub mod builtin_rules {
    #[path = "artifact_hygiene.rs"]
    pub(crate) mod artifact_hygiene;
    #[path = "builtin_conventions.rs"]
    pub mod builtin_conventions;
    #[path = "dependency_graph.rs"]
    pub(crate) mod dependency_graph;
    #[path = "dispatch.rs"]
    pub mod dispatch;
    #[path = "file_syntax.rs"]
    pub(crate) mod file_syntax;
    #[path = "graph_cycles.rs"]
    pub(crate) mod graph_cycles;
    #[path = "language_allow_list.rs"]
    pub mod language_allow_list;
    #[path = "language_syntax.rs"]
    pub mod language_syntax;
    #[path = "syntax_evidence.rs"]
    pub(crate) mod syntax_evidence;
    #[path = "yaml_review.rs"]
    pub(crate) mod yaml_review;
    #[path = "native_context.rs"]
    pub(crate) mod native_context;
    #[path = "native_syntax.rs"]
    pub mod native_syntax;
    #[path = "project_checks.rs"]
    pub mod project_checks;
    #[path = "shell_conventions.rs"]
    pub mod shell_conventions;
    #[path = "structure_rules.rs"]
    pub mod structure_rules;
}

#[path = "../../src/qualitygate/rule_engine"]
pub mod rule_engine {
    #[path = "custom_rules/mod.rs"]
    pub mod custom_rules;
    #[path = "evaluation_facts.rs"]
    pub mod evaluation_facts;
    #[path = "markers.rs"]
    pub mod markers;
    #[path = "operators_v2.rs"]
    pub mod operators_v2;
    #[path = "operators_v3.rs"]
    pub mod operators_v3;
    #[path = "operators_v4.rs"]
    pub mod operators_v4;
    pub use qualitygate_domain::rule_engine::{
        assertion_v4, expression_walk, operators_v4_facts, scalar_collections,
    };
}

pub mod rule_evaluation {
    pub use crate::builtin_rules::{
        builtin_conventions, dispatch as builtin_rules, language_syntax, native_syntax,
        project_checks, shell_conventions, structure_rules,
    };
    pub use crate::rule_engine::{
        assertion_v4, custom_rules, evaluation_facts, markers, operators_v2, operators_v3,
        operators_v4, operators_v4_facts,
    };
}

#[path = "../../src/qualitygate/selfcheck"]
pub mod selfcheck {
    pub use qualitygate_config::selfcheck::fixture_catalog;
    pub use qualitygate_config::selfcheck::policy_fixtures;
    pub use qualitygate_domain::selfcheck::fixture_results;
}

#[path = "../../src/qualitygate/check_preflight"]
pub mod check_preflight {
    pub use qualitygate_config::check_preflight::preflight_schema;
    pub use qualitygate_domain::check_preflight::readiness_contracts;
}

#[path = "../../src/qualitygate/source_analysis"]
pub mod source_analysis {
    #[path = "analysis_workers.rs"]
    pub mod analysis_workers;
    #[path = "declaration_fields.rs"]
    pub(crate) mod declaration_fields;
    #[path = "entity_changes.rs"]
    pub mod entity_changes;
    #[path = "go_bindings.rs"]
    pub(crate) mod go_bindings;
    #[path = "graph_imports.rs"]
    pub(crate) mod graph_imports;
    #[path = "graph_resolution.rs"]
    pub(crate) mod graph_resolution;
    #[path = "graph_rust.rs"]
    pub(crate) mod graph_rust;
    #[path = "java_bindings.rs"]
    pub(crate) mod java_bindings;
    #[path = "language_bindings.rs"]
    pub mod language_bindings;
    #[path = "archive_review.rs"]
    pub(crate) mod archive_review;
    #[path = "language_review.rs"]
    pub(crate) mod language_review;
    #[path = "shell_expansions.rs"]
    pub(crate) mod shell_expansions;
    #[path = "language_shell.rs"]
    pub mod language_shell;
    #[path = "native_flow.rs"]
    pub(crate) mod native_flow;
    #[path = "native_format.rs"]
    pub(crate) mod native_format;
    #[path = "native_guards.rs"]
    pub(crate) mod native_guards;
    #[path = "native_macros.rs"]
    pub(crate) mod native_macros;
    #[path = "native_records.rs"]
    pub(crate) mod native_records;
    #[path = "native_review.rs"]
    pub(crate) mod native_review;
    #[path = "native_sites.rs"]
    pub(crate) mod native_sites;
    #[path = "native_test_state.rs"]
    pub(crate) mod native_test_state;
    #[path = "rust_functions.rs"]
    pub(crate) mod rust_functions;
    #[path = "syntax/mod.rs"]
    pub mod syntax;
    #[path = "typescript_bindings.rs"]
    pub(crate) mod typescript_bindings;
    #[path = "typescript_calls.rs"]
    pub(crate) mod typescript_calls;
}

#[path = "../../src/qualitygate/test_effectiveness"]
pub mod test_effectiveness {
    pub use qualitygate_config::test_effectiveness::execution_spec;
    pub use qualitygate_domain::test_effectiveness::counterexample_decisions;
}

#[path = "../../src/qualitygate/xml_parsing"]
pub mod xml_parsing {
    #[path = "document.rs"]
    pub mod document;
    pub use qualitygate_domain::xml_parsing::xml_budget;
}

#[path = "../../src/qualitygate/tool_evidence"]
pub mod tool_evidence {
    #[path = "collection_validation.rs"]
    pub(crate) mod collection_validation;
    #[path = "crapper.rs"]
    pub(crate) mod crapper;
    #[path = "dryer.rs"]
    pub(crate) mod dryer;
    pub use qualitygate_domain::tool_evidence::contracts;
    pub use qualitygate_domain::tool_evidence::decimal;
    pub use qualitygate_domain::tool_evidence::schema;
    #[path = "edn.rs"]
    pub(crate) mod edn;
    #[path = "inventory.rs"]
    pub mod inventory;
    #[path = "normalization.rs"]
    pub mod normalization;
}
