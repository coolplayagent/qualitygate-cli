//! File-local Rust functions in the tool-facts v1 language. Keep crate layout
//! and producer identities out of the reusable source facts.

use crate::tool_evidence::contracts::{MAX_FACT_BYTES, MAX_RECORDS};
use anyhow::{Context, Result, bail, ensure};
use std::{ops::ControlFlow, time::Instant};
use tree_sitter::{Node, ParseOptions, Parser};

#[derive(Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Function {
    pub start_line: usize,
    pub end_line: usize,
    /// Includes inline modules and a simple impl owner, without the file's module path.
    pub symbol: String,
}

impl Function {
    pub(crate) fn parts(&self) -> (&str, &str) {
        self.symbol.rsplit_once("::").unwrap_or(("", &self.symbol))
    }
}

#[derive(Debug)]
pub(crate) struct Functions {
    pub entries: Vec<Function>,
    pub visited: usize,
}

impl Functions {
    pub(crate) fn retained_bytes(&self) -> usize {
        self.entries.iter().fold(
            size_of::<Self>() + self.entries.capacity() * size_of::<Function>(),
            |total, item| total.saturating_add(item.symbol.capacity()),
        )
    }
}

pub(crate) fn parser() -> Result<Parser> {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_rust::LANGUAGE.into())?;
    Ok(parser)
}

pub(crate) fn collect(
    parser: &mut Parser,
    file: &str,
    bytes: &[u8],
    remaining: usize,
    deadline: Instant,
) -> Result<Functions> {
    let text = std::str::from_utf8(bytes).context("Source inventory is not UTF-8")?;
    let mut progress = |_: &tree_sitter::ParseState| {
        if Instant::now() >= deadline {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let tree = parser
        .parse_with_options(
            &mut |offset, _| &bytes[offset..],
            None,
            Some(ParseOptions::new().progress_callback(&mut progress)),
        )
        .context("Tool inventory parsing exceeded deadline")?;
    ensure!(
        !tree.root_node().has_error(),
        "Incomplete Rust syntax in tool scope: {file}"
    );
    let mut walk = Walk::default();
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        if node.is_named() {
            walk.visited += 1;
            ensure!(
                walk.visited <= remaining && Instant::now() < deadline,
                "Tool inventory work budget exceeded"
            );
            walk.enter(node, text)?;
        }
        if cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.node().kind() == "mod_item" {
                walk.leave_module()?;
            }
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                walk.entries.sort_unstable();
                return Ok(Functions {
                    entries: walk.entries,
                    visited: walk.visited,
                });
            }
        }
    }
}

#[derive(Default)]
struct Walk {
    visited: usize,
    entries: Vec<Function>,
    symbol_bytes: usize,
    scope: String,
    modules: Vec<(usize, bool)>,
    in_tests: bool,
}

impl Walk {
    fn enter(&mut self, node: Node<'_>, text: &str) -> Result<()> {
        if node.kind() == "mod_item" {
            let name = field(node, "name", text)?;
            self.modules.push((self.scope.len(), self.in_tests));
            self.in_tests |= name == "tests";
            self.scope.push_str(name);
            self.scope.push_str("::");
        } else if node.kind() == "function_item"
            && !self.in_tests
            && node.child_by_field_name("body").is_some()
            && node.parent().is_none_or(|p| p.kind() != "block")
        {
            ensure!(
                self.entries.len() < MAX_RECORDS,
                "Function inventory exceeds bound"
            );
            let owner = impl_owner(node, text)?;
            let name = field(node, "name", text)?;
            let size = self.scope.len() + owner.map_or(0, |ty| ty.len() + 2) + name.len();
            self.symbol_bytes = self.symbol_bytes.saturating_add(size);
            ensure!(
                self.symbol_bytes <= MAX_FACT_BYTES,
                "Function names exceed fact budget"
            );
            let mut symbol = String::with_capacity(size);
            symbol.push_str(&self.scope);
            if let Some(owner) = owner {
                symbol.push_str(owner);
                symbol.push_str("::");
            }
            symbol.push_str(name);
            let end = node.end_position();
            self.entries.push(Function {
                start_line: node.start_position().row + 1,
                end_line: end.row + usize::from(end.column != 0),
                symbol,
            });
        }
        Ok(())
    }

    fn leave_module(&mut self) -> Result<()> {
        let (length, in_tests) = self.modules.pop().context("Missing Rust module scope")?;
        self.scope.truncate(length);
        self.in_tests = in_tests;
        Ok(())
    }
}

fn field<'a>(node: Node<'_>, key: &str, text: &'a str) -> Result<&'a str> {
    let value = node
        .child_by_field_name(key)
        .with_context(|| format!("Rust item has no {key}"))?;
    text.get(value.byte_range())
        .context("Invalid Rust item boundary")
}

fn impl_owner<'a>(node: Node<'_>, text: &'a str) -> Result<Option<&'a str>> {
    let Some(parent) = node
        .parent()
        .and_then(|p| p.parent())
        .filter(|p| p.kind() == "impl_item")
    else {
        return Ok(None);
    };
    let owner = parent
        .child_by_field_name("type")
        .context("Impl has no self type")?;
    if owner.kind() != "type_identifier" {
        bail!("Native tool inventory requires an unambiguous simple impl self type");
    }
    Ok(Some(
        text.get(owner.byte_range())
            .context("Invalid impl boundary")?,
    ))
}
