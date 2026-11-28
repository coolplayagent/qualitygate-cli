//! Resolve explicit Rust imports against Cargo targets and reachable module declarations.
use super::graph_imports::{FileFacts, Resolution, Spec};
use crate::snapshot::Snapshot;
use anyhow::{Result, ensure};
use std::collections::{BTreeMap, BTreeSet};
use std::{rc::Rc, time::Instant};
use tree_sitter::Node;

#[derive(Debug, Default)]
pub(crate) struct FileData {
    modules: Vec<(String, Module)>,
    items: BTreeSet<String>,
    shadowed_std_names: BTreeSet<String>,
}

#[derive(Debug)]
enum Module {
    Inline,
    Conventional,
    Path(String),
    Unknown,
}

fn record_binding(facts: &mut FileFacts, name: &str) {
    if matches!(name, "std" | "core" | "alloc") {
        facts.rust.shadowed_std_names.insert(name.to_owned());
    }
}

fn text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    &source[node.byte_range()]
}

fn qualified(prefix: &str, name: &str) -> String {
    let name = name.strip_prefix("r#").unwrap_or(name);
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}::{name}")
    }
}

// Block-local definitions and associated items are outside the module index.
fn module_scope(node: Node<'_>, source: &str, facts: &mut FileFacts) -> Result<Option<String>> {
    let mut scope = Vec::new();
    let mut bytes = 0;
    let mut parent = node.parent();
    while let Some(ancestor) = parent {
        facts.charge()?;
        if ancestor.kind() == "mod_item" {
            let Some(name) = ancestor.child_by_field_name("name") else {
                return Ok(None);
            };
            let part = text(name, source).trim_start_matches("r#");
            bytes += part.len() + 2;
            ensure!(bytes <= 2048, "graph budget exceeded: Rust module path");
            if ancestor
                .parent()
                .is_some_and(|parent| parent.kind() == "block")
            {
                return Ok(None);
            }
            scope.push(part);
        }
        parent = ancestor.parent();
    }
    scope.reverse();
    Ok(Some(scope.join("::")))
}

fn module_file(node: Node<'_>, source: &str, facts: &mut FileFacts) -> Result<Module> {
    let inline = node.child_by_field_name("body").is_some();
    let mut previous = node.prev_named_sibling();
    let mut redirected = None;
    while let Some(sibling) = previous {
        facts.charge()?;
        previous = sibling.prev_named_sibling();
        if matches!(sibling.kind(), "line_comment" | "block_comment") {
            continue;
        }
        if sibling.kind() != "attribute_item" {
            break;
        }
        if let Some(attr) = sibling.named_child(0)
            && let Some(name) = attr.named_child(0)
        {
            match text(name, source) {
                "cfg_attr" => return Ok(Module::Unknown),
                "path" => {
                    if inline || redirected.is_some() {
                        return Ok(Module::Unknown);
                    }
                    redirected = attr.child_by_field_name("value").and_then(|value| {
                        text(value, source)
                            .strip_prefix('"')?
                            .strip_suffix('"')
                            .filter(|p| !p.is_empty() && !p.contains(['\\', '"']))
                            .map(str::to_owned)
                    });
                    if redirected.is_none() {
                        return Ok(Module::Unknown);
                    }
                }
                _ => {}
            }
        }
    }
    Ok(if inline {
        Module::Inline
    } else {
        redirected.map_or(Module::Conventional, Module::Path)
    })
}

pub(crate) fn collect(node: Node<'_>, source: &str, facts: &mut FileFacts) -> Result<()> {
    match node.kind() {
        "extern_crate_declaration" => {
            if let Some(alias) = node.child_by_field_name("alias") {
                record_binding(facts, text(alias, source));
            }
            let target = node
                .child_by_field_name("name")
                .map(|name| text(name, source));
            let spec = target.map_or(Spec::Unknown, |name| Spec::Rust(format!("|{name}")));
            facts.push(node, spec)
        }
        "use_declaration" => {
            let Some(arg) = node.child_by_field_name("argument") else {
                return facts.push(node, Spec::Unknown);
            };
            let Some(scope) = module_scope(node, source, facts)? else {
                return facts.push(node, Spec::Unknown);
            };
            expand(arg, source, &scope, facts)
        }
        "macro_invocation"
            if node
                .child_by_field_name("macro")
                .is_some_and(|name| text(name, source) == "include") =>
        {
            facts.push(node, Spec::Unknown)
        }
        "mod_item" | "function_item" | "const_item" | "type_item" | "struct_item" | "enum_item"
        | "trait_item" | "static_item" | "union_item" => {
            let direct = node.parent().is_some_and(|p| {
                p.kind() == "source_file"
                    || p.kind() == "declaration_list"
                        && p.parent().is_some_and(|p| p.kind() == "mod_item")
            });
            if direct
                && let Some(name) = node.child_by_field_name("name")
                && let Some(scope) = module_scope(node, source, facts)?
            {
                let name = text(name, source).trim_start_matches("r#");
                record_binding(facts, name);
                let logical = qualified(&scope, name);
                facts.retain_text(logical.len())?;
                if node.kind() == "mod_item" {
                    let location = module_file(node, source, facts)?;
                    if let Module::Path(path) = &location {
                        facts.retain_text(path.len())?;
                    }
                    facts.rust.modules.push((logical, location));
                } else {
                    facts.rust.items.insert(logical);
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn expand(first: Node<'_>, source: &str, scope: &str, facts: &mut FileFacts) -> Result<()> {
    let mut work = vec![(first, Rc::<str>::from(""))];
    while let Some((node, prefix)) = work.pop() {
        facts.charge()?;
        let path = |part: Node<'_>| -> Option<String> {
            let raw = text(part, source);
            if raw.len() > 2048
                || !raw
                    .chars()
                    .all(|c| c.is_alphanumeric() || "_:#".contains(c))
            {
                return None;
            }
            Some(qualified(&prefix, raw))
        };
        let leaf = match node.kind() {
            "use_list" => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    facts.charge()?;
                    if !matches!(child.kind(), "line_comment" | "block_comment") {
                        work.push((child, prefix.clone()));
                    }
                }
                continue;
            }
            "scoped_use_list" => {
                if let (Some(next), Some(list)) = (
                    node.child_by_field_name("path").and_then(path),
                    node.child_by_field_name("list"),
                ) && next.len() <= 2048
                {
                    work.push((list, Rc::from(next)));
                    continue;
                }
                None
            }
            "use_as_clause" => {
                if let Some(alias) = node.child_by_field_name("alias") {
                    record_binding(facts, text(alias, source));
                }
                if let Some(target) = node.child_by_field_name("path") {
                    work.push((target, prefix));
                    continue;
                }
                None
            }
            "use_wildcard" => match node.named_child(0) {
                Some(child) => path(child),
                None => (!prefix.is_empty()).then(|| prefix.to_string()),
            },
            "self" if !prefix.is_empty() => Some(prefix.to_string()),
            "identifier" | "self" | "super" | "crate" | "scoped_identifier" => path(node),
            _ => None,
        };
        if let Some(name) = leaf.as_deref().and_then(|path| path.rsplit("::").next()) {
            record_binding(facts, name);
        }
        let spec = leaf.map_or(Spec::Unknown, |target| {
            Spec::Rust(format!("{scope}|{target}"))
        });
        facts.push(node, spec)?;
    }
    Ok(())
}

fn directory(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

// Paths remain lexical throughout. No working-tree files are consulted.
fn join(dir: &str, path: &str) -> Option<String> {
    if path.starts_with('/') || path.contains(['\\', ':']) {
        return None;
    }
    let mut parts: Vec<_> = dir.split('/').filter(|part| !part.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

#[derive(Default)]
struct CrateIndex<'a> {
    // None marks a conflicting declaration or unsupported module form.
    targets: BTreeMap<String, Option<&'a str>>,
    shadowed_std_names: BTreeSet<String>,
}

pub(crate) struct Index<'a> {
    crates: Vec<CrateIndex<'a>>,
    origins: BTreeMap<&'a str, Option<(usize, String)>>,
}

fn record<'a>(
    targets: &mut BTreeMap<String, Option<&'a str>>,
    name: String,
    path: Option<&'a str>,
) {
    targets
        .entry(name)
        .and_modify(|known| {
            if *known != path {
                *known = None;
            }
        })
        .or_insert(path);
}

fn cargo_targets<'a>(
    snapshot: &Snapshot,
    manifest: &str,
    files: &BTreeMap<&'a str, FileFacts>,
) -> Result<(BTreeSet<&'a str>, BTreeSet<String>)> {
    let bytes = &snapshot.files[manifest].bytes;
    ensure!(
        bytes.len() <= 1024 * 1024,
        "graph budget exceeded: Cargo manifest"
    );
    let doc: toml::Table = toml::from_str(std::str::from_utf8(bytes)?)?;
    if !doc.contains_key("package") {
        return Ok(Default::default());
    }
    let dir = directory(manifest);
    let root_path = |path: &str| {
        join(dir, path).and_then(|p| files.get_key_value(p.as_str()).map(|(&name, _)| name))
    };
    let mut roots = BTreeSet::new();
    if (doc.contains_key("lib")
        || doc["package"].get("autolib").and_then(toml::Value::as_bool) != Some(false))
        && let Some(path) = root_path(
            doc.get("lib")
                .and_then(|lib| lib.get("path"))
                .and_then(toml::Value::as_str)
                .unwrap_or("src/lib.rs"),
        )
    {
        roots.insert(path);
    }
    if doc
        .get("package")
        .and_then(|p| p.get("autobins"))
        .and_then(toml::Value::as_bool)
        != Some(false)
        && let Some(p) = root_path("src/main.rs")
    {
        roots.insert(p);
    }
    for bin in doc
        .get("bin")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(p) = bin
            .get("path")
            .and_then(toml::Value::as_str)
            .and_then(root_path)
        {
            roots.insert(p);
        }
    }
    // Cargo places dependency aliases in the extern prelude. Even conditional,
    // optional and inherited aliases can shadow the toolchain crate name.
    let mut aliases = BTreeSet::new();
    let target_tables = doc
        .get("target")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(|table| table.values().filter_map(toml::Value::as_table));
    for table in std::iter::once(&doc).chain(target_tables) {
        for section in [
            "dependencies",
            "dev-dependencies",
            "build-dependencies",
            "dev_dependencies",
            "build_dependencies",
        ] {
            if let Some(deps) = table.get(section).and_then(toml::Value::as_table) {
                aliases.extend(
                    ["std", "core", "alloc"]
                        .into_iter()
                        .filter(|name| deps.contains_key(*name))
                        .map(str::to_owned),
                );
            }
        }
    }
    Ok((roots, aliases))
}

fn child_file<'a>(
    snapshot: &Snapshot,
    files: &BTreeMap<&'a str, FileFacts>,
    file: &str,
    module_dir: &str,
    name: &str,
    kind: &Module,
) -> Option<&'a str> {
    let (inline, short) = name.rsplit_once("::").unwrap_or(("", name));
    let dir = join(module_dir, &inline.replace("::", "/"))?;
    let path = match kind {
        Module::Conventional => {
            let flat = join(&dir, &format!("{short}.rs"))?;
            let sub = join(&dir, &format!("{short}/mod.rs"))?;
            match (
                snapshot.files.contains_key(&flat),
                snapshot.files.contains_key(&sub),
            ) {
                (true, false) => flat,
                (false, true) => sub,
                _ => return None,
            }
        }
        Module::Path(custom) => join(
            if inline.is_empty() {
                directory(file)
            } else {
                &dir
            },
            custom,
        )?,
        _ => return None,
    };
    files.get_key_value(path.as_str()).map(|(&path, _)| path)
}

impl<'a> Index<'a> {
    pub(crate) fn build(
        snapshot: &'a Snapshot,
        files: &BTreeMap<&'a str, FileFacts>,
        deadline: Instant,
    ) -> Result<Self> {
        let mut index = Self {
            crates: Vec::new(),
            origins: BTreeMap::new(),
        };
        let mut manifests = BTreeSet::new();
        for &path in files.keys().filter(|p| p.ends_with(".rs")) {
            let mut dir = directory(path);
            loop {
                ensure!(
                    Instant::now() < deadline,
                    "graph budget exceeded: Rust module index"
                );
                let candidate = if dir.is_empty() {
                    "Cargo.toml".into()
                } else {
                    format!("{dir}/Cargo.toml")
                };
                if let Some((manifest, _)) = snapshot.files.get_key_value(&candidate) {
                    manifests.insert(manifest.as_str());
                    break;
                }
                if dir.is_empty() {
                    break;
                }
                dir = directory(dir);
            }
        }
        let mut index_bytes = 0usize;
        for manifest in manifests {
            let (roots, aliases) = cargo_targets(snapshot, manifest, files)?;
            for root in roots {
                let mut krate = CrateIndex {
                    shadowed_std_names: aliases.clone(),
                    ..Default::default()
                };
                let mut work = vec![(root, String::new(), directory(root).to_owned())];
                let mut visited = BTreeSet::new();
                record(&mut krate.targets, String::new(), Some(root));
                while let Some((file, logical, module_dir)) = work.pop() {
                    ensure!(
                        Instant::now() < deadline && logical.len() <= 2048,
                        "graph budget exceeded: Rust module index"
                    );
                    let origin = (index.crates.len(), logical.clone());
                    index
                        .origins
                        .entry(file)
                        .and_modify(|entry| {
                            if entry.as_ref() != Some(&origin) {
                                *entry = None;
                            }
                        })
                        .or_insert(Some(origin));
                    if !visited.insert(file) {
                        continue;
                    }
                    let data = &files[file].rust;
                    krate
                        .shadowed_std_names
                        .extend(data.shadowed_std_names.iter().cloned());
                    for (name, kind) in &data.modules {
                        index_bytes += logical.len() + name.len() + 64;
                        ensure!(
                            index_bytes <= 32 * 1024 * 1024 && Instant::now() < deadline,
                            "graph budget exceeded: Rust module declarations"
                        );
                        let key = qualified(&logical, name);
                        if matches!(kind, Module::Inline) {
                            record(&mut krate.targets, key, Some(file));
                            continue;
                        }
                        let target = child_file(snapshot, files, file, &module_dir, name, kind);
                        record(&mut krate.targets, key.clone(), target);
                        if let Some(child) = target {
                            let child_dir =
                                if child.ends_with("/mod.rs") || matches!(kind, Module::Path(_)) {
                                    directory(child).to_owned()
                                } else {
                                    child.trim_end_matches(".rs").to_owned()
                                };
                            work.push((child, key, child_dir));
                        }
                    }
                    for item in &data.items {
                        index_bytes += logical.len() + item.len() + 64;
                        ensure!(
                            index_bytes <= 32 * 1024 * 1024 && Instant::now() < deadline,
                            "graph budget exceeded: Rust module declarations"
                        );
                        record(&mut krate.targets, qualified(&logical, item), Some(file));
                    }
                }
                index.crates.push(krate);
            }
        }
        Ok(index)
    }

    pub(crate) fn resolve(&self, file: &str, spec: &str) -> Resolution<'a> {
        let Some((scope, target)) = spec.split_once('|') else {
            return Resolution::Unresolved;
        };
        let mut segments = target.split("::").peekable();
        let first = segments.next().unwrap_or("");
        let Some(Some((idx, origin))) = self.origins.get(file) else {
            return Resolution::Unresolved;
        };
        let krate = &self.crates[*idx];
        let mut path = match first {
            "crate" => vec![],
            "self" | "super" => {
                let mut parts: Vec<_> = origin
                    .split("::")
                    .chain(scope.split("::"))
                    .filter(|s| !s.is_empty())
                    .collect();
                if first == "super" && parts.pop().is_none() {
                    return Resolution::Unresolved;
                }
                while segments.peek() == Some(&"super") {
                    segments.next();
                    if parts.pop().is_none() {
                        return Resolution::Unresolved;
                    }
                }
                parts
            }
            "std" | "core" | "alloc" if !krate.shadowed_std_names.contains(first) => {
                return Resolution::External;
            }
            _ => return Resolution::Unresolved,
        };
        path.extend(segments.map(|s| s.trim_start_matches("r#")));
        let mut name = String::new();
        for segment in path {
            name = qualified(&name, segment);
            if !matches!(krate.targets.get(&name), Some(Some(_))) {
                return Resolution::Unresolved;
            }
        }
        krate
            .targets
            .get(&name)
            .and_then(|p| *p)
            .map_or(Resolution::Unresolved, Resolution::Internal)
    }
}

#[cfg(test)]
#[path = "graph_rust_tests.rs"]
mod tests;
