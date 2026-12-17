//! File-local bindings for Go package names, Java receivers and JavaScript values.
use crate::source_analysis::syntax::review::View;
use anyhow::{Result, ensure};
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;

/// For presence checks the earliest declaration of a name in a scope
/// subsumes all later declarations in that same scope. A use only needs to
/// look at its ancestors, never declarations in unrelated functions.
#[derive(Default)]
struct Bindings {
    names: BTreeMap<String, BTreeMap<usize, usize>>,
    declarations: BTreeSet<usize>,
}
impl Bindings {
    fn add(&mut self, view: &View<'_>, name: Node<'_>, scope: Node<'_>, from: usize) {
        self.names
            .entry(view.text(name).into())
            .or_default()
            .entry(scope.id())
            .and_modify(|first| *first = (*first).min(from))
            .or_insert(from);
        self.declarations.insert(name.id());
    }
    fn shadows(
        &self,
        view: &View<'_>,
        name: &str,
        reference: Node<'_>,
        boundary: Option<Node<'_>>,
    ) -> Result<bool> {
        let Some(scopes) = self.names.get(name) else {
            return Ok(false);
        };
        let mut current = reference.parent();
        while let Some(scope) = current {
            view.charge()?;
            if scopes
                .get(&scope.id())
                .is_some_and(|&from| from <= reference.start_byte())
            {
                return Ok(true);
            }
            if Some(scope) == boundary {
                break;
            }
            current = scope.parent();
        }
        Ok(false)
    }
}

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
                if bindings.declarations.contains(&node.id()) {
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
    /// Keep all declarations consumed by go_bindings, package imports and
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
        let mut imports = Imports::default();
        for &node in &view.nodes {
            view.charge()?;
            if node.kind() != "import_spec" {
                continue;
            }
            let Some(path) = node.child_by_field_name("path") else {
                continue;
            };
            let Some(path) = go_string(view.text(path)) else {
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
        let mut relevant: BTreeSet<_> = imports.named.keys().map(String::as_str).collect();
        relevant.extend(["Exit", "Goexit"]);
        relevant.extend(UNSAFE_NAMES.iter().copied());
        let bindings = go_bindings(view, &relevant)?;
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

    pub fn matches(&self, id: &str, node: Node<'_>) -> bool {
        match id {
            "go-os-exit" => self.exits.contains(&node.id()),
            "go-unsafe-package" => self.unsafe_uses.contains(&node.id()),
            _ => false,
        }
    }
}

fn go_bindings(view: &View<'_>, relevant: &BTreeSet<&str>) -> Result<Bindings> {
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
                if let Some(alias) = node.child_by_field_name("alias") {
                    let names = view.children(alias)?;
                    for case in view.children(node)? {
                        if !matches!(case.kind(), "type_case" | "default_case") {
                            continue;
                        }
                        let body = view
                            .children(case)?
                            .into_iter()
                            .find(|child| child.kind() == "statement_list");
                        if let Some(body) = body {
                            for &name in &names {
                                if relevant.contains(view.text(name)) {
                                    bindings.add(view, name, case, body.start_byte());
                                }
                            }
                        }
                    }
                }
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

/// Resolve only the standard time package, its aliases and dot imports.
/// A local binding takes precedence over conventional names in snippets.
pub(crate) fn go_sleeps<'a>(view: &View<'a>) -> Result<BTreeSet<usize>> {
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
            .and_then(|p| go_string(view.text(p)))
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
    let bindings = go_bindings(view, &relevant)?;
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

pub(crate) fn go_string(value: &str) -> Option<String> {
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

/// Resolve explicit JDK owners. The scope index excludes file-local
/// declarations with the same spelling, including value names used as receivers.
#[derive(Default)]
pub(crate) struct Java {
    bindings: Bindings,
    unit_imports: BTreeSet<String>,
}

impl Java {
    pub const KINDS: &'static [&'static str] = &[
        "method_invocation",
        "method_declaration",
        "import_declaration",
        "variable_declarator",
        "catch_formal_parameter",
        "formal_parameter",
        "enhanced_for_statement",
        "resource",
        "lambda_expression",
        "class_declaration",
        "record_declaration",
        "enum_declaration",
        "annotation_type_declaration",
        "interface_declaration",
    ];

    pub fn new(view: &View<'_>) -> Result<Self> {
        let mut index = Self::default();
        for &node in &view.nodes {
            view.charge()?;
            if node.kind() == "lambda_expression" {
                if let Some(params) = node.child_by_field_name("parameters") {
                    match params.kind() {
                        "identifier" => index.add(view, params, node, false),
                        "inferred_parameters" => {
                            for name in view.children(params)? {
                                index.add(view, name, node, false);
                            }
                        }
                        _ => {}
                    }
                }
                continue;
            }
            if node.kind() == "import_declaration" {
                let parts = view.children(node)?;
                // An import on demand alone does not establish a local name.
                if let [path] = parts.as_slice()
                    && let Some(name) = path.child_by_field_name("name")
                    && let Some(root) = node.parent()
                {
                    let owner = view.text(name);
                    if Self::time_constant(owner)
                        && node
                            .children(&mut node.walk())
                            .any(|n| n.kind() == "static")
                        && path
                            .child_by_field_name("scope")
                            .and_then(|p| Self::qualified_owner(view, p, "TimeUnit"))
                            .is_some()
                    {
                        index.unit_imports.insert(owner.to_owned());
                    } else if Self::qualified_owner(view, *path, owner).is_none() {
                        index.add(view, name, root, false);
                    }
                }
                continue;
            }
            if matches!(node.kind(), "method_invocation" | "method_declaration") {
                continue;
            }
            let Some(name) = node.child_by_field_name("name") else {
                continue;
            };
            if !Self::relevant(view.text(name)) {
                continue;
            }
            if let Some((scope, local)) = java_declaration_scope(view, node)? {
                index.add(view, name, scope, local);
            }
        }
        Ok(index)
    }

    fn relevant(name: &str) -> bool {
        matches!(name, "Thread" | "System" | "Runtime" | "TimeUnit" | "java")
            || Self::time_constant(name)
    }

    fn add(&mut self, view: &View<'_>, name: Node<'_>, scope: Node<'_>, local: bool) {
        if Self::relevant(view.text(name)) {
            let start = if local {
                name.start_byte()
            } else {
                scope.start_byte()
            };
            self.bindings.add(view, name, scope, start);
        }
    }

    fn time_constant(name: &str) -> bool {
        matches!(
            name,
            "NANOSECONDS"
                | "MICROSECONDS"
                | "MILLISECONDS"
                | "SECONDS"
                | "MINUTES"
                | "HOURS"
                | "DAYS"
        )
    }

    pub fn time_unit(&self, view: &View<'_>, node: Node<'_>) -> Result<bool> {
        if node.kind() == "identifier" && self.unit_imports.contains(view.text(node)) {
            return self.standard_owner(view, node, view.text(node));
        }
        if node.kind() == "field_access"
            && node
                .child_by_field_name("field")
                .is_some_and(|n| Self::time_constant(view.text(n)))
            && let Some(owner) = node.child_by_field_name("object")
        {
            return self.standard_owner(view, owner, "TimeUnit");
        }
        Ok(false)
    }

    fn qualified_owner<'a>(view: &View<'_>, node: Node<'a>, owner: &str) -> Option<Node<'a>> {
        let (object, field) = match node.kind() {
            "scoped_identifier" => ("scope", "name"),
            "field_access" => ("object", "field"),
            _ => return None,
        };
        let path: &[&str] = if owner == "TimeUnit" {
            &["concurrent", "util"]
        } else {
            &["lang"]
        };
        let mut current = node;
        for expected in std::iter::once(owner).chain(path.iter().copied()) {
            if view.text(current.child_by_field_name(field)?) != expected {
                return None;
            }
            current = current.child_by_field_name(object)?;
        }
        (current.kind() == "identifier" && view.text(current) == "java").then_some(current)
    }

    pub fn standard_owner(&self, view: &View<'_>, node: Node<'_>, owner: &str) -> Result<bool> {
        let root = if node.kind() == "identifier" && view.text(node) == owner {
            node
        } else if let Some(root) = Self::qualified_owner(view, node, owner) {
            root
        } else {
            return Ok(false);
        };
        Ok(!self.bindings.shadows(view, view.text(root), root, None)?)
    }
}

/// Java names and their declared receiver types must use the same scope.
pub(crate) fn java_declaration_scope<'a>(
    view: &View<'a>,
    node: Node<'a>,
) -> Result<Option<(Node<'a>, bool)>> {
    let scope = match node.kind() {
        "enhanced_for_statement" => node.child_by_field_name("body"),
        "catch_formal_parameter" => view.ancestor(node, &["catch_clause"])?,
        "formal_parameter" => view.ancestor(node, JAVA_EXECUTABLES)?,
        "resource" => view
            .ancestor(node, &["try_with_resources_statement"])?
            .and_then(|statement| statement.child_by_field_name("body")),
        "variable_declarator"
            if node
                .parent()
                .is_some_and(|p| p.kind() == "spread_parameter") =>
        {
            view.ancestor(node, JAVA_EXECUTABLES)?
        }
        _ => view.ancestor(
            node,
            &[
                "block",
                "for_statement",
                "constructor_body",
                "class_body",
                "enum_body",
                "interface_body",
                "annotation_type_body",
                "switch_block",
                "program",
            ],
        )?,
    };
    Ok(scope.map(|scope| {
        let local = matches!(
            scope.kind(),
            "block" | "for_statement" | "constructor_body" | "switch_block"
        );
        (scope, local)
    }))
}
const JAVA_EXECUTABLES: &[&str] = &[
    "method_declaration",
    "constructor_declaration",
    "lambda_expression",
    "record_declaration",
];

pub(crate) const TS_FUNCTIONS: &[&str] = &[
    "function_declaration",
    "function_expression",
    "generator_function_declaration",
    "generator_function",
    "method_definition",
    "arrow_function",
];
const TS_PARAMETERS: &[&str] = &[
    "function_declaration",
    "function_expression",
    "generator_function_declaration",
    "generator_function",
    "method_definition",
    "arrow_function",
    "function_type",
    "constructor_type",
    "call_signature",
    "construct_signature",
    "method_signature",
    "function_signature",
    "abstract_method_signature",
];
const TS_SCOPES: &[&str] = &[
    "statement_block",
    "for_statement",
    "for_in_statement",
    "switch_body",
    "catch_clause",
    "program",
];
/// Test registrations and implicit arguments use the same declaration shapes
/// and lexical scopes. Resolve only the declarations needed by each analysis.
pub(crate) fn ts_binding_pattern(node: Node<'_>) -> Option<Node<'_>> {
    match node.kind() {
        "for_in_statement" if node.child_by_field_name("kind").is_some() => {
            node.child_by_field_name("left")
        }
        "required_parameter" | "optional_parameter" => node
            .child_by_field_name("pattern")
            .or_else(|| node.child_by_field_name("name")),
        "arrow_function" | "catch_clause" => node.child_by_field_name("parameter"),
        "variable_declarator"
        | "function_declaration"
        | "generator_function_declaration"
        | "class_declaration"
        | "abstract_class_declaration"
        | "class"
        | "enum_declaration"
        | "function_expression"
        | "generator_function" => node.child_by_field_name("name"),
        "import_specifier" => node
            .child_by_field_name("alias")
            .or_else(|| node.child_by_field_name("name")),
        _ => None,
    }
}

pub(crate) fn ts_binding_scope<'a>(view: &View<'a>, node: Node<'a>) -> Result<Option<Node<'a>>> {
    let is_var = match node.kind() {
        "for_in_statement" => node
            .child_by_field_name("kind")
            .is_some_and(|kind| kind.kind() == "var"),
        "variable_declarator" => node
            .parent()
            .is_some_and(|parent| parent.kind() == "variable_declaration"),
        _ => false,
    };
    if is_var {
        // Body locals do not shadow parameter defaults. Static blocks
        // and namespace bodies also have their own var environment.
        let mut scope = node;
        while let Some(parent) = scope.parent() {
            view.charge()?;
            match parent.kind() {
                "program" => return Ok(Some(parent)),
                "class_static_block" | "internal_module" => return Ok(Some(scope)),
                kind if TS_FUNCTIONS.contains(&kind) => return Ok(Some(scope)),
                _ => scope = parent,
            }
        }
        return Ok(None);
    }
    match node.kind() {
        "required_parameter" | "optional_parameter" => Ok(view
            .ancestor(node, TS_PARAMETERS)?
            .filter(|owner| owner.child_by_field_name("body").is_some())),
        "arrow_function"
        | "catch_clause"
        | "for_in_statement"
        | "class"
        | "function_expression"
        | "generator_function" => Ok(Some(node)),
        "import_specifier" => view.ancestor(node, &["program"]),
        _ => view.ancestor(node, TS_SCOPES),
    }
}

/// Return the runtime binding pattern, omitting type-only imports. Default
/// and namespace imports bind a name outside an import specifier.
pub(crate) fn ts_value_pattern<'a>(view: &View<'a>, node: Node<'a>) -> Result<Option<Node<'a>>> {
    if !matches!(
        node.kind(),
        "import_clause" | "import_require_clause" | "namespace_import" | "import_specifier"
    ) {
        return Ok(ts_binding_pattern(node));
    }
    let specifier = node.kind() == "import_specifier";
    if specifier && node.child(0).is_some_and(|n| n.kind() == "type") {
        return Ok(None);
    }
    if let Some(import) = view.ancestor(node, &["import_statement"])? {
        for part in import.children(&mut import.walk()) {
            view.charge()?;
            if part.kind() == "type" {
                return Ok(None);
            }
            if part.is_named() && !part.is_extra() {
                break;
            }
        }
    }
    if specifier {
        return Ok(ts_binding_pattern(node));
    }
    Ok(view
        .children(node)?
        .into_iter()
        .find(|n| n.kind() == "identifier"))
}

pub(crate) struct TypeScript {
    bindings: Bindings,
}
impl TypeScript {
    /// All value bindings used by ts_binding_pattern plus the actual calls.
    pub const CALL_KINDS: &'static [&'static str] = &[
        "call_expression",
        "import_clause",
        "import_require_clause",
        "namespace_import",
        "import_specifier",
        "for_in_statement",
        "required_parameter",
        "optional_parameter",
        "arrow_function",
        "catch_clause",
        "variable_declarator",
        "function_declaration",
        "generator_function_declaration",
        "class_declaration",
        "abstract_class_declaration",
        "class",
        "enum_declaration",
        "function_expression",
        "generator_function",
    ];

    pub fn new(view: &View<'_>) -> Result<Self> {
        let mut bindings = Bindings::default();
        for &node in &view.nodes {
            view.charge()?;
            let Some(pattern) = ts_binding_pattern(node) else {
                continue;
            };
            if matches!(node.kind(), "function_expression" | "generator_function") {
                bindings.declarations.insert(pattern.id());
                continue;
            }
            for name in ts_pattern(view, pattern)? {
                if view.text(name) == "arguments" {
                    bindings.declarations.insert(name.id());
                    if let Some(scope) = ts_binding_scope(view, node)? {
                        bindings.add(view, name, scope, scope.start_byte());
                    }
                }
            }
        }
        Ok(Self { bindings })
    }

    pub fn implicit_arguments(&self, node: Node<'_>, view: &View<'_>) -> Result<bool> {
        if !matches!(node.kind(), "identifier" | "shorthand_property_identifier")
            || view.text(node) != "arguments"
            || self.bindings.declarations.contains(&node.id())
        {
            return Ok(false);
        }
        let mut owner = node;
        while let Some(function) = view.ancestor(owner, TS_FUNCTIONS)? {
            if function.kind() != "arrow_function" {
                return Ok(!self
                    .bindings
                    .shadows(view, "arguments", node, Some(function))?);
            }
            owner = function;
        }
        Ok(false)
    }
}

pub(crate) fn ts_pattern<'a>(view: &View<'a>, pattern: Node<'a>) -> Result<Vec<Node<'a>>> {
    let mut pending = vec![pattern];
    let mut names = Vec::new();
    while let Some(node) = pending.pop() {
        view.charge()?;
        match node.kind() {
            // A class name is a type_identifier, but also shadows a value at runtime.
            "identifier" | "type_identifier" | "shorthand_property_identifier_pattern" => {
                names.push(node)
            }
            "pair_pattern" => {
                if let Some(value) = node.child_by_field_name("value") {
                    pending.push(value);
                }
            }
            "assignment_pattern" | "object_assignment_pattern" => {
                if let Some(left) = node.child_by_field_name("left") {
                    pending.push(left);
                }
            }
            "rest_pattern" | "object_pattern" | "array_pattern" => {
                pending.extend(view.children(node)?)
            }
            _ => (),
        }
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filtered_go_nodes_preserve_package_and_sleep_evidence_for_every_changed_line() {
        use crate::source_analysis::syntax::review;
        use std::time::{Duration, Instant};

        for source in [
            r#"package example
import proc "os"
import mem "unsafe"
import clock "time"
var p mem.Pointer
func direct() { (proc.Exit)(1); clock.Sleep(2); _ = mem.Sizeof(p) }
func params(proc T, clock ...T) { proc.Exit(0); clock.Sleep(0) }
func inner(v any) {
    if proc := v; ok { proc.Exit(0) }
    switch clock := v.(type) { case T: clock.Sleep(0) }
    for _, mem := range values { _ = mem.Sizeof(v) }
    select { case proc := <-ch: proc.Exit(0) }
    var mem T; _ = mem.Sizeof(v)
}
"#,
            r#"package example
import . "os"
import . "unsafe"
import . "time"
type P = Pointer
func direct() { Exit(1); Sleep(2); _ = Sizeof(0) }
func inner() { type Pointer T; var a Pointer; const Exit = c; Exit(0); _ = a }
func sleep() {}
func local() { sleep(); Sleep := run; Sleep(0) }
"#,
        ] {
            let deadline = Instant::now() + Duration::from_secs(5);
            let bytes = source.as_bytes();
            let tree = review::parse(bytes, "go", "scope.go", deadline).unwrap();
            for row in 1..=source.lines().count() {
                let rows = BTreeSet::from([row]);
                let positions = |kinds: &[&str]| {
                    let view = View::for_kinds(&tree, bytes, &rows, deadline, 0, kinds).unwrap();
                    let go = Go::new(&view).unwrap();
                    (go.exits, go.unsafe_uses, go_sleeps(&view).unwrap())
                };
                assert_eq!(positions(Go::KINDS), positions(&[]), "row {row}");
            }
        }
    }

    #[test]
    fn go_import_literal_decoding_preserves_actual_package_identity() {
        for literal in [
            r#""os""#,
            r#""\x6fs""#,
            r#""\u006fs""#,
            r#""\U0000006fs""#,
            r#""\157s""#,
            "`o\rs`",
        ] {
            assert_eq!(go_string(literal).as_deref(), Some("os"), "{literal}");
        }
        assert_eq!(
            go_string(r#""\a\b\f\n\r\t\v\\\"""#).unwrap(),
            "\x07\x08\x0c\n\r\t\x0b\\\""
        );
        for invalid in [
            "os",
            r#""\q""#,
            r#""\x0""#,
            r#""\uD800""#,
            r#""\U00110000""#,
            r#""\xZZ""#,
        ] {
            assert!(go_string(invalid).is_none(), "{invalid}");
        }
    }
}
