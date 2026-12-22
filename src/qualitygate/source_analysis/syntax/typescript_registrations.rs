//! File-local test registration evidence. An import must actually bind a test
//! function. Mentions in strings and comments do not opt a file into discovery.
use super::{Node, review::View, text, ts_literal as literal, ts_member as member};
use crate::source_analysis::typescript_bindings::{ts_binding_scope, ts_pattern};
use anyhow::Result;
use std::{collections::BTreeMap, time::Instant};

#[derive(Clone, Copy, PartialEq)]
enum Binding {
    Test,
    Namespace,
    NodeTest,
    Suite,
    Context(usize),
    Other,
}

pub(super) enum Source<'a> {
    File(&'a str),
    NodeInventory,
}

pub(super) struct TypeScript<'a> {
    imports: BTreeMap<&'a str, Binding>,
    globals: bool,
    locals: BTreeMap<&'a str, BTreeMap<usize, Binding>>,
    budget: View<'a>,
}

impl<'a> TypeScript<'a> {
    pub(super) fn new(
        source: Source<'_>,
        imports: &[Node<'_>],
        declarations: &[(Node<'_>, Node<'_>)],
        bytes: &'a [u8],
        deadline: Instant,
    ) -> Result<Option<Self>> {
        let node_only = matches!(source, Source::NodeInventory);
        let globals = match source {
            Source::File(path) => {
                let file = path.rsplit('/').next().unwrap_or(path);
                file.contains(".test.")
                    || file.contains(".spec.")
                    || path.split('/').any(|part| part == "__tests__")
            }
            Source::NodeInventory => false,
        };
        let mut index = Self {
            globals,
            imports: BTreeMap::new(),
            locals: BTreeMap::new(),
            budget: View::for_bindings(bytes, deadline),
        };
        for &import in imports {
            let mut cursor = import.walk();
            if import.children(&mut cursor).any(|n| n.kind() == "type") {
                continue;
            }
            let Some(clause) = import
                .named_children(&mut cursor)
                .find(|n| matches!(n.kind(), "import_clause" | "import_require_clause"))
            else {
                continue;
            };
            // TypeScript import aliases put the source under the require clause.
            let Some(module) = import
                .child_by_field_name("source")
                .or_else(|| clause.child_by_field_name("source"))
                .and_then(|source| literal(source, bytes))
            else {
                continue;
            };
            let framework = framework(module) && (!node_only || module == "node:test");
            let mut cursor = clause.walk();
            for binding in clause.named_children(&mut cursor) {
                match binding.kind() {
                    "named_imports" => {
                        let mut cursor = binding.walk();
                        for spec in binding.named_children(&mut cursor) {
                            let Some(name) = spec.child_by_field_name("name") else {
                                continue;
                            };
                            if spec.child(0).is_some_and(|n| n.kind() == "type") {
                                continue;
                            }
                            let local = spec.child_by_field_name("alias").unwrap_or(name);
                            let kind = if framework
                                && matches!(super::ts_property(name, bytes), Some("it" | "test"))
                            {
                                Binding::Test
                            } else if module == "node:test"
                                && matches!(
                                    super::ts_property(name, bytes),
                                    Some("suite" | "describe")
                                )
                            {
                                Binding::Suite
                            } else {
                                Binding::Other
                            };
                            index.imports.insert(text(local, bytes), kind);
                        }
                    }
                    "namespace_import" => {
                        // A comment between the star and alias is a named extra child.
                        if let Some(name) = binding
                            .named_children(&mut binding.walk())
                            .find(|n| n.kind() == "identifier")
                        {
                            let kind = if framework {
                                Binding::Namespace
                            } else {
                                Binding::Other
                            };
                            index.imports.insert(text(name, bytes), kind);
                        }
                    }
                    "identifier" => {
                        let kind = if module == "node:test" {
                            Binding::NodeTest
                        } else if framework && clause.kind() == "import_require_clause" {
                            Binding::Namespace
                        } else {
                            Binding::Other
                        };
                        index.imports.insert(text(binding, bytes), kind);
                    }
                    _ => {}
                }
            }
        }
        let required = |node: Node<'_>| {
            if node.kind() != "variable_declarator" {
                return None;
            }
            node.child_by_field_name("value")
                .and_then(|value| super::ts_require(value, bytes))
                .filter(|(module, _)| framework(module) && (!node_only || *module == "node:test"))
        };
        if !index.globals
            && index.imports.values().all(|kind| *kind == Binding::Other)
            && !declarations
                .iter()
                .any(|(node, _)| required(*node).is_some())
        {
            return Ok(None);
        }
        // Index every local binding before resolving require. A parameter,
        // block local or hoisted declaration shadows a framework or a global.
        let mut pending = Vec::new();
        for &(node, pattern) in declarations {
            index.budget.charge()?;
            let Some(scope) = ts_binding_scope(&index.budget, node)? else {
                continue;
            };
            let required = required(node);
            for name in ts_pattern(&index.budget, pattern)? {
                let local = text(name, bytes);
                let binding = index.locals.entry(local).or_default();
                binding.insert(scope.id(), Binding::Other);
                if let Some((module, member)) = required {
                    let kind = required_binding(pattern, name, module, member, bytes);
                    if kind != Binding::Other {
                        pending.push((node, local, scope.id(), kind));
                    }
                }
            }
        }
        for (node, name, scope, kind) in pending {
            if index.lookup(node, "require")?.is_none() {
                index.locals.entry(name).or_default().insert(scope, kind);
            }
        }
        Ok(Some(index))
    }

    fn lookup(&self, node: Node<'_>, name: &str) -> Result<Option<Binding>> {
        if let Some(locals) = self.locals.get(name) {
            let mut scope = node.parent();
            while let Some(parent) = scope {
                self.budget.charge()?;
                if let Some(binding) = locals.get(&parent.id()) {
                    return Ok(Some(*binding));
                }
                scope = parent.parent();
            }
        }
        Ok(self.imports.get(name).copied())
    }

    /// Node's event location points to the final property, or to the
    /// argument list for a bracket call. A dynamic title needs no guessing.
    pub(super) fn node_site<'tree>(
        &mut self,
        call: Node<'tree>,
    ) -> Result<Option<NodeSite<'tree>>> {
        let bytes = self.budget.bytes;
        let (Some(function), Some(args)) = (
            call.child_by_field_name("function"),
            call.child_by_field_name("arguments"),
        ) else {
            return Ok(None);
        };
        if args.kind() != "arguments" {
            return Ok(None);
        }
        let mut target = function;
        if let Some((object, "skip" | "todo" | "only")) = member(target, bytes) {
            target = object;
        }
        let (root, property) =
            member(target, bytes).map_or((target, None), |(obj, key)| (obj, Some(key)));
        if root.kind() != "identifier" {
            return Ok(None);
        }
        let (suite, parent) = match (self.lookup(call, text(root, bytes))?, property) {
            (Some(Binding::NodeTest | Binding::Test), None)
            | (Some(Binding::Namespace | Binding::NodeTest), Some("test" | "it")) => (false, None),
            (Some(Binding::Suite), None)
            | (Some(Binding::Namespace | Binding::NodeTest), Some("suite" | "describe")) => {
                (true, None)
            }
            (Some(Binding::Context(parent)), Some("test")) if function == target => {
                (false, Some(parent))
            }
            _ => return Ok(None),
        };
        // The callback's first parameter is a TestContext only for tests.
        // Record the declaring site so an unrelated parent cannot claim a child.
        if !suite
            && let Some(callback) = args
                .named_children(&mut args.walk())
                .filter(|n| !n.is_extra())
                .last()
            && matches!(callback.kind(), "arrow_function" | "function_expression")
            && let Some(parameter) = callback.child_by_field_name("parameter").or_else(|| {
                let parameters = callback.child_by_field_name("parameters")?;
                let first = parameters
                    .named_children(&mut parameters.walk())
                    .find(|n| !n.is_extra())?;
                first.child_by_field_name("pattern")
            })
            && parameter.kind() == "identifier"
        {
            self.locals
                .entry(text(parameter, bytes))
                .or_default()
                .insert(callback.id(), Binding::Context(call.id()));
        }
        let anchor = match function.kind() {
            "member_expression" => function.child_by_field_name("property").unwrap_or(function),
            "subscript_expression" => args,
            _ => function,
        };
        Ok(Some(NodeSite {
            anchor,
            suite,
            parent,
        }))
    }

    pub(super) fn registration<'tree>(
        &self,
        node: Node<'tree>,
        bytes: &[u8],
        annotations: &mut BTreeMap<String, String>,
    ) -> Result<Option<Node<'tree>>> {
        let Some((callee, namespace, each)) = callee(node, bytes) else {
            return Ok(None);
        };
        let name = text(callee, bytes);
        let bound = match self.lookup(node, name)? {
            Some(Binding::Test) => !namespace,
            Some(Binding::Namespace) => namespace,
            Some(Binding::NodeTest) => true,
            Some(Binding::Other | Binding::Suite | Binding::Context(_)) => false,
            None => !namespace && self.globals && matches!(name, "it" | "test"),
        };
        if !bound {
            return Ok(None);
        }
        Ok(title(node, bytes, each, annotations))
    }
}

pub(super) struct NodeSite<'tree> {
    pub anchor: Node<'tree>,
    pub suite: bool,
    pub parent: Option<usize>,
}

fn framework(module: &str) -> bool {
    matches!(
        module,
        "vitest" | "@jest/globals" | "node:test" | "bun:test"
    )
}

fn required_binding(
    pattern: Node<'_>,
    name: Node<'_>,
    module: &str,
    member: Option<&str>,
    bytes: &[u8],
) -> Binding {
    let member = if pattern == name {
        member
    } else if member.is_none() {
        let Some(key) = super::ts_destructured_key(pattern, name, bytes) else {
            return Binding::Other;
        };
        Some(key)
    } else {
        return Binding::Other;
    };
    match member {
        Some("it" | "test") => Binding::Test,
        Some("describe" | "suite") if module == "node:test" => Binding::Suite,
        Some(_) => Binding::Other,
        None if module == "node:test" => Binding::NodeTest,
        None => Binding::Namespace,
    }
}

fn callee<'tree>(node: Node<'tree>, bytes: &[u8]) -> Option<(Node<'tree>, bool, bool)> {
    let function = node.child_by_field_name("function")?;
    let curried = function.kind() == "call_expression";
    let mut callee = if curried {
        function.child_by_field_name("function")?
    } else {
        function
    };
    let mut each = false;
    let mut conditional = false;
    let mut namespace = false;
    while let Some((object, key)) = member(callee, bytes) {
        match key {
            "it" | "test" => namespace = true,
            "each" | "for" => each = true,
            "skipIf" | "runIf" => conditional = true,
            "skip" | "only" | "todo" | "concurrent" | "sequential" | "fails" | "failing" => {}
            _ => return None,
        }
        callee = object;
        if namespace {
            break;
        }
    }
    if callee.kind() != "identifier" || (curried && !each && !conditional) {
        return None;
    }
    if !curried && (each || conditional) {
        if node
            .parent()
            .is_some_and(|outer| outer.child_by_field_name("function") == Some(node))
        {
            return None;
        }
        let arguments = node.child_by_field_name("arguments")?;
        let mut cursor = arguments.walk();
        arguments
            .named_children(&mut cursor)
            .filter(|n| !n.is_extra())
            .nth(1)?;
    }
    Some((callee, namespace, each))
}

fn title<'tree>(
    node: Node<'tree>,
    bytes: &[u8],
    each: bool,
    annotations: &mut BTreeMap<String, String>,
) -> Option<Node<'tree>> {
    let arguments = node.child_by_field_name("arguments")?;
    let mut cursor = arguments.walk();
    let mut args = arguments
        .named_children(&mut cursor)
        .filter(|n| !n.is_extra());
    let title = args.next()?;
    if !matches!(title.kind(), "string" | "template_string") {
        return None;
    }
    if each {
        let function = node.child_by_field_name("function")?;
        let registration = function.child_by_field_name("function").unwrap_or(function);
        annotations.insert("parameterized".into(), text(registration, bytes).into());
    }
    Some(title)
}
