//! Bounded file-local type information for Java throw and receiver checks.
//! Preserve an uncertain throw unless an enclosing handler covers every
//! possible type. Never follow arbitrary calls or load a project class path.
use super::review::View;
use crate::source_analysis::language_bindings::java_declaration_scope;
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;

const THREAD: &str = "java.lang.Thread";
const THROWABLE: &str = "java.lang.Throwable";

#[derive(Clone, Debug, PartialEq, Eq)]
enum Type<'a> {
    Named(String),
    Local(Node<'a>),
    Unknown,
}

impl Type<'_> {
    fn named(&self, name: &str) -> bool {
        matches!(self,Self::Named(found) if found == name)
    }
}

type Declarations<'a> = BTreeMap<(usize, &'a str), (usize, Node<'a>)>;

#[derive(Default)]
pub(crate) struct JavaTypes<'a> {
    imports: BTreeMap<&'a str, String>,
    wildcards: BTreeSet<String>,
    classes: Declarations<'a>,
    values: Declarations<'a>,
    methods: BTreeMap<(usize, &'a str), Option<Node<'a>>>,
}

impl<'a> JavaTypes<'a> {
    pub(crate) const KINDS: &'static [&'static str] = &[
        "method_invocation",
        "method_declaration",
        "import_declaration",
        "formal_parameter",
        "variable_declarator",
        "catch_formal_parameter",
        "enhanced_for_statement",
        "resource",
        "lambda_expression",
        "class_declaration",
        "record_declaration",
        "enum_declaration",
        "interface_declaration",
        "annotation_type_declaration",
        "instanceof_expression",
        "type_parameter",
        "finally",
        "return_statement",
        "throw_statement",
        "break_statement",
        "continue_statement",
    ];

    pub(crate) fn new(view: &View<'a>) -> Result<Self> {
        let mut index = Self::default();
        for &node in &view.nodes {
            view.charge()?;
            let type_name = match node.kind() {
                "import_declaration" => {
                    match view.children(node)?.as_slice() {
                        [path] => {
                            if let Some(name) = path.child_by_field_name("name") {
                                index.imports.insert(view.text(name), dotted(view, *path)?);
                            }
                        }
                        [path, wildcard] if wildcard.kind() == "asterisk" => {
                            index.wildcards.insert(dotted(view, *path)?);
                        }
                        _ => {}
                    }
                    continue;
                }
                "method_declaration" => {
                    if let (Some(body), Some(name)) =
                        (node.parent(), node.child_by_field_name("name"))
                        && body.kind() == "class_body"
                    {
                        index
                            .methods
                            .entry((body.id(), view.text(name)))
                            .and_modify(|entry| *entry = None)
                            .or_insert(Some(node));
                    }
                    continue;
                }
                "lambda_expression" => {
                    if let Some(parameters) = node.child_by_field_name("parameters") {
                        let names = match parameters.kind() {
                            "identifier" => vec![parameters],
                            "inferred_parameters" => view.children(parameters)?,
                            _ => vec![],
                        };
                        for name in names {
                            index.values.insert((node.id(), view.text(name)), (0, name));
                        }
                    }
                    continue;
                }
                "instanceof_expression" => {
                    if let Some(name) = node.child_by_field_name("name")
                        && let Some(branch) =
                            view.ancestor(node, &["if_statement", "while_statement"])?
                        && let Some(body) = branch
                            .child_by_field_name("consequence")
                            .or_else(|| branch.child_by_field_name("body"))
                    {
                        index.values.insert((body.id(), view.text(name)), (0, node));
                    }
                    continue;
                }
                "type_parameter" => {
                    if let Some(name) = view
                        .children(node)?
                        .into_iter()
                        .find(|n| n.kind() == "type_identifier")
                        && let Some(owner) = node.parent().and_then(|p| p.parent())
                    {
                        index
                            .classes
                            .insert((owner.id(), view.text(name)), (0, node));
                    }
                    continue;
                }
                "class_declaration"
                | "record_declaration"
                | "enum_declaration"
                | "interface_declaration"
                | "annotation_type_declaration" => true,
                "variable_declarator"
                | "formal_parameter"
                | "resource"
                | "catch_formal_parameter"
                | "enhanced_for_statement" => false,
                _ => continue,
            };
            let Some(name) = node.child_by_field_name("name") else {
                continue;
            };
            if let Some((owner, local)) = java_declaration_scope(view, node)? {
                let names = if type_name {
                    &mut index.classes
                } else {
                    &mut index.values
                };
                let from = if local { name.start_byte() } else { 0 };
                names.insert((owner.id(), view.text(name)), (from, node));
            }
        }
        Ok(index)
    }

    fn lookup(
        view: &View<'a>,
        names: &Declarations<'a>,
        site: Node<'a>,
        name: &str,
        field: bool,
    ) -> Result<Option<Node<'a>>> {
        let mut cursor = site.parent();
        while let Some(parent) = cursor {
            view.charge()?;
            let class_body = matches!(parent.kind(), "class_body" | "enum_body" | "interface_body");
            if (!field || class_body)
                && let Some(&(from, declaration)) = names.get(&(parent.id(), name))
                && from <= site.start_byte()
            {
                return Ok(Some(declaration));
            }
            if field && class_body {
                break;
            }
            cursor = parent.parent();
        }
        Ok(None)
    }

    fn resolve(&self, view: &View<'a>, mut node: Node<'a>) -> Result<Type<'a>> {
        while matches!(node.kind(), "generic_type" | "annotated_type") {
            node = view
                .children(node)?
                .into_iter()
                .find(|n| !matches!(n.kind(), "annotation" | "marker_annotation"))
                .context("Missing Java base type")?;
        }
        if matches!(
            node.kind(),
            "scoped_type_identifier" | "scoped_identifier" | "field_access"
        ) {
            return Ok(Type::Named(dotted(view, node)?));
        }
        if !matches!(node.kind(), "type_identifier" | "identifier") {
            return Ok(Type::Unknown);
        }
        let name = view.text(node);
        if let Some(class) = Self::lookup(view, &self.classes, node, name, false)? {
            return Ok(Type::Local(class));
        }
        if let Some(import) = self.imports.get(name) {
            return Ok(Type::Named(import.clone()));
        }
        // Only the modeled JDK names have implicit or wildcard resolution.
        for package in [
            "java.lang",
            "java.io",
            "java.util",
            "java.util.concurrent",
            "java.sql",
            "java.net",
            "java.nio.file",
        ] {
            if package != "java.lang" && !self.wildcards.contains(package) {
                continue;
            }
            let qualified = format!("{package}.{name}");
            if matches!(qualified.as_str(), THREAD | THROWABLE)
                || standard_parent(&qualified).is_some()
            {
                return Ok(Type::Named(qualified));
            }
        }
        Ok(Type::Named(name.to_owned()))
    }

    fn subtype(&self, view: &View<'a>, mut actual: Type<'a>, expected: &Type<'a>) -> Result<bool> {
        let mut visited = BTreeSet::new();
        loop {
            view.charge()?;
            if actual == Type::Unknown {
                return Ok(false);
            }
            if actual == *expected {
                return Ok(true);
            }
            actual = match actual {
                Type::Local(class) => {
                    if !visited.insert(class.id()) {
                        return Ok(false);
                    }
                    // The first bound is the only possible class bound.
                    // Further intersection members must be interfaces.
                    let base = if class.kind() == "type_parameter" {
                        view.children(class)?
                            .into_iter()
                            .find(|n| n.kind() == "type_bound")
                    } else {
                        class.child_by_field_name("superclass")
                    };
                    let Some(base) = base else { return Ok(false) };
                    let base = view
                        .children(base)?
                        .into_iter()
                        .next()
                        .context("Missing Java superclass")?;
                    self.resolve(view, base)?
                }
                Type::Named(name) => match standard_parent(&name) {
                    Some(parent) => Type::Named(parent.into()),
                    None => return Ok(false),
                },
                Type::Unknown => return Ok(false),
            };
        }
    }

    fn current_thread(&self, view: &View<'a>, call: Node<'a>) -> Result<bool> {
        if !call
            .child_by_field_name("name")
            .is_some_and(|n| view.text(n) == "currentThread")
        {
            return Ok(false);
        }
        let Some(object) = call.child_by_field_name("object") else {
            return Ok(false);
        };
        let object = view.unparen(object)?;
        let mut root = object;
        while let Some(parent) = root.child_by_field_name("object") {
            view.charge()?;
            root = parent;
        }
        if Self::lookup(view, &self.values, root, view.text(root), false)?.is_some() {
            return Ok(false);
        }
        let args = call
            .child_by_field_name("arguments")
            .context("Missing Java call arguments")?;
        Ok(view.children(args)?.is_empty() && self.resolve(view, object)?.named(THREAD))
    }

    /// Resolve explicit declarations and non-recursive var initializers.
    fn expression(&self, view: &View<'a>, mut expr: Node<'a>) -> Result<Vec<Type<'a>>> {
        let mut visited = BTreeSet::new();
        loop {
            expr = view.unparen(expr)?;
            view.charge()?;
            let (name, field) = match expr.kind() {
                "identifier" => (expr, false),
                "field_access"
                    if expr
                        .child_by_field_name("object")
                        .is_some_and(|n| n.kind() == "this") =>
                {
                    (
                        expr.child_by_field_name("field")
                            .context("Missing Java field name")?,
                        true,
                    )
                }
                "null_literal" => {
                    return Ok(vec![Type::Named("java.lang.NullPointerException".into())]);
                }
                "object_creation_expression" | "cast_expression" => {
                    let node = expr
                        .child_by_field_name("type")
                        .context("Missing Java expression type")?;
                    return Ok(vec![self.resolve(view, node)?]);
                }
                "method_invocation" if self.current_thread(view, expr)? => {
                    return Ok(vec![Type::Named(THREAD.into())]);
                }
                "this" | "super" => return Ok(vec![self.enclosing_class(view, expr)?]),
                _ => break,
            };
            let Some(decl) = Self::lookup(view, &self.values, name, view.text(name), field)? else {
                break;
            };
            if !visited.insert(decl.id()) || decl.child_by_field_name("dimensions").is_some() {
                break;
            }
            if decl.kind() == "catch_formal_parameter" {
                return self.catch_types(view, decl);
            }
            let declared = match decl.kind() {
                "variable_declarator" => decl.parent().and_then(|p| p.child_by_field_name("type")),
                "instanceof_expression" => decl.child_by_field_name("right"),
                _ => decl.child_by_field_name("type"),
            };
            let Some(declared) = declared else { break };
            if view.text(declared) != "var" {
                return Ok(vec![self.resolve(view, declared)?]);
            }
            let Some(value) = decl.child_by_field_name("value") else {
                break;
            };
            expr = value;
        }
        Ok(vec![Type::Unknown])
    }

    fn enclosing_class(&self, view: &View<'a>, node: Node<'a>) -> Result<Type<'a>> {
        let owner = view.ancestor(node, &["class_body", "enum_body", "interface_body"])?;
        Ok(match owner.and_then(|body| body.parent()) {
            Some(class) if class.kind() == "class_declaration" => Type::Local(class),
            Some(new) if new.kind() == "object_creation_expression" => self.resolve(
                view,
                new.child_by_field_name("type")
                    .context("Missing anonymous Java class type")?,
            )?,
            _ => Type::Unknown,
        })
    }

    pub(crate) fn thread_receiver(&self, view: &View<'a>, call: Node<'a>) -> Result<bool> {
        let actual = if let Some(object) = call.child_by_field_name("object") {
            let object = view.unparen(object)?;
            // Keep the canonical standalone review fragment, with no declared
            // receiver. A declared value always wins, including a foreign type.
            if object.kind() == "identifier"
                && view.text(object) == "thread"
                && Self::lookup(view, &self.values, object, "thread", false)?.is_none()
                && view
                    .ancestor(object, &["class_body", "interface_body", "enum_body"])?
                    .is_none()
            {
                return Ok(true);
            }
            self.expression(view, object)?
                .into_iter()
                .next()
                .unwrap_or(Type::Unknown)
        } else {
            self.enclosing_class(view, call)?
        };
        self.subtype(view, actual, &Type::Named(THREAD.into()))
    }

    fn catch_types(&self, view: &View<'a>, parameter: Node<'a>) -> Result<Vec<Type<'a>>> {
        let union = view
            .children(parameter)?
            .into_iter()
            .find(|n| n.kind() == "catch_type")
            .context("Missing Java catch type")?;
        view.children(union)?
            .into_iter()
            .map(|ty| self.resolve(view, ty))
            .collect()
    }

    /// A same-class, non-virtual helper can make the constructed exception
    /// visible without guessing its type from an arbitrary method signature.
    /// Never follow a second call, an overload or a conditional factory body.
    fn thrown_factory(&self, view: &View<'a>, call: Node<'a>) -> Result<Option<Node<'a>>> {
        if call.kind() != "method_invocation"
            || call
                .child_by_field_name("object")
                .is_some_and(|o| o.kind() != "this")
            || call.child_by_field_name("type_arguments").is_some()
        {
            return Ok(None);
        }
        let Some(owner) = view.ancestor(
            call,
            &[
                "class_body",
                "enum_body",
                "interface_body",
                "annotation_type_body",
            ],
        )?
        else {
            return Ok(None);
        };
        let name = call
            .child_by_field_name("name")
            .context("Missing Java method name")?;
        let Some(&Some(method)) = self.methods.get(&(owner.id(), view.text(name))) else {
            return Ok(None);
        };
        let args = call
            .child_by_field_name("arguments")
            .context("Missing Java call arguments")?;
        let params = method
            .child_by_field_name("parameters")
            .context("Missing Java method parameters")?;
        if !view.children(args)?.is_empty()
            || !view.children(params)?.is_empty()
            || method.child_by_field_name("type_parameters").is_some()
        {
            return Ok(None);
        }
        let Some(modifiers) = view
            .children(method)?
            .into_iter()
            .find(|n| n.kind() == "modifiers")
        else {
            return Ok(None);
        };
        let mut fixed = false;
        for modifier in modifiers.children(&mut modifiers.walk()) {
            view.charge()?;
            fixed |= matches!(modifier.kind(), "static" | "private" | "final");
        }
        let Some(body) = method.child_by_field_name("body").filter(|_| fixed) else {
            return Ok(None);
        };
        let Some(result) = view.single_return(body)? else {
            return Ok(None);
        };
        if result.kind() != "object_creation_expression"
            || view
                .children(result)?
                .iter()
                .any(|n| n.kind() == "class_body")
        {
            return Ok(None);
        }
        let args = result
            .child_by_field_name("arguments")
            .context("Missing Java constructor arguments")?;
        Ok(view.children(args)?.is_empty().then_some(result))
    }

    /// A conditional throw can choose more than one exception type. Retain
    /// each branch until an inner handler has covered every alternative.
    fn thrown_types(&self, view: &View<'a>, expression: Node<'a>) -> Result<Vec<Type<'a>>> {
        let mut pending = vec![expression];
        let mut types = Vec::new();
        while let Some(candidate) = pending.pop() {
            view.charge()?;
            let node = view.unparen(candidate)?;
            if node.kind() == "ternary_expression" {
                for field in ["consequence", "alternative"] {
                    pending.push(
                        node.child_by_field_name(field)
                            .context("Missing Java conditional branch")?,
                    );
                }
            } else {
                let value = self.thrown_factory(view, node)?.unwrap_or(node);
                types.extend(self.expression(view, value)?);
            }
        }
        Ok(types)
    }

    pub(crate) fn caught_inside(
        &self,
        view: &View<'a>,
        statement: Node<'a>,
        boundary: Node<'a>,
    ) -> Result<bool> {
        let mut child = statement;
        let mut remaining = None;
        while let Some(parent) = child.parent() {
            view.charge()?;
            if parent == boundary {
                break;
            }
            // Neither a sibling handler nor the same try's finally is protected
            // by that try. A try enclosing this finally lies beyond boundary.
            if matches!(
                parent.kind(),
                "try_statement" | "try_with_resources_statement"
            ) && parent.child_by_field_name("body") == Some(child)
            {
                for handler in view
                    .children(parent)?
                    .into_iter()
                    .filter(|n| n.kind() == "catch_clause")
                {
                    let parameter = view
                        .children(handler)?
                        .into_iter()
                        .find(|n| n.kind() == "catch_formal_parameter")
                        .context("Missing Java catch parameter")?;
                    for expected in self.catch_types(view, parameter)? {
                        if expected.named(THROWABLE) {
                            return Ok(true);
                        }
                        if remaining.is_none() {
                            let expr = view
                                .children(statement)?
                                .into_iter()
                                .next()
                                .context("Missing thrown Java expression")?;
                            remaining = Some(self.thrown_types(view, expr)?);
                        }
                        let mut uncaught = Vec::new();
                        for actual in remaining.take().context("Missing thrown Java types")? {
                            if !self.subtype(view, actual.clone(), &expected)? {
                                uncaught.push(actual);
                            }
                        }
                        if uncaught.is_empty() {
                            return Ok(true);
                        }
                        remaining = Some(uncaught);
                    }
                }
            }
            child = parent;
        }
        Ok(false)
    }
}

fn dotted(view: &View<'_>, node: Node<'_>) -> Result<String> {
    let mut parts = Vec::new();
    let mut pending = vec![node];
    while let Some(part) = pending.pop() {
        view.charge()?;
        match part.kind() {
            "identifier" | "type_identifier" => parts.push(view.text(part)),
            "scoped_identifier" | "scoped_type_identifier" | "field_access" => {
                pending.extend(view.children(part)?.into_iter().rev());
            }
            "annotation" | "marker_annotation" => {}
            _ => return Ok(view.text(node).to_owned()),
        }
    }
    Ok(parts.join("."))
}

/// A deliberately small assignability table. Exact names, local inheritance
/// and a catch of Throwable also work for unmodeled exception types.
fn standard_parent(name: &str) -> Option<&'static str> {
    Some(match name {
        "java.lang.Exception" | "java.lang.Error" => THROWABLE,
        "java.lang.RuntimeException"
        | "java.lang.InterruptedException"
        | "java.lang.ReflectiveOperationException"
        | "java.lang.CloneNotSupportedException"
        | "java.io.IOException"
        | "java.sql.SQLException"
        | "java.util.concurrent.ExecutionException"
        | "java.util.concurrent.TimeoutException" => "java.lang.Exception",
        "java.lang.ClassNotFoundException"
        | "java.lang.IllegalAccessException"
        | "java.lang.NoSuchMethodException"
        | "java.lang.NoSuchFieldException"
        | "java.lang.InstantiationException" => "java.lang.ReflectiveOperationException",
        "java.lang.ArithmeticException"
        | "java.lang.ArrayStoreException"
        | "java.lang.ClassCastException"
        | "java.lang.IllegalArgumentException"
        | "java.lang.IllegalStateException"
        | "java.lang.IndexOutOfBoundsException"
        | "java.lang.NullPointerException"
        | "java.lang.SecurityException"
        | "java.lang.UnsupportedOperationException"
        | "java.util.NoSuchElementException"
        | "java.util.ConcurrentModificationException"
        | "java.util.concurrent.CompletionException"
        | "java.io.UncheckedIOException" => "java.lang.RuntimeException",
        "java.lang.NumberFormatException" | "java.lang.IllegalThreadStateException" => {
            "java.lang.IllegalArgumentException"
        }
        "java.util.concurrent.CancellationException" => "java.lang.IllegalStateException",
        "java.lang.ArrayIndexOutOfBoundsException"
        | "java.lang.StringIndexOutOfBoundsException" => "java.lang.IndexOutOfBoundsException",
        "java.lang.AssertionError"
        | "java.lang.LinkageError"
        | "java.lang.VirtualMachineError"
        | "java.lang.ThreadDeath" => "java.lang.Error",
        "java.lang.OutOfMemoryError" | "java.lang.StackOverflowError" => {
            "java.lang.VirtualMachineError"
        }
        "java.lang.NoClassDefFoundError" | "java.lang.ExceptionInInitializerError" => {
            "java.lang.LinkageError"
        }
        "java.io.FileNotFoundException"
        | "java.io.EOFException"
        | "java.io.InterruptedIOException"
        | "java.io.UnsupportedEncodingException"
        | "java.net.SocketException"
        | "java.net.UnknownHostException"
        | "java.nio.file.FileSystemException" => "java.io.IOException",
        "java.net.SocketTimeoutException" => "java.io.InterruptedIOException",
        "java.nio.file.NoSuchFileException" | "java.nio.file.AccessDeniedException" => {
            "java.nio.file.FileSystemException"
        }
        _ => return None,
    })
}
