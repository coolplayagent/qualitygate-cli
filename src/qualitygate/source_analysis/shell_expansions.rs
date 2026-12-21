//! Distinguish Shell word contexts, literal arguments and delayed trap actions.
use super::{
    language_shell::{invocation, literal},
    syntax::review::{self, View},
};
use anyhow::{Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};
use tree_sitter::Node;

pub(crate) fn unquoted(view: &View<'_>, node: Node<'_>) -> Result<bool> {
    if !view.changed(node.byte_range())
        || node
            .child_by_field_name("operator")
            .is_some_and(|op| op.kind() == "#" && op.start_byte() == node.start_byte() + 2)
        || matches!(view.text(node), "$?" | "$$" | "$!" | "$#" | "$-")
        || (node
            .child_by_field_name("operator")
            .is_some_and(|op| matches!(op.kind(), "+" | ":+"))
            && node
                .named_child(1)
                .is_some_and(|word| matches!(word.kind(), "string" | "raw_string")))
    {
        return Ok(false);
    }
    let mut part = node;
    while let Some(parent) = part.parent() {
        view.charge()?;
        match parent.kind() {
            "concatenation" | "command_name" => part = parent,
            // Inner defaults are part of the outer expansion. Quoting and
            // assignment semantics are decided for the outer word only.
            "command" => {
                // Bash can attach a loop header to a preceding group of
                // empty assignments. Keep the iteration list exempt there too.
                return Ok(!parent
                    .child_by_field_name("name")
                    .is_some_and(|name| matches!(view.text(name), "for" | "case" | ":")));
            }
            "file_redirect" => return Ok(true),
            "test_command" => return Ok(!view.text(parent).starts_with("[[")),
            "binary_expression" | "unary_expression" => part = parent,
            _ => return Ok(false),
        }
    }
    Ok(false)
}

pub(crate) const QUOTED_KINDS: &[&str] = &[
    "variable_assignment",
    "simple_expansion",
    "expansion",
    "raw_string",
];

/// A command may be stored in a literal variable and expanded by eval later.
/// Only accept the first use in the same function, before reassignment, as
/// an entire command operand. No string interpolation or execution is needed.
pub(crate) fn deferred(view: &View<'_>) -> Result<BTreeSet<usize>> {
    let mut pending = BTreeMap::new();
    let mut programs = BTreeSet::new();
    let scope = |n| {
        view.ancestor(n, &["function_definition"])
            .map(|owner| owner.map(|f| f.id()))
    };
    for &node in &view.nodes {
        view.charge()?;
        if node.kind() == "variable_assignment" {
            if let Some(name) = node.child_by_field_name("name") {
                let key = (scope(node)?, view.text(name));
                pending.remove(&key);
                if let Some(value) = node.child_by_field_name("value")
                    && value.kind() == "raw_string"
                    && view.changed(value.byte_range())
                    && view.text(value).contains('$')
                {
                    pending.insert(key, value.id());
                }
            }
            continue;
        }
        if pending.is_empty() || !matches!(node.kind(), "simple_expansion" | "expansion") {
            continue;
        }
        let Some(name) = node.named_child(0) else {
            continue;
        };
        let Some(literal) = pending.remove(&(scope(node)?, view.text(name))) else {
            continue;
        };
        if node.kind() == "expansion" && node.child_by_field_name("operator").is_some() {
            continue;
        }
        let operand = node
            .parent()
            .filter(|p| p.kind() == "string" && p.named_child_count() == 1)
            .unwrap_or(node);
        if let Some(parent) = operand.parent().filter(|p| p.kind() == "command")
            && let Some(call) = invocation(parent, view)?
            && matches!((call.command.as_str(),call.args.as_slice()),
                ("eval", [arg]) | ("trap", [arg,_,..]) if *arg==operand)
        {
            programs.insert(literal);
        }
    }
    Ok(programs)
}

pub(crate) fn single_quoted(view: &View<'_>, node: Node<'_>) -> Result<bool> {
    let text = view.text(node);
    if !view.changed(node.byte_range()) || !text.contains('$') {
        return Ok(false);
    }
    let mut part = node;
    while let Some(parent) = part.parent() {
        view.charge()?;
        match parent.kind() {
            "concatenation" | "command_name" => part = parent,
            "command" => {
                let name = parent
                    .child_by_field_name("name")
                    .context("Missing Shell command")?;
                let word = literal(name, view)?;
                let command = word
                    .as_deref()
                    .unwrap_or_default()
                    .rsplit('/')
                    .next()
                    .unwrap_or_default();
                // These operands are commonly literal programs, not text
                // expected to expand in the invoking shell.
                if matches!(
                    command,
                    "trap"
                        | "awk"
                        | "gawk"
                        | "mawk"
                        | "sed"
                        | "perl"
                        | "sh"
                        | "bash"
                        | "eval"
                        | "ssh"
                        | "python"
                        | "python3"
                        | "test_expect_success"
                        | "test_expect_failure"
                ) || (matches!(command, "command" | "builtin")
                    && invocation(parent, view)?
                        .is_some_and(|call| matches!(call.command.as_str(), "trap" | "eval")))
                {
                    return Ok(false);
                }
                break;
            }
            "variable_assignment" | "test_command" => break,
            _ => return Ok(false),
        }
    }
    view.charge_steps(text.len().div_ceil(128))?;
    let mut escaped = false;
    for (i, byte) in text.bytes().enumerate() {
        if escaped {
            escaped = false;
        } else if byte == b'\\' {
            escaped = true;
        } else if byte == b'$' {
            let tail = &text[i + 1..];
            let name = tail.strip_prefix('{').unwrap_or(tail);
            if name.starts_with(|c: char| c == '_' || c.is_ascii_alphabetic()) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[derive(Default)]
pub(crate) struct Locals<'a> {
    declared: BTreeMap<(usize, &'a str), Node<'a>>,
}

impl<'a> Locals<'a> {
    pub(crate) fn trap(&mut self, view: &View<'a>, node: Node<'a>) -> Result<Option<Range<usize>>> {
        if node.kind() == "declaration_command" {
            if node.child(0).is_some_and(|c| c.kind() == "local")
                && let Some(owner) = view.ancestor(node, &["function_definition"])?
            {
                for part in view.children(node)? {
                    let name = part.child_by_field_name("name").unwrap_or(part);
                    if name.kind() == "variable_name" {
                        self.declared.insert((owner.id(), view.text(name)), name);
                    }
                }
            }
            return Ok(None);
        }
        if self.declared.is_empty() {
            return Ok(None);
        }
        let Some(call) = invocation(node, view)? else {
            return Ok(None);
        };
        if call.command != "trap" {
            return Ok(None);
        }
        let mut args = call.args.as_slice();
        if args.first().is_some_and(|n| view.text(*n) == "--") {
            args = &args[1..]
        }
        let [action, signals @ ..] = args else {
            return Ok(None);
        };
        if !view.text(*action).contains('$') {
            return Ok(None);
        }
        let mut delayed = false;
        for &signal in signals {
            if let Some(word) = literal(signal, view)?
                && !matches!(word.as_str(), "DEBUG" | "RETURN")
            {
                delayed = true;
                break;
            }
        }
        if !delayed {
            return Ok(None);
        }
        let Some(owner) = view.ancestor(node, &["function_definition"])? else {
            return Ok(None);
        };
        let Some(program) = literal(*action, view)? else {
            return Ok(None);
        };
        if program.starts_with('-') || !program.contains('$') {
            return Ok(None);
        }
        // Parse the deferred command without executing it. An outer double
        // quote with a live expansion was already rejected by literal().
        let tree = review::parse(program.as_bytes(), "shell", "trap action", view.deadline())?;
        let mut cursor = tree.walk();
        loop {
            view.charge()?;
            let current = cursor.node();
            if matches!(current.kind(), "simple_expansion" | "expansion")
                && let Some(name) = current.named_child(0)
            {
                let name = name.child_by_field_name("name").unwrap_or(name);
                if let Some(local) = self
                    .declared
                    .get(&(owner.id(), &program[name.byte_range()]))
                {
                    if view.changed(node.byte_range()) {
                        return Ok(Some(node.byte_range()));
                    }
                    if view.changed(local.byte_range()) {
                        return Ok(Some(local.byte_range()));
                    }
                }
            }
            if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    return Ok(None);
                }
            }
        }
    }
}
