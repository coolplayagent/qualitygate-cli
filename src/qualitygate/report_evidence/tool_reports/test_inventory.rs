//! Join a fresh, version-pinned runner report to actual declaration sites.
//! Report producers cannot supply their own snapshot, path index or totals.
use super::{Data, Issue, google_test, json_budget, junit_inventory, node_test};
use crate::{
    config::{InventoryRunner, InventorySpec},
    paths,
    snapshot::{self, Snapshot},
    source_analysis::syntax::{
        self,
        runner_declarations::{self as declarations, Form, Site},
    },
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::{Duration, Instant},
};

pub struct Report {
    pub data: Data,
    pub metadata: Value,
    pub artifact: Vec<u8>,
    pub gap: Option<String>,
}

/// One exact, unambiguous source key per test or suite.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Key {
    Google(String, usize, String),
    Java(String),
    Node(String, usize, usize),
}

pub(super) struct Declaration {
    pub file: String,
    pub site: Site,
    seen: bool,
}

#[derive(Serialize)]
struct Instance {
    id: String,
    name: String,
    outcome: &'static str,
    file: String,
    line: usize,
    column: Option<usize>,
    symbol: String,
}

pub(super) struct Inventory<'a> {
    pub deadline: Instant,
    workspace: &'a Path,
    cwd: &'a str,
    sites: BTreeMap<Key, Declaration>,
    ids: BTreeSet<String>,
    cases: Vec<Instance>,
    budget: json_budget::Budget,
}

pub fn collect(
    bytes: &[u8],
    spec: &InventorySpec,
    snapshot: &Snapshot,
    workspace: &Path,
    cwd: &str,
    producer: &str,
) -> Result<Report> {
    ensure!(
        bytes.len() <= snapshot::MAX_FILE_BYTES,
        "Test inventory report exceeds byte budget"
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    let text = std::str::from_utf8(bytes)?;
    let mut inventory = Inventory {
        deadline,
        workspace,
        cwd,
        sites: BTreeMap::new(),
        ids: BTreeSet::new(),
        cases: Vec::new(),
        budget: json_budget::Budget::new("Normalized test instances"),
    };
    inventory.discover(spec, snapshot)?;
    let tests = match spec.runner {
        InventoryRunner::GoogleTest => {
            google_test::parse(text, &mut inventory)?;
            None
        }
        InventoryRunner::NodeTest => Some(node_test::parse(text, &mut inventory)?),
        InventoryRunner::JunitJupiter => Some(junit_inventory::parse(text, &mut inventory)?),
    };
    let mut data = Data {
        tests,
        ..Default::default()
    };
    let missing_sites: Vec<_> = inventory.sites.values().filter(|decl| !decl.seen).collect();
    let missing_ids: Vec<_> = spec
        .required_instances
        .iter()
        .filter(|id| !inventory.ids.contains(*id))
        .collect();
    let declarations = inventory
        .sites
        .values()
        .filter(|decl| !matches!(decl.site.form, Form::Node { suite: true, .. }))
        .count();
    let complete = missing_sites.is_empty() && missing_ids.is_empty();
    let gap = (!complete).then(|| {
        let sites = missing_sites.len();
        let instances = missing_ids.len();
        format!(
            "Incomplete test inventory: {sites} missing source registrations and {instances} missing required instances"
        )
    });
    let mut cases = inventory.cases;
    cases.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    let minimum = spec.minimum_instances.unwrap_or(1);
    if cases.len() < minimum {
        data.issues.push(Issue {
            rule: "minimum-instances".into(),
            file: None,
            line: None,
            symbol: None,
            message: format!(
                "Only {} test instances reported, at least {minimum} required",
                cases.len()
            ),
            tool: Some(spec.tool_id.clone()),
            locations: Vec::new(),
        });
    }
    if let Some(pattern) = spec.names()? {
        for case in &cases {
            ensure!(
                Instant::now() < deadline,
                "Test inventory validation timed out"
            );
            if !pattern.is_match(&case.name) {
                inventory.budget.push(
                    &mut data.issues,
                    Issue {
                        rule: "test-instance-name".into(),
                        file: Some(case.file.clone()),
                        line: Some(case.line),
                        message: format!(
                            "Test instance does not match name_pattern: {}",
                            case.name
                        ),
                        symbol: Some(case.id.clone()),
                        tool: Some(spec.tool_id.clone()),
                        locations: Vec::new(),
                    },
                )?;
            }
        }
    }
    let mut metadata = json!({
        "schema_version":1,"runner":spec.runner,"producer":producer,"tool_id":spec.tool_id,
        "tool_version":spec.tool_version,"snapshot_digest":snapshot.identity.content_digest,
        "report_digest":snapshot::digest(bytes),"complete":complete,"declarations":declarations,
        "instances":cases.len(),"minimum_instances":minimum,
        "missing_registrations":missing_sites.len(),"missing_instances":missing_ids.len(),
        "missing_registration_sample":missing_sites.iter().take(16).map(|d|json!({
            "file":d.file,"line":d.site.line,"symbol":d.site.symbol
        })).collect::<Vec<_>>(),
        "missing_instance_sample":&missing_ids[..missing_ids.len().min(16)],
    });
    #[derive(Serialize)]
    struct Artifact<'a> {
        inventory: &'a Value,
        instances: &'a [Instance],
    }
    let artifact = Artifact {
        inventory: &metadata,
        instances: &cases,
    };
    json_budget::Budget::new("Test inventory artifact bytes").charge(&artifact)?;
    let artifact = serde_json::to_vec(&artifact)?;
    metadata["sample"] = serde_json::to_value(&cases[..cases.len().min(16)])?;
    metadata["omitted"] = cases.len().saturating_sub(16).into();
    metadata["artifact_digest"] = snapshot::digest(&artifact).into();
    ensure!(
        Instant::now() < deadline,
        "Test inventory validation timed out"
    );
    Ok(Report {
        data,
        metadata,
        artifact,
        gap,
    })
}

impl Inventory<'_> {
    fn discover(&mut self, spec: &InventorySpec, snapshot: &Snapshot) -> Result<()> {
        let mut patterns = globset::GlobSetBuilder::new();
        for path in &spec.paths {
            patterns.add(globset::Glob::new(path)?);
        }
        let patterns = patterns.build()?;
        let mut matched = BTreeSet::new();
        let mut source_bytes = 32usize * 1024 * 1024;
        let mut key_bytes = 8usize * 1024 * 1024;
        let sources = syntax::TestSources::new(&snapshot.files, None);
        for (path, file) in &snapshot.files {
            ensure!(
                Instant::now() < self.deadline,
                "Test inventory discovery timed out"
            );
            let hits = patterns.matches(path);
            if hits.is_empty() {
                continue;
            }
            matched.extend(hits);
            validate_text(path, "inventory path")?;
            source_bytes = source_bytes
                .checked_sub(file.bytes.len())
                .context("Test inventory inputs exceed 32 MiB")?;
            let end = self.deadline.min(Instant::now() + Duration::from_secs(2));
            let sites = match spec.runner {
                InventoryRunner::GoogleTest => {
                    ensure!(
                        matches!(
                            path.rsplit('.').next(),
                            Some("cc" | "cpp" | "cxx" | "h" | "hh" | "hpp" | "hxx" | "C")
                        ),
                        "Expected C++ test source: {path}"
                    );
                    declarations::google(path, &file.bytes, end)?
                }
                InventoryRunner::NodeTest => {
                    ensure!(
                        syntax::language(path) == Some("typescript"),
                        "Expected Node test source: {path}"
                    );
                    declarations::node(path, &file.bytes, end)?
                }
                InventoryRunner::JunitJupiter => {
                    ensure!(path.ends_with(".java"), "Expected Java test source: {path}");
                    declarations::java(&sources, path, &file.bytes, self.deadline)?
                }
            };
            for site in sites {
                ensure!(
                    self.sites.len() < 50_000,
                    "Test inventory exceeds 50000 registrations"
                );
                validate_text(&site.symbol, "test declaration")?;
                let title_bytes = match &site.form {
                    Form::Node {
                        title: Some(title), ..
                    } => title.len(),
                    _ => 0,
                };
                key_bytes = key_bytes
                    .checked_sub(path.len() + site.symbol.len() + title_bytes)
                    .context("Test inventory keys exceed 8 MiB")?;
                let key = match site.form {
                    Form::Google(_) => Key::Google(path.clone(), site.line, site.symbol.clone()),
                    Form::Java(_) => Key::Java(junit_inventory::key(&site.symbol)?),
                    Form::Node { .. } => Key::Node(path.clone(), site.line, site.column),
                };
                let decl = Declaration {
                    file: path.clone(),
                    site,
                    seen: false,
                };
                ensure!(
                    self.sites.insert(key, decl).is_none(),
                    "Ambiguous test inventory declaration in {path}"
                );
            }
        }
        ensure!(
            matched.len() == spec.paths.len(),
            "Test inventory paths did not all match captured files"
        );
        ensure!(
            self.sites
                .values()
                .any(|d| !matches!(d.site.form, Form::Node { suite: true, .. })),
            "Test inventory has no supported test declarations"
        );
        Ok(())
    }

    pub(super) fn file(&self, raw: &str) -> Result<String> {
        validate_text(raw, "runner path")?;
        let path = Path::new(raw);
        if path.is_absolute() {
            paths::from_native(
                dunce::simplified(path)
                    .strip_prefix(dunce::simplified(self.workspace))
                    .context("Runner file outside execution workspace")?,
            )
        } else {
            paths::from_native(&Path::new(self.cwd).join(path))
        }
    }

    pub(super) fn lookup(&self, key: &Key) -> Result<&Declaration> {
        self.sites
            .get(key)
            .context("Test instance has no exact declaration in selected sources")
    }

    pub(super) fn observe(
        &mut self,
        key: &Key,
        id: String,
        name: String,
        outcome: &'static str,
    ) -> Result<()> {
        ensure!(
            Instant::now() < self.deadline && self.cases.len() < 50_000,
            "Test inventory exceeded time or 50000 instance budget"
        );
        let decl = self
            .sites
            .get_mut(key)
            .context("Unresolved test instance")?;
        decl.seen = true;
        if matches!(decl.site.form, Form::Node { suite: true, .. }) {
            return Ok(());
        }
        validate_text(&id, "runner instance ID")?;
        validate_text(&name, "runner test name")?;
        ensure!(
            self.ids.insert(id.clone()),
            "Duplicate runner instance ID: {id}"
        );
        self.budget.push(
            &mut self.cases,
            Instance {
                id,
                name,
                outcome,
                file: decl.file.clone(),
                line: decl.site.line,
                column: (decl.site.column > 0).then_some(decl.site.column),
                symbol: decl.site.symbol.clone(),
            },
        )
    }
}

pub(super) fn validate_text(value: &str, field: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty() && value.len() <= 4096 && !value.contains(['\0', '\r', '\n']),
        "Invalid or oversized {field}"
    );
    Ok(())
}
