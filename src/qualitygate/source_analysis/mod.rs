//! Extracts bounded syntax and change facts from source code.

pub(crate) mod analysis_workers;
pub(crate) mod archive_review;
pub(crate) mod declaration_fields;
pub(crate) mod entity_changes;
pub(crate) mod go_bindings;
pub(crate) mod graph_imports;
pub(crate) mod graph_resolution;
pub(crate) mod graph_rust;
pub(crate) mod java_bindings;
pub(crate) mod language_bindings;
pub(crate) mod language_review;
pub(crate) mod language_shell;
pub(crate) mod native_flow;
pub(crate) mod native_format;
pub(crate) mod native_guards;
pub(crate) mod native_macros;
pub(crate) mod native_records;
pub(crate) mod native_review;
pub(crate) mod native_sites;
pub(crate) mod native_test_state;
pub(crate) mod rust_functions;
pub(crate) mod shell_expansions;
pub mod syntax;
pub(crate) mod typescript_bindings;
pub(crate) mod typescript_calls;
