//! Bind runner locations to declarations in the selected sources. These facts
//! are separate from ordinary method discovery and never synthesize tests.
pub(crate) use super::java_annotations::Kind as JavaKind;
use super::{
    TestSources,
    review::{self, View},
    text,
    typescript_registrations::{Source, TypeScript},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Form {
    Google(Macro),
    Java(JavaKind),
    Node {
        suite: bool,
        title: Option<String>,
        parent: Option<(usize, usize)>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Macro {
    Ordinary,
    Value,
    Typed,
    TypedPattern,
}

#[derive(Debug)]
pub(crate) struct Site {
    pub line: usize,
    pub column: usize,
    pub symbol: String,
    pub form: Form,
}

pub(crate) fn java(
    sources: &TestSources<'_>,
    path: &str,
    bytes: &[u8],
    deadline: Instant,
) -> Result<Vec<Site>> {
    let view = sources
        .parse(path, bytes, deadline)?
        .context("Expected a Java source")?;
    ensure!(
        view.tests.len() == view.java_methods.len(),
        "Incomplete Java method identities"
    );
    let mut sites = Vec::new();
    let mut remaining = 8usize * 1024 * 1024;
    for (test, &(_, kind)) in view.tests.iter().zip(&view.java_methods) {
        remaining = remaining
            .checked_sub(view.java_package.len() + test.symbol.len() + 1)
            .context("Java test identities exceed 8 MiB")?;
        let mut symbol = test.symbol.replace("::", "$");
        if !view.java_package.is_empty() {
            symbol = format!("{}.{symbol}", view.java_package);
        }
        sites.push(Site {
            line: test.range.start_line,
            column: 0,
            symbol,
            form: Form::Java(kind),
        });
    }
    Ok(sites)
}

pub(crate) fn google(path: &str, bytes: &[u8], deadline: Instant) -> Result<Vec<Site>> {
    let tree = review::parse(bytes, "cpp", path, deadline)?;
    let view = View::for_kinds(
        &tree,
        bytes,
        &BTreeSet::new(),
        deadline,
        0,
        &["function_definition"],
    )?;
    let mut sites = Vec::new();
    for &node in &view.nodes {
        let Some(decl) = node
            .child_by_field_name("declarator")
            .filter(|d| d.kind() == "function_declarator")
        else {
            continue;
        };
        let Some(name) = decl
            .child_by_field_name("declarator")
            .filter(|n| n.kind() == "identifier")
        else {
            continue;
        };
        let kind = match text(name, bytes) {
            "TEST" | "GTEST_TEST" | "TEST_F" => Macro::Ordinary,
            "TEST_P" => Macro::Value,
            "TYPED_TEST" => Macro::Typed,
            "TYPED_TEST_P" => Macro::TypedPattern,
            _ => continue,
        };
        if node.child_by_field_name("type").is_some() {
            continue;
        }
        let parameters = decl
            .child_by_field_name("parameters")
            .context("GoogleTest macro has no arguments")?;
        let mut cursor = parameters.walk();
        let mut args = parameters
            .named_children(&mut cursor)
            .filter(|n| !n.is_extra());
        let mut argument = || -> Result<&str> {
            let parameter = args.next().context("Missing GoogleTest macro argument")?;
            let ty = parameter
                .child_by_field_name("type")
                .filter(|ty| {
                    ty.kind() == "type_identifier" && parameter.byte_range() == ty.byte_range()
                })
                .context("GoogleTest requires direct suite and test identifiers")?;
            Ok(text(ty, bytes))
        };
        let symbol = format!("{}.{}", argument()?, argument()?);
        ensure!(args.next().is_none(), "Extra GoogleTest macro arguments");
        sites.push(Site {
            line: name.start_position().row + 1,
            column: 0,
            symbol,
            form: Form::Google(kind),
        });
    }
    Ok(sites)
}

pub(crate) fn node(path: &str, bytes: &[u8], deadline: Instant) -> Result<Vec<Site>> {
    let tree = review::parse(bytes, "typescript", path, deadline)?;
    let view = View::new(&tree, bytes, &BTreeSet::new(), deadline)?;
    let mut bindings = Vec::new();
    let mut imports = Vec::new();
    for &node in &view.nodes {
        if node.kind() == "import_statement" {
            imports.push(node);
        } else if node.kind() != "import_specifier"
            && let Some(pattern) =
                crate::source_analysis::typescript_bindings::ts_binding_pattern(node)
        {
            bindings.push((node, pattern));
        }
    }
    let Some(mut index) =
        TypeScript::new(Source::NodeInventory, &imports, &bindings, bytes, deadline)?
    else {
        return Ok(Vec::new());
    };
    let mut positions = BTreeMap::new();
    let mut sites = Vec::new();
    let mut offset = 0;
    let mut column = 1;
    // V8 columns are one-based UTF-16 code units. Walk only the gap from
    // the preceding site, even for a generated file containing one long line.
    for &call in view.nodes.iter().filter(|n| n.kind() == "call_expression") {
        view.charge()?;
        let Some(site) = index.node_site(call)? else {
            continue;
        };
        let end = site.anchor.start_byte();
        ensure!(end >= offset, "Overlapping Node registration positions");
        for ch in std::str::from_utf8(&bytes[offset..end])?.chars() {
            column = if ch == '\n' {
                1
            } else {
                column + ch.len_utf16()
            };
        }
        offset = end;
        let line = site.anchor.start_position().row + 1;
        positions.insert(call.id(), (line, column));
        let parent = site
            .parent
            .map(|p| {
                positions
                    .get(&p)
                    .copied()
                    .context("Missing Node test parent")
            })
            .transpose()?;
        let symbol = call
            .child_by_field_name("function")
            .context("Missing Node test function")?;
        sites.push(Site {
            line,
            column,
            symbol: text(symbol, bytes).into(),
            form: Form::Node {
                suite: site.suite,
                title: literal_title(&view, call)?,
                parent,
            },
        });
    }
    Ok(sites)
}

// Direct, unescaped titles must match the reporter. Escapes and computed
// names require runtime evidence and still use the exact declaration site.
fn literal_title<'a>(view: &View<'a>, call: tree_sitter::Node<'a>) -> Result<Option<String>> {
    let args = call
        .child_by_field_name("arguments")
        .context("Missing Node arguments")?;
    let Some(first) = args
        .named_children(&mut args.walk())
        .find(|n| !n.is_extra())
    else {
        return Ok(None);
    };
    let name = view.unparen(first)?;
    let raw = view.text(name);
    let title = match name.kind() {
        "string" => super::ts_literal(name, view.bytes),
        "template_string" if !raw.contains("${") => {
            raw.strip_prefix('`').and_then(|s| s.strip_suffix('`'))
        }
        _ => None,
    };
    Ok(title
        .filter(|s| !s.is_empty() && !s.contains('\\'))
        .map(str::to_owned))
}
