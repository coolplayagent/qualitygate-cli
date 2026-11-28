//! Validate a bounded architecture inventory and compile its path selectors once.
use super::model::{Direction, Edge, Element, Interface, Inventory, Settings, ValidationErrors};
use anyhow::Result;
use globset::{Glob, GlobBuilder, GlobSet, GlobSetBuilder};
use serde::{Deserialize, de::DeserializeOwned};
use serde_norway::Value;
use std::collections::BTreeSet;

#[cfg(test)]
#[path = "inventory_tests.rs"]
mod tests;

#[derive(Debug, Clone)]
pub struct Compiled {
    inventory: Inventory,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InterfaceFields {
    id: String,
    element: String,
    direction: Option<Value>,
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
            let Some(element) = row::<Element>(raw, "elements", index, &mut errors) else {
                continue;
            };
            validate_id(
                &element.id,
                &mut ids,
                "architecture.duplicate_element",
                &mut errors,
            );
            validate_kind(&element.kind, &element.id, &mut errors);
            if element.paths.is_empty() {
                errors.push(
                    "architecture.invalid_inventory",
                    &element.id,
                    "Element requires a nonempty paths list",
                );
            }
            for path in &element.paths {
                if let Some(glob) = pattern(path, &element.id, &mut errors) {
                    patterns.add(glob);
                    owners.push(elements.len());
                }
            }
            elements.push(element);
        }

        let interfaces = decode_interfaces(tables.interfaces, &ids, &mut errors);
        let edges = decode_edges(tables.edges, &ids, &mut errors);
        errors.finish()?;
        Ok(Self {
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
        let Some(fields) = row::<InterfaceFields>(raw, "interfaces", index, errors) else {
            continue;
        };
        validate_id(
            &fields.id,
            &mut interface_ids,
            "architecture.duplicate_interface",
            errors,
        );
        if ids.contains(&fields.id) {
            errors.push(
                "architecture.duplicate_interface",
                &fields.id,
                "Interface ID also identifies an element",
            );
        }
        check_reference(&fields.element, &fields.id, ids, errors);
        let Some(direction) = fields
            .direction
            .and_then(|value| serde_norway::from_value::<Direction>(value).ok())
        else {
            errors.push(
                "architecture.interface_direction",
                &fields.id,
                "Interface direction must be provided or required",
            );
            continue;
        };
        interfaces.push(Interface {
            id: fields.id,
            element: fields.element,
            direction,
        });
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
        let Some(edge) = row::<Edge>(raw, "edges", index, errors) else {
            continue;
        };
        validate_kind(&edge.kind, &format!("edges[{index}].kind"), errors);
        for id in [&edge.from, &edge.to] {
            check_reference(id, id, ids, errors);
        }
        edges.push(edge);
    }
    edges
}

fn row<T: DeserializeOwned>(
    value: Value,
    table: &str,
    index: usize,
    errors: &mut ValidationErrors,
) -> Option<T> {
    let field = value
        .get("id")
        .and_then(Value::as_str)
        .map(|id| id.chars().take(256).collect())
        .unwrap_or_else(|| format!("{table}[{index}]"));
    serde_norway::from_value(value)
        .map_err(|error| errors.push("architecture.invalid_inventory", &field, error.to_string()))
        .ok()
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
