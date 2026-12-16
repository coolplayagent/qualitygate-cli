//! Shared scalar semantics and fallible indexing for V3 and V4. The caller
//! supplies the clock and source location adapter. Only the numeric type varies.
use crate::domain::operator::{MAX_ENTITIES, MAX_FACT_BYTES, MAX_SCAN_BYTES, MAX_STEPS, Relation};
use anyhow::{Result, bail, ensure};
use serde::Serialize;
use std::{cmp::Ordering, sync::Arc};

#[derive(Clone)]
pub enum Atom<N> {
    Bool(bool),
    Number(N),
    String(Arc<str>),
    Path(Arc<str>),
    Entity(usize),
}
#[derive(Clone)]
pub struct Item<N> {
    pub atom: Atom<N>,
    pub origin: Option<usize>,
}
pub enum Value<N> {
    Item(Item<N>),
    Collection(Vec<Item<N>>),
}

// Probe adjacent sorted runs only when the prefix is large enough to
// amortize its boundary comparisons and the second buffer copy.
const MIN_ORDERED_RUN: usize = 128;
// For inputs within a factor of four, probe up to four successors.
const NEIGHBOR_LIMIT: usize = 4;

#[derive(Debug)]
enum ScalarIndex {
    Small(Vec<usize>),
    Presorted(Vec<usize>),
    Ordered(Vec<usize>),
}
impl<N> Value<N> {
    pub fn item(self) -> Result<Item<N>> {
        match self {
            Self::Item(v) => Ok(v),
            _ => bail!("Expected scalar or entity"),
        }
    }
    pub fn collection(self) -> Result<Vec<Item<N>>> {
        match self {
            Self::Collection(v) => Ok(v),
            _ => bail!("Expected collection"),
        }
    }
    pub fn boolean(self) -> Result<bool> {
        match self.item()?.atom {
            Atom::Bool(v) => Ok(v),
            _ => bail!("Expected boolean"),
        }
    }
    pub fn string(self) -> Result<Arc<str>> {
        match self.item()?.atom {
            Atom::String(v) | Atom::Path(v) => Ok(v),
            _ => bail!("Expected string"),
        }
    }
    /// Only actual path fields and direct replacements of them can be previewed.
    /// Do not copy source text, names or arbitrary string expressions into reports.
    pub fn path(self) -> Result<Self> {
        let mut item = self.item()?;
        let Atom::String(path) = item.atom else {
            bail!("Expected a path string")
        };
        item.atom = Atom::Path(path);
        Ok(Self::Item(item))
    }
    pub fn scalar(atom: Atom<N>, current: Option<&Item<N>>) -> Self {
        Self::Item(Item {
            atom,
            origin: current.and_then(|v| v.origin),
        })
    }
}

#[derive(Debug, Serialize)]
pub struct MissingItem<L> {
    pub expression_path: String,
    pub origin: Option<L>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_path: Option<String>,
    pub path_truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct MissingItems<L> {
    pub total: usize,
    pub omitted: usize,
    pub samples: Vec<MissingItem<L>>,
}

pub enum Replacement {
    All,
    Prefix,
    Suffix,
}
pub enum SetOperation {
    Subset,
    Difference,
}

pub struct Work<'a, L> {
    expired: &'a dyn Fn() -> bool,
    pub operations: usize,
    pub scanned_bytes: usize,
    pub materialized_bytes: usize,
    pub missing_items: Option<MissingItems<L>>,
}

impl<'a, L> Work<'a, L> {
    pub fn new(expired: &'a dyn Fn() -> bool) -> Self {
        Self {
            expired,
            operations: 0,
            scanned_bytes: 0,
            materialized_bytes: 0,
            missing_items: None,
        }
    }
    pub fn deadline(&self) -> Result<()> {
        ensure!(
            !(self.expired)(),
            "Expression exceeded its 30-second deadline"
        );
        Ok(())
    }
    pub fn step(&mut self, count: usize) -> Result<()> {
        self.deadline()?;
        self.operations = self.operations.saturating_add(count);
        ensure!(
            self.operations <= MAX_STEPS,
            "Expression exceeded 100000 operations"
        );
        Ok(())
    }
    pub fn scan(&mut self, bytes: usize) -> Result<()> {
        self.deadline()?;
        self.scanned_bytes = self.scanned_bytes.saturating_add(bytes);
        ensure!(
            self.scanned_bytes <= MAX_SCAN_BYTES,
            "Expression exceeded 32 MiB scanned bytes"
        );
        Ok(())
    }
    pub fn allocate(&mut self, bytes: usize) -> Result<()> {
        self.deadline()?;
        self.materialized_bytes = self.materialized_bytes.saturating_add(bytes);
        ensure!(
            self.materialized_bytes <= MAX_FACT_BYTES,
            "Expression exceeded 32 MiB materialized bytes"
        );
        Ok(())
    }

    pub fn push<N>(&mut self, output: &mut Vec<Item<N>>, item: Item<N>) -> Result<()> {
        ensure!(
            output.len() < MAX_ENTITIES,
            "Intermediate collection exceeds 50000 items"
        );
        self.allocate(
            std::mem::size_of::<Item<N>>()
                + match &item.atom {
                    Atom::String(s) | Atom::Path(s) => s.len(),
                    _ => 0,
                },
        )?;
        output.push(item);
        Ok(())
    }
    fn order<N: Ord>(&mut self, a: &Item<N>, b: &Item<N>) -> Result<Ordering> {
        self.step(1)?;
        Ok(match (&a.atom, &b.atom) {
            (Atom::Bool(a), Atom::Bool(b)) => a.cmp(b),
            (Atom::Number(a), Atom::Number(b)) => a.cmp(b),
            (Atom::String(a) | Atom::Path(a), Atom::String(b) | Atom::Path(b)) => {
                self.scan(a.len().saturating_add(b.len()))?;
                a.cmp(b)
            }
            _ => bail!("Inconsistent scalar comparison"),
        })
    }
    pub fn compare<N: Ord>(
        &mut self,
        a: &Item<N>,
        relation: Relation,
        b: &Item<N>,
    ) -> Result<bool> {
        let order = self.order(a, b)?;
        Ok(match relation {
            Relation::Eq => order.is_eq(),
            Relation::Ne => !order.is_eq(),
            Relation::Lt => order.is_lt(),
            Relation::Le => !order.is_gt(),
            Relation::Gt => order.is_gt(),
            Relation::Ge => !order.is_lt(),
        })
    }
    pub fn contains<N: Ord>(&mut self, items: &[Item<N>], value: &Item<N>) -> Result<bool> {
        self.deadline()?;
        let mut found = false;
        for item in items {
            found |= self.compare(item, Relation::Eq, value)?;
        }
        Ok(found)
    }

    fn contains_indices<N: Ord>(
        &mut self,
        items: &[Item<N>],
        indices: &[usize],
        value: &Item<N>,
    ) -> Result<bool> {
        self.deadline()?;
        let mut found = false;
        for &index in indices {
            found |= self.compare(&items[index], Relation::Eq, value)?;
        }
        Ok(found)
    }

    fn scalar_index<N: Ord>(&mut self, items: &[Item<N>]) -> Result<ScalarIndex> {
        // Few distinct values need only linear work, even with many duplicates.
        // Bound this probe before choosing the general ordered index.
        let mut indices = Vec::new();
        for index in 0..items.len() {
            if !self.contains_indices(items, &indices, &items[index])? {
                if indices.len() == 16 {
                    return self.ordered_indices(items);
                }
                self.allocate(std::mem::size_of::<usize>())?;
                indices.push(index);
            }
        }
        Ok(ScalarIndex::Small(indices))
    }

    /// Perform width-one merges in place. Pair boundaries before the first
    /// swap tell us how much of the original index is already in value order.
    fn pair_pass<N: Ord>(&mut self, items: &[Item<N>], indices: &mut [usize]) -> Result<usize> {
        let mut prefix = items.len();
        for (i, pair) in indices.chunks_exact_mut(2).enumerate() {
            if self.order(&items[pair[0]], &items[pair[1]])? == Ordering::Greater {
                self.step(2)?;
                pair.swap(0, 1);
                prefix = prefix.min(i * 2);
            }
        }
        if prefix < MIN_ORDERED_RUN {
            return Ok(0);
        }
        for end in (2..prefix).step_by(2) {
            if self.order(&items[end - 1], &items[end])? == Ordering::Greater {
                return Ok(end);
            }
        }
        Ok(prefix)
    }

    /// Stable merge ordering permits each comparison and index move to fail at
    /// the shared budget boundary. Sorting indices leaves values and origins intact.
    fn ordered_indices<N: Ord>(&mut self, items: &[Item<N>]) -> Result<ScalarIndex> {
        let len = items.len();
        let bytes = len.saturating_mul(std::mem::size_of::<usize>());
        self.allocate(bytes)?;
        self.step(len)?;
        let mut indices: Vec<_> = (0..len).collect();
        let (mut width, prefix) = if len >= MIN_ORDERED_RUN {
            let prefix = self.pair_pass(items, &mut indices)?;
            if prefix == len {
                return Ok(ScalarIndex::Presorted(indices));
            }
            (2, prefix)
        } else {
            (1, 0)
        };
        self.allocate(bytes)?;
        let mut scratch = vec![0; len];
        // Both buffers must contain the same complete runs when we swap
        // them. Copy each skippable prefix index just once. A run crossing
        // the boundary is merged in full, including an odd final item.
        let copied = prefix / (2 * width) * (2 * width);
        self.step(copied)?;
        scratch[..copied].copy_from_slice(&indices[..copied]);
        while width < len {
            let skip = prefix / (2 * width) * (2 * width);
            for start in (skip..len).step_by(2 * width) {
                let middle = (start + width).min(len);
                let end = (middle + width).min(len);
                let (mut left, mut right) = (start, middle);
                for slot in &mut scratch[start..end] {
                    self.step(1)?;
                    let take_left = right == end
                        || left < middle
                            && self.order(&items[indices[left]], &items[indices[right]])?
                                != Ordering::Greater;
                    *slot = if take_left {
                        let index = indices[left];
                        left += 1;
                        index
                    } else {
                        let index = indices[right];
                        right += 1;
                        index
                    };
                }
            }
            std::mem::swap(&mut indices, &mut scratch);
            width *= 2;
        }
        Ok(ScalarIndex::Ordered(indices))
    }

    pub fn distinct<N: Clone + Ord>(&mut self, items: Vec<Item<N>>) -> Result<Vec<Item<N>>> {
        self.deadline()?;
        let indices = match self.scalar_index(&items)? {
            ScalarIndex::Ordered(indices) | ScalarIndex::Presorted(indices) => indices,
            ScalarIndex::Small(indices) => {
                let mut output = Vec::new();
                for index in indices {
                    self.push(&mut output, items[index].clone())?;
                }
                return Ok(output);
            }
        };
        self.allocate(items.len())?;
        let mut keep = vec![false; items.len()];
        let mut previous: Option<usize> = None;
        for index in indices {
            self.step(1)?;
            let unique = match previous {
                Some(previous) => self.order(&items[previous], &items[index])? != Ordering::Equal,
                None => true,
            };
            if unique {
                keep[index] = true;
                previous = Some(index);
            }
        }
        let mut output = Vec::new();
        for (index, item) in items.into_iter().enumerate() {
            self.step(1)?;
            if keep[index] {
                self.push(&mut output, item)?;
            }
        }
        Ok(output)
    }

    /// Probe the last match or predecessor and a few successors, then bisect
    /// the remaining range. A backward jump disables the hint. The left side
    /// needs no ordering pass, which avoids scanning long strings twice.
    fn indexed_contains<N: Ord>(
        &mut self,
        items: &[Item<N>],
        index: &ScalarIndex,
        value: &Item<N>,
        hint: &mut Option<usize>,
    ) -> Result<bool> {
        let indices = match index {
            ScalarIndex::Small(indices) => return self.contains_indices(items, indices, value),
            ScalarIndex::Ordered(indices) | ScalarIndex::Presorted(indices) => indices,
        };
        let (mut start, mut end) = (0, indices.len());
        if let Some(last) = *hint {
            self.deadline()?;
            for (i, &at) in indices
                .iter()
                .enumerate()
                .skip(last)
                .take(1 + NEIGHBOR_LIMIT)
            {
                match self.order(&items[at], value)? {
                    Ordering::Equal => {
                        *hint = Some(i);
                        return Ok(true);
                    }
                    Ordering::Less => start = i + 1,
                    // Before the first key or between adjacent keys.
                    Ordering::Greater if i == start => {
                        *hint = Some(i.saturating_sub(1));
                        return Ok(false);
                    }
                    Ordering::Greater => {
                        *hint = None;
                        end = i;
                        break;
                    }
                }
            }
        }

        while start < end {
            let middle = start + (end - start) / 2;
            match self.order(&items[indices[middle]], value)? {
                Ordering::Equal => {
                    if let Some(last) = hint {
                        *last = middle;
                    }
                    return Ok(true);
                }
                Ordering::Less => start = middle + 1,
                Ordering::Greater => end = middle,
            }
        }
        if let Some(last) = hint {
            *last = start.saturating_sub(1);
        }
        Ok(false)
    }

    /// A missing value is an observation. Boolean composition determines
    /// whether the complete expression produces a diagnostic.
    fn missing<N>(&mut self, item: &Item<N>, pointer: &str, locate: &impl Fn(usize) -> L) {
        const LIMIT: usize = 16;
        let details = self.missing_items.get_or_insert_with(|| MissingItems {
            total: 0,
            omitted: 0,
            samples: Vec::new(),
        });
        details.total += 1;
        if details.samples.len() >= LIMIT {
            details.omitted += 1;
            return;
        }
        let (expected_path, path_truncated) = if let Atom::Path(path) = &item.atom {
            let end = path
                .char_indices()
                .nth(1024)
                .map_or(path.len(), |(index, _)| index);
            (Some(path[..end].to_owned()), end < path.len())
        } else {
            (None, false)
        };
        details.samples.push(MissingItem {
            expression_path: pointer.to_owned(),
            origin: item.origin.map(locate),
            expected_path,
            path_truncated,
        });
    }

    /// Subset checks every left occurrence. Difference keeps the first origin
    /// per distinct value. Both evaluate the right operand even for an empty left.
    pub fn set_operation<N: Ord + Clone>(
        &mut self,
        mut left: Vec<Item<N>>,
        right: &[Item<N>],
        mode: SetOperation,
        current: Option<&Item<N>>,
        pointer: &str,
        locate: impl Fn(usize) -> L,
    ) -> Result<Value<N>> {
        self.deadline()?;
        let difference = matches!(mode, SetOperation::Difference);
        let mut missing = 0;
        // Keep direct scans for few lookups. Otherwise share the fallible
        // ordered index with distinct, including its bounded small-set probe.
        let scan_limit = 2 * right.len().max(1).ilog2() as usize + 1;
        let index = (left.len() > scan_limit)
            .then(|| self.scalar_index(right))
            .transpose()?;
        // Save the sort first. Start at the end (an empty probe window)
        // so the initial lookup does a normal binary search.
        let mut hint = match &index {
            Some(ScalarIndex::Presorted(_))
                if left.len() <= right.len() * NEIGHBOR_LIMIT
                    && right.len() <= left.len() * NEIGHBOR_LIMIT =>
            {
                Some(right.len())
            }
            _ => None,
        };
        for index_left in 0..left.len() {
            let item = &left[index_left];
            let found = if let Some(index) = &index {
                self.indexed_contains(right, index, item, &mut hint)?
            } else {
                self.contains(right, item)?
            };
            if !found {
                if difference {
                    // Compact in place. Only unmatched values need ordering
                    // and deduplication, often none in correspondence checks.
                    if missing != index_left {
                        self.step(1)?;
                        left.swap(missing, index_left);
                    }
                } else {
                    self.missing(item, pointer, &locate);
                }
                missing += 1;
            }
        }
        if !difference {
            return Ok(Value::scalar(Atom::Bool(missing == 0), current));
        }
        left.truncate(missing);
        let unique = self.distinct(left)?;
        for item in &unique {
            self.missing(item, pointer, &locate);
        }
        Ok(Value::Collection(unique))
    }

    pub fn replace<N>(
        &mut self,
        mut item: Item<N>,
        from: &str,
        to: &str,
        mode: Replacement,
    ) -> Result<Value<N>> {
        let (Atom::String(value) | Atom::Path(value)) = &item.atom else {
            bail!("Expected string")
        };
        ensure!(!from.is_empty(), "Replacement from must be nonempty");
        self.scan(value.len().saturating_add(from.len()))?;
        let output = match mode {
            Replacement::All => {
                let count = value.matches(from).count();
                let size = value
                    .len()
                    .saturating_sub(count.saturating_mul(from.len()))
                    .saturating_add(count.saturating_mul(to.len()));
                self.allocate(size)?;
                self.scan(value.len())?;
                value.replace(from, to)
            }
            Replacement::Prefix | Replacement::Suffix => {
                let parts = match mode {
                    Replacement::Prefix => value.strip_prefix(from).map(|tail| (to, tail)),
                    _ => value.strip_suffix(from).map(|head| (head, to)),
                };
                let Some((head, tail)) = parts else {
                    return Ok(Value::Item(item));
                };
                let size = head.len().saturating_add(tail.len());
                self.allocate(size)?;
                let mut output = String::with_capacity(size);
                output.push_str(head);
                output.push_str(tail);
                output
            }
        };
        self.allocate(output.len())?;
        item.atom = if matches!(item.atom, Atom::Path(_)) {
            Atom::Path(Arc::from(output))
        } else {
            Atom::String(Arc::from(output))
        };
        Ok(Value::Item(item))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: &str, index: usize) -> Item<i64> {
        Item {
            atom: Atom::Path(Arc::from(text)),
            origin: Some(index),
        }
    }

    #[test]
    fn literal_operations_preserve_utf8_boundaries_and_only_change_the_requested_end() {
        use Replacement::*;
        for (mode, input, from, to, expected) in [
            (
                Prefix,
                "src/源码/src/例.rs",
                "src/",
                "tests/",
                "tests/源码/src/例.rs",
            ),
            (Prefix, "a/src/file.rs", "src/", "tests/", "a/src/file.rs"),
            (Suffix, "a.rs.rs", ".rs", "_test.rs", "a.rs_test.rs"),
            (Suffix, "a.rs.tmp", ".rs", "_test.rs", "a.rs.tmp"),
            (All, "a.rs.rs", ".rs", "_test.rs", "a_test.rs_test.rs"),
            (Prefix, "模块/模块", "模块/", "", "模块"),
            (Suffix, "模块/模块", "/模块", "", "模块"),
            (Prefix, "", "x", "y", ""),
            (Suffix, "abc", "abc", "", ""),
            (Suffix, "e\u{301}", "é", "x", "e\u{301}"),
        ] {
            let mut work = Work::<usize>::new(&|| false);
            let entry = work
                .replace(item(input, 9), from, to, mode)
                .unwrap()
                .item()
                .unwrap();
            assert_eq!(entry.origin, Some(9));
            assert!(matches!(entry.atom, Atom::Path(value) if &*value==expected));
            assert!(work.scanned_bytes >= from.len() + input.len());
        }
        let mut work = Work::<usize>::new(&|| false);
        assert!(work.replace(item("a", 1), "", "b", Prefix).is_err());
        work.scanned_bytes = MAX_SCAN_BYTES;
        assert!(work.replace(item("a", 1), "a", "b", Prefix).is_err());
        let mut work = Work::<usize>::new(&|| false);
        work.materialized_bytes = MAX_FACT_BYTES - 1;
        assert!(work.replace(item("x", 1), "x", "yy", Suffix).is_err());
    }

    #[test]
    fn missing_previews_are_bounded_and_do_not_echo_general_strings() {
        let mut work = Work::<usize>::new(&|| false);
        let path = "长".repeat(1025);
        let left = vec![
            item(&path, 1),
            Item {
                atom: Atom::String(Arc::from("private text")),
                origin: Some(2),
            },
        ];
        let pass = work
            .set_operation(left, &[], SetOperation::Subset, None, "/expression", |i| i)
            .unwrap()
            .boolean()
            .unwrap();
        assert!(!pass);
        let missing = work.missing_items.unwrap();
        assert_eq!(
            missing.samples[0].expected_path.as_deref(),
            Some("长".repeat(1024).as_str())
        );
        assert!(missing.samples[0].path_truncated);
        assert!(missing.samples[1].expected_path.is_none());
        assert_eq!(missing.samples[1].origin, Some(2));
        assert!(
            !serde_json::to_string(&missing)
                .unwrap()
                .contains("private text")
        );
    }

    #[test]
    fn empty_and_invalid_inputs_cannot_bypass_evaluation_errors() {
        let mut expired = Work::<usize>::new(&|| true);
        let value = item("x", 0);
        assert!(expired.contains(&[], &value).is_err());
        assert!(expired.distinct::<i64>(vec![]).is_err());
        for mode in [SetOperation::Subset, SetOperation::Difference] {
            assert!(
                expired
                    .set_operation::<i64>(vec![], &[], mode, None, "/expression", |i| i)
                    .is_err()
            );
        }
        let mut work = Work::<usize>::new(&|| false);
        let number = Item {
            atom: Atom::Number(1),
            origin: None,
        };
        assert!(work.compare(&number, Relation::Eq, &value).is_err());
        assert!(
            work.replace(number.clone(), "a", "b", Replacement::All)
                .is_err()
        );
        assert!(Value::<i64>::Collection(Vec::new()).item().is_err());
        assert!(Value::Item(value.clone()).boolean().is_err());
        assert!(Value::Item(value).collection().is_err());
        assert!(Value::Item(number.clone()).path().is_err());
        assert!(Value::Item(number).string().is_err());
    }

    #[test]
    fn set_operations_agree_with_a_linear_oracle_across_index_thresholds() {
        for n in [0, 1, 2, 15, 16, 17, 31, 40] {
            let series = |offset: i64, count: usize| {
                (0..count)
                    .map(|i| Item {
                        atom: Atom::Number((i as i64 * 7 + offset) % 41),
                        origin: Some(i),
                    })
                    .collect::<Vec<_>>()
            };
            let left = series(3, 2 * n);
            let right = series(7, n);
            let number = |item: &Item<i64>| match item.atom {
                Atom::Number(n) => n,
                _ => unreachable!(),
            };
            let missing: Vec<_> = left
                .iter()
                .filter(|a| !right.iter().any(|b| number(a) == number(b)))
                .collect();
            for mode in [SetOperation::Subset, SetOperation::Difference] {
                let unique = matches!(mode, SetOperation::Difference);
                let mut seen = std::collections::BTreeSet::new();
                let origins = missing
                    .iter()
                    .filter(|m| !unique || seen.insert(number(m)))
                    .map(|m| m.origin)
                    .collect::<Vec<_>>();
                let mut work = Work::new(&|| false);
                let result = work
                    .set_operation(left.clone(), &right, mode, None, "/expression", |i| i)
                    .unwrap();
                if unique {
                    let items = result.collection().unwrap();
                    assert_eq!(items.iter().map(|i| i.origin).collect::<Vec<_>>(), origins);
                } else {
                    assert_eq!(result.boolean().unwrap(), origins.is_empty());
                }
                if let Some(evidence) = work.missing_items {
                    assert_eq!(evidence.total, origins.len());
                    assert_eq!(evidence.omitted, origins.len().saturating_sub(16));
                    assert_eq!(
                        evidence
                            .samples
                            .iter()
                            .map(|m| m.origin)
                            .collect::<Vec<_>>(),
                        origins[..origins.len().min(16)]
                    );
                } else {
                    assert!(origins.is_empty());
                }
            }
        }
    }

    #[test]
    fn ordered_sets_keep_duplicates_and_recover_from_late_inversions() {
        let numbers = |keys: Vec<i64>| {
            keys.into_iter()
                .enumerate()
                .map(|(i, k)| Item {
                    atom: Atom::Number(k),
                    origin: Some(i),
                })
                .collect::<Vec<_>>()
        };
        // Repeat each key. Miss the first value, an interior pair and the tail.
        let left: Vec<_> = (0..72).flat_map(|i| [i, i]).collect();
        let right: Vec<_> = (1..=68).filter(|i| *i != 5).flat_map(|i| [i, i]).collect();
        for (invert_left, invert_right) in
            [(false, false), (true, false), (false, true), (true, true)]
        {
            let (mut a, mut b) = (left.clone(), right.clone());
            if invert_left {
                // After exhausting the right side, reintroduce a present key.
                *a.last_mut().unwrap() = 1;
            }
            if invert_right {
                // A late inversion adds a previously missing value.
                *b.last_mut().unwrap() = 5;
            }
            let lhs = numbers(a);
            let rhs = numbers(b);
            let wanted = match (invert_left, invert_right) {
                (false, false) => vec![0, 1, 10, 11, 138, 139, 140, 141, 142, 143],
                (true, false) => vec![0, 1, 10, 11, 138, 139, 140, 141, 142],
                (false, true) => vec![0, 1, 138, 139, 140, 141, 142, 143],
                (true, true) => vec![0, 1, 138, 139, 140, 141, 142],
            };
            for mode in [SetOperation::Subset, SetOperation::Difference] {
                let unique = matches!(mode, SetOperation::Difference);
                let mut work = Work::new(&|| false);
                let value = work
                    .set_operation(lhs.clone(), &rhs, mode, None, "/expression", |i| i)
                    .unwrap();
                let expected: Vec<_> = wanted
                    .iter()
                    .copied()
                    .filter(|i| !unique || i % 2 == 0)
                    .map(Some)
                    .collect();
                if unique {
                    let items = value.collection().unwrap();
                    assert_eq!(items.iter().map(|i| i.origin).collect::<Vec<_>>(), expected);
                } else {
                    assert!(!value.boolean().unwrap());
                }
                let missing = work.missing_items.unwrap();
                assert_eq!(missing.total, expected.len());
                assert_eq!(
                    missing.samples.iter().map(|s| s.origin).collect::<Vec<_>>(),
                    expected
                );
            }
        }
    }

    #[test]
    fn ordered_index_charges_comparisons_and_only_allocates_needed_buffers() {
        let n = 128;
        let mut values: Vec<_> = (0..n).map(|i| item(&format!("库/{i:04}"), i)).collect();
        let bytes = std::mem::size_of::<usize>() * n;
        let mut work = Work::<usize>::new(&|| false);
        let ScalarIndex::Presorted(indices) = work.ordered_indices(&values).unwrap() else {
            panic!("sorted paths should use one buffer")
        };
        assert!(indices.into_iter().eq(0..n));
        assert_eq!(work.materialized_bytes, bytes);
        assert_eq!(work.scanned_bytes, 2 * "库/0000".len() * (n - 1));
        assert_eq!(work.operations, n + n - 1);

        let mut steps = Work::<usize>::new(&|| false);
        steps.operations = MAX_STEPS - n;
        assert!(
            steps
                .ordered_indices(&values)
                .unwrap_err()
                .to_string()
                .contains("operations")
        );
        let mut scans = Work::<usize>::new(&|| false);
        scans.scanned_bytes = MAX_SCAN_BYTES;
        assert!(
            scans
                .ordered_indices(&values)
                .unwrap_err()
                .to_string()
                .contains("scanned bytes")
        );
        values.swap(n - 1, n - 2);
        let mut allocation = Work::<usize>::new(&|| false);
        allocation.materialized_bytes = MAX_FACT_BYTES - bytes;
        assert!(
            allocation
                .ordered_indices(&values)
                .unwrap_err()
                .to_string()
                .contains("materialized")
        );
        let mut late = Work::<usize>::new(&|| true);
        assert!(
            late.indexed_contains(
                &values,
                &ScalarIndex::Presorted(Vec::new()),
                &values[0],
                &mut Some(0)
            )
            .is_err()
        );
    }

    #[test]
    fn ordered_lookup_keeps_long_repeated_values_within_the_scan_budget() {
        let mut right = (0..512)
            .map(|i| item(&format!("a{i:05}"), i))
            .collect::<Vec<_>>();
        right[256] = item(&format!("a00256{}", "z".repeat(3994)), 256);
        for last in [256, 0] {
            let mut left = vec![right[256].clone(); 2048];
            left[2047] = right[last].clone();
            let mut work = Work::<usize>::new(&|| false);
            let result = work
                .set_operation(
                    left,
                    &right,
                    SetOperation::Subset,
                    None,
                    "/expression",
                    |i| i,
                )
                .unwrap();
            assert!(result.boolean().unwrap());
            assert!(work.missing_items.is_none());
            // Each repeated comparison still charges both 4,000-byte values.
            assert!((2047 * 8000..=18 * 1024 * 1024).contains(&work.scanned_bytes));
        }
    }

    #[test]
    fn nearby_probes_keep_the_predecessor_of_repeated_gaps() {
        let row = |i: usize, value: usize| Item {
            atom: Atom::Number(value as i64),
            origin: Some(i),
        };
        let left = (0..192).map(|i| row(i, i / 3)).collect();
        let right = (0..192).map(|i| row(i, i / 3 * 2)).collect::<Vec<_>>();
        let mut work = Work::new(&|| false);
        // Three equal keys per side. Missing odd keys must not repeatedly
        // restart a search of the entire index near the shared step limit.
        work.operations = MAX_STEPS - 1350;
        let result = work
            .set_operation(
                left,
                &right,
                SetOperation::Subset,
                None,
                "/expression",
                |i| i,
            )
            .unwrap();
        assert!(!result.boolean().unwrap());
        let missing = work.missing_items.unwrap();
        assert_eq!((missing.total, missing.omitted), (96, 80));
        assert_eq!(missing.samples[3].origin, Some(9));
    }

    #[test]
    fn ordered_prefix_includes_odd_tails_without_reordering_equal_origins() {
        let mut values = (0..=128)
            .map(|i| item(&format!("p/{i:03}"), i))
            .collect::<Vec<_>>();
        // This inversion falls between pairs. The last value repeats an
        // earlier path whose first origin must survive the final merge.
        values[128] = item("p/003", 128);
        let mut work = Work::<usize>::new(&|| false);
        let ScalarIndex::Ordered(indices) = work.ordered_indices(&values).unwrap() else {
            panic!("the odd tail still needs merging");
        };
        assert!(indices.into_iter().eq((0..4).chain([128]).chain(4..128)));
        let distinct = work.distinct(values).unwrap();
        assert!(distinct.iter().map(|v| v.origin.unwrap()).eq(0..128));
    }

    #[test]
    fn reversed_sets_still_fit_the_previous_operation_budget() {
        let row = |i| Item {
            atom: Atom::Number(i as i64),
            origin: Some(i),
        };
        let left = (0..160).rev().map(row).collect();
        let right = (0..160)
            .rev()
            .filter(|i| i % 5 != 0)
            .map(row)
            .collect::<Vec<_>>();
        let mut work = Work::new(&|| false);
        // The previous indexed implementation consumed 2,610 steps on
        // these operands. A speculative ordering pass would exceed it.
        work.operations = MAX_STEPS - 2_610;
        let result = work
            .set_operation(
                left,
                &right,
                SetOperation::Subset,
                None,
                "/expression",
                |i| i,
            )
            .unwrap();
        assert!(!result.boolean().unwrap());
        let gaps = work.missing_items.unwrap();
        assert_eq!((gaps.total, gaps.omitted), (32, 16));
        assert_eq!(gaps.samples[0].origin, Some(155));
    }

    #[test]
    fn difference_keeps_first_sources_after_interleaved_matches_and_duplicates() {
        let mut work = Work::<usize>::new(&|| false);
        let left = ["ok", "β", "ok", "α", "β", "α"]
            .into_iter()
            .enumerate()
            .map(|(i, s)| item(s, i))
            .collect();
        let right = [item("ok", 0), item("ok", 1)];
        let items = work
            .set_operation(
                left,
                &right,
                SetOperation::Difference,
                None,
                "/assertion",
                |i| i,
            )
            .unwrap()
            .collection()
            .unwrap();
        let expected = vec![Some(1), Some(3)];
        assert_eq!(
            items.iter().map(|item| item.origin).collect::<Vec<_>>(),
            expected
        );
        let missing = work.missing_items.unwrap();
        assert_eq!(missing.total, 2);
        assert_eq!(
            missing
                .samples
                .iter()
                .map(|item| item.origin)
                .collect::<Vec<_>>(),
            expected
        );
        let mut expired = Work::<usize>::new(&|| true);
        assert!(
            expired
                .set_operation(
                    vec![item("ok", 1)],
                    &right,
                    SetOperation::Difference,
                    None,
                    "/assertion",
                    |i| i
                )
                .is_err()
        );
    }
}
