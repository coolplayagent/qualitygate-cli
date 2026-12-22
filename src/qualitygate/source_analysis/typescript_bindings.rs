//! Runtime declaration patterns, lexical scopes and implicit arguments in JS and TS.
use super::{language_bindings::Bindings, syntax::review::View};
use anyhow::Result;
use tree_sitter::Node;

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
                bindings.mark_declaration(pattern);
                continue;
            }
            for name in ts_pattern(view, pattern)? {
                if view.text(name) == "arguments" {
                    if let Some(scope) = ts_binding_scope(view, node)? {
                        bindings.add(view, name, scope, scope.start_byte());
                    } else {
                        bindings.mark_declaration(name);
                    }
                }
            }
        }
        Ok(Self { bindings })
    }

    pub fn implicit_arguments(&self, node: Node<'_>, view: &View<'_>) -> Result<bool> {
        if !matches!(node.kind(), "identifier" | "shorthand_property_identifier")
            || view.text(node) != "arguments"
            || self.bindings.is_declaration(node)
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
