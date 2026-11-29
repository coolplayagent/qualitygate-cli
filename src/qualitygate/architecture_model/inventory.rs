//! Validate a bounded architecture inventory and compile its path selectors once.
use super::model::{Direction, Edge, Element, Interface, Inventory, Settings, ValidationErrors};
use anyhow::Result;
use globset::{Glob, GlobBuilder, GlobSet, GlobSetBuilder};
use serde::Deserialize;
use serde_norway::Value;
use std::{borrow::Cow, collections::BTreeSet};

#[cfg(test)]
#[path = "inventory_tests.rs"]
mod tests;

#[derive(Debug, Clone)]
pub struct Compiled {
    inventory: Inventory,
    path: String,
    source_paths: GlobSet,
    element_paths: GlobSet,
    // GlobSet returns pattern indices. Multiple patterns can belong to one element.
    owners: Vec<usize>,
    require_mapping: bool,
    digest: String,
}

// Keep records separate so a malformed entry does not hide errors in other rows.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tables {
    schema_version: u32,
    elements: Vec<Value>,
    #[serde(default)]
    interfaces: Vec<Value>,
    #[serde(default)]
    edges: Vec<Value>,
}

// Read each field independently. A malformed sibling cannot hide a declared ID
// or prevent the remaining paths and references from being checked.
struct Row<'a> {
    value: &'a Value,
    location: Cow<'a, str>,
}

impl<'a> Row<'a> {
    fn read(
        value: &'a Value,
        table: &str,
        index: usize,
        allowed: &[&str],
        errors: &mut ValidationErrors,
    ) -> Option<Self> {
        let location = value
            .get("id")
            .and_then(Value::as_str)
            .map_or_else(|| Cow::Owned(format!("{table}[{index}]")), Cow::Borrowed);
        let Some(mapping) = value.as_mapping() else {
            errors.push(
                "architecture.invalid_inventory",
                &location,
                "Expected a mapping",
            );
            return None;
        };
        for key in mapping.keys() {
            let name = key.as_str().unwrap_or("<non-string>");
            if !allowed.contains(&name) {
                errors.push(
                    "architecture.invalid_inventory",
                    &location,
                    format!("Unknown {table} field: {name}"),
                );
            }
        }
        Some(Self { value, location })
    }

    fn text(&self, name: &str, errors: &mut ValidationErrors) -> Option<&'a str> {
        let text = self.value.get(name).and_then(Value::as_str);
        if text.is_none() {
            errors.push(
                "architecture.invalid_inventory",
                &self.location,
                format!("Field {name} requires a string"),
            );
        }
        text
    }

    fn kind(&self, errors: &mut ValidationErrors) -> Option<&'a str> {
        let kind = self.text("kind", errors)?;
        validate_kind(kind, &self.location, errors);
        Some(kind)
    }
}

impl Compiled {
    pub fn load(settings: &Settings, bytes: &[u8]) -> Result<Self> {
        let source_paths = source_paths(settings)?;
        let tables = decode_tables(bytes)?;

        let mut errors = ValidationErrors::default();
        let mut ids = BTreeSet::new();
        let mut elements = Vec::new();
        let mut owners = Vec::new();
        let mut patterns = GlobSetBuilder::new();
        for (index, raw) in tables.elements.into_iter().enumerate() {
            let Some(row) = Row::read(
                &raw,
                "elements",
                index,
                &["id", "kind", "paths"],
                &mut errors,
            ) else {
                continue;
            };
            let id = row.text("id", &mut errors);
            if let Some(id) = id {
                validate_id(id, &mut ids, "architecture.duplicate_element", &mut errors);
            }
            let kind = row.kind(&mut errors);
            let Some(raw_paths) = raw
                .get("paths")
                .and_then(Value::as_sequence)
                .filter(|paths| !paths.is_empty())
            else {
                errors.push(
                    "architecture.invalid_inventory",
                    &row.location,
                    "Element requires a nonempty paths list",
                );
                continue;
            };
            let mut paths = Vec::new();
            for raw_path in raw_paths {
                let Some(path) = raw_path.as_str() else {
                    errors.push(
                        "architecture.invalid_inventory",
                        &row.location,
                        "Each element path must be a string",
                    );
                    continue;
                };
                if let Some(glob) = pattern(path, &row.location, &mut errors) {
                    patterns.add(glob);
                    owners.push(elements.len());
                    paths.push(path.to_owned());
                }
            }
            if let (Some(id), Some(kind)) = (id, kind) {
                elements.push(Element {
                    id: id.to_owned(),
                    kind: kind.to_owned(),
                    paths,
                });
            }
        }

        let interfaces = decode_interfaces(tables.interfaces, &ids, &mut errors);
        let edges = decode_edges(tables.edges, &ids, &mut errors);
        errors.finish()?;
        Ok(Self {
            path: settings.path.clone(),
            inventory: Inventory {
                schema_version: tables.schema_version,
                elements,
                interfaces,
                edges,
            },
            source_paths,
            element_paths: compile(patterns, "elements")?,
            owners,
            require_mapping: settings.require_mapping,
            digest: crate::domain::digest::sha256(bytes),
        })
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn matching(&self, path: &str) -> Vec<String> {
        let owners: BTreeSet<_> = self
            .element_paths
            .matches(path)
            .into_iter()
            .map(|pattern| &self.inventory.elements[self.owners[pattern]].id)
            .collect();
        owners.into_iter().cloned().collect()
    }

    pub fn in_scope(&self, path: &str) -> bool {
        self.source_paths.is_match(path)
    }
    pub fn elements(&self) -> usize {
        self.inventory.elements.len()
    }
    pub fn interfaces(&self) -> usize {
        self.inventory.interfaces.len()
    }
    pub fn require_mapping(&self) -> bool {
        self.require_mapping
    }
    pub fn digest(&self) -> &str {
        &self.digest
    }
    pub fn inventory(&self) -> &Inventory {
        &self.inventory
    }
}

fn decode_tables(bytes: &[u8]) -> Result<Tables> {
    if bytes.len() > crate::config::MAX_CONFIG_BYTES {
        return Err(ValidationErrors::single(
            "architecture.inventory_limit",
            "architecture.path",
            "Architecture inventory exceeds 1 MiB",
        )
        .into());
    }
    let value = crate::check_planning::yaml_budget::value(bytes).map_err(|error| {
        let mut errors = ValidationErrors::single(
            "architecture.invalid_inventory",
            "architecture.path",
            error.to_string(),
        );
        if let Some((line, column)) = error.location() {
            errors.diagnostics[0].line = Some(line);
            errors.diagnostics[0].column = Some(column);
        }
        errors
    })?;
    let tables: Tables = serde_norway::from_value(value).map_err(|error| {
        ValidationErrors::single(
            "architecture.invalid_inventory",
            "architecture.path",
            error.to_string(),
        )
    })?;
    let mut errors = ValidationErrors::default();
    if tables.schema_version != 1 {
        errors.push(
            "architecture.invalid_inventory",
            "schema_version",
            "Architecture inventory requires schema_version 1",
        );
    }
    if !(1..=256).contains(&tables.elements.len()) {
        errors.push(
            "architecture.inventory_limit",
            "elements",
            "Architecture inventory needs 1..256 elements",
        );
    }
    if tables.edges.len() > 1024 {
        errors.push(
            "architecture.inventory_limit",
            "edges",
            "Architecture inventory exceeds 1024 edges",
        );
    }
    errors.finish()?;
    Ok(tables)
}

fn decode_interfaces(
    rows: Vec<Value>,
    ids: &BTreeSet<String>,
    errors: &mut ValidationErrors,
) -> Vec<Interface> {
    let mut interface_ids = BTreeSet::new();
    let mut interfaces = Vec::new();
    for (index, raw) in rows.into_iter().enumerate() {
        let Some(row) = Row::read(
            &raw,
            "interfaces",
            index,
            &["id", "element", "direction"],
            errors,
        ) else {
            continue;
        };
        let id = row.text("id", errors);
        if let Some(id) = id {
            validate_id(
                id,
                &mut interface_ids,
                "architecture.duplicate_interface",
                errors,
            );
            if ids.contains(id) {
                errors.push(
                    "architecture.duplicate_interface",
                    id,
                    "Interface ID also identifies an element",
                );
            }
        }
        let element = row.text("element", errors);
        if let Some(element) = element {
            check_reference(element, &row.location, ids, errors);
        }
        let Some(direction) = raw
            .get("direction")
            .and_then(|value| Direction::deserialize(value).ok())
        else {
            errors.push(
                "architecture.interface_direction",
                &row.location,
                "Interface direction must be provided or required",
            );
            continue;
        };
        if let (Some(id), Some(element)) = (id, element) {
            interfaces.push(Interface {
                id: id.to_owned(),
                element: element.to_owned(),
                direction,
            });
        }
    }

    interfaces
}

fn decode_edges(
    rows: Vec<Value>,
    ids: &BTreeSet<String>,
    errors: &mut ValidationErrors,
) -> Vec<Edge> {
    let mut edges = Vec::new();
    for (index, raw) in rows.into_iter().enumerate() {
        let Some(row) = Row::read(&raw, "edges", index, &["from", "to", "kind"], errors) else {
            continue;
        };
        let kind = row.kind(errors);
        let from = row.text("from", errors);
        let to = row.text("to", errors);
        for id in [from, to].into_iter().flatten() {
            check_reference(id, id, ids, errors);
        }
        if let (Some(kind), Some(from), Some(to)) = (kind, from, to) {
            edges.push(Edge {
                kind: kind.to_owned(),
                from: from.to_owned(),
                to: to.to_owned(),
            });
        }
    }
    edges
}

fn validate_id(
    id: &str,
    seen: &mut BTreeSet<String>,
    duplicate: &str,
    errors: &mut ValidationErrors,
) {
    if crate::constraint_coverage::constraints::id(id).is_err() {
        errors.push(
            "architecture.invalid_inventory",
            id,
            "Invalid architecture ID",
        );
    } else if !seen.insert(id.to_owned()) {
        errors.push(duplicate, id, "Duplicate architecture ID");
    }
}

fn validate_kind(kind: &str, field: &str, errors: &mut ValidationErrors) {
    if kind.trim().is_empty() || kind.chars().any(char::is_control) {
        errors.push(
            "architecture.invalid_inventory",
            field,
            "Architecture kind must be nonempty text without control characters",
        );
    }
}

fn check_reference(id: &str, field: &str, ids: &BTreeSet<String>, errors: &mut ValidationErrors) {
    if !ids.contains(id) {
        errors.push(
            "architecture.unknown_element",
            field,
            format!("Unknown architecture element: {id}"),
        );
    }
}

fn normalized(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(':')
        && crate::paths::relative(path.as_ref()).is_ok_and(|normalized| normalized == path)
}

fn pattern(path: &str, field: &str, errors: &mut ValidationErrors) -> Option<Glob> {
    if !normalized(path) {
        errors.push(
            "architecture.path_escape",
            field,
            "Architecture path must be normalized and repository-relative",
        );
        return None;
    }
    if path.len() > 1024 {
        errors.push(
            "architecture.invalid_glob",
            field,
            "Architecture glob exceeds 1024 bytes",
        );
        return None;
    }
    GlobBuilder::new(path)
        .literal_separator(true)
        .build()
        .map_err(|error| errors.push("architecture.invalid_glob", field, error.to_string()))
        .ok()
}

fn compile(patterns: GlobSetBuilder, field: &str) -> Result<GlobSet> {
    Ok(patterns.build().map_err(|error| {
        ValidationErrors::single("architecture.invalid_glob", field, error.to_string())
    })?)
}

fn source_paths(settings: &Settings) -> Result<GlobSet> {
    let mut errors = ValidationErrors::default();
    if !normalized(&settings.path) {
        errors.push(
            "architecture.path_escape",
            "architecture.path",
            "Inventory path must be a normalized repository-relative file",
        );
    }
    if settings.source_paths.is_empty() {
        errors.push(
            "architecture.invalid_inventory",
            "architecture.source_paths",
            "source_paths requires a nonempty list of globs",
        );
    }
    let mut paths = GlobSetBuilder::new();
    for path in &settings.source_paths {
        if let Some(glob) = pattern(path, "architecture.source_paths", &mut errors) {
            paths.add(glob);
        }
    }
    errors.finish()?;
    compile(paths, "architecture.source_paths")
}

pub(crate) fn validate_settings(settings: &Settings) -> Result<()> {
    source_paths(settings).map(|_| ())
}
