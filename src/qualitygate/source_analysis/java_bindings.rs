//! JDK receiver identity, local declarations and static TimeUnit imports.
use super::{language_bindings::Bindings, syntax::review::View};
use anyhow::Result;
use std::collections::BTreeSet;
use tree_sitter::Node;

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
                index.record_import(view, node)?;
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

    fn record_import(&mut self, view: &View<'_>, node: Node<'_>) -> Result<()> {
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
                self.unit_imports.insert(owner.to_owned());
            } else if Self::qualified_owner(view, *path, owner).is_none() {
                self.add(view, name, root, false);
            }
        }
        Ok(())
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
