//! Bounded syntax observations for the architecture graph. The cached Import
//! contract retains statements, while this consumer needs targets and declarations.
use super::{graph_resolution::Index, graph_rust};
use crate::{domain::Range, snapshot::Snapshot};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    ops::ControlFlow,
    time::{Duration, Instant},
};
use tree_sitter::{Language, Node, ParseOptions, Parser};

const MAX_FILES: usize = 10_000;
const MAX_IMPORTS: usize = 100_000;
const MAX_TEXT: usize = 2048;
const MAX_RETAINED_TEXT: usize = 16 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Resolution<'a> {
    Internal(&'a str),
    /// Go imports a whole directory package. All members must have one owner.
    Package(&'a [&'a str]),
    External,
    Unresolved,
}

pub(crate) struct ImportEvent<'a> {
    pub source: &'a str,
    pub range: Range,
    pub target: Resolution<'a>,
}

pub(crate) enum Spec {
    Java(String),
    Go(String),
    Js(String),
    Require(String),
    Python {
        module: String,
        member: Option<String>,
    },
    Rust(String),
    Unknown,
}

pub(crate) struct FileFacts {
    imports: Vec<(Range, Spec)>,
    pub(crate) rust: graph_rust::FileData,
    pub(crate) java_package: String,
    pub(crate) java_types: Vec<String>,
    pub(crate) require_shadowed: bool,
    limit: usize,
    text_limit: usize,
    text_bytes: usize,
    work: usize,
    deadline: Instant,
}

impl FileFacts {
    fn new(limit: usize, text_limit: usize, deadline: Instant) -> Self {
        Self {
            imports: Vec::new(),
            rust: Default::default(),
            java_package: String::new(),
            java_types: Vec::new(),
            require_shadowed: false,
            limit,
            text_limit,
            text_bytes: 0,
            work: 0,
            deadline,
        }
    }

    pub(crate) fn charge(&mut self) -> Result<()> {
        self.work += 1;
        ensure!(
            Instant::now() < self.deadline,
            "graph budget exceeded: syntax deadline"
        );
        ensure!(
            self.work <= super::syntax::review::MAX_WORK,
            "graph budget exceeded: syntax work"
        );
        Ok(())
    }

    pub(crate) fn retain_text(&mut self, bytes: usize) -> Result<()> {
        self.text_bytes = self.text_bytes.saturating_add(bytes);
        ensure!(
            self.text_bytes <= self.text_limit,
            "graph budget exceeded: retained fact text"
        );
        Ok(())
    }

    pub(crate) fn push(&mut self, node: Node<'_>, spec: Spec) -> Result<()> {
        self.charge()?;
        ensure!(
            self.imports.len() < self.limit,
            "graph budget exceeded: import observations"
        );
        let bytes = match &spec {
            Spec::Java(s) | Spec::Go(s) | Spec::Js(s) | Spec::Require(s) | Spec::Rust(s) => s.len(),
            Spec::Python { module, member } => {
                module.len() + member.as_ref().map_or(0, String::len)
            }
            Spec::Unknown => 0,
        };
        let spec = if bytes > MAX_TEXT {
            Spec::Unknown
        } else {
            self.retain_text(bytes)?;
            spec
        };
        self.imports.push((
            Range {
                start_line: node.start_position().row + 1,
                end_line: node.end_position().row + 1,
            },
            spec,
        ));
        Ok(())
    }
}

pub(crate) fn scan(
    snapshot: &Snapshot,
    in_scope: impl Fn(&str) -> bool,
    deadline: Instant,
    mut on_file: impl FnMut(&str) -> Result<()>,
    mut on_import: impl FnMut(ImportEvent<'_>) -> Result<()>,
) -> Result<()> {
    let mut files = BTreeMap::new();
    let mut observations = 0;
    let mut retained_text = 0;
    for (path, file) in &snapshot.files {
        ensure!(
            Instant::now() < deadline,
            "graph budget exceeded: graph deadline"
        );
        if !in_scope(path) {
            continue;
        }
        let language = super::syntax::language(path);
        let Some(language @ ("java" | "go" | "typescript" | "python" | "rust")) = language else {
            // Source globs often include project manifests and documentation.
            // Unknown in-scope files are explicit gaps (including new languages).
            if !auxiliary(path)
                || crate::domain::language::for_text_source(path, &file.bytes).is_some()
            {
                anyhow::bail!("Unsupported dependency graph language: {path}");
            }
            continue;
        };
        on_file(path)?;
        ensure!(
            files.len() < MAX_FILES,
            "graph budget exceeded: source files"
        );
        let mut facts = FileFacts::new(
            MAX_IMPORTS - observations,
            MAX_RETAINED_TEXT - retained_text,
            deadline.min(Instant::now() + Duration::from_secs(2)),
        );
        parse(path, language, &file.bytes, &mut facts)?;
        observations += facts.imports.len();
        retained_text += facts.text_bytes;
        files.insert(path.as_str(), facts);
    }
    let index = Index::build(snapshot, &files, deadline)?;
    for (&path, facts) in &files {
        for (range, spec) in &facts.imports {
            ensure!(
                Instant::now() < deadline,
                "graph budget exceeded: graph deadline"
            );
            on_import(ImportEvent {
                source: path,
                range: range.clone(),
                target: index.resolve(path, facts, spec),
            })?;
        }
    }
    ensure!(
        Instant::now() < deadline,
        "graph budget exceeded: graph deadline"
    );
    Ok(())
}

fn auxiliary(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    matches!(
        name,
        "go.mod" | "go.sum" | "go.work" | "go.work.sum" | "README" | "LICENSE" | "NOTICE"
    ) || name.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext,
            "md" | "rst" | "txt" | "json" | "yaml" | "yml" | "toml" | "xml" | "lock"
        )
    })
}

fn parse(path: &str, lang: &str, bytes: &[u8], facts: &mut FileFacts) -> Result<()> {
    ensure!(
        bytes.len() <= super::syntax::review::MAX_BYTES,
        "graph budget exceeded: source size: {path}"
    );
    let source =
        std::str::from_utf8(bytes).with_context(|| format!("Source is not UTF-8: {path}"))?;
    let grammar: Language = match lang {
        "java" => tree_sitter_java::LANGUAGE.into(),
        "go" => tree_sitter_go::LANGUAGE.into(),
        "rust" => tree_sitter_rust::LANGUAGE.into(),
        "python" => tree_sitter_python::LANGUAGE.into(),
        "typescript" if path.ends_with(".jsx") || path.ends_with(".tsx") => {
            tree_sitter_typescript::LANGUAGE_TSX.into()
        }
        "typescript" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        _ => unreachable!(),
    };
    let mut parser = Parser::new();
    parser.set_language(&grammar)?;
    let mut progress = |_: &tree_sitter::ParseState| {
        if Instant::now() >= facts.deadline {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let tree = parser
        .parse_with_options(
            &mut |offset, _| &bytes[offset..],
            None,
            Some(ParseOptions::new().progress_callback(&mut progress)),
        )
        .context("graph budget exceeded: syntax deadline")?;
    ensure!(
        !tree.root_node().has_error(),
        "Source syntax could not be parsed completely: {path}"
    );
    let mut cursor = tree.walk();
    loop {
        facts.charge()?;
        let node = cursor.node();
        if node.is_named() {
            match lang {
                "rust" => graph_rust::collect(node, source, facts)?,
                "typescript" => javascript(node, source, facts)?,
                "python" => python(node, source, facts)?,
                "java" => java(node, source, facts)?,
                "go" if node.kind() == "import_spec" => {
                    let spec = node
                        .child_by_field_name("path")
                        .and_then(|p| literal(p, source))
                        .map_or(Spec::Unknown, Spec::Go);
                    facts.push(node, spec)?;
                }
                _ => (),
            }
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Ok(());
            }
        }
    }
}

fn text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    &source[node.byte_range()]
}

fn literal(node: Node<'_>, source: &str) -> Option<String> {
    let raw = text(node, source);
    if raw.len() < 3 || raw.len() > MAX_TEXT {
        return None;
    }
    let delimiter = raw.as_bytes()[0];
    if !matches!(delimiter, b'"' | b'\'' | b'`') || raw.as_bytes().last() != Some(&delimiter) {
        return None;
    }
    let value = &raw[1..raw.len() - 1];
    (!value.contains(['\\', '\n', '\r']) && !value.contains("${")).then(|| value.to_owned())
}

fn unparenthesized<'t>(mut node: Node<'t>, facts: &mut FileFacts) -> Result<Node<'t>> {
    while node.kind() == "parenthesized_expression" {
        facts.charge()?;
        let mut cursor = node.walk();
        let Some(inner) = node.named_children(&mut cursor).find(|n| !n.is_extra()) else {
            break;
        };
        node = inner;
    }
    Ok(node)
}

fn direct_call(mut node: Node<'_>, facts: &mut FileFacts) -> Result<bool> {
    while let Some(parent) = node.parent() {
        facts.charge()?;
        if parent.kind() != "parenthesized_expression" {
            return Ok(parent.kind() == "call_expression"
                && parent.child_by_field_name("function") == Some(node));
        }
        node = parent;
    }
    Ok(false)
}

fn javascript(node: Node<'_>, src: &str, facts: &mut FileFacts) -> Result<()> {
    match node.kind() {
        "import_statement" | "export_statement" => {
            let mut cursor = node.walk();
            let source = node.child_by_field_name("source").or_else(|| {
                node.named_children(&mut cursor)
                    .find(|n| n.kind() == "import_require_clause")
                    .and_then(|n| n.child_by_field_name("source"))
            });
            if let Some(value) = source {
                facts.push(node, literal(value, src).map_or(Spec::Unknown, Spec::Js))?;
            }
        }
        "call_expression" => {
            let Some(function) = node.child_by_field_name("function") else {
                return Ok(());
            };
            let function = unparenthesized(function, facts)?;
            let name = text(function, src);
            if matches!(name, "import" | "require") {
                let value = node
                    .child_by_field_name("arguments")
                    .and_then(|args| {
                        let mut cursor = args.walk();
                        let mut children =
                            args.named_children(&mut cursor).filter(|n| !n.is_extra());
                        let value = children.next()?;
                        children.next().is_none().then_some(value)
                    })
                    .map(|n| unparenthesized(n, facts))
                    .transpose()?
                    .filter(|n| matches!(n.kind(), "string" | "template_string"))
                    .and_then(|n| literal(n, src));
                facts.push(
                    node,
                    match value {
                        Some(v) if name == "require" => Spec::Require(v),
                        Some(v) => Spec::Js(v),
                        None => Spec::Unknown,
                    },
                )?;
            }
        }
        "identifier" | "shorthand_property_identifier_pattern"
            if text(node, src) == "require" && !direct_call(node, facts)? =>
        {
            facts.require_shadowed = true;
        }
        _ => (),
    }
    Ok(())
}

fn simple_name<'s>(node: Node<'_>, src: &'s str) -> Option<&'s str> {
    let value = text(node, src);
    (value.len() <= MAX_TEXT
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.')))
    .then_some(value)
}

fn java(node: Node<'_>, src: &str, facts: &mut FileFacts) -> Result<()> {
    match node.kind() {
        "package_declaration" | "import_declaration" => {
            let mut cursor = node.walk();
            let name = node
                .named_children(&mut cursor)
                .find(|n| matches!(n.kind(), "identifier" | "scoped_identifier"))
                .and_then(|n| simple_name(n, src));
            if node.kind() == "package_declaration" {
                let package = name.unwrap_or("!unresolved");
                facts.retain_text(package.len())?;
                facts.java_package = package.to_owned();
            } else {
                let wildcard = node
                    .named_children(&mut cursor)
                    .any(|n| n.kind() == "asterisk");
                let is_static = node.children(&mut cursor).any(|n| n.kind() == "static");
                let target = if is_static && !wildcard {
                    name.and_then(|n| n.rsplit_once('.').map(|(owner, _)| owner))
                } else {
                    name
                };
                facts.push(
                    node,
                    target.map_or(Spec::Unknown, |s| Spec::Java(s.to_owned())),
                )?;
            }
        }
        "class_declaration"
        | "enum_declaration"
        | "interface_declaration"
        | "annotation_type_declaration"
        | "record_declaration" => {
            // Qualify nested member types through their actual declaring types.
            // Local/anonymous classes do not provide names importable across files.
            let mut parts = Vec::new();
            let mut current = node;
            loop {
                facts.charge()?;
                let Some(name) = current
                    .child_by_field_name("name")
                    .and_then(|n| simple_name(n, src))
                else {
                    return Ok(());
                };
                if parts.len() >= 32 {
                    return Ok(());
                }
                parts.push(name);
                let Some(body) = current.parent() else {
                    return Ok(());
                };
                if body.kind() == "program" {
                    break;
                }
                if !matches!(
                    body.kind(),
                    "class_body"
                        | "interface_body"
                        | "enum_body_declarations"
                        | "annotation_type_body"
                ) {
                    return Ok(());
                }
                let Some(owner) = body.parent() else {
                    return Ok(());
                };
                current = if owner.kind() == "enum_body" {
                    let Some(declaration) = owner.parent() else {
                        return Ok(());
                    };
                    declaration
                } else {
                    owner
                };
            }
            parts.reverse();
            let name = parts.join(".");
            facts.retain_text(name.len() * 2 + facts.java_package.len() + 128)?;
            facts.java_types.push(name);
        }
        _ => (),
    }
    Ok(())
}

fn python_name<'s>(node: Node<'_>, src: &'s str) -> Option<&'s str> {
    let value = node.child_by_field_name("name").unwrap_or(node);
    simple_name(value, src)
}

fn python(node: Node<'_>, src: &str, facts: &mut FileFacts) -> Result<()> {
    match node.kind() {
        "import_statement" | "import_from_statement" => {
            let from = node.kind() == "import_from_statement";
            let module = node
                .child_by_field_name("module_name")
                .and_then(|n| simple_name(n, src));
            let mut cursor = node.walk();
            let mut count = 0;
            for item in node.children_by_field_name("name", &mut cursor) {
                count += 1;
                let name = python_name(item, src);
                let spec = match (from, module, name) {
                    (true, Some(m), Some(n)) => Spec::Python {
                        module: m.into(),
                        member: Some(n.into()),
                    },
                    (false, _, Some(n)) => Spec::Python {
                        module: n.into(),
                        member: None,
                    },
                    _ => Spec::Unknown,
                };
                facts.push(node, spec)?;
            }
            if count == 0 {
                let spec = module.map_or(Spec::Unknown, |m| Spec::Python {
                    module: m.into(),
                    member: Some("*".into()),
                });
                facts.push(node, spec)?;
            }
        }
        "future_import_statement" => facts.push(
            node,
            Spec::Python {
                module: "__future__".to_owned(),
                member: None,
            },
        )?,
        "call" => {
            if let Some(f) = node.child_by_field_name("function") {
                let called = f.child_by_field_name("attribute").unwrap_or(f);
                if matches!(text(called, src), "__import__" | "import_module") {
                    facts.push(node, Spec::Unknown)?;
                }
            }
        }
        _ => (),
    }
    Ok(())
}

#[cfg(test)]
#[path = "graph_imports_tests.rs"]
pub(crate) mod tests;
