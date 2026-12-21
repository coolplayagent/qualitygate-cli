//! Field inventories and ordered layout comparison without ABI inference.
use super::{
    native_review::{Observation, Signal, Site, declarator},
    syntax::review::View,
};
use anyhow::{Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Instant,
};
use tree_sitter::{Node, Tree};

#[derive(Clone, Copy)]
pub(crate) struct Decl<'a> {
    pub spec: Node<'a>,
    pub pointer: bool,
    pub name: Node<'a>,
    end: usize,
}

#[derive(Default)]
pub(crate) struct Types<'a> {
    names: BTreeMap<&'a str, Vec<Decl<'a>>>,
    records: BTreeMap<&'a str, Arc<BTreeSet<&'a str>>>,
}

impl<'a> Types<'a> {
    pub fn record(&mut self, view: &View<'a>, node: Node<'a>) -> Result<()> {
        let Some(body) = node.child_by_field_name("body") else {
            return Ok(());
        };
        let mut fields = BTreeSet::new();
        for field in view.children(body)? {
            if !instance_field(view, field)? {
                continue;
            }
            for item in field.children_by_field_name("declarator", &mut field.walk()) {
                if let Some(name) = declarator(view, item)? {
                    fields.insert(view.text(name));
                }
            }
        }
        let fields = Arc::new(fields);
        for name in record_names(node) {
            self.records.insert(view.text(name), fields.clone());
        }
        Ok(())
    }

    pub fn declare(&mut self, view: &View<'a>, node: Node<'a>) -> Result<()> {
        let Some(spec) = node.child_by_field_name("type") else {
            return Ok(());
        };
        let scope = view.ancestor(
            node,
            &[
                "compound_statement",
                "function_definition",
                "lambda_expression",
                "for_statement",
                "translation_unit",
                "field_declaration_list",
            ],
        )?;
        let end = scope.map_or(view.bytes.len(), |n| n.end_byte());
        for item in node.children_by_field_name("declarator", &mut node.walk()) {
            let Some(name) = declarator(view, item)? else {
                continue;
            };
            let shape = if item.kind() == "init_declarator" {
                item.child_by_field_name("declarator").unwrap_or(item)
            } else {
                item
            };
            let pointer = matches!(shape.kind(), "pointer_declarator" | "array_declarator");
            let history = self.names.entry(view.text(name)).or_default();
            while history
                .last()
                .is_some_and(|old| old.end <= node.start_byte())
            {
                history.pop();
            }
            history.push(Decl {
                spec,
                pointer,
                name,
                end,
            });
        }
        Ok(())
    }

    pub fn get(&self, key: &str, offset: usize) -> Option<Decl<'a>> {
        self.names
            .get(key)?
            .iter()
            .rev()
            .find(|decl| decl.name.start_byte() <= offset && offset < decl.end)
            .copied()
    }

    pub fn fields(
        &self,
        view: &View<'a>,
        key: &str,
        offset: usize,
    ) -> Option<Arc<BTreeSet<&'a str>>> {
        let spec = self.get(key, offset)?.spec;
        let name = spec.child_by_field_name("name").unwrap_or(spec);
        self.records.get(view.text(name)).cloned()
    }
}

fn record_names(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    let tag = node.child_by_field_name("name");
    let alias = node
        .parent()
        .filter(|p| p.kind() == "type_definition")
        .and_then(|p| p.child_by_field_name("declarator"))
        .filter(|n| n.kind() == "type_identifier");
    tag.into_iter().chain(alias)
}

// A static data member has no slot in an instance. An ordinary method
// declaration is distinct from a field storing a function pointer.
fn instance_field(view: &View<'_>, field: Node<'_>) -> Result<bool> {
    if field.kind() != "field_declaration" {
        return Ok(false);
    }
    for part in field.named_children(&mut field.walk()) {
        view.charge()?;
        if (part.kind() == "storage_class_specifier" && view.text(part) == "static")
            || (part.kind() == "function_declarator"
                && part
                    .child_by_field_name("declarator")
                    .is_some_and(|name| name.kind() == "field_identifier"))
        {
            return Ok(false);
        }
    }
    Ok(true)
}

struct Field<'a> {
    declaration: Node<'a>,
    tokens: Vec<&'a str>,
    type_tokens: std::ops::Range<usize>,
}

impl Field<'_> {
    fn only_type_differs(&self, other: &Self) -> bool {
        !self.type_tokens.is_empty()
            && !other.type_tokens.is_empty()
            && self.tokens[..self.type_tokens.start] == other.tokens[..other.type_tokens.start]
            && self.tokens[self.type_tokens.end..] == other.tokens[other.type_tokens.end..]
    }
}

struct Layout<'a> {
    name: Node<'a>,
    fields: Vec<Field<'a>>,
}

fn layout_index<'a>(
    source: (&'a Tree, &'a [u8]),
    selected: &BTreeSet<&str>,
    deadline: Instant,
) -> Result<BTreeMap<&'a str, Layout<'a>>> {
    let view = View::for_kinds(
        source.0,
        source.1,
        &BTreeSet::new(),
        deadline,
        0,
        &["struct_specifier", "class_specifier"],
    )?;
    let mut result = BTreeMap::new();
    for &record in &view.nodes {
        view.charge()?;
        let Some(body) = record.child_by_field_name("body") else {
            continue;
        };
        let Some(name) = record_names(record).find(|n| selected.contains(view.text(*n))) else {
            continue;
        };
        let mut fields = Vec::new();
        for field in view.children(body)? {
            ensure!(
                !field.kind().starts_with("preproc_if"),
                "Conditional field layout requires preprocessor evidence"
            );
            if !instance_field(&view, field)? {
                continue;
            }
            let mut tokens = Vec::new();
            let mut type_tokens = 0..0;
            let spec = field.child_by_field_name("type").filter(|n| {
                matches!(
                    n.kind(),
                    "primitive_type"
                        | "type_identifier"
                        | "sized_type_specifier"
                        | "qualified_identifier"
                )
            });
            let mut cursor = field.walk();
            // A token sequence retains type, names, array extents and bit
            // widths. Whitespace and comments have no place in that sequence.
            loop {
                view.charge()?;
                let node = cursor.node();
                if !node.is_extra() {
                    if cursor.goto_first_child() {
                        continue;
                    }
                    if node.kind() != ";" {
                        if spec.is_some_and(|ty| ty.start_byte() == node.start_byte()) {
                            type_tokens.start = tokens.len();
                        }
                        tokens.push(view.text(node));
                        if spec.is_some_and(|ty| ty.end_byte() == node.end_byte()) {
                            type_tokens.end = tokens.len();
                        }
                    }
                }
                while !cursor.goto_next_sibling() {
                    if !cursor.goto_parent() {
                        break;
                    }
                }
                if cursor.node() == field {
                    break;
                }
            }
            fields.push(Field {
                declaration: field,
                tokens,
                type_tokens,
            });
        }
        ensure!(
            result
                .insert(view.text(name), Layout { name, fields })
                .is_none(),
            "Multiple definitions for selected structure {}",
            view.text(name)
        );
    }
    Ok(result)
}

pub(crate) fn compare(
    old: (&Tree, &[u8]),
    current: (&Tree, &[u8]),
    selected: &BTreeSet<&str>,
    deadline: Instant,
) -> Result<Vec<Site>> {
    let before = layout_index(old, selected, deadline)?;
    let after = layout_index(current, selected, deadline)?;
    let mut sites = Vec::new();
    for (name, layout) in before {
        ensure!(Instant::now() < deadline, "Structure comparison timed out");
        let Some(next) = after.get(name) else {
            // There is no current token for a removed declaration.
            let mut site = Site::new(Signal::Layout, current.0.root_node());
            site.kind = "removed_struct";
            // Use the previous name for identity. Two records removed in the
            // same edit must still have separate fingerprints.
            site.observation = Observation::Layout("removed_record");
            site.bytes = layout.name.byte_range();
            site.name = Some(layout.name.byte_range());
            site.lines.end_line = site.lines.start_line;
            site.related_line = Some(layout.name.start_position().row + 1);
            sites.push(site);
            continue;
        };
        for (index, previous) in layout.fields.iter().enumerate() {
            let tokens = &previous.tokens;
            let field = next.fields.get(index);
            if field.is_some_and(|f| {
                let current = &f.tokens;
                current == tokens
                    || (index + 1 == layout.fields.len()
                        && current.starts_with(tokens)
                        && current.get(tokens.len()) == Some(&","))
            }) {
                continue;
            }
            let reason = match field {
                None => "removed_field",
                Some(_)
                    if next.fields.len() > layout.fields.len()
                        && next.fields[index + 1..].iter().any(|f| &f.tokens == tokens) =>
                {
                    "inserted_field"
                }
                Some(_) if next.fields.len() < layout.fields.len() => "removed_field",
                Some(_) if next.fields[index + 1..].iter().any(|f| &f.tokens == tokens) => {
                    "reordered_fields"
                }
                Some(now) if previous.only_type_differs(now) => "type_spelling_change",
                Some(now) if tokens.contains(&":") || now.tokens.contains(&":") => {
                    "bit_field_change"
                }
                Some(_) => "field_change",
            };
            let mut site = Site::new(Signal::Layout, field.map_or(next.name, |f| f.declaration));
            site.observation = Observation::Layout(reason);
            site.name = Some(next.name.byte_range());
            site.related_line = Some(previous.declaration.start_position().row + 1);
            sites.push(site);
            break;
        }
    }
    sites.sort_by_key(|site| site.bytes.start);
    Ok(sites)
}
