//! Compare observed, snapshot-local source dependencies to the selected architecture inventory.
use super::graph_cycles::{self, Edge};
use crate::{
    adapters::diagnostic_budget::BuiltinResult,
    architecture_model::inventory::Compiled,
    domain::{
        Diagnostic, ExecutionStatus, Range,
        rule_parameters::{DependencyGraphParameters, GraphUndeclared},
    },
    report_evidence::report::diagnostic,
    snapshot::{ScopeIndex, Snapshot},
    source_analysis::graph_imports::{self, ImportEvent, Resolution},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

#[derive(Clone, Copy)]
struct Limits {
    files: usize,
    observations: usize,
    nodes: usize,
    edges: usize,
    diagnostics: usize,
}

const LIMITS: Limits = Limits {
    files: 10_000,
    observations: 100_000,
    nodes: 10_000,
    edges: 100_000,
    diagnostics: crate::domain::MAX_DIAGNOSTICS,
};

#[derive(Clone)]
struct Location<'a> {
    source: &'a str,
    range: Range,
    target: &'a str,
}

impl Location<'_> {
    fn order(&self) -> (&str, usize, usize, &str) {
        (
            self.source,
            self.range.start_line,
            self.range.end_line,
            self.target,
        )
    }
}

struct Observed<'a> {
    first: Location<'a>,
    selected: Option<Location<'a>>,
    count: usize,
}

struct Graph<'a> {
    snapshot: &'a Snapshot,
    scope: ScopeIndex<'a>,
    model: &'a Compiled,
    ids: Vec<&'a str>,
    owners: BTreeMap<&'a str, Option<usize>>,
    packages: BTreeMap<&'a str, Option<usize>>,
    edges: BTreeMap<Edge, Observed<'a>>,
    files: usize,
    observations: usize,
    unresolved: usize,
    external: usize,
    resolved: usize,
    unmapped_files: usize,
    unresolved_examples: Vec<Value>,
}

impl<'a> Graph<'a> {
    fn new(snapshot: &'a Snapshot, model: &'a Compiled) -> Self {
        let mut ids: Vec<_> = model
            .inventory()
            .elements
            .iter()
            .map(|e| e.id.as_str())
            .collect();
        ids.sort_unstable();
        Self {
            snapshot,
            scope: snapshot.scope_index(),
            model,
            ids,
            owners: BTreeMap::new(),
            packages: BTreeMap::new(),
            edges: BTreeMap::new(),
            files: 0,
            observations: 0,
            unresolved: 0,
            external: 0,
            resolved: 0,
            unmapped_files: 0,
            unresolved_examples: Vec::new(),
        }
    }

    // Keep references to interned snapshot keys, including on dense graphs with long paths.
    fn path(&self, name: &str) -> Result<&'a str> {
        self.snapshot
            .files
            .get_key_value(name)
            .map(|(path, _)| path.as_str())
            .context("Resolved dependency path is absent from the selected snapshot")
    }

    fn owner(&mut self, path: &'a str) -> Result<Option<usize>> {
        if let Some(owner) = self.owners.get(path) {
            return Ok(*owner);
        }
        if !self.model.in_scope(path) {
            return Ok(None);
        }
        let matches = self.model.matching(path);
        let index = match matches.as_slice() {
            [] => None,
            [id] => Some(
                self.ids
                    .binary_search(&id.as_str())
                    .expect("compiled element"),
            ),
            _ => anyhow::bail!("ambiguous element mapping for {path}: {matches:?}"),
        };
        self.owners.insert(path, index);
        Ok(index)
    }

    fn file(&mut self, path: &str, limits: Limits) -> Result<()> {
        self.files += 1;
        ensure!(
            self.files <= limits.files,
            "graph budget exceeded: source files"
        );
        if self.owner(self.path(path)?)?.is_none() {
            self.unmapped_files += 1;
        }
        Ok(())
    }

    fn unresolved(&mut self, source: &str, range: &Range, reason: &str) {
        self.unresolved += 1;
        if self.unresolved_examples.len() < 8 {
            self.unresolved_examples
                .push(json!({"file":source,"range":range,"reason":reason}));
        }
    }

    // A package target has a single architecture owner only if every package member agrees.
    fn package(&mut self, members: &[&str], end: Instant) -> Result<Option<(usize, &'a str)>> {
        let first = self.path(members.first().context("Resolved empty package")?)?;
        if let Some(owner) = self.packages.get(first) {
            return Ok(owner.map(|owner| (owner, first)));
        }
        let mut owner = self.owner(first)?;
        for &path in &members[1..] {
            graph_cycles::deadline(end)?;
            if owner.is_none() || self.owner(self.path(path)?)? != owner {
                owner = None;
                break;
            }
        }
        self.packages.insert(first, owner);
        Ok(owner.map(|owner| (owner, first)))
    }

    fn observe(&mut self, event: ImportEvent<'_>, limits: Limits, end: Instant) -> Result<()> {
        self.observations += 1;
        ensure!(
            self.observations <= limits.observations,
            "graph budget exceeded: observed imports"
        );
        let source = self.path(event.source)?;
        let target = match event.target {
            Resolution::External => {
                self.external += 1;
                return Ok(());
            }
            Resolution::Unresolved => {
                self.unresolved(source, &event.range, "unresolved_import");
                return Ok(());
            }
            Resolution::Internal(path) => {
                if !self.model.in_scope(path) {
                    self.unresolved(source, &event.range, "target_outside_source_paths");
                    return Ok(());
                }
                let path = self.path(path)?;
                self.owner(path)?.map(|owner| (owner, path))
            }
            Resolution::Package(paths) => self.package(paths, end)?,
        };
        let (Some(from), Some((to, path))) = (self.owner(source)?, target) else {
            self.unresolved(source, &event.range, "unresolved_element_mapping");
            return Ok(());
        };
        self.resolved += 1;
        if from == to {
            return Ok(());
        }
        ensure!(
            self.edges.len() < limits.edges || self.edges.contains_key(&(from, to)),
            "graph budget exceeded: directed edges"
        );
        let selected = self
            .scope
            .selects_diagnostic(Some(source), Some(&event.range));
        let occurrence = Location {
            source,
            range: event.range,
            target: path,
        };
        let edge = self.edges.entry((from, to)).or_insert_with(|| Observed {
            first: occurrence.clone(),
            selected: None,
            count: 0,
        });
        edge.count += 1;
        if occurrence.order() < edge.first.order() {
            edge.first = occurrence.clone();
        }
        if selected
            && edge
                .selected
                .as_ref()
                .is_none_or(|old| occurrence.order() < old.order())
        {
            edge.selected = Some(occurrence);
        }
        Ok(())
    }

    fn collect(&mut self, limits: Limits, end: Instant) -> Result<()> {
        let (snapshot, model) = (self.snapshot, self.model);
        let graph = RefCell::new(self);
        graph_imports::scan(
            snapshot,
            |path| model.in_scope(path),
            end,
            |path| graph.borrow_mut().file(path, limits),
            |event| graph.borrow_mut().observe(event, limits, end),
        )
    }

    fn metadata(&self, result: &mut BuiltinResult, params: &DependencyGraphParameters) {
        let denominator = self.unresolved + self.resolved;
        for (key, value) in [
            ("source_files", json!(self.files)),
            ("observed_imports", json!(self.observations)),
            ("resolved_internal_imports", json!(self.resolved)),
            ("external_imports", json!(self.external)),
            ("unresolved_imports", json!(self.unresolved)),
            ("unresolved_denominator", json!(denominator)),
            (
                "max_unresolved_percent",
                json!(params.max_unresolved_percent),
            ),
            ("unmapped_source_files", json!(self.unmapped_files)),
            ("unresolved_examples", json!(self.unresolved_examples)),
            ("elements", json!(self.ids.len())),
            ("observed_element_edges", json!(self.edges.len())),
            ("model_digest", json!(self.model.digest())),
        ] {
            result.metadata.insert(key.into(), value);
        }
        result.matched_entities = self.files;
    }

    fn hop(&self, edge: Edge, location: &Location<'_>) -> Value {
        json!({"from":self.ids[edge.0], "to":self.ids[edge.1], "file":location.source,
               "range":location.range, "target_file":location.target, "occurrences":self.edges[&edge].count})
    }

    fn findings(
        &self,
        result: &mut BuiltinResult,
        params: &DependencyGraphParameters,
        policy_anchor: Option<&str>,
        limits: Limits,
        end: Instant,
    ) -> Result<()> {
        let allowed: BTreeSet<_> = self
            .model
            .inventory()
            .edges
            .iter()
            .filter(|edge| edge.kind == "uses")
            .map(|edge| (edge.from.as_str(), edge.to.as_str()))
            .collect();
        let mut adjacency = vec![Vec::new(); self.ids.len()];
        let mut selected = BTreeSet::new();
        let mut diagnostics = Vec::new();
        let mut incomplete = false;
        let mut emit = |finding: Diagnostic| {
            ensure!(
                diagnostics.len() < limits.diagnostics,
                "graph budget exceeded: diagnostic count"
            );
            result
                .push_buffered(&mut diagnostics, finding)
                .context("graph budget exceeded: diagnostic output")
        };
        for (&edge @ (u, v), observed) in &self.edges {
            graph_cycles::deadline(end)?;
            adjacency[u].push(v);
            let location = observed
                .selected
                .as_ref()
                .or(policy_anchor.map(|_| &observed.first));
            let Some(location) = location else { continue };
            selected.insert(edge);
            let (from, to) = (self.ids[u], self.ids[v]);
            if allowed.contains(&(from, to)) {
                continue;
            }
            let reverse = params
                .layers
                .get(from)
                .zip(params.layers.get(to))
                .is_some_and(|(left, right)| left > right);
            let classification = if reverse {
                "reverse_dependency"
            } else {
                "undeclared"
            };
            incomplete |= !reverse && params.undeclared == GraphUndeclared::Incomplete;
            let (file, range) = anchor(observed.selected.as_ref(), policy_anchor);
            let mut evidence = self.hop(edge, location);
            evidence["classification"] = json!(classification);
            emit(diagnostic(
                &result.id,
                Some(file),
                range,
                format!("{classification}: {from} → {to}"),
                evidence,
                "Review the import direction and declared uses edges.",
                &format!("{classification}:{from}:{to}"),
            ))?;
        }
        graph_cycles::enumerate(&adjacency, &selected, end, |cycle| {
            let ids: Vec<_> = cycle.iter().map(|&index| self.ids[index]).collect();
            let mut hops = Vec::with_capacity(cycle.len() - 1);
            let mut selected_location = None;
            for endpoints in cycle.windows(2) {
                let edge = (endpoints[0], endpoints[1]);
                let observed = &self.edges[&edge];
                if selected_location.is_none() {
                    selected_location = observed.selected.as_ref();
                }
                hops.push(self.hop(edge, observed.selected.as_ref().unwrap_or(&observed.first)));
            }
            let (file, range) = anchor(selected_location, policy_anchor);
            emit(diagnostic(
                &result.id,
                Some(file),
                range,
                format!("Dependency cycle: {}", ids.join(" → ")),
                json!({"classification":"cycle","cycle":ids,"hops":hops}),
                "Remove a dependency from the observed cycle.",
                &format!("cycle:{}", ids.join(":")),
            ))
        })?;
        graph_cycles::deadline(end)?;
        result.diagnostics = diagnostics;
        if incomplete {
            result.block(
                ExecutionStatus::Blocked,
                "undeclared dependency requires complete declarations",
            );
        }
        Ok(())
    }
}

fn anchor<'a>(
    location: Option<&Location<'a>>,
    policy: Option<&'a str>,
) -> (&'a str, Option<Range>) {
    match location {
        Some(location) => (location.source, Some(location.range.clone())),
        None => (
            policy.expect("only attributable findings are enumerated"),
            None,
        ),
    }
}

pub(crate) fn evaluate(
    result: &mut BuiltinResult,
    snapshot: &Snapshot,
    model: &Compiled,
    policy_anchor: Option<&str>,
    params: &DependencyGraphParameters,
) -> Result<()> {
    evaluate_with(
        result,
        snapshot,
        model,
        policy_anchor,
        params,
        LIMITS,
        result.deadline(),
    )
}

fn evaluate_with(
    result: &mut BuiltinResult,
    snapshot: &Snapshot,
    model: &Compiled,
    policy_anchor: Option<&str>,
    params: &DependencyGraphParameters,
    limits: Limits,
    end: Instant,
) -> Result<()> {
    graph_cycles::deadline(end)?;
    let mut graph = Graph::new(snapshot, model);
    ensure!(
        graph.ids.len() <= limits.nodes,
        "graph budget exceeded: element nodes"
    );
    let collected = graph.collect(limits, end);
    graph.metadata(result, params);
    result.metadata.insert(
        "import_collection_complete".into(),
        json!(collected.is_ok()),
    );
    collected?;
    ensure!(
        graph.unresolved * 100
            <= (graph.resolved + graph.unresolved) * usize::from(params.max_unresolved_percent),
        "unresolved import ratio exceeds {}% ({}/{})",
        params.max_unresolved_percent,
        graph.unresolved,
        graph.resolved + graph.unresolved
    );
    graph.findings(result, params, policy_anchor, limits, end)
}

#[cfg(test)]
#[path = "dependency_graph_tests.rs"]
mod tests;
