//! Framework-aware syntax facts from bounded Tree-sitter parsing.

mod cache;
mod java_annotations;
pub(crate) mod java_types;
pub(crate) mod python_calls;
pub(crate) mod review;
pub(crate) mod runner_declarations;
pub(crate) mod sleep_calls;
mod tests_in_source;
mod typescript_registrations;
pub use cache::Cache;
pub(crate) use cache::{
    NodeScan, TestSources, changed_calls, context_sites, native_facts, parse_cached,
    python_calls as cached_python_calls, review_tree, rust_functions as cached_rust_functions,
};

use crate::domain::Range;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use tree_sitter::Node;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entity {
    pub name: String,
    pub symbol: String,
    pub range: Range,
    pub byte_range: std::ops::Range<usize>,
    pub annotations: BTreeMap<String, String>,
    pub body_digest: String,
    pub shape_digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Comment {
    pub text: String,
    pub range: Range,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Import {
    pub text: String,
    pub range: Range,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Structure {
    pub language: String,
    pub tests: Vec<Entity>,
    pub comments: Vec<Comment>,
    pub imports: Vec<Import>,
    /// One-based nonblank lines support declaration binding without rescanning
    /// the full source for every entity. This is invocation-local derived data.
    #[serde(skip)]
    pub(crate) nonblank_lines: Vec<usize>,
    /// Byte ranges into the corresponding Rust import texts, in import order.
    #[serde(skip)]
    rust_use_arguments: Vec<std::ops::Range<usize>>,
    /// Composed annotations affect test classification, never marker evidence.
    #[serde(skip)]
    java_methods: Vec<(usize, java_annotations::Kind)>,
    #[serde(skip)]
    java_package: String,
}

impl Structure {
    pub(crate) fn is_parameterized(&self, test: &Entity) -> bool {
        if self.language == "java" {
            return self
                .java_methods
                .binary_search_by_key(&test.byte_range.start, |(start, _)| *start)
                .is_ok_and(|i| self.java_methods[i].1 == java_annotations::Kind::Parameterized);
        }
        ["parametrize", "rstest", "parameterized", "test_case"]
            .iter()
            .any(|key| test.annotations.contains_key(*key))
    }

    pub(crate) fn declared_import_text(&self, index: usize) -> Result<&str> {
        let import = self
            .imports
            .get(index)
            .context("Import syntax is unavailable")?;
        if self.language != "rust" {
            return Ok(&import.text);
        }
        self.rust_use_arguments
            .get(index)
            .and_then(|range| import.text.get(range.clone()))
            .context("Rust use argument syntax is unavailable")
    }
}

pub fn language(path: &str) -> Option<&'static str> {
    crate::domain::language::for_path(path).map(|language| language.name)
}

pub fn parse(path: &str, bytes: &[u8]) -> Result<Option<Structure>> {
    parse_before(path, bytes, Instant::now() + Duration::from_secs(2))
}

/// Parsing and fact extraction cannot outlive the caller's acquisition deadline.
pub(crate) fn parse_before(
    path: &str,
    bytes: &[u8],
    deadline: Instant,
) -> Result<Option<Structure>> {
    parse_in(path, bytes, deadline, None)
}

fn parse_in(
    path: &str,
    bytes: &[u8],
    deadline: Instant,
    java: Option<&java_annotations::Index>,
) -> Result<Option<Structure>> {
    let deadline = deadline.min(Instant::now() + Duration::from_secs(2));
    let check_deadline = || -> Result<()> {
        anyhow::ensure!(
            Instant::now() < deadline,
            "Syntax parsing exceeded its budget: {path}"
        );
        Ok(())
    };
    check_deadline()?;
    let Some(language) = language(path) else {
        return Ok(None);
    };
    let source =
        std::str::from_utf8(bytes).with_context(|| format!("Source file is not UTF-8: {path}"))?;
    let tree = review::parse_grammar(bytes, language, path, deadline)?;
    if tree.root_node().has_error() {
        bail!("Source syntax could not be parsed completely: {path}");
    }
    let mut result = Structure {
        language: language.into(),
        tests: Vec::new(),
        comments: Vec::new(),
        imports: Vec::new(),
        rust_use_arguments: Vec::new(),
        java_methods: Vec::new(),
        java_package: String::new(),
        nonblank_lines: source
            .lines()
            .enumerate()
            .filter_map(|(index, line)| (!line.trim().is_empty()).then_some(index + 1))
            .collect(),
    };
    let mut pending = vec![tree.root_node()];
    let mut imports = Vec::new();
    let mut tests = tests_in_source::Candidates::default();
    let mut visited = 0;
    while let Some(node) = pending.pop() {
        check_deadline()?;
        visited += 1;
        if visited > 200_000 {
            bail!("Source syntax exceeds node budget: {path}");
        }
        if matches!(node.kind(), "comment" | "line_comment" | "block_comment") {
            result.comments.push(Comment {
                text: text(node, bytes).into(),
                range: range(node),
            });
        }
        // Go has a declaration wrapper around each spec, including a single
        // import. Capture only specs so grouped imports retain individual
        // locations and the wrapper cannot duplicate a finding.
        if (language == "go" && node.kind() == "import_spec")
            || (language != "go"
                && matches!(
                    node.kind(),
                    "import_declaration"
                        | "import_statement"
                        | "import_from_statement"
                        | "use_declaration"
                ))
        {
            imports.push(node);
        }
        tests.visit(language, node);
        let mut cursor = node.walk();
        let start = pending.len();
        pending.extend(node.named_children(&mut cursor));
        // Pop siblings in source order, including declarations on the same line.
        pending[start..].reverse();
    }
    tests.extract(&mut result, path, bytes, &imports, deadline, java)?;
    for node in imports {
        check_deadline()?;
        if language == "rust" {
            let argument = node
                .child_by_field_name("argument")
                .with_context(|| format!("Rust use argument syntax is unavailable: {path}"))?;
            let start = node.start_byte();
            result
                .rust_use_arguments
                .push(argument.start_byte() - start..argument.end_byte() - start);
        }
        result.imports.push(Import {
            text: if language == "go" {
                format!("import {}", text(node, bytes))
            } else {
                text(node, bytes).into()
            },
            range: range(node),
        });
    }
    check_deadline()?;
    Ok(Some(result))
}

pub(crate) fn ts_literal<'a>(node: Node<'_>, bytes: &'a [u8]) -> Option<&'a str> {
    if node.kind() != "string" {
        return None;
    }
    let raw = text(node, bytes);
    raw.get(1..raw.len().checked_sub(1)?)
}

/// In brackets only a literal string names a known property. A variable
/// named after an API can contain an unrelated key at run time.
pub(crate) fn ts_member<'tree, 'src>(
    node: Node<'tree>,
    bytes: &'src [u8],
) -> Option<(Node<'tree>, &'src str)> {
    let name = match node.kind() {
        "member_expression" => text(node.child_by_field_name("property")?, bytes),
        "subscript_expression" => ts_literal(node.child_by_field_name("index")?, bytes)?,
        _ => return None,
    };
    Some((node.child_by_field_name("object")?, name))
}

fn ts_property<'a>(node: Node<'_>, bytes: &'a [u8]) -> Option<&'a str> {
    match node.kind() {
        "identifier" | "property_identifier" => Some(text(node, bytes)),
        "computed_property_name" => {
            let key = node
                .named_children(&mut node.walk())
                .find(|n| !n.is_extra())?;
            ts_literal(key, bytes)
        }
        _ => ts_literal(node, bytes),
    }
}

/// A literal CommonJS import can expose a module or one static property.
fn ts_require<'a>(value: Node<'_>, bytes: &'a [u8]) -> Option<(&'a str, Option<&'a str>)> {
    let (call, member) =
        ts_member(value, bytes).map_or((value, None), |(call, key)| (call, Some(key)));
    if call.kind() != "call_expression"
        || text(call.child_by_field_name("function")?, bytes) != "require"
    {
        return None;
    }
    let args = call.child_by_field_name("arguments")?;
    let mut cursor = args.walk();
    let mut values = args.named_children(&mut cursor).filter(|n| !n.is_extra());
    let module = ts_literal(values.next()?, bytes)?;
    values.next().is_none().then_some((module, member))
}

/// Recover the imported key for a direct, aliased or defaulted local in a
/// first-level object pattern. Deeper destructuring and dynamic keys are unknown.
pub(crate) fn ts_destructured_key<'a>(
    pattern: Node<'_>,
    name: Node<'_>,
    bytes: &'a [u8],
) -> Option<&'a str> {
    if pattern.kind() != "object_pattern" {
        return None;
    }
    let binding = name
        .parent()
        .filter(|n| matches!(n.kind(), "assignment_pattern" | "object_assignment_pattern"))
        .unwrap_or(name);
    let parent = binding.parent()?;
    if parent == pattern {
        Some(text(name, bytes))
    } else if parent.kind() == "pair_pattern" && parent.parent() == Some(pattern) {
        ts_property(parent.child_by_field_name("key")?, bytes)
    } else {
        None
    }
}

fn text<'a>(node: Node<'_>, bytes: &'a [u8]) -> &'a str {
    node.utf8_text(bytes).unwrap_or_default()
}
fn range(node: Node<'_>) -> Range {
    Range {
        start_line: node.start_position().row + 1,
        end_line: node.end_position().row + 1,
    }
}

#[cfg(test)]
mod tests;
