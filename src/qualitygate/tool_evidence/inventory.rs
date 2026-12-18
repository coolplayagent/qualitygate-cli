//! Bind file-local functions to producer namespaces. Consumers can check the
//! declared functions and ranges without inferring a producer's crate layout.

use super::contracts::{
    Inventory, InventoryEntry, Location, MAX_FACT_BYTES, MAX_RECORDS, MAX_SOURCE_BYTES,
    validate_path, validate_text,
};
use crate::source_analysis::{
    rust_functions::{self, Functions},
    syntax,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, Instant},
};

pub fn expected_inventory(
    spec: &super::contracts::OutputSpec,
    sources: &BTreeMap<String, Vec<u8>>,
) -> Result<Inventory> {
    spec.validate()?;
    let requested: BTreeSet<_> = spec.paths.iter().collect();
    let actual: BTreeSet<_> = sources.keys().collect();
    ensure!(
        requested == actual,
        "Snapshot sources do not match declared tool inventory"
    );
    rust_inventory(sources, &spec.crate_root, &spec.crate_name)
}

/// `crate_root` is repository-relative (empty for the repository root). Inputs
/// must already come from the selected snapshot; this function performs no I/O.
pub fn rust_inventory(
    sources: &BTreeMap<String, Vec<u8>>,
    crate_root: &str,
    crate_name: &str,
) -> Result<Inventory> {
    validate_text(crate_name)?;
    ensure!(
        crate_name
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || v == b'_'),
        "Invalid Rust crate name"
    );
    if !crate_root.is_empty() {
        validate_path(crate_root)?;
    }
    ensure!(
        sources.len() <= MAX_RECORDS,
        "Source file inventory exceeds bound"
    );
    let mut scan = Scan::new(Instant::now() + Duration::from_secs(30))?;
    let mut entities = Vec::new();
    let mut identity = BTreeSet::new();
    let mut text_bytes = 0usize;
    for (file, bytes) in sources {
        validate_path(file)?;
        let functions = scan.file(file, bytes, None)?;
        let module = file_modules(file, crate_root, crate_name)?.join("::");
        for function in &functions.entries {
            let (qualifier, name) = function.parts();
            let symbol = format!("{module}::{}", function.symbol);
            validate_text(&symbol)?;
            let namespace = if qualifier.is_empty() {
                module.clone()
            } else {
                format!("{module}::{qualifier}")
            };
            text_bytes =
                text_bytes.saturating_add(namespace.len() + name.len() + file.len() + symbol.len());
            ensure!(
                text_bytes <= MAX_FACT_BYTES,
                "Inventory text exceeds fact budget"
            );
            ensure!(
                identity.insert((namespace.clone(), name.to_owned())),
                "Ambiguous upstream namespace/function identity: {symbol}"
            );
            entities.push(InventoryEntry {
                namespace,
                name: name.to_owned(),
                location: Location {
                    file: file.clone(),
                    start_line: function.start_line,
                    end_line: function.end_line,
                    symbol,
                },
            });
        }
    }
    scan.check_deadline()?;
    Ok(Inventory {
        files: sources.keys().cloned().collect(),
        entities,
    })
}

/// Each acquisition charges the original source bytes, node visits and functions
/// even when the syntax cache already holds the file's complete function list.
pub(crate) struct Scan {
    parser: tree_sitter::Parser,
    deadline: Instant,
    bytes: usize,
    remaining: usize,
    functions: usize,
}

impl Scan {
    pub(crate) fn new(deadline: Instant) -> Result<Self> {
        Ok(Self {
            parser: rust_functions::parser()?,
            deadline,
            bytes: 0,
            remaining: 500_000,
            functions: 0,
        })
    }

    pub(crate) fn check_deadline(&self) -> Result<()> {
        ensure!(
            Instant::now() < self.deadline,
            "Inventory validation deadline exceeded"
        );
        Ok(())
    }

    fn file(
        &mut self,
        path: &str,
        bytes: &[u8],
        cache: Option<&syntax::Cache>,
    ) -> Result<Arc<Functions>> {
        self.check_deadline()?;
        ensure!(
            path.ends_with(".rs"),
            "Native tool inventory supports Rust source files only"
        );
        self.bytes = self.bytes.saturating_add(bytes.len());
        ensure!(
            self.bytes <= MAX_SOURCE_BYTES,
            "Source inventory exceeds 32 MiB"
        );
        let functions = syntax::cached_rust_functions(cache, path, bytes, self.deadline, || {
            rust_functions::collect(&mut self.parser, path, bytes, self.remaining, self.deadline)
        })?;
        self.remaining = self
            .remaining
            .checked_sub(functions.visited)
            .context("Tool inventory work budget exceeded")?;
        self.functions = self.functions.saturating_add(functions.entries.len());
        ensure!(
            self.functions <= MAX_RECORDS,
            "Function inventory exceeds bound"
        );
        Ok(functions)
    }

    /// Both lists are ordered by inclusive range then symbol. The crate and
    /// file module prefix is constant for a file and absent from local syntax.
    pub(crate) fn verify(
        &mut self,
        path: &str,
        bytes: &[u8],
        cache: Option<&syntax::Cache>,
        claims: &[&InventoryEntry],
    ) -> Result<()> {
        let functions = self.file(path, bytes, cache)?;
        ensure!(
            functions.entries.len() == claims.len(),
            "Rust function inventory differs from snapshot at {path}"
        );
        let mut prefix = None;
        for (item, claim) in functions.entries.iter().zip(claims) {
            let location = &claim.location;
            ensure!(
                location.start_line == item.start_line && location.end_line == item.end_line,
                "Rust function inventory differs from snapshot lines at {path}:{}",
                item.start_line
            );
            let base = location
                .symbol
                .strip_suffix(&item.symbol)
                .and_then(|prefix| prefix.strip_suffix("::"))
                .filter(|base| !base.is_empty())
                .context("Tool symbol differs from Rust function inventory")?;
            ensure!(
                claim.name == item.parts().1
                    && location.symbol == format!("{}::{}", claim.namespace, claim.name)
                    && *prefix.get_or_insert(base) == base,
                "Inconsistent function identity in Rust inventory: {path}"
            );
        }
        self.check_deadline()
    }
}

fn file_modules(file: &str, root: &str, name: &str) -> Result<Vec<String>> {
    let relative = if root.is_empty() {
        file
    } else {
        file.strip_prefix(&format!("{root}/"))
            .context("Source is outside its declared crate root")?
    };
    let relative = relative.strip_prefix("src/").unwrap_or(relative);
    if matches!(relative, "lib.rs" | "main.rs") {
        return Ok(vec![name.to_string()]);
    }
    let mut parts: Vec<String> = relative.split('/').map(str::to_owned).collect();
    let last = parts.pop().context("Missing file name")?;
    if last != "mod.rs" {
        parts.push(
            last.strip_suffix(".rs")
                .context("Expected Rust file")?
                .to_string(),
        );
    }
    if parts.first().is_some_and(|v| v == "bin") && parts.len() >= 2 {
        parts.remove(0);
    } else {
        parts.insert(0, name.to_string());
    }
    Ok(parts)
}

#[cfg(test)]
#[path = "inventory_tests.rs"]
mod tests;
