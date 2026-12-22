//! Parses root CLI commands and dispatches to domain-specific interfaces.
//!

pub(crate) mod check;
pub mod cli;
pub(crate) mod output;
pub(crate) mod rule_commands;
pub(crate) mod schema_commands;
pub(crate) mod value_parsers;
