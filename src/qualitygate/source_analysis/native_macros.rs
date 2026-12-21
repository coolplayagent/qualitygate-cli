//! Inspect a macro replacement as C/C++ statements. Never expand a macro.
//! A free update is a loop-counter signal only in a loop header or at a
//! visible invocation in a loop using the same counter.
use super::{
    native_review::{Signal, Site, declarator},
    syntax::review::{self, View},
};
use anyhow::{Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
use tree_sitter::{Node, Tree};

pub(crate) fn scan<'a>(
    tree: &'a Tree,
    bytes: &'a [u8],
    lines: &BTreeSet<usize>,
    language: &str,
    deadline: Instant,
) -> Result<Vec<Site>> {
    let view = View::for_kinds(
        tree,
        bytes,
        lines,
        deadline,
        0,
        &["preproc_def", "preproc_function_def", "identifier"],
    )?;
    let mut sites = Vec::new();
    let mut external: BTreeMap<&str, (Node<'a>, BTreeSet<String>)> = BTreeMap::new();
    for &node in &view.nodes {
        view.charge()?;
        if node.kind() == "identifier" {
            if let Some((definition, counters)) = external.get(view.text(node))
                && let Some(loop_node) = view.ancestor(node, &["for_statement"])?
                && let Some(update) = loop_node.child_by_field_name("update")
                && let Some(counter) = written_name(&view, update)?
                && counters.contains(view.text(counter))
            {
                sites.extend(Site::pair(&view, Signal::Macro, *definition, node));
            }
            continue;
        }
        let name = node
            .child_by_field_name("name")
            .context("Missing macro name")?;
        external.remove(view.text(name));
        let Some(value) = node.child_by_field_name("value") else {
            continue;
        };
        let text = view.text(value);
        if !text.contains("++") && !text.contains("--") && !text.contains('=') {
            continue;
        }
        let mut parameters = BTreeSet::new();
        if let Some(params) = node.child_by_field_name("parameters") {
            for arg in view.children(params)? {
                parameters.insert(view.text(arg));
            }
        }
        let source = format!(
            "void inspect(){{\n{}\n;\n}}",
            text.replace("\\\r\n", " ").replace("\\\n", " ")
        );
        let body = review::parse_grammar(source.as_bytes(), language, "macro body", deadline)?;
        view.charge_steps(body.root_node().descendant_count())?;
        // Some valid replacements are token fragments, not statement lists.
        if body.root_node().has_error() {
            continue;
        }
        let replacement = View::for_kinds(
            &body,
            source.as_bytes(),
            &BTreeSet::new(),
            deadline,
            0,
            &["declaration", "update_expression", "assignment_expression"],
        )?;
        let mut counters = BTreeSet::new();
        let mut declared = BTreeMap::new();
        for &part in &replacement.nodes {
            view.charge()?;
            if part.kind() == "declaration" {
                let scope = replacement.ancestor(part, &["for_statement", "compound_statement"])?;
                for item in part.children_by_field_name("declarator", &mut part.walk()) {
                    if let Some(id) = declarator(&replacement, item)? {
                        declared.insert(
                            replacement.text(id),
                            scope.map_or(source.len(), |s| s.end_byte()),
                        );
                    }
                }
                continue;
            }
            let Some(id) = written_name(&replacement, part)? else {
                continue;
            };
            let key = replacement.text(id);
            if parameters.contains(key)
                || declared.get(key).is_some_and(|end| id.start_byte() < *end)
            {
                continue;
            }
            if let Some(loop_node) = replacement.ancestor(part, &["for_statement"])?
                && loop_node
                    .child_by_field_name("body")
                    .is_some_and(|body| part.end_byte() <= body.start_byte())
            {
                if view.changed(node.byte_range()) {
                    sites.push(Site::new(Signal::Macro, node));
                }
                counters.clear();
                break;
            }
            counters.insert(key.to_owned());
        }
        if !counters.is_empty() {
            external.insert(view.text(name), (node, counters));
        }
    }
    Ok(sites)
}

fn written_name<'a>(view: &View<'a>, expr: Node<'a>) -> Result<Option<Node<'a>>> {
    let target = match expr.kind() {
        "assignment_expression" => expr.child_by_field_name("left"),
        "update_expression" => expr.child_by_field_name("argument"),
        _ => None,
    };
    Ok(target
        .map(|n| view.unparen(n))
        .transpose()?
        .filter(|n| n.kind() == "identifier"))
}
