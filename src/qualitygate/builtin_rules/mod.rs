//! Dispatch and implementations for the built-in checks.

pub(crate) mod artifact_hygiene;
pub(crate) mod builtin_conventions;
pub(crate) mod dependency_graph;
pub mod dispatch;
pub(crate) mod file_syntax;
pub(crate) mod graph_cycles;
pub(crate) mod language_allow_list;
pub(crate) mod language_syntax;
pub(crate) mod native_context;
pub(crate) mod native_syntax;
pub(crate) mod project_checks;
pub(crate) mod shell_conventions;
pub(crate) mod structure_rules;
pub(crate) mod syntax_evidence;
pub(crate) mod yaml_review;
