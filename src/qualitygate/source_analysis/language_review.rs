//! Go assignment arity and TypeScript export boundaries.
use super::syntax::review::View;
use anyhow::{Context, Result};
use std::{collections::BTreeMap, ops::Range};
use tree_sitter::Node;

/// A comma-ok assertion must supply the entire right-hand side. Two
/// independent single-result expressions still each require review.
pub(crate) fn unchecked_assertion<'a>(view: &View<'a>, mut node: Node<'a>) -> Result<bool> {
    while let Some(parent) = node.parent() {
        view.charge()?;
        if parent.kind() != "parenthesized_expression" {
            break;
        }
        node = parent;
    }
    let Some(rhs) = node.parent().filter(|n| n.kind() == "expression_list") else {
        return Ok(true);
    };
    if view.children(rhs)?.len() != 1 {
        return Ok(true);
    }
    let assignment = rhs.parent().context("Missing Go expression owner")?;
    match assignment.kind() {
        "assignment_statement" | "short_var_declaration"
            if assignment.child_by_field_name("right") == Some(rhs) =>
        {
            let lhs = assignment
                .child_by_field_name("left")
                .context("Missing Go assignment target")?;
            Ok(view.children(lhs)?.len() != 2)
        }
        "var_spec" => {
            let mut count = 0;
            for _ in assignment.children_by_field_name("name", &mut assignment.walk()) {
                view.charge()?;
                count += 1;
            }
            Ok(count != 2)
        }
        _ => Ok(true),
    }
}

pub(crate) const EXPORT_KINDS: &[&str] = &[
    "function_declaration",
    "function_signature",
    "generator_function_declaration",
    "function_expression",
    "generator_function",
    "export_statement",
    "export_specifier",
    // Preserve changed tokens on an isolated export and a bound name even
    // when the function expression starts later in the file.
    "expression_statement",
    "variable_declarator",
];

/// A separate export can occur before or after its local declaration. Keep
/// the containing module with the name and prefer a changed export token.
#[derive(Default)]
pub(crate) struct Exports<'a>(BTreeMap<(usize, &'a str), Node<'a>>);

fn has_token(view: &View<'_>, node: Node<'_>, kind: &str) -> Result<bool> {
    for child in node.children(&mut node.walk()) {
        view.charge()?;
        if child.kind() == kind {
            return Ok(true);
        }
    }
    Ok(false)
}

// The TypeScript grammar can split an export across a line break into a
// bare identifier and the following top-level declaration. An explicit
// semicolon, different expression, or nested binding ends this pairing.
fn split_export<'a>(view: &View<'a>, declaration: Node<'a>) -> Result<Option<Range<usize>>> {
    if !declaration.parent().is_some_and(|n| n.kind() == "program") {
        return Ok(None);
    }
    let mut previous = declaration.prev_named_sibling();
    while let Some(sibling) = previous {
        view.charge()?;
        if sibling.is_extra() {
            previous = sibling.prev_named_sibling();
            continue;
        }
        if sibling.kind() == "expression_statement"
            && let [word] = view.children(sibling)?.as_slice()
            && word.kind() == "identifier"
            && view.text(*word) == "export"
            && !has_token(view, sibling, ";")?
        {
            return Ok(Some(word.byte_range()));
        }
        break;
    }
    Ok(None)
}

impl<'a> Exports<'a> {
    pub(crate) fn new(view: &View<'a>) -> Result<Self> {
        let mut exports = Self::default();
        for &node in &view.nodes {
            view.charge()?;
            let (statement, name) = match node.kind() {
                "export_specifier" => {
                    let Some(statement) = view.ancestor(node, &["export_statement"])? else {
                        continue;
                    };
                    (statement, node.child_by_field_name("name"))
                }
                "export_statement" => {
                    let mut value = node.child_by_field_name("value");
                    if value.is_none() && has_token(view, node, "=")? {
                        value = view.children(node)?.last().copied();
                    }
                    (node, value.map(|n| view.unparen(n)).transpose()?)
                }
                _ => continue,
            };
            let Some(name) = name.filter(|n| n.kind() == "identifier") else {
                continue;
            };
            if statement.child_by_field_name("source").is_some()
                || has_token(view, statement, "type")?
                || (statement != node && has_token(view, node, "type")?)
            {
                continue;
            }
            let owner = statement.parent().context("Missing TypeScript module")?;
            let entry = exports
                .0
                .entry((owner.id(), view.text(name)))
                .or_insert(node);
            if view.changed(node.byte_range()) {
                *entry = node;
            }
        }
        Ok(exports)
    }

    pub(crate) fn focus(&self, view: &View<'a>, node: Node<'a>) -> Result<Option<Range<usize>>> {
        if matches!(
            node.kind(),
            "export_specifier"
                | "export_statement"
                | "expression_statement"
                | "variable_declarator"
        ) || node.child_by_field_name("return_type").is_some()
        {
            return Ok(None);
        }
        let end = match node.child_by_field_name("body") {
            Some(body) => body.start_byte(),
            None if node.kind() == "function_signature" => node.end_byte(),
            None => return Ok(None),
        };
        let header = node.start_byte()..end;
        let mut expression = node;
        while let Some(parent) = expression
            .parent()
            .filter(|p| p.kind() == "parenthesized_expression")
        {
            view.charge()?;
            expression = parent;
        }
        let Some(owner) = expression.parent() else {
            return Ok(None);
        };
        let binding = owner.kind() == "variable_declarator"
            && owner.child_by_field_name("value") == Some(expression);
        let (declaration, name) = if binding {
            let Some(name) = owner
                .child_by_field_name("name")
                .filter(|n| n.kind() == "identifier")
            else {
                return Ok(None);
            };
            if owner.child_by_field_name("type").is_some() {
                return Ok(None);
            }
            (
                owner
                    .parent()
                    .context("Missing TypeScript variable declaration")?,
                Some(name),
            )
        } else {
            if matches!(node.kind(), "function_expression" | "generator_function")
                && owner.kind() != "export_statement"
            {
                // An argument does not inherit its enclosing call's export.
                return Ok(None);
            }
            let declaration = if owner.kind() == "ambient_declaration" {
                owner
            } else {
                expression
            };
            (declaration, node.child_by_field_name("name"))
        };
        let parent = declaration.parent().context("Missing declaration owner")?;
        let export = if parent.kind() == "export_statement" {
            Some(parent.start_byte()..declaration.start_byte())
        } else if let Some(separate) = name.and_then(|n| self.0.get(&(parent.id(), view.text(n)))) {
            Some(separate.byte_range())
        } else {
            split_export(view, declaration)?
        };
        let Some(export) = export else {
            return Ok(None);
        };
        // Do not select another initializer in a multi-declarator statement.
        Ok(if view.changed(header.clone()) {
            Some(header)
        } else if view.changed(export.clone()) {
            Some(export)
        } else if binding {
            name.map(|n| n.byte_range())
        } else {
            None
        })
    }
}
