//! Extracts bounded syntax and change facts from source code.

pub(crate) mod analysis_workers;
pub(crate) mod declaration_fields;
pub(crate) mod entity_changes;
pub(crate) mod graph_imports;
pub(crate) mod graph_resolution;
pub(crate) mod graph_rust;
pub(crate) mod language_bindings;
pub(crate) mod language_shell;
pub(crate) mod rust_functions;
pub mod syntax;
pub(crate) mod typescript_calls;
