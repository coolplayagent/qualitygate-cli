use super::rust_references::{References, test_only};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

pub(super) const OWNERS: &[(&str, &[&str])] = &[
    ("domain", &[]),
    ("env", &[]),
    ("paths", &["env"]),
    ("net", &["domain", "env"]),
    ("runner", &["domain", "env"]),
    ("snapshot", &["domain", "net", "paths", "runner"]),
    ("config", &["domain", "env", "paths"]),
    ("adapters", &["config", "domain", "paths", "snapshot"]),
    (
        "application",
        &[
            "adapters", "config", "domain", "env", "net", "paths", "runner", "snapshot",
        ],
    ),
    (
        "interfaces",
        &["application", "config", "domain", "snapshot"],
    ),
    ("main", &["interfaces"]),
];

// Business roots contain concrete modules; capability ownership is independent
// of the physical directory layout and remains an explicit reviewed contract.
#[path = "architecture_owners.rs"]
mod owner_contract;
use owner_contract::{FEATURES, SINGLE_MODULE_FEATURES};
#[path = "architecture_check_boundaries.rs"]
mod check_boundaries;
#[path = "architecture_entries.rs"]
mod entries;
#[path = "architecture_rule_boundaries.rs"]
mod rule_boundaries;
#[path = "architecture_sources.rs"]
mod source_inventory;

fn owner_of(location: &[String]) -> Option<&str> {
    let (first, module) = rule_boundaries::target(
        location.first()?.as_str(),
        location.get(1).map(String::as_str),
    );
    let (first, module) = check_boundaries::target(first, module);
    if OWNERS.iter().any(|(owner, _)| *owner == first) {
        return Some(first);
    }
    if let Some((_, owner)) = SINGLE_MODULE_FEATURES
        .iter()
        .find(|(feature, _)| *feature == first)
    {
        return Some(*owner);
    }
    let (_, modules) = FEATURES.iter().find(|(feature, _)| *feature == first)?;
    let module = module?;
    modules
        .iter()
        .find(|(name, _)| *name == module)
        .map(|(_, owner)| *owner)
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
struct Edge {
    from: String,
    to: String,
    file: String,
    line: usize,
}

#[derive(Default)]
struct Graph {
    edges: BTreeSet<Edge>,
    errors: Vec<String>,
    files: BTreeSet<PathBuf>,
    sources: BTreeMap<String, String>,
}

impl Graph {
    fn source(&mut self, file: &str, location: Vec<String>, text: &str) -> References {
        let mut parsed = syn::parse_file(text).unwrap_or_else(|error| panic!("{file}: {error}"));
        if let [root] = location.as_slice()
            && !check_boundaries::exports(root).is_empty()
        {
            parsed
                .items
                .retain(|item| !matches!(item, syn::Item::Use(_)));
        }
        let references = References::analyze(&parsed.items, location.clone());
        self.errors.extend(
            references
                .errors
                .iter()
                .map(|error| format!("{file}: {error}")),
        );
        let owner = owner_of(&location).unwrap_or("lib");
        if matches!(owner, "domain" | "interfaces") {
            for (method, line) in &references.methods {
                if path_io_method(method) {
                    self.errors.push(format!(
                        "{file}:{line}: {owner} must delegate reserved path I/O method {method}"
                    ));
                }
            }
        }
        for reference in &references.paths {
            let path = &reference.path;
            if path.first().is_some_and(|part| part == "crate") && path.len() > 1 {
                if rule_boundaries::forbidden_dependency(&location, &path[1..]) {
                    self.errors.push(format!(
                        "{file}:{}: forbidden rule dependency {} -> {}",
                        reference.line,
                        location.join("::"),
                        path.join("::"),
                    ));
                }
                if check_boundaries::forbidden_dependency(&location, &path[1..]) {
                    self.errors.push(format!(
                        "{file}:{}: forbidden check workflow dependency {} -> {}",
                        reference.line,
                        location.join("::"),
                        path.join("::"),
                    ));
                }
                if let Some(target) = owner_of(&path[1..]) {
                    if owner != target {
                        self.edges.insert(Edge {
                            from: owner.into(),
                            to: target.into(),
                            file: file.into(),
                            line: reference.line,
                        });
                    }
                } else {
                    self.errors.push(format!(
                        "{file}:{}: unknown root dependency {}",
                        reference.line,
                        path.join("::")
                    ));
                }
            }
            self.capability(owner, file, reference.line, path);
        }
        references
    }

    fn capability(&mut self, owner: &str, file: &str, line: usize, path: &[String]) {
        let parts: Vec<_> = path.iter().map(String::as_str).collect();
        if owner == "domain" && parts.first() == Some(&"clap") {
            self.errors.push(format!(
                "{file}:{line}: domain must not depend on CLI framework {}",
                path.join("::")
            ));
        }
        let external_io = matches!(
            parts.as_slice(),
            ["std" | "tokio", "fs" | "net" | "process" | "env" | "io", ..]
        ) || matches!(
            parts.first(),
            Some(&"reqwest" | &"process_wrap" | &"tempfile" | &"which" | &"file_id")
        ) || matches!(parts.as_slice(), ["std", "path", "Path" | "PathBuf", method] if path_io_method(method));
        if owner == "domain" && external_io {
            self.errors.push(format!(
                "{file}:{line}: domain owns external I/O via {}",
                path.join("::")
            ));
        }
        if owner == "interfaces" && external_io {
            self.errors.push(format!(
                "{file}:{line}: interfaces must delegate external I/O via {}",
                path.join("::")
            ));
        }
        if owner == "domain" && matches!(parts.as_slice(), ["std" | "tokio"]) {
            self.errors.push(format!(
                "{file}:{line}: domain must import explicit pure capabilities"
            ));
        }
        if owner != "env" && matches!(parts.as_slice(), ["std", "env", ..]) {
            self.errors.push(format!(
                "{file}:{line}: environment access outside env via {}",
                path.join("::")
            ));
        }
        // Importing entire external namespaces through a glob cannot establish
        // which capability a later unqualified name uses.
        if matches!(parts.as_slice(), ["std" | "tokio", "*"]) {
            self.errors.push(format!(
                "{file}:{line}: external root glob hides capability ownership"
            ));
        }
    }

    fn load(&mut self, root: &Path, file: PathBuf, location: Vec<String>) {
        assert!(
            self.files.len() < 4096,
            "architecture source inventory exceeds budget"
        );
        assert!(
            self.files.insert(file.clone()),
            "duplicate source ownership: {}",
            file.display()
        );
        let metadata = std::fs::symlink_metadata(&file).unwrap();
        assert!(
            metadata.is_file() && metadata.len() <= 2 * 1024 * 1024,
            "invalid source: {}",
            file.display()
        );
        let name = file
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(&file).unwrap();
        self.sources.insert(
            name.clone(),
            format!("sha256:{:x}", Sha256::digest(text.as_bytes())),
        );
        if location.is_empty() {
            let parsed = syn::parse_file(&text).unwrap();
            let declared: BTreeSet<_> = parsed
                .items
                .iter()
                .filter_map(|item| match item {
                    syn::Item::Mod(item) if !test_only(&item.attrs) && item.content.is_none() => {
                        Some(item.ident.to_string())
                    }
                    _ => None,
                })
                .collect();
            let expected: BTreeSet<_> = OWNERS
                .iter()
                .filter(|(name, _)| *name != "main")
                .map(|(name, _)| name.to_string())
                .chain(FEATURES.iter().map(|(name, _)| name.to_string()))
                .chain(
                    SINGLE_MODULE_FEATURES
                        .iter()
                        .map(|(name, _)| name.to_string()),
                )
                .chain(std::iter::once(rule_boundaries::LEGACY_ROOT.to_owned()))
                .chain(
                    check_boundaries::LEGACY_ROOTS
                        .iter()
                        .map(|name| name.to_string()),
                )
                .collect();
            assert_eq!(
                declared, expected,
                "lib.rs must declare every reviewed owner"
            );
            assert!(
                parsed
                    .items
                    .iter()
                    .all(|item| matches!(item, syn::Item::Mod(_))),
                "crate root must only declare owners, without hidden root re-exports"
            );
        }
        if location.len() == 1
            && let Some((_, modules)) = FEATURES.iter().find(|(name, _)| *name == location[0])
        {
            let parsed = syn::parse_file(&text).unwrap();
            let mut declared = BTreeSet::new();
            for item in parsed.items {
                if matches!(item, syn::Item::Use(_))
                    && !check_boundaries::exports(&location[0]).is_empty()
                {
                    continue;
                }
                let syn::Item::Mod(module) = item else {
                    panic!("business roots must only declare concrete modules: {name}");
                };
                assert!(module.content.is_none(), "inline business module in {name}");
                declared.insert(module.ident.to_string());
            }
            assert_eq!(
                declared,
                modules
                    .iter()
                    .map(|(module, _)| module.to_string())
                    .collect(),
                "business root must declare every reviewed module: {name}"
            );
        }
        if let [module] = location.as_slice()
            && !check_boundaries::exports(module).is_empty()
        {
            let parsed = syn::parse_file(&text).unwrap();
            if let Err(error) = check_boundaries::validate_exports(module, &parsed.items) {
                self.errors.push(format!("{name}: {error}"));
            }
            if check_boundaries::LEGACY_ROOTS.contains(&module.as_str()) {
                return;
            }
        }
        if let [module] = location.as_slice()
            && matches!(module.as_str(), "adapters" | rule_boundaries::LEGACY_ROOT)
        {
            let parsed = syn::parse_file(&text).unwrap();
            if let Err(error) = rule_boundaries::validate_exports(module, &parsed.items) {
                self.errors.push(format!("{name}: {error}"));
            }
            if module == rule_boundaries::LEGACY_ROOT {
                // A facade has no implementation or capability owner. Its
                // importers are checked against each concrete export target.
                return;
            }
        }
        let references = self.source(&name, location.clone(), &text);
        let directory = if matches!(
            file.file_name().and_then(|name| name.to_str()),
            Some("lib.rs" | "main.rs" | "mod.rs")
        ) {
            file.parent().unwrap().to_path_buf()
        } else {
            file.with_extension("")
        };
        for (child, _) in references.modules {
            let relative: PathBuf = child.iter().skip(location.len()).collect();
            let base = directory.join(relative);
            let flat = base.with_extension("rs");
            let nested = base.join("mod.rs");
            assert_ne!(
                flat.exists(),
                nested.exists(),
                "missing or ambiguous owner: {}",
                base.display()
            );
            self.load(root, if flat.exists() { flat } else { nested }, child);
        }
    }

    fn violations(&self) -> Vec<String> {
        let mut errors = self.errors.clone();
        for edge in &self.edges {
            let allowed = OWNERS
                .iter()
                .find(|(name, _)| *name == edge.from)
                .map(|(_, allowed)| *allowed)
                .unwrap_or_default();
            if !allowed.contains(&edge.to.as_str()) {
                errors.push(format!(
                    "{}:{}: forbidden dependency {} -> {}",
                    edge.file, edge.line, edge.from, edge.to
                ));
            }
        }
        if let Some(cycle) = self.cycle() {
            errors.push(format!("module dependency cycle: {}", cycle.join(" -> ")));
        }
        errors.sort();
        errors.dedup();
        errors
    }

    fn cycle(&self) -> Option<Vec<String>> {
        fn visit(
            node: &str,
            adjacency: &BTreeMap<&str, BTreeSet<&str>>,
            stack: &mut Vec<String>,
            done: &mut BTreeSet<String>,
        ) -> Option<Vec<String>> {
            if let Some(index) = stack.iter().position(|part| part == node) {
                let mut cycle = stack[index..].to_vec();
                cycle.push(node.into());
                return Some(cycle);
            }
            if done.contains(node) {
                return None;
            }
            stack.push(node.into());
            for next in adjacency.get(node).into_iter().flatten() {
                if let Some(cycle) = visit(next, adjacency, stack, done) {
                    return Some(cycle);
                }
            }
            stack.pop();
            done.insert(node.into());
            None
        }
        let mut adjacency = BTreeMap::<&str, BTreeSet<&str>>::new();
        for edge in &self.edges {
            adjacency.entry(&edge.from).or_default().insert(&edge.to);
        }
        let mut done = BTreeSet::new();
        for node in adjacency.keys() {
            if let Some(cycle) = visit(node, &adjacency, &mut Vec::new(), &mut done) {
                return Some(cycle);
            }
        }
        None
    }
}

// Reserved in pure/CLI owners: a syntactic guard, not receiver type inference.
fn path_io_method(method: &str) -> bool {
    matches!(
        method,
        "canonicalize"
            | "try_exists"
            | "exists"
            | "metadata"
            | "symlink_metadata"
            | "read_dir"
            | "read_link"
            | "is_file"
            | "is_dir"
    )
}

#[test]
fn architecture_rejects_cli_framework_and_path_io_in_pure_owners() {
    for owner in ["domain", "interfaces"] {
        let mut graph = Graph::default();
        graph.source(
            "sample.rs",
            vec![owner.into()],
            r#"
            use std::path::Path as P;
            fn run(root: &P) {
                root.canonicalize();
                P::metadata(root);
                assert!(root.exists());
                root.join("pure");
            }
            #[cfg(test)] fn only_test(root: &P) { root.is_file(); }
        "#,
        );
        let errors = graph.violations().join("\n");
        assert!(errors.contains("sample.rs:4:"));
        assert!(errors.contains("path I/O method canonicalize"));
        assert!(errors.contains("external I/O via std::path::Path::metadata"));
        assert!(errors.contains("path I/O method exists"));
        assert!(!errors.contains("is_file"));
        assert!(!errors.contains("join"));
    }
    for source in [
        "use clap::ValueEnum as Values; #[derive(Values)] enum Choice { One }",
        "#[derive(clap::ValueEnum)] enum Choice { One }",
    ] {
        let mut graph = Graph::default();
        graph.source("model.rs", vec!["domain".into()], source);
        assert!(
            graph
                .violations()
                .join("\n")
                .contains("domain must not depend on CLI framework")
        );
        let mut interface = Graph::default();
        interface.source("cli.rs", vec!["interfaces".into()], source);
        assert!(interface.violations().is_empty());
    }
}

#[tokio::test]
async fn architecture_module_graph_is_acyclic_and_respects_owners() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut graph = Graph::default();
    let entries = entries::production_entries(root).await;
    for (_, kind, path) in &entries {
        let location = if kind == "lib" {
            vec![]
        } else {
            vec!["main".into()]
        };
        graph.load(root, root.join(path), location);
    }
    source_inventory::assert_complete(root, &entries);
    let errors = graph.violations();
    let output = root.join("target/architecture");
    std::fs::create_dir_all(&output).unwrap();
    std::fs::write(output.join("report.json"), serde_json::to_vec_pretty(&serde_json::json!({
        "schema_version": 1, "scope": "production top-level Rust owners; all target/feature configurations",
        "entries": entries, "files": graph.files.len(), "sources": graph.sources, "edges": graph.edges, "violations": errors,
    })).unwrap()).unwrap();
    let edges: BTreeSet<_> = graph
        .edges
        .iter()
        .map(|edge| format!("  \"{}\" -> \"{}\";", edge.from, edge.to))
        .collect();
    std::fs::write(
        output.join("graph.dot"),
        format!(
            "digraph qualitygate {{\n{}\n}}\n",
            edges.into_iter().collect::<Vec<_>>().join("\n")
        ),
    )
    .unwrap();
    assert!(
        errors.is_empty(),
        "{}\nSee target/architecture/report.json",
        errors.join("\n")
    );
}

#[test]
fn architecture_detects_grouped_alias_relative_macro_and_conditional_edges() {
    let mut graph = Graph::default();
    graph.source(
        "domain/sample.rs",
        vec!["domain".into(), "sample".into()],
        r#"
        use crate::{interfaces as ui, application::{self, CheckOptions}};
        pub use super::super::runner::capture;
        #[cfg(test)] fn test_only() { crate::adapters::run(); }
        #[cfg(not(test))] fn production() { crate::config::read(); }
        #[cfg(any(test, unix))] fn also_production() { crate::net::run(); }
        fn inside_macro() { assert!(crate::snapshot::run()); }
        mod nested { fn run() { super::super::super::paths::run(); } }
        // crate::env::must_not_be_a_dependency();
        const TEXT: &str = "crate::env::must_not_be_a_dependency()";
    "#,
    );
    let targets: BTreeSet<_> = graph.edges.iter().map(|edge| edge.to.as_str()).collect();
    assert_eq!(
        targets,
        BTreeSet::from([
            "interfaces",
            "application",
            "runner",
            "config",
            "net",
            "snapshot",
            "paths"
        ])
    );
    assert!(graph.edges.iter().all(|edge| edge.line > 1));
    assert_eq!(graph.violations().len(), graph.edges.len());
}

#[test]
fn architecture_rejects_forbidden_dependencies_in_each_supported_reference_form() {
    for source in [
        "use crate::application::work; fn call() { work(); }",
        "use crate::application as app; fn call() { app::work(); }",
        "pub use crate::application::work;",
        "fn call() { crate::application::work(); }",
    ] {
        let mut graph = Graph::default();
        graph.source(
            "domain/model.rs",
            vec!["domain".into(), "model".into()],
            source,
        );
        assert!(
            graph
                .violations()
                .iter()
                .any(|message| message.contains("forbidden dependency domain -> application")),
            "{source}"
        );
    }
}

#[test]
fn architecture_distinguishes_owner_cycles_from_shared_and_same_owner_dependencies() {
    let mut graph = Graph::default();
    for (owner, source) in [
        ("interfaces", "use crate::{application, config};"),
        ("application", "use crate::config;"),
        ("config", "use crate::domain;"),
    ] {
        graph.source(&format!("{owner}.rs"), vec![owner.into()], source);
    }
    assert_eq!(graph.edges.len(), 4);
    assert!(graph.violations().is_empty());

    graph.source(
        "domain.rs",
        vec!["domain".into()],
        "use crate::application;",
    );
    let violations = graph.violations();
    assert!(violations.contains(&"domain.rs:1: forbidden dependency domain -> application".into()));
    assert!(violations.contains(
        &"module dependency cycle: application -> config -> domain -> application".into()
    ));

    let mut same_owner = Graph::default();
    for (module, dependency) in [
        ("package_metadata", "project_model"),
        ("project_model", "package_metadata"),
    ] {
        let references = same_owner.source(
            &format!("python_analysis/{module}.rs"),
            vec!["python_analysis".into(), module.into()],
            &format!("use crate::python_analysis::{dependency};"),
        );
        assert!(!references.paths.is_empty());
    }
    assert!(same_owner.edges.is_empty());
    assert!(same_owner.violations().is_empty());
}

#[test]
fn architecture_rejects_cycles_and_capability_alias_bypasses() {
    let mut graph = Graph::default();
    graph.source(
        "domain/model.rs",
        vec!["domain".into()],
        r#"
        use std as sys;
        use tokio::{fs as disk};
        fn run() { sys::env::var("SECRET"); disk::read("file"); }
        pub use crate::interfaces::Cli;
    "#,
    );
    graph.source(
        "interfaces/mod.rs",
        vec!["interfaces".into()],
        "use crate::domain::Model;",
    );
    let errors = graph.violations().join("\n");
    assert!(errors.contains("domain owns external I/O"));
    assert!(errors.contains("environment access outside env"));
    assert!(errors.contains("domain -> interfaces -> domain"));
    assert!(errors.contains("forbidden dependency domain -> interfaces"));
    let parsed = References::analyze(
        &syn::parse_file(
            r#"
        #[cfg(test)] #[path = "external.rs"] mod tests;
        #[path = "external.rs"] mod hidden;
        include!("generated.rs");
        extern crate qualitygate as bypass;
    "#,
        )
        .unwrap()
        .items,
        vec!["domain".into()],
    );
    assert_eq!(parsed.errors.len(), 3);
    assert!(parsed.modules.is_empty());
}

#[test]
fn architecture_follows_declared_production_files_even_with_test_names() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(
        root.join("domain.rs"),
        "mod hidden_tests;\n#[cfg(test)] mod unavailable;\n",
    )
    .unwrap();
    std::fs::create_dir(root.join("domain")).unwrap();
    std::fs::write(
        root.join("domain/hidden_tests.rs"),
        "use crate::interfaces::Cli;",
    )
    .unwrap();
    let mut graph = Graph::default();
    graph.load(root, root.join("domain.rs"), vec!["domain".into()]);
    assert_eq!(graph.files.len(), 2);
    assert_eq!(graph.sources.len(), 2);
    assert!(
        graph
            .violations()
            .iter()
            .any(|error| error.contains("domain/hidden_tests.rs:1"))
    );
    let mut macros = Graph::default();
    macros.source(
        "domain.rs",
        vec!["domain".into()],
        "wrapper! { use crate::{interfaces::Cli, runner as run}; include!(\"hidden.rs\"); }",
    );
    assert!(macros.edges.iter().any(|edge| edge.to == "interfaces"));
    assert!(macros.edges.iter().any(|edge| edge.to == "runner"));
    assert!(
        macros
            .violations()
            .iter()
            .any(|error| error.contains("generated production source inside macro"))
    );
}

#[test]
fn architecture_business_modules_preserve_capability_and_dependency_boundaries() {
    for (feature, module) in [
        ("agent_runtime", "obligation_contracts"),
        ("policy_lifecycle", "rollback_contracts"),
        ("report_evidence", "report"),
        ("rule_engine", "assertion_v4"),
    ] {
        let mut graph = Graph::default();
        graph.source(
            "sample.rs",
            vec![feature.into(), module.into()],
            "use std::fs; use crate::agent_runtime::host_controller;",
        );
        let errors = graph.violations();
        assert!(
            errors
                .iter()
                .any(|error| error.contains("domain owns external I/O"))
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("domain -> application"))
        );
    }
    let mut graph = Graph::default();
    graph.source(
        "sample.rs",
        vec!["check_preflight".into(), "readiness_args".into()],
        "use crate::check_preflight::readiness_check; use std::fs;",
    );
    assert!(
        graph
            .violations()
            .iter()
            .any(|error| error.contains("interfaces must delegate"))
    );
    assert!(owner_of(&["agent_runtime".into(), "unknown".into()]).is_none());
    assert!(owner_of(&["unknown_feature".into(), "domain".into()]).is_none());
    let mut single_module = Graph::default();
    single_module.source(
        "content_digest.rs",
        vec!["content_digest".into()],
        "use std::fs; use crate::gate_execution::workflow;",
    );
    let errors = single_module.violations().join("\n");
    assert!(errors.contains("domain owns external I/O"));
    assert!(errors.contains("domain -> application"));
}

#[test]
fn architecture_adapter_features_cannot_depend_on_cli_or_orchestration() {
    for (feature, module) in [
        ("builtin_rules", "dispatch"),
        ("source_analysis", "syntax"),
        ("report_evidence", "tool_reports"),
        ("xml_parsing", "document"),
    ] {
        let mut graph = Graph::default();
        graph.source(
            "sample.rs",
            vec![feature.into(), module.into()],
            "use crate::cli_dispatch::cli; use crate::gate_execution::workflow;",
        );
        let errors = graph.violations();
        assert!(
            errors
                .iter()
                .any(|error| error.contains("adapters -> interfaces"))
        );
        assert!(
            errors
                .iter()
                .any(|error| error.contains("adapters -> application"))
        );
    }
}

#[test]
fn architecture_rejects_rule_engine_dependencies_on_builtin_implementations() {
    for source in [
        "use crate::builtin_rules::dispatch;",
        "use crate::adapters::rules;",
        "use crate::rule_evaluation::builtin_rules;",
        "use crate::adapters as old; fn f() { old::rules::evaluate(); }",
        "use crate::adapters::*; fn f() { rules::evaluate(); }",
    ] {
        let mut graph = Graph::default();
        graph.source(
            "rule_engine.rs",
            vec!["rule_engine".into(), "custom_rules".into()],
            source,
        );
        assert!(
            graph.violations().iter().any(|error| error.starts_with(
                "rule_engine.rs:1: forbidden rule dependency rule_engine::custom_rules"
            )),
            "{source}",
        );
    }
    for (source, forbidden) in [
        (
            "use crate::rule_engine::{evaluation_facts, markers};",
            false,
        ),
        ("use crate::rule_engine::custom_rules;", true),
    ] {
        let mut graph = Graph::default();
        graph.source(
            "builtin_rules.rs",
            vec!["builtin_rules".into(), "dispatch".into()],
            source,
        );
        assert_eq!(!graph.violations().is_empty(), forbidden, "{source}");
    }
    assert_eq!(
        owner_of(&["rule_evaluation".into(), "operators_v4_facts".into()]),
        Some("domain"),
    );
}

#[test]
fn architecture_keeps_trailer_analysis_independent_of_rule_evaluation() {
    for (source, forbidden) in [
        ("use crate::source_analysis::declaration_fields;", false),
        ("use crate::rule_engine::markers;", true),
        ("use crate::adapters::facts;", true),
        ("use crate::adapters::*;", true),
    ] {
        let mut graph = Graph::default();
        graph.source(
            "trailer_analysis.rs",
            vec!["external_acceptance".into(), "trailer_analysis".into()],
            source,
        );
        let violations = graph.violations();
        if forbidden {
            assert!(
                violations
                    .iter()
                    .any(|error| error
                        .starts_with("trailer_analysis.rs:1: forbidden rule dependency")),
                "{source}"
            );
        } else {
            assert!(violations.is_empty(), "{source}: {violations:?}");
        }
    }
}

#[test]
fn architecture_business_ownership_inventory_is_unique_and_miri_covers_pure_modules() {
    let mut features = BTreeSet::new();
    let mut pure_modules = BTreeSet::new();
    for (feature, owner) in SINGLE_MODULE_FEATURES {
        assert!(
            features.insert(feature),
            "duplicate business owner: {feature}"
        );
        assert!(
            OWNERS.iter().any(|(name, _)| name == owner),
            "unknown capability owner: {feature} -> {owner}"
        );
        if *owner == "domain" {
            pure_modules.insert(format!("{feature}::"));
        }
    }
    for (feature, modules) in FEATURES {
        assert!(
            features.insert(feature),
            "duplicate business owner: {feature}"
        );
        let mut names = BTreeSet::new();
        for (module, owner) in *modules {
            assert!(
                names.insert(module),
                "ambiguous capability ownership: {feature}::{module}"
            );
            assert!(
                OWNERS.iter().any(|(name, _)| name == owner),
                "unknown capability owner: {feature}::{module} -> {owner}"
            );
            if *owner == "domain" {
                pure_modules.insert(format!("{feature}::{module}::"));
            }
        }
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(root.join(".github/workflows/pr-checks.yml")).unwrap();
    let workflow: serde_norway::Value = serde_norway::from_str(&text).unwrap();
    let configured: Vec<_> = workflow["jobs"]["miri"]["env"]["PURE_DOMAIN_MODULES"]
        .as_str()
        .expect("Miri must declare its complete pure-module inventory")
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let selected: BTreeSet<_> = configured.iter().cloned().collect();
    assert_eq!(configured.len(), selected.len(), "duplicate Miri selector");
    assert_eq!(
        selected, pure_modules,
        "Miri must track every pure module after ownership or path changes"
    );
}

#[test]
fn architecture_source_layout_has_consistent_names_and_no_empty_directories() {
    fn snake_case(name: &str) -> bool {
        name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            && !name.ends_with('_')
            && !name.contains("__")
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/qualitygate");
    for owner in [
        "adapters",
        "application",
        "config",
        "domain",
        "env",
        "interfaces",
        "paths",
    ] {
        assert!(
            root.join(format!("{owner}.rs")).is_file() && !root.join(owner).exists(),
            "single-module owners must use files without wrapper directories: {owner}"
        );
    }
    for (feature, _) in SINGLE_MODULE_FEATURES {
        assert!(
            root.join(format!("{feature}.rs")).is_file() && !root.join(feature).exists(),
            "single-module features must use files without wrapper directories: {feature}"
        );
    }
    for role in ["adapters", "application", "config", "domain", "interfaces"] {
        for (feature, _) in FEATURES {
            assert!(
                !root.join(feature).join(role).exists()
                    && !root.join(feature).join(format!("{role}.rs")).exists(),
                "business modules must not reintroduce role wrappers: {feature}/{role}"
            );
        }
    }
    let mut pending = vec![root];
    while let Some(directory) = pending.pop() {
        let entries: Vec<_> = std::fs::read_dir(&directory)
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(
            !entries.is_empty(),
            "empty source directory: {}",
            directory.display()
        );
        for entry in entries {
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                assert!(
                    snake_case(path.file_name().unwrap().to_str().unwrap()),
                    "{}",
                    path.display()
                );
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                assert!(
                    snake_case(path.file_stem().unwrap().to_str().unwrap()),
                    "{}",
                    path.display()
                );
                assert!(
                    !path.with_extension("").is_dir(),
                    "modules with children must use directory/mod.rs: {}",
                    path.display()
                );
            }
        }
    }
}
