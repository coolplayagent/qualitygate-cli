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
    // Walk both sorted maps once. Defer edited paths until all potential
    // rename sources are known, including old names after the new name.
    let mut target = head.iter().peekable();
    let mut edited = Vec::new();
    let mut removed: BTreeMap<String, VecDeque<(&String, &File)>> = BTreeMap::new();
    for (path, old) in base {
        check_deadline(deadline)?;
        while let Some((name, file)) = target.next_if(|(name, _)| *name < path) {
            check_deadline(deadline)?;
            edited.push((name, file, None));
        }
        if let Some((_, file)) = target.next_if(|(name, _)| *name == path) {
            if old.executable != file.executable || old.bytes != file.bytes {
                edited.push((path, file, Some(old)));
            }
        } else {
            removed
                .entry(super::digest(&old.bytes))
                .or_default()
                .push_back((path, old));
        }
    }
    // Consume each old name once, in lexical order within a content bucket.
    let tail = target.map(|(path, file)| (path, file, None));
    for (path, file, old) in edited.into_iter().chain(tail) {
        check_deadline(deadline)?;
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
    for (path, _) in removed.into_values().flatten() {
        check_deadline(deadline)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_merge_matches_path_lookup_and_first_available_rename() {
        // All combinations of absence, edits and executable bits in three
        // adjacent paths. Include a second location for identical bytes.
        let trees: Vec<BTreeMap<_, _>> = (0..64)
            .map(|mask| {
                ["a", "b", "c"]
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, name)| {
                        let state = (mask >> (index * 2)) & 3;
                        let file = File {
                            bytes: vec![if state == 2 { b'2' } else { b'1' }],
                            executable: state == 3,
                        };
                        (state != 0).then_some((name.to_owned(), file))
                    })
                    .collect()
            })
            .collect();
        for base in &trees {
            for head in &trees {
                let mut actual = compare(base, head);
                let mut deleted: BTreeMap<_, _> = base
                    .iter()
                    .filter(|(path, _)| !head.contains_key(*path))
                    .collect();
                for (path, file) in head {
                    let (kind, previous, added, removed) = if let Some(old) = base.get(path) {
                        let edited = old.bytes != file.bytes;
                        if !edited && old.executable == file.executable {
                            assert!(!actual.contains_key(path));
                            continue;
                        }
                        ("modified", Some(path), edited, edited)
                    } else if let Some(&source) = deleted
                        .iter()
                        .find_map(|(name, old)| (old.bytes == file.bytes).then_some(name))
                    {
                        deleted.remove(source);
                        ("renamed", Some(source), false, false)
                    } else {
                        ("added", None, true, false)
                    };
                    let change = actual.remove(path).unwrap();
                    assert_eq!(change.kind, kind);
                    assert_eq!(change.old_path.as_ref(), previous);
                    assert_eq!(change.added_lines, added.then_some(1).into_iter().collect());
                    assert_eq!(
                        change.removed_lines,
                        removed.then_some(1).into_iter().collect()
                    );
                }
                for path in deleted.keys() {
                    let change = actual.remove(*path).unwrap();
                    assert_eq!(change.kind, "deleted");
                    assert_eq!(change.old_path.as_ref(), Some(*path));
                    assert!(change.added_lines.is_empty() && change.removed_lines.is_empty());
                }
                assert!(actual.is_empty());
            }
        }
    }
}
