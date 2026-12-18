//! Bazel-only entry point for the domain capability boundary.

#[path = "../../src/qualitygate/domain.rs"]
pub mod domain;

#[path = "../../src/qualitygate/agent_runtime"]
pub mod agent_runtime {
    #[path = "host_decisions.rs"]
    pub mod host_decisions;
    #[path = "obligation_contracts.rs"]
    pub mod obligation_contracts;
}

#[path = "../../src/qualitygate/check_planning"]
pub mod check_planning {
    #[path = "project.rs"]
    pub mod project;
    #[path = "runtime_contracts.rs"]
    pub mod runtime_contracts;
    #[path = "selection_contracts.rs"]
    pub mod selection_contracts;
}

#[path = "../../src/qualitygate/architecture_model"]
pub mod architecture_model {
    #[path = "model.rs"]
    pub mod model;
}

#[path = "../../src/qualitygate/constraint_coverage"]
pub mod constraint_coverage {
    #[path = "constraint.rs"]
    pub mod constraint;
}

#[path = "../../src/qualitygate/content_digest.rs"]
pub mod content_digest;

#[path = "../../src/qualitygate/external_acceptance"]
pub mod external_acceptance {
    #[path = "case_lineage.rs"]
    pub mod case_lineage;
    #[path = "manual_contracts.rs"]
    pub mod manual_contracts;
    #[path = "provenance_contracts.rs"]
    pub mod provenance_contracts;
}

#[path = "../../src/qualitygate/gate_execution"]
pub mod gate_execution {
    #[path = "check_scope.rs"]
    pub mod check_scope;
    #[path = "gate.rs"]
    pub mod gate;
}

#[path = "../../src/qualitygate/judgment_review"]
pub mod judgment_review {
    #[path = "assessment_contracts.rs"]
    pub mod assessment_contracts;
}

#[path = "../../src/qualitygate/pilot_acceptance"]
pub mod pilot_acceptance {
    #[path = "pilot_contracts/mod.rs"]
    pub mod pilot_contracts;
}

#[path = "../../src/qualitygate/policy_lifecycle"]
pub mod policy_lifecycle {
    #[path = "effectiveness_measures.rs"]
    pub mod effectiveness_measures;
    #[path = "evolution.rs"]
    pub mod evolution;
    #[path = "policy_approval.rs"]
    pub mod policy_approval;
    #[path = "policy_evaluation.rs"]
    pub mod policy_evaluation;
    #[path = "policy_input.rs"]
    pub mod policy_input;
    #[path = "rollback_contracts.rs"]
    pub mod rollback_contracts;
    #[path = "source_review.rs"]
    pub mod source_review;
}

#[path = "../../src/qualitygate/delivery_export"]
pub mod delivery_export {
    #[path = "delivery_contracts.rs"]
    pub mod delivery_contracts;
}

#[path = "../../src/qualitygate/repair_feedback"]
pub mod repair_feedback {
    #[path = "feedback_projection.rs"]
    pub mod feedback_projection;
    #[path = "feedback_verification.rs"]
    pub mod feedback_verification;
}

#[path = "../../src/qualitygate/report_evidence"]
pub mod report_evidence {
    #[path = "coverage.rs"]
    pub mod coverage;
    #[path = "decision_envelope.rs"]
    pub mod decision_envelope;
    #[path = "ratchet.rs"]
    pub mod ratchet;
    #[path = "report.rs"]
    pub mod report;
    #[path = "verification.rs"]
    pub mod verification;
}

#[path = "../../src/qualitygate/snapshot_scope"]
pub mod snapshot_scope {
    #[path = "resource_exclusions.rs"]
    pub mod resource_exclusions;
    #[path = "snapshot_budget.rs"]
    pub mod snapshot_budget;
}

#[path = "../../src/qualitygate/rule_catalog"]
pub mod rule_catalog {
    #[path = "expression_node.rs"]
    pub mod expression_node;
    #[path = "expression_types.rs"]
    pub mod expression_types;
    #[path = "category.rs"]
    pub mod category;
    #[path = "language.rs"]
    pub mod language;
    #[path = "normative.rs"]
    pub mod normative;
    #[path = "operator.rs"]
    pub mod operator;
    #[path = "operator_v3.rs"]
    pub mod operator_v3;
    #[path = "operator_v4.rs"]
    pub mod operator_v4;
    #[path = "operator_v4_types.rs"]
    pub mod operator_v4_types;
    #[path = "rule_guidance.rs"]
    pub mod rule_guidance;
    #[path = "rule_lifecycle.rs"]
    pub mod rule_lifecycle;
    #[path = "rule_parameters.rs"]
    pub mod rule_parameters;
    #[path = "rule_validation.rs"]
    pub mod rule_validation;
}

#[path = "../../src/qualitygate/rule_engine"]
pub mod rule_engine {
    #[path = "assertion_v4.rs"]
    pub mod assertion_v4;
    #[path = "expression_walk.rs"]
    pub mod expression_walk;
    #[path = "operators_v4_facts.rs"]
    pub mod operators_v4_facts;
    #[path = "scalar_collections.rs"]
    pub mod scalar_collections;
}

pub use rule_engine as rule_evaluation;

#[path = "../../src/qualitygate/selfcheck"]
pub mod selfcheck {
    #[path = "fixture_results.rs"]
    pub mod fixture_results;
}

#[path = "../../src/qualitygate/check_preflight"]
pub mod check_preflight {
    #[path = "readiness_contracts.rs"]
    pub mod readiness_contracts;
}

#[path = "../../src/qualitygate/test_effectiveness"]
pub mod test_effectiveness {
    #[path = "counterexample_decisions.rs"]
    pub mod counterexample_decisions;
}

#[path = "../../src/qualitygate/xml_parsing"]
pub mod xml_parsing {
    #[path = "xml_budget.rs"]
    pub mod xml_budget;
}

#[path = "../../src/qualitygate/tool_evidence"]
pub mod tool_evidence {
    #[path = "contracts.rs"]
    pub mod contracts;
    #[path = "decimal.rs"]
    pub mod decimal;
    #[path = "schema.rs"]
    pub mod schema;
}
