//! Resolve report paths against immutable inputs without repeatedly scanning them.

use crate::{paths, snapshot::Snapshot};
use anyhow::{Result, bail};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashMap, hash_map::Entry},
    path::{Path, PathBuf},
};

pub(crate) struct Sources<'a> {
    snapshot: &'a Snapshot,
    workspace: &'a Path,
    exact_cwd: Option<PathBuf>,
    current: Option<Vec<&'a str>>,
    baseline: Option<Vec<&'a str>>,
    renames: Option<BTreeMap<&'a str, &'a str>>,
    last: Option<(bool, &'a str)>,
    line_counts: HashMap<(bool, &'a str), usize>,
}

impl<'a> Sources<'a> {
    pub(crate) fn new(snapshot: &'a Snapshot, workspace: &'a Path) -> Self {
        Self {
            snapshot,
            workspace,
            exact_cwd: None,
            current: None,
            baseline: None,
            renames: None,
            last: None,
            line_counts: HashMap::new(),
        }
    }

    pub(crate) fn with_exact_cwd(mut self, cwd: &str) -> Self {
        self.exact_cwd = Some(PathBuf::from(cwd));
        self
    }

    pub(crate) fn map(&mut self, file: &str, base: bool) -> Result<&'a str> {
        let files = if base {
            &self.snapshot.base_files
        } else {
            &self.snapshot.files
        };
        let path = Path::new(file.strip_prefix("file://").unwrap_or(file));
        let relative = if let Some(cwd) = &self.exact_cwd {
            // Javac retains the source argument's path. A filename relative
            // to the command's cwd must not resolve to a same-named file elsewhere.
            paths::from_native(&cwd.join(path))?
        } else {
            let path = path
                .strip_prefix(self.workspace)
                .or_else(|_| path.strip_prefix(&self.snapshot.root))
                .unwrap_or(path);
            // Reuse only a previously validated canonical name on the same side.
            // Compare the bytes before component normalization. Path equality can
            // otherwise fold distinct spellings such as repeated separators.
            if let Some((side, name)) = self.last
                && side == base
                && path.to_str() == Some(name)
            {
                return Ok(name);
            }
            paths::from_native(path)?
        };
        if let Some((name, _)) = files.get_key_value(&relative) {
            self.last = Some((base, name));
            return Ok(name);
        }
        if self.exact_cwd.is_some() {
            bail!(
                "Report path does not match a checked source relative to the command directory: {file}"
            );
        }
        let index = if base {
            &mut self.baseline
        } else {
            &mut self.current
        };
        let names = index.get_or_insert_with(|| {
            let mut names: Vec<_> = files.keys().map(String::as_str).collect();
            names.sort_unstable_by(|left, right| reversed(left, right));
            names
        });
        // Reversed byte ordering groups suffixes contiguously. The leading slash
        // requires a component boundary; a second match proves ambiguity.
        let suffix = format!("/{relative}");
        let first = names.partition_point(|name| reversed(name, &suffix).is_lt());
        if let Some(name) = names.get(first)
            && name.ends_with(&suffix)
            && names
                .get(first + 1)
                .is_none_or(|next| !next.ends_with(&suffix))
        {
            return Ok(name);
        }
        bail!("Report path cannot be mapped uniquely to checked sources: {file}")
    }

    /// Validate the original source before applying any baseline rename.
    pub(crate) fn normalize_location(
        &mut self,
        file: &mut Option<String>,
        line: Option<usize>,
        end: Option<usize>,
        base: bool,
    ) -> Result<()> {
        let Some(file) = file else { return Ok(()) };
        let mapped = self.map(file, base)?;
        if let Some(line) = line {
            let count = match self.line_counts.entry((base, mapped)) {
                Entry::Occupied(count) => *count.get(),
                Entry::Vacant(slot) => {
                    let files = if base {
                        &self.snapshot.base_files
                    } else {
                        &self.snapshot.files
                    };
                    let lines = std::str::from_utf8(&files[mapped].bytes)?
                        .lines()
                        .count()
                        .max(1);
                    *slot.insert(lines)
                }
            };
            if line == 0 || line > count || end.is_some_and(|end| end < line || end > count) {
                bail!("Report location is outside the selected source: {file}");
            }
        }
        let name = if base {
            self.remap_baseline(mapped)
        } else {
            mapped
        };
        if name != file {
            name.clone_into(file);
        }
        Ok(())
    }

    fn remap_baseline(&mut self, file: &'a str) -> &'a str {
        let renames = self.renames.get_or_insert_with(|| {
            let mut renames = BTreeMap::new();
            for (path, change) in &self.snapshot.changes {
                if change.kind == "renamed"
                    && let Some(old) = change.old_path.as_deref()
                {
                    // Preserve the first target in snapshot order if old paths repeat.
                    renames.entry(old).or_insert(path.as_str());
                }
            }
            renames
        });
        renames.get(file).copied().unwrap_or(file)
    }
}

fn reversed(left: &str, right: &str) -> Ordering {
    left.bytes().rev().cmp(right.bytes().rev())
}

#[cfg(test)]
#[path = "report_sources_tests.rs"]
mod tests;
