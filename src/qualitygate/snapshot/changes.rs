use super::File;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use similar::{Algorithm, DiffTag, capture_diff_slices_deadline};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Change {
    pub kind: String,
    pub old_path: Option<String>,
    pub added_lines: BTreeSet<usize>,
    #[serde(default)]
    pub removed_lines: BTreeSet<usize>,
}

impl Change {
    /// A deletion is the only change with no current file. The consumer
    /// decides whether the path is in scope before relying on these bytes.
    pub fn current_file<'a>(
        &self,
        path: &str,
        files: &'a BTreeMap<String, File>,
    ) -> Result<Option<&'a File>> {
        let file = files.get(path);
        if self.kind == "deleted" {
            ensure!(file.is_none(), "Deleted file is still present: {path}");
            return Ok(None);
        }
        file.with_context(|| format!("Changed file is absent from snapshot: {path}"))
            .map(Some)
    }

    /// Only an addition can be evaluated against an absent baseline.
    pub fn previous_file<'a>(
        &'a self,
        path: &str,
        base_files: &'a BTreeMap<String, File>,
    ) -> Result<Option<(&'a str, &'a File)>> {
        let Some(old_path) = self.old_path.as_deref() else {
            ensure!(
                self.kind == "added",
                "Missing previous path for changed file: {path}"
            );
            return Ok(None);
        };
        let file = base_files
            .get(old_path)
            .with_context(|| format!("Previous file is absent from baseline: {old_path}"))?;
        Ok(Some((old_path, file)))
    }
}

pub fn compare(
    base: &BTreeMap<String, File>,
    head: &BTreeMap<String, File>,
) -> BTreeMap<String, Change> {
    compare_until(base, head, None).expect("comparison without a deadline cannot time out")
}

pub(super) fn check_deadline(deadline: Option<Instant>) -> Result<()> {
    if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
        bail!("Snapshot acquisition timed out during change mapping or hashing");
    }
    Ok(())
}

pub(super) fn compare_until(
    base: &BTreeMap<String, File>,
    head: &BTreeMap<String, File>,
    deadline: Option<Instant>,
) -> Result<BTreeMap<String, Change>> {
    check_deadline(deadline)?;
    let mut changes = BTreeMap::new();
    // Index only removed content once. A rename storm must not scan the entire
    // baseline for each newly named file. Consume each old path once in lexical
    // order; deque removal keeps identical-content buckets cheap to drain.
    let mut removed: BTreeMap<String, VecDeque<(&String, &File)>> = BTreeMap::new();
    for (path, file) in base.iter().filter(|(path, _)| !head.contains_key(*path)) {
        check_deadline(deadline)?;
        removed
            .entry(super::digest(&file.bytes))
            .or_default()
            .push_back((path, file));
    }
    let mut renamed = BTreeSet::new();
    for (path, file) in head {
        check_deadline(deadline)?;
        let old = base.get(path);
        if old.is_some_and(|old| old.bytes == file.bytes && old.executable == file.executable) {
            continue;
        }
        let moved = if old.is_none() && !removed.is_empty() {
            removed
                .get_mut(&super::digest(&file.bytes))
                .and_then(|entries| {
                    let index = entries
                        .iter()
                        .position(|(_, old)| old.bytes == file.bytes)?;
                    entries.remove(index)
                })
        } else {
            None
        };
        if let Some((path, _)) = moved {
            renamed.insert(path);
        }
        let old_bytes = old.map(|file| file.bytes.as_slice()).unwrap_or_default();
        let (added_lines, removed_lines) = if moved.is_some() {
            Default::default()
        } else {
            changed_lines(old_bytes, &file.bytes, deadline)?
        };
        changes.insert(
            path.clone(),
            Change {
                kind: if moved.is_some() {
                    "renamed"
                } else if old.is_some() {
                    "modified"
                } else {
                    "added"
                }
                .into(),
                old_path: moved
                    .map(|(name, _)| name.clone())
                    .or_else(|| old.map(|_| path.clone())),
                added_lines,
                removed_lines,
            },
        );
    }
    for path in base.keys().filter(|path| !head.contains_key(*path)) {
        check_deadline(deadline)?;
        if renamed.contains(path) {
            continue;
        }
        changes.insert(
            path.clone(),
            Change {
                kind: "deleted".into(),
                old_path: Some(path.clone()),
                removed_lines: Default::default(),
                added_lines: BTreeSet::new(),
            },
        );
    }
    check_deadline(deadline)?;
    Ok(changes)
}

fn changed_lines(
    old: &[u8],
    new: &[u8],
    deadline: Option<Instant>,
) -> Result<(BTreeSet<usize>, BTreeSet<usize>)> {
    if old == new || old.contains(&0) || new.contains(&0) {
        return Ok(Default::default());
    }
    // Match the LF coordinates used by syntax, source patterns and reports.
    // Keep terminators and non-UTF-8 bytes in the identity of each row.
    let lines = |bytes: &[u8]| {
        bytes.iter().filter(|&&b| b == b'\n').count()
            + usize::from(!bytes.is_empty() && !bytes.ends_with(b"\n"))
    };
    if old.is_empty() || new.is_empty() {
        let result = ((1..=lines(new)).collect(), (1..=lines(old)).collect());
        check_deadline(deadline)?;
        return Ok(result);
    }
    let old: Vec<_> = old.split_inclusive(|&b| b == b'\n').collect();
    let new: Vec<_> = new.split_inclusive(|&b| b == b'\n').collect();
    check_deadline(deadline)?;
    let ops = capture_diff_slices_deadline(Algorithm::Myers, &old, &new, deadline);
    // A deadline-expired diff may be approximate. Never publish its ranges.
    check_deadline(deadline)?;
    let mut added = BTreeSet::new();
    let mut removed = BTreeSet::new();
    for op in ops {
        let (tag, before, after) = op.as_tag_tuple();
        if tag != DiffTag::Equal {
            removed.extend(before.map(|i| i + 1));
            added.extend(after.map(|i| i + 1));
        }
    }
    check_deadline(deadline)?;
    Ok((added, removed))
}
