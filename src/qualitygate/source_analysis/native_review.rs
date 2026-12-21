//! Common C/C++ expression and source-location helpers.
pub(crate) use super::native_sites::{Observation, Signal, Site};
use super::syntax::review::{self, View};
use anyhow::{Context, Result};
use tree_sitter::Node;

impl Site {
    pub fn new(signal: Signal, node: Node<'_>) -> Self {
        Self {
            signal,
            observation: Observation::Syntax,
            kind: node.kind(),
            lines: review::lines(node),
            bytes: node.byte_range(),
            name: None,
            related_line: None,
        }
    }

    /// Either endpoint can introduce an interaction with retained code.
    pub fn pair(
        view: &View<'_>,
        signal: Signal,
        origin: Node<'_>,
        usage: Node<'_>,
    ) -> Option<Self> {
        let (primary, other) = if view.changed(usage.byte_range()) {
            (usage, origin)
        } else if view.changed(origin.byte_range()) {
            (origin, usage)
        } else {
            return None;
        };
        let mut site = Self::new(signal, primary);
        site.related_line = Some(other.start_position().row + 1);
        Some(site)
    }
}

pub(crate) fn operator<'a>(view: &View<'a>, node: Node<'a>) -> &'a str {
    node.child_by_field_name("operator")
        .map_or("", |op| view.text(op))
}

pub(crate) fn operand<'a>(view: &View<'a>, mut node: Node<'a>) -> Result<Node<'a>> {
    loop {
        node = view.unparen(node)?;
        match node.kind() {
            "cast_expression" | "condition_clause" => {
                view.charge()?;
                let Some(value) = node.child_by_field_name("value") else {
                    return Ok(node);
                };
                node = value;
            }
            _ => return Ok(node),
        }
    }
}

/// Match the same local spelling. Strip address-of from object arguments,
/// while keeping a receiver and its field distinct.
pub(crate) fn object<'a>(view: &View<'a>, node: Node<'a>) -> Result<Option<&'a str>> {
    let mut node = operand(view, node)?;
    if node.kind() == "pointer_expression" && operator(view, node) == "&" {
        node = operand(
            view,
            node.child_by_field_name("argument")
                .context("Missing native address operand")?,
        )?;
    }
    Ok(matches!(
        node.kind(),
        "identifier" | "field_expression" | "qualified_identifier" | "this"
    )
    .then(|| view.text(node)))
}

pub(crate) fn call_name<'a>(view: &View<'a>, node: Node<'a>) -> Result<Option<&'a str>> {
    if node.kind() != "call_expression" {
        return Ok(None);
    }
    let name = view.unparen(
        node.child_by_field_name("function")
            .context("Missing C/C++ function")?,
    )?;
    let name = match name.kind() {
        "identifier" => name,
        "qualified_identifier"
            if name
                .child_by_field_name("scope")
                .is_none_or(|s| view.text(s) == "std") =>
        {
            name.child_by_field_name("name")
                .context("Missing qualified name")?
        }
        _ => return Ok(None),
    };
    Ok(Some(view.text(name)))
}

pub(crate) fn method<'a>(view: &View<'a>, node: Node<'a>) -> Result<Option<(&'a str, &'a str)>> {
    if node.kind() == "call_expression"
        && let Some(function) = node.child_by_field_name("function")
        && function.kind() == "field_expression"
        && let (Some(owner), Some(name)) = (
            function.child_by_field_name("argument"),
            function.child_by_field_name("field"),
        )
        && let Some(key) = object(view, owner)?
    {
        return Ok(Some((key, view.text(name))));
    }
    Ok(None)
}

pub(crate) fn arguments<'a>(view: &View<'a>, node: Node<'a>) -> Result<Vec<Node<'a>>> {
    view.children(
        node.child_by_field_name("arguments")
            .context("Missing C/C++ arguments")?,
    )
}

pub(crate) fn declarator<'a>(view: &View<'a>, mut node: Node<'a>) -> Result<Option<Node<'a>>> {
    loop {
        view.charge()?;
        match node.kind() {
            "identifier" | "field_identifier" | "type_identifier" => return Ok(Some(node)),
            "function_declarator" => return Ok(None),
            _ => {
                let Some(child) = node.child_by_field_name("declarator") else {
                    return Ok(None);
                };
                node = child;
            }
        }
    }
}
