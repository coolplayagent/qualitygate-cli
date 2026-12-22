//! Resolve Go imports and their visible uses for package and sleep checks.
use super::{language_bindings::Bindings, syntax::review::View};
use anyhow::{Result, ensure};
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;

struct Import<'a> {
    path: String,
    node: Node<'a>,
}
#[derive(Default)]
struct Imports<'a> {
    named: BTreeMap<String, Import<'a>>,
    dot: BTreeMap<String, Import<'a>>,
    unsafe_nodes: BTreeSet<usize>,
}
const UNSAFE_NAMES: &[&str] = &[
    "Pointer",
    "Sizeof",
    "Offsetof",
    "Alignof",
    "Add",
    "Slice",
    "SliceData",
    "String",
    "StringData",
];
pub(crate) struct Go {
    exits: BTreeSet<usize>,
    unsafe_uses: BTreeSet<usize>,
}
const GO_SCOPES: &[&str] = &[
    "block",
    "if_statement",
    "for_statement",
    "expression_switch_statement",
    "type_switch_statement",
    "communication_case",
    "expression_case",
    "type_case",
    "source_file",
];
const GO_FUNCTIONS: &[&str] = &[
    "function_declaration",
    "method_declaration",
    "func_literal",
    "function_type",
];

impl<'a> Imports<'a> {
    fn collect(view: &View<'a>) -> Result<Self> {
        let mut imports = Imports::default();
        for &node in &view.nodes {
            view.charge()?;
            if node.kind() != "import_spec" {
                continue;
            }
            let Some(path) = node.child_by_field_name("path") else {
                continue;
            };
            let Some(path) = import_path(view.text(path)) else {
                anyhow::bail!("Go import string could not be decoded");
            };
            if !matches!(path.as_str(), "os" | "runtime" | "unsafe") {
                continue;
            }
            if path == "unsafe" {
                imports.unsafe_nodes.insert(node.id());
            }
            let alias = node
                .child_by_field_name("name")
                .map(|name| view.text(name))
                .unwrap_or(&path)
                .to_owned();
            let import = Import { path, node };
            match alias.as_str() {
                "_" => (),
                "." => {
                    ensure!(
                        imports.dot.insert(import.path.clone(), import).is_none(),
                        "Ambiguous Go dot import bindings"
                    );
                }
                _ => {
                    ensure!(
                        imports.named.insert(alias, import).is_none(),
                        "Ambiguous Go package import bindings"
                    );
                }
            }
        }
        Ok(imports)
    }

    fn reference<'s>(
        &'s self,
        node: Node<'a>,
        view: &View<'a>,
        bindings: &Bindings,
    ) -> Result<Option<(&'a str, &'s Import<'a>)>> {
        let (alias, member, import) = match node.kind() {
            "selector_expression" | "qualified_type" => {
                let package = node
                    .child_by_field_name("operand")
                    .or_else(|| node.child_by_field_name("package"));
                let member = node
                    .child_by_field_name("field")
                    .or_else(|| node.child_by_field_name("name"));
                let (Some(package), Some(member)) = (package, member) else {
                    return Ok(None);
                };
                if !matches!(package.kind(), "identifier" | "package_identifier") {
                    return Ok(None);
                }
                let alias = view.text(package);
                (alias, view.text(member), self.named.get(alias))
            }
            "identifier" | "type_identifier" => {
                if bindings.is_declaration(node) {
                    return Ok(None);
                }
                if node.parent().is_some_and(|parent| {
                    parent.kind() == "qualified_type"
                        && parent.child_by_field_name("name") == Some(node)
                }) {
                    return Ok(None);
                }
                // A bare keyed-literal name may be a struct field, not a dot-import reference.
                if let Some(parent) = node.parent()
                    && parent.kind() == "literal_element"
                    && parent.parent().is_some_and(|owner| {
                        owner.kind() == "keyed_element"
                            && owner.child_by_field_name("key") == Some(parent)
                    })
                {
                    return Ok(None);
                }
                let member = view.text(node);
                let path = match member {
                    "Exit" => "os",
                    "Goexit" => "runtime",
                    _ if UNSAFE_NAMES.contains(&member) => "unsafe",
                    _ => return Ok(None),
                };
                (member, member, self.dot.get(path))
            }
            _ => return Ok(None),
        };
        if import.is_none() || bindings.shadows(view, alias, node, None)? {
            return Ok(None);
        }
        Ok(import.map(|import| (member, import)))
    }
}

impl Go {
    /// Keep all declarations consumed by collect_bindings, package imports and
    /// possible references. The latter include bare names from dot imports.
    /// Receivers and declaration scopes still use the original tree.
    pub(crate) const KINDS: &[&str] = &[
        "identifier",
        "type_identifier",
        "call_expression",
        "selector_expression",
        "qualified_type",
        "import_spec",
        "function_declaration",
        "parameter_declaration",
        "variadic_parameter_declaration",
        "var_spec",
        "const_spec",
        "type_spec",
        "type_alias",
        "type_switch_statement",
        "short_var_declaration",
        "range_clause",
        "receive_statement",
    ];

    pub fn new(view: &View<'_>) -> Result<Self> {
        let imports = Imports::collect(view)?;
        let mut relevant: BTreeSet<_> = imports.named.keys().map(String::as_str).collect();
        relevant.extend(["Exit", "Goexit"]);
        relevant.extend(UNSAFE_NAMES.iter().copied());
        let bindings = collect_bindings(view, &relevant)?;
        let mut exits = BTreeSet::new();
        let mut unsafe_uses = imports.unsafe_nodes.clone();
        for &node in &view.nodes {
            view.charge()?;
            if !imports.unsafe_nodes.is_empty()
                && let Some((_, import)) = imports.reference(node, view, &bindings)?
                && import.path == "unsafe"
                && !view.changed(import.node.byte_range())
            {
                unsafe_uses.insert(node.id());
            }
            if node.kind() == "call_expression"
                && let Some(function) = node.child_by_field_name("function")
                && let Some((member, import)) =
                    imports.reference(view.unparen(function)?, view, &bindings)?
                && matches!(
                    (import.path.as_str(), member),
                    ("os", "Exit") | ("runtime", "Goexit")
                )
            {
                // A changed import changes the meaning of retained calls. Attach
                // the review to that changed import so delivery filtering retains it.
                exits.insert(if view.changed(import.node.byte_range()) {
                    import.node.id()
                } else {
                    node.id()
                });
            }
        }
        Ok(Self { exits, unsafe_uses })
    }

    pub fn calls_exit(&self, node: Node<'_>) -> bool {
        self.exits.contains(&node.id())
    }

    pub fn uses_unsafe(&self, node: Node<'_>) -> bool {
        self.unsafe_uses.contains(&node.id())
    }
}

fn collect_bindings(view: &View<'_>, relevant: &BTreeSet<&str>) -> Result<Bindings> {
    let mut bindings = Bindings::default();
    for &node in &view.nodes {
        view.charge()?;
        let (names, scope, from) = match node.kind() {
            "function_declaration" => (
                named_fields(view, node, "name")?,
                view.ancestor(node, &["source_file"])?,
                0,
            ),
            "parameter_declaration" | "variadic_parameter_declaration" => {
                let scope = view
                    .ancestor(node, GO_FUNCTIONS)?
                    .and_then(|owner| owner.child_by_field_name("body"));
                (
                    named_fields(view, node, "name")?,
                    scope,
                    scope.map_or(0, |scope| scope.start_byte()),
                )
            }
            "var_spec" | "const_spec" | "type_spec" | "type_alias" => (
                named_fields(view, node, "name")?,
                view.ancestor(node, GO_SCOPES)?,
                node.end_byte(),
            ),
            "type_switch_statement" => {
                bind_type_switch(view, node, relevant, &mut bindings)?;
                continue;
            }
            "short_var_declaration" | "range_clause" | "receive_statement" => {
                let mut cursor = node.walk();
                let mut declares = false;
                for child in node.children(&mut cursor) {
                    view.charge()?;
                    declares |= child.kind() == ":=";
                }
                if !declares {
                    continue;
                }
                let names = match node.child_by_field_name("left") {
                    Some(left) => view.children(left)?,
                    None => Vec::new(),
                };
                (names, view.ancestor(node, GO_SCOPES)?, node.end_byte())
            }
            _ => continue,
        };
        if let Some(scope) = scope {
            for name in names {
                if relevant.contains(view.text(name)) {
                    bindings.add(view, name, scope, from);
                }
            }
        }
    }

    Ok(bindings)
}

// The alias has a distinct binding in each case, visible only in its body.
fn bind_type_switch(
    view: &View<'_>,
    node: Node<'_>,
    relevant: &BTreeSet<&str>,
    bindings: &mut Bindings,
) -> Result<()> {
    let Some(alias) = node.child_by_field_name("alias") else {
        return Ok(());
    };
    let names = view.children(alias)?;
    for case in view.children(node)? {
        if !matches!(case.kind(), "type_case" | "default_case") {
            continue;
        }
        let Some(body) = view
            .children(case)?
            .into_iter()
            .find(|child| child.kind() == "statement_list")
        else {
            continue;
        };
        for &name in &names {
            if relevant.contains(view.text(name)) {
                bindings.add(view, name, case, body.start_byte());
            }
        }
    }
    Ok(())
}

/// Resolve only the standard time package, its aliases and dot imports.
/// A local binding takes precedence over conventional names in snippets.
pub(crate) fn sleep_calls<'a>(view: &View<'a>) -> Result<BTreeSet<usize>> {
    let mut packages = BTreeSet::from(["time"]);
    let mut aliases = BTreeSet::new();
    let mut other_time = false;
    for &node in &view.nodes {
        view.charge()?;
        if node.kind() != "import_spec" {
            continue;
        }
        let path = node
            .child_by_field_name("path")
            .and_then(|p| import_path(view.text(p)))
            .ok_or_else(|| anyhow::anyhow!("Go import string could not be decoded"))?;
        let name = node.child_by_field_name("name").map(|n| view.text(n));
        if path == "time" {
            packages.remove("time");
            if let Some(alias) = name {
                if !matches!(alias, "_" | ".") {
                    aliases.insert(alias);
                }
            } else {
                aliases.insert("time");
            }
        } else if name.or_else(|| path.rsplit('/').next()) == Some("time") {
            other_time = true;
        }
    }
    packages.extend(aliases);
    if other_time {
        packages.remove("time");
    }
    let mut relevant = packages.clone();
    relevant.extend(["sleep", "Sleep", "usleep", "nanosleep"]);
    let bindings = collect_bindings(view, &relevant)?;
    let mut calls = BTreeSet::new();
    for &node in &view.nodes {
        view.charge()?;
        if node.kind() != "call_expression" {
            continue;
        }
        let Some(function) = node.child_by_field_name("function") else {
            continue;
        };
        let function = view.unparen(function)?;
        let receiver = match function.kind() {
            "identifier"
                if relevant.contains(view.text(function))
                    && !packages.contains(view.text(function)) =>
            {
                function
            }
            "selector_expression"
                if function
                    .child_by_field_name("field")
                    .is_some_and(|n| view.text(n) == "Sleep") =>
            {
                let Some(receiver) = function.child_by_field_name("operand") else {
                    continue;
                };
                if !packages.contains(view.text(receiver)) {
                    continue;
                }
                receiver
            }
            _ => continue,
        };
        if !bindings.shadows(view, view.text(receiver), node, None)? {
            calls.insert(node.id());
        }
    }
    Ok(calls)
}

fn named_fields<'a>(view: &View<'a>, node: Node<'a>, field: &str) -> Result<Vec<Node<'a>>> {
    let mut cursor = node.walk();
    let mut result = Vec::new();
    for name in node.children_by_field_name(field, &mut cursor) {
        view.charge()?;
        if name.is_named() {
            result.push(name);
        }
    }
    Ok(result)
}

pub(crate) fn import_path(value: &str) -> Option<String> {
    if let Some(raw) = value
        .strip_prefix('`')
        .and_then(|value| value.strip_suffix('`'))
    {
        return Some(raw.replace('\r', ""));
    }
    let value = value.strip_prefix('"')?.strip_suffix('"')?;
    let mut chars = value.chars();
    let mut result = String::new();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            result.push(ch);
            continue;
        }
        let escape = chars.next()?;
        let decoded = match escape {
            'a' => '\x07',
            'b' => '\x08',
            'f' => '\x0c',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'v' => '\x0b',
            '\\' => '\\',
            '"' => '"',
            'x' | 'u' | 'U' | '0'..='7' => {
                let (radix, count, mut digits) = match escape {
                    'x' => (16, 2, String::new()),
                    'u' => (16, 4, String::new()),
                    'U' => (16, 8, String::new()),
                    _ => (8, 2, escape.to_string()),
                };
                for _ in 0..count {
                    digits.push(chars.next()?);
                }
                char::from_u32(u32::from_str_radix(&digits, radix).ok()?)?
            }
            _ => return None,
        };
        result.push(decoded);
    }
    Some(result)
}

#[cfg(test)]
#[path = "go_bindings_tests.rs"]
mod tests;
