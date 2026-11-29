//! Resolve bounded import observations against repository-relative snapshot paths.
use super::{
    graph_imports::{FileFacts, Resolution, Spec},
    graph_rust,
};
use crate::snapshot::Snapshot;
use anyhow::{Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

struct GoModule<'a> {
    name: &'a str,
    nested: BTreeSet<&'a str>,
}

pub(crate) struct Index<'a> {
    snapshot: &'a Snapshot,
    java: BTreeMap<String, Option<&'a str>>,
    go_modules: BTreeMap<&'a str, Option<GoModule<'a>>>,
    go_packages: BTreeMap<&'a str, Vec<&'a str>>,
    rust: graph_rust::Index<'a>,
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn join(dir: &str, child: &str) -> String {
    if dir.is_empty() {
        child.to_owned()
    } else {
        format!("{dir}/{child}")
    }
}

fn normalize(dir: &str, relative: &str) -> Option<String> {
    if relative.contains(['\\', '\0', '#', '?', '%']) || relative.starts_with('/') {
        return None;
    }
    let mut pieces: Vec<_> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for part in relative.split('/') {
        match part {
            "." | "" => (),
            ".." => {
                pieces.pop()?;
            }
            other => pieces.push(other),
        }
    }
    Some(pieces.join("/"))
}

impl<'a> Index<'a> {
    pub(crate) fn build(
        snapshot: &'a Snapshot,
        files: &BTreeMap<&'a str, FileFacts>,
        deadline: Instant,
    ) -> Result<Self> {
        let mut java = BTreeMap::new();
        for (&path, facts) in files {
            ensure!(
                Instant::now() < deadline,
                "graph budget exceeded: graph deadline"
            );
            for name in &facts.java_types {
                let qualified = if facts.java_package.is_empty() {
                    name.clone()
                } else {
                    format!("{}.{}", facts.java_package, name)
                };
                // Duplicate binary names (different source roots/modules) cannot identify an owner.
                java.entry(qualified)
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(path));
            }
        }
        let mut go_packages = BTreeMap::<_, Vec<_>>::new();
        let mut go_modules = BTreeMap::new();
        let mut manifest_roots = BTreeSet::new();
        let mut source_dirs = BTreeSet::new();
        for path in files.keys().filter(|p| p.ends_with(".go")) {
            let mut dir = parent(path);
            if !source_dirs.insert(dir) {
                continue;
            }
            loop {
                ensure!(
                    Instant::now() < deadline,
                    "graph budget exceeded: graph deadline"
                );
                if snapshot.files.contains_key(&join(dir, "go.mod")) {
                    manifest_roots.insert(dir);
                    break;
                }
                if dir.is_empty() {
                    break;
                }
                dir = parent(dir);
            }
        }
        if !source_dirs.is_empty() {
            for (path, file) in &snapshot.files {
                ensure!(
                    Instant::now() < deadline,
                    "graph budget exceeded: graph deadline"
                );
                let name = path.rsplit('/').next().unwrap_or(path);
                if name == "go.mod" {
                    // An unrelated module is a boundary. Its contents cannot
                    // affect resolution inside the module owning an input file.
                    if !manifest_roots.contains(parent(path)) {
                        go_modules.insert(parent(path), None);
                        continue;
                    }
                    ensure!(
                        file.bytes.len() <= 1024 * 1024,
                        "graph budget exceeded: Go manifest size"
                    );
                    let module = std::str::from_utf8(&file.bytes).ok().and_then(go_manifest);
                    go_modules.insert(parent(path), module);
                } else if name.ends_with(".go")
                    && !name.ends_with("_test.go")
                    && !name.starts_with(['.', '_'])
                {
                    go_packages
                        .entry(parent(path))
                        .or_default()
                        .push(path.as_str());
                }
            }
        }
        Ok(Self {
            snapshot,
            java,
            go_modules,
            go_packages,
            rust: graph_rust::Index::build(snapshot, files, deadline)?,
        })
    }

    pub(crate) fn resolve(&self, path: &str, facts: &FileFacts, spec: &Spec) -> Resolution<'_> {
        match spec {
            Spec::Java(name) => self.java(name),
            Spec::Go(name) => self.go(path, name),
            Spec::Require(_) if facts.require_shadowed => Resolution::Unresolved,
            Spec::Js(name) => self.javascript(path, name, false),
            Spec::Require(name) => self.javascript(path, name, true),
            Spec::Python { module, member } => self.python(path, module, member.as_deref()),
            Spec::Rust(name) => self.rust.resolve(path, name),
            Spec::Unknown => Resolution::Unresolved,
        }
    }

    fn file(&self, path: &str) -> Option<&'a str> {
        self.snapshot
            .files
            .get_key_value(path)
            .map(|(key, _)| key.as_str())
    }

    fn javascript(&self, path: &str, name: &str, commonjs: bool) -> Resolution<'a> {
        if name.starts_with("node:") {
            // The node: scheme refers to the runtime's module namespace even if
            // the local runtime version does not implement a particular member.
            return Resolution::External;
        }
        if !matches!(name, "." | "..") && !name.starts_with("./") && !name.starts_with("../") {
            return Resolution::Unresolved;
        }
        let Some(target) = normalize(parent(path), name) else {
            return Resolution::Unresolved;
        };
        let directory = name.ends_with('/') || matches!(name.rsplit('/').next(), Some("." | ".."));
        if directory && !commonjs {
            // A literal directory is not an ESM module file.
            return Resolution::Unresolved;
        }
        let typescript = path.ends_with(".ts") || path.ends_with(".tsx");
        if typescript
            && !directory
            && let Some((base, ext)) = target.rsplit_once('.')
        {
            let replacements: &[&str] = match ext {
                "js" => &[".ts", ".tsx", ".d.ts"],
                "jsx" => &[".tsx", ".d.ts"],
                "mjs" => &[".mts", ".d.mts"],
                "cjs" => &[".cts", ".d.cts"],
                _ => &[],
            };
            if replacements
                .iter()
                .any(|s| self.file(&format!("{base}{s}")).is_some())
            {
                // TypeScript may substitute a source or declaration file for this
                // runtime suffix. Choosing a file requires the compiler configuration.
                return Resolution::Unresolved;
            }
        }
        let mut candidates = Vec::new();
        if !directory && let Some(found) = self.file(&target) {
            candidates.push(found);
        }
        let extensionless = !target.rsplit('/').next().unwrap_or("").contains('.');
        if directory || (extensionless && (typescript || commonjs)) {
            if self.file(&join(&target, "package.json")).is_some() {
                return Resolution::Unresolved;
            }
            let suffixes: &[&str] = if commonjs {
                &["js", "json", "node"]
            } else {
                &["ts", "tsx", "js", "jsx", "mjs", "cjs"]
            };
            for ext in suffixes {
                if !directory && let Some(found) = self.file(&format!("{target}.{ext}")) {
                    candidates.push(found);
                }
                if let Some(found) = self.file(&join(&target, &format!("index.{ext}"))) {
                    candidates.push(found);
                }
            }
        }
        match candidates.as_slice() {
            [p] => Resolution::Internal(p),
            _ => Resolution::Unresolved,
        }
    }

    fn java(&self, name: &str) -> Resolution<'a> {
        if let Some(owner) = self.java.get(name) {
            return owner.map_or(Resolution::Unresolved, Resolution::Internal);
        }
        if name.starts_with("java.") {
            Resolution::External
        } else {
            Resolution::Unresolved
        }
    }

    fn go_module(&self, mut dir: &str) -> Option<(&'a str, &GoModule<'a>)> {
        loop {
            if let Some((root, module)) = self.go_modules.get_key_value(dir) {
                return module.as_ref().map(|m| (*root, m));
            }
            if dir.is_empty() {
                return None;
            }
            dir = parent(dir);
        }
    }

    fn go(&self, path: &str, name: &str) -> Resolution<'_> {
        let Some((root, module)) = self.go_module(parent(path)) else {
            return Resolution::Unresolved;
        };
        if name == module.name
            || name
                .strip_prefix(module.name)
                .is_some_and(|s| s.starts_with('/'))
        {
            // A workspace or separately declared nested module can override the
            // apparent source directory. Do not select a same-named local folder.
            let mut dir = parent(path);
            loop {
                if self.file(&join(dir, "go.work")).is_some() {
                    return Resolution::Unresolved;
                }
                if dir.is_empty() {
                    break;
                }
                dir = parent(dir);
            }
            if module.nested.contains(name)
                || name
                    .match_indices('/')
                    .any(|(i, _)| module.nested.contains(&name[..i]))
            {
                return Resolution::Unresolved;
            }
            let rel = name[module.name.len()..].trim_start_matches('/');
            if rel.split('/').any(|s| matches!(s, "." | "..")) {
                return Resolution::Unresolved;
            }
            let dir = if rel.is_empty() {
                root.to_owned()
            } else {
                join(root, rel)
            };
            if self.go_module(&dir).map(|(root, _)| root) != Some(root) {
                return Resolution::Unresolved;
            }
            return self
                .go_packages
                .get(dir.as_str())
                .map_or(Resolution::Unresolved, |p| Resolution::Package(p));
        }
        if matches!(
            name,
            "fmt"
                | "os"
                | "io"
                | "io/fs"
                | "net"
                | "net/http"
                | "strings"
                | "bytes"
                | "errors"
                | "context"
                | "time"
                | "testing"
                | "math"
                | "path"
                | "path/filepath"
                | "encoding/json"
                | "sync"
                | "runtime"
                | "unsafe"
                | "C"
        ) {
            Resolution::External
        } else {
            Resolution::Unresolved
        }
    }

    fn python(&self, path: &str, module: &str, member: Option<&str>) -> Resolution<'a> {
        let dots = module.bytes().take_while(|b| *b == b'.').count();
        let tail = &module[dots..];
        if tail.split('.').count() > 64 || dots > 64 {
            return Resolution::Unresolved;
        }
        let dir = parent(path);
        // Ordinary packages establish their root by a contiguous chain of
        // __init__.py markers. Namespace packages and installation/PYTHONPATH
        // layouts have no unique root in this model.
        let has_init = |dir: &str| self.file(&join(dir, "__init__.py")).is_some();
        let mut base = dir;
        if dots != 0 {
            if !has_init(base) {
                return Resolution::Unresolved;
            }
            for _ in 1..dots {
                if base.is_empty() {
                    return Resolution::Unresolved;
                }
                base = parent(base);
                if !has_init(base) {
                    return Resolution::Unresolved;
                }
            }
        } else {
            if !base.is_empty() && !has_init(base) {
                return Resolution::Unresolved;
            }
            while !base.is_empty() && has_init(base) {
                base = parent(base);
            }
            if matches!(module, "sys" | "builtins") {
                return Resolution::External;
            }
        }
        let mut target = base.to_owned();
        if !tail.is_empty() {
            let mut parts = tail.split('.').peekable();
            while let Some(part) = parts.next() {
                if part.is_empty() {
                    return Resolution::Unresolved;
                }
                target = join(&target, part);
                if parts.peek().is_some()
                    && (!has_init(&target) || self.file(&format!("{target}.py")).is_some())
                {
                    return Resolution::Unresolved;
                }
            }
        }
        let file = (!tail.is_empty())
            .then(|| self.file(&format!("{target}.py")))
            .flatten();
        let init = self.file(&join(&target, "__init__.py"));
        match (file, init, member) {
            (None, None, _) if module == "__future__" => Resolution::External,
            (Some(p), None, _) | (None, Some(p), None) => Resolution::Internal(p),
            (None, Some(init), Some(name)) if name != "*" => {
                // "from pkg import child" can instead be a value supplied by
                // pkg.__init__. Only an inert initializer proves a sibling import.
                let bytes = &self.snapshot.files[init].bytes;
                if bytes.len() > 8192
                    || !std::str::from_utf8(bytes).is_ok_and(|s| {
                        s.lines()
                            .all(|l| l.trim().is_empty() || l.trim_start().starts_with('#'))
                    })
                {
                    return Resolution::Unresolved;
                }
                let sub = join(&target, name);
                match (
                    self.file(&format!("{sub}.py")),
                    self.file(&join(&sub, "__init__.py")),
                ) {
                    (Some(p), None) | (None, Some(p)) => Resolution::Internal(p),
                    _ => Resolution::Unresolved,
                }
            }
            _ => Resolution::Unresolved,
        }
    }
}

fn go_manifest(text: &str) -> Option<GoModule<'_>> {
    let lines = || text.lines().filter_map(|line| line.split("//").next());
    let mut names = lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        (words.next() == Some("module")).then(|| {
            let name = words.next()?;
            words
                .next()
                .is_none()
                .then_some(name.trim_matches(['"', '`']))
        })
    });
    let name = names.next()??;
    if name.is_empty() || names.next().is_some() || text.contains('\\') {
        return None;
    }
    // Only paths that might shadow this module matter. Treat a mention in any
    // directive conservatively; resolving a replace/workspace needs the Go tool.
    let nested = lines()
        .flat_map(str::split_whitespace)
        .map(|word| word.trim_matches(['"', '`']))
        .filter(|word| word.strip_prefix(name).is_some_and(|s| s.starts_with('/')))
        .collect();
    Some(GoModule { name, nested })
}
