//! Collect declarations in source order, then bind them once all imports and
//! local annotation types are available, including forward references.
use super::*;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Candidates<'tree> {
    methods: Vec<Node<'tree>>,
    java_root: Option<Node<'tree>>,
    java_types: Vec<Node<'tree>>,
    ts_bindings: Vec<(Node<'tree>, Node<'tree>)>,
}

impl<'tree> Candidates<'tree> {
    pub(super) fn visit(&mut self, language: &str, node: Node<'tree>) {
        match (language, node.kind()) {
            ("java", "program") => self.java_root = Some(node),
            ("java", "annotation_type_declaration") => self.java_types.push(node),
            ("java", "method_declaration")
            | ("python", "function_definition")
            | ("go", "function_declaration")
            | ("rust", "function_item")
            | ("typescript", "call_expression") => self.methods.push(node),
            ("typescript", kind) if kind != "import_specifier" => {
                if let Some(pattern) =
                    crate::source_analysis::language_bindings::ts_binding_pattern(node)
                {
                    self.ts_bindings.push((node, pattern));
                }
            }
            _ => {}
        }
    }

    pub(super) fn extract(
        self,
        view: &mut Structure,
        path: &str,
        bytes: &[u8],
        imports: &[Node<'_>],
        deadline: Instant,
        java: Option<&java_annotations::Index>,
    ) -> Result<()> {
        if self.methods.is_empty() {
            return Ok(());
        }
        let framework = match view.language.as_str() {
            "java" => Framework::Java(java_annotations::Java::new(
                self.java_root.context("Missing Java compilation unit")?,
                imports,
                &self.java_types,
                bytes,
                deadline,
                java,
            )?),
            "python" => Framework::Python,
            "rust" => Framework::Rust,
            "go" if path.ends_with("_test.go") => Framework::Go(testing_imports(imports, bytes)),
            "typescript" => {
                let Some(index) = typescript_registrations::TypeScript::new(
                    typescript_registrations::Source::File(path),
                    imports,
                    &self.ts_bindings,
                    bytes,
                    deadline,
                )?
                else {
                    return Ok(());
                };
                Framework::TypeScript(index)
            }
            _ => return Ok(()),
        };
        if let Framework::Java(index) = &framework {
            view.java_package = index.package().into();
        }
        for node in self.methods {
            anyhow::ensure!(
                Instant::now() < deadline,
                "Syntax parsing exceeded its budget: {path}"
            );
            if let Some(test) = framework.extract(node, bytes, view, deadline)? {
                view.tests.push(test);
            }
        }
        Ok(())
    }
}

enum Framework<'a> {
    Java(java_annotations::Java<'a>),
    Python,
    Rust,
    Go(BTreeSet<&'a str>),
    TypeScript(typescript_registrations::TypeScript<'a>),
}

impl Framework<'_> {
    fn extract(
        &self,
        node: Node<'_>,
        bytes: &[u8],
        view: &mut Structure,
        deadline: Instant,
    ) -> Result<Option<Entity>> {
        let mut annotations = BTreeMap::new();
        let mut start = node;
        let mut title = None;
        let name = match self {
            Self::Java(index) => {
                let Some(kind) = index.classify(node, bytes, &mut annotations)? else {
                    return Ok(None);
                };
                view.java_methods.push((node.start_byte(), kind));
                node.child_by_field_name("name")
            }
            Self::Python => {
                if !node
                    .child_by_field_name("name")
                    .is_some_and(|name| text(name, bytes).starts_with("test"))
                {
                    return Ok(None);
                }
                let mut scope = node.parent();
                while let Some(parent) = scope {
                    if parent.kind() == "function_definition" {
                        return Ok(None);
                    }
                    scope = parent.parent();
                }
                if let Some(parent) = node.parent().filter(|p| p.kind() == "decorated_definition") {
                    start = parent;
                    let mut cursor = parent.walk();
                    for decorator in parent
                        .named_children(&mut cursor)
                        .filter(|n| n.kind() == "decorator")
                    {
                        let Some(expr) = first_child(decorator) else {
                            continue;
                        };
                        let function = expr.child_by_field_name("function").unwrap_or(expr);
                        let name = function
                            .child_by_field_name("attribute")
                            .unwrap_or(function);
                        annotations.insert(text(name, bytes).into(), text(expr, bytes).into());
                    }
                }
                node.child_by_field_name("name")
            }
            Self::Rust => {
                let mut previous = node.prev_named_sibling();
                while let Some(item) = previous {
                    if item.kind() == "attribute_item" {
                        start = item;
                        let attr = first_child(item).context("Missing Rust attribute")?;
                        let path = first_child(attr).context("Missing Rust attribute path")?;
                        let name = path.child_by_field_name("name").unwrap_or(path);
                        annotations.insert(text(name, bytes).into(), text(attr, bytes).into());
                    } else if !matches!(item.kind(), "line_comment" | "block_comment") {
                        break;
                    }
                    previous = item.prev_named_sibling();
                }
                if !["test", "rstest", "test_case"]
                    .iter()
                    .any(|key| annotations.contains_key(*key))
                {
                    return Ok(None);
                }
                node.child_by_field_name("name")
            }
            Self::Go(aliases) => go_test(node, bytes, aliases),
            Self::TypeScript(index) => {
                title = index.registration(node, bytes, &mut annotations)?;
                title
            }
        };
        let Some(name) = name else { return Ok(None) };
        let name = text(name, bytes);
        let name = if title.is_some() {
            &name[1..name.len() - 1]
        } else {
            name
        };
        let body = node.child_by_field_name("body").unwrap_or(node);
        let (body_digest, shape_digest) = digests(body, title, bytes, deadline)?;
        let owner = owner(node, bytes);
        let signature = if matches!(self, Self::Java(_)) {
            java_signature(node, bytes)
        } else {
            String::new()
        };
        let mut entity_range = range(node);
        entity_range.start_line = range(start).start_line;
        Ok(Some(Entity {
            symbol: format!("{owner}#{name}{signature}"),
            name: name.into(),
            range: entity_range,
            byte_range: start.start_byte()..node.end_byte(),
            annotations,
            body_digest,
            shape_digest,
        }))
    }
}

fn first_child(node: Node<'_>) -> Option<Node<'_>> {
    node.named_children(&mut node.walk())
        .find(|n| !n.is_extra())
}

fn testing_imports<'a>(imports: &[Node<'_>], bytes: &'a [u8]) -> BTreeSet<&'a str> {
    imports
        .iter()
        .filter_map(|node| {
            let path = node.child_by_field_name("path")?;
            if crate::source_analysis::language_bindings::go_string(text(path, bytes)).as_deref()
                != Some("testing")
            {
                return None;
            }
            let name = node
                .child_by_field_name("name")
                .map_or("testing", |name| text(name, bytes));
            (name != "_").then_some(name)
        })
        .collect()
}

fn go_test<'tree>(
    node: Node<'tree>,
    bytes: &[u8],
    aliases: &BTreeSet<&str>,
) -> Option<Node<'tree>> {
    let name = node.child_by_field_name("name")?;
    let suffix = text(name, bytes).strip_prefix("Test")?;
    if suffix.chars().next().is_some_and(char::is_lowercase)
        || node.child_by_field_name("result").is_some()
        || node.child_by_field_name("type_parameters").is_some()
    {
        return None;
    }
    let list = node.child_by_field_name("parameters")?;
    let mut cursor = list.walk();
    let mut params = list.named_children(&mut cursor).filter(|n| !n.is_extra());
    let param = params.next()?;
    if params.next().is_some()
        || param.kind() != "parameter_declaration"
        || param
            .children_by_field_name("name", &mut param.walk())
            .count()
            > 1
    {
        return None;
    }
    let pointer = param.child_by_field_name("type")?;
    if pointer.kind() != "pointer_type" {
        return None;
    }
    let ty = first_child(pointer)?;
    let (package, identifier) = match ty.kind() {
        "qualified_type" => (
            text(ty.child_by_field_name("package")?, bytes),
            ty.child_by_field_name("name")?,
        ),
        "type_identifier" => (".", ty),
        _ => return None,
    };
    (aliases.contains(package) && text(identifier, bytes) == "T").then_some(name)
}

// Traverse the body once without a per-node children allocation. A TypeScript
// title is the declaration's name, not part of its body identity.
fn digests(
    body: Node<'_>,
    title: Option<Node<'_>>,
    bytes: &[u8],
    deadline: Instant,
) -> Result<(String, String)> {
    let mut normalized = String::new();
    let mut shape = String::new();
    let mut cursor = body.walk();
    let mut visited = 0usize;
    loop {
        visited += 1;
        if visited.is_multiple_of(256) {
            anyhow::ensure!(
                Instant::now() < deadline,
                "Test body analysis exceeded its budget"
            );
        }
        let child = cursor.node();
        if !child.kind().contains("comment") && Some(child) != title {
            shape.push_str(child.kind());
            shape.push(';');
            if cursor.goto_first_child() {
                continue;
            }
            normalized.push_str(text(child, bytes));
            normalized.push('\0');
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Ok((
                    crate::snapshot::digest(normalized.as_bytes()),
                    crate::snapshot::digest(shape.as_bytes()),
                ));
            }
        }
    }
}

fn java_signature(node: Node<'_>, bytes: &[u8]) -> String {
    let Some(parameters) = node.child_by_field_name("parameters") else {
        return String::new();
    };
    let types: Vec<_> = parameters
        .named_children(&mut parameters.walk())
        .filter(|n| !n.is_extra())
        .map(|parameter| {
            let ty = parameter.child_by_field_name("type").unwrap_or(parameter);
            text(ty, bytes).split_whitespace().collect::<String>()
        })
        .collect();
    format!("({})", types.join(","))
}

fn owner(mut node: Node<'_>, bytes: &[u8]) -> String {
    let mut owners = Vec::new();
    while let Some(parent) = node.parent() {
        if [
            "class_declaration",
            "class_definition",
            "mod_item",
            "impl_item",
        ]
        .contains(&parent.kind())
            && let Some(name) = parent
                .child_by_field_name("name")
                .or_else(|| parent.child_by_field_name("type"))
        {
            owners.push(text(name, bytes));
        }
        node = parent;
    }
    owners.reverse();
    owners.join("::")
}
