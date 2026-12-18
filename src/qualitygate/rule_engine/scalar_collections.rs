//! Scalar semantics, bounded collection work and expression evidence for V3 and V4.
//! Each evaluator supplies its clock, numeric type and source locations.
use crate::domain::operator::{MAX_ENTITIES, MAX_FACT_BYTES, MAX_SCAN_BYTES, MAX_STEPS, Relation};
use crate::rule_catalog::expression_node::{Replacement, SetOperation};
use anyhow::{Result, bail, ensure};
use serde::Serialize;
use std::{cmp::Ordering, collections::BTreeMap, fmt::Display, sync::Arc};

/// Input facts and literals outlive the evaluation. Only computed text
/// needs shared ownership when a variable or collection retains a copy.
/// Keep path provenance separate so ordinary strings never enter previews.
#[derive(Clone)]
pub enum Text<'a> {
    Input(&'a str),
    Path(&'a str),
    Computed(Arc<str>),
    ReplacedPath(Arc<str>),
}

impl Text<'_> {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Input(s) | Self::Path(s) => s,
            Self::Computed(s) | Self::ReplacedPath(s) => s,
        }
    }

    fn is_path(&self) -> bool {
        matches!(self, Self::Path(_) | Self::ReplacedPath(_))
    }
}

#[derive(Clone)]
pub enum Atom<'a, N> {
    Bool(bool),
    Number(N),
    Text(Text<'a>),
    Entity(usize),
}

impl<'a, N> Atom<'a, N> {
    /// Only path fields and direct replacements can be previewed in reports.
    /// Never preview source text, names or arbitrary string expressions.
    pub fn path(self) -> Result<Self> {
        match self {
            Self::Text(Text::Input(value)) => Ok(Self::Text(Text::Path(value))),
            _ => bail!("Expected a path string"),
        }
    }
}

#[derive(Clone)]
pub struct Item<'a, N> {
    pub atom: Atom<'a, N>,
    pub origin: Option<usize>,
}
pub enum Value<'a, N> {
    Item(Item<'a, N>),
    Collection(Vec<Item<'a, N>>),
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

/// An index and its cursor must never outlive or be applied to other values.
pub(crate) struct Membership<Items> {
    items: Items,
    index: Option<ScalarIndex>,
    hint: Option<usize>,
}

impl<'a, N> Value<'a, N> {
    pub fn item(self) -> Result<Item<'a, N>> {
        match self {
            Self::Item(v) => Ok(v),
            _ => bail!("Expected scalar or entity"),
        }
    }
    pub fn collection(self) -> Result<Vec<Item<'a, N>>> {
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
    pub fn string(self) -> Result<Text<'a>> {
        match self.item()?.atom {
            Atom::Text(v) => Ok(v),
            _ => bail!("Expected string"),
        }
    }
    pub fn scalar(atom: Atom<'a, N>, current: Option<&Item<'a, N>>) -> Self {
        Self::Item(Item {
            atom,
            origin: current.and_then(|v| v.origin),
        })
    }
}

/// The location type preserves version-specific evidence, including V4 related locations.
#[derive(Debug, Serialize)]
pub struct Outcome<L> {
    pub passed: bool,
    pub operations: usize,
    pub scanned_bytes: usize,
    pub materialized_bytes: usize,
    pub entities: usize,
    pub sources: BTreeMap<String, usize>,
    pub false_observations: Vec<Observation<L>>,
    pub omitted_observations: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing_items: Option<MissingItems<L>>,
}

#[derive(Debug, Serialize)]
pub struct Observation<L> {
    pub expression_path: String,
    pub current: Option<L>,
    pub bindings: BTreeMap<String, L>,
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

const MAX_RETAINED_OBSERVATIONS: usize = 64;

pub struct Work<'a, L> {
    expired: &'a dyn Fn() -> bool,
    operations: usize,
    scanned_bytes: usize,
    materialized_bytes: usize,
    missing_items: Option<MissingItems<L>>,
    observations: Vec<Observation<L>>,
    omitted: usize,
}

impl<'a, L> Work<'a, L> {
    pub fn new(expired: &'a dyn Fn() -> bool) -> Self {
        Self {
            expired,
            operations: 0,
            scanned_bytes: 0,
            materialized_bytes: 0,
            missing_items: None,
            observations: Vec::new(),
            omitted: 0,
        }
    }

    /// Keep paths on the stack and resolve locations only for retained observations.
    #[inline]
    pub fn observe<N>(
        &mut self,
        value: &Value<'_, N>,
        pointer: impl Display,
        current: Option<&Item<'_, N>>,
        variables: &[(&str, Item<'_, N>)],
        locate: impl Fn(usize) -> L,
    ) {
        let Value::Item(Item {
            atom: Atom::Bool(false),
            ..
        }) = value
        else {
            return;
        };
        if self.observations.len() >= MAX_RETAINED_OBSERVATIONS {
            self.omitted += 1;
            return;
        }
        self.record(pointer, current, variables, locate);
    }

    #[cold]
    fn record<N>(
        &mut self,
        pointer: impl Display,
        current: Option<&Item<'_, N>>,
        variables: &[(&str, Item<'_, N>)],
        locate: impl Fn(usize) -> L,
    ) {
        self.observations.push(Observation {
            expression_path: pointer.to_string(),
            current: current.and_then(|item| item.origin).map(&locate),
            bindings: variables
                .iter()
                .filter_map(|(name, item)| {
                    item.origin.map(|index| ((*name).to_owned(), locate(index)))
                })
                .collect(),
        });
    }

    pub fn finish(
        self,
        passed: bool,
        ranges: BTreeMap<&str, std::ops::Range<usize>>,
    ) -> Result<Outcome<L>> {
        let sources: BTreeMap<_, _> = ranges
            .into_iter()
            .map(|(name, range)| (name.to_owned(), range.len()))
            .collect();
        self.deadline()?;
        Ok(Outcome {
            passed,
            operations: self.operations,
            scanned_bytes: self.scanned_bytes,
            materialized_bytes: self.materialized_bytes,
            entities: sources.values().sum(),
            sources,
            false_observations: self.observations,
            omitted_observations: self.omitted,
            missing_items: self.missing_items,
        })
    }

    fn deadline(&self) -> Result<()> {
        ensure!(
            !(self.expired)(),
            "Expression exceeded its 30-second deadline"
        );
        Ok(())
    }
    #[inline]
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
        self.charge_scan(bytes)
    }

    fn charge_scan(&mut self, bytes: usize) -> Result<()> {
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

    pub fn push<N>(&mut self, output: &mut Vec<Item<'a, N>>, item: Item<'a, N>) -> Result<()> {
        ensure!(
            output.len() < MAX_ENTITIES,
            "Intermediate collection exceeds 50000 items"
        );
        self.allocate(
            std::mem::size_of::<Item<'a, N>>()
                + match &item.atom {
                    Atom::Text(s) => s.as_str().len(),
                    _ => 0,
                },
        )?;
        output.push(item);
        Ok(())
    }
    fn order<N: Ord>(&mut self, a: &Item<'a, N>, b: &Item<'a, N>) -> Result<Ordering> {
        self.step(1)?;
        Ok(match (&a.atom, &b.atom) {
            (Atom::Bool(a), Atom::Bool(b)) => a.cmp(b),
            (Atom::Number(a), Atom::Number(b)) => a.cmp(b),
            (Atom::Text(a), Atom::Text(b)) => {
                let (a, b) = (a.as_str(), b.as_str());
                // step checked the deadline for this comparison. Charge both
                // operands before looking at any bytes, even for equal inputs.
                self.charge_scan(a.len().saturating_add(b.len()))?;
                a.cmp(b)
            }
            _ => bail!("Inconsistent scalar comparison"),
        })
    }
    pub fn compare<N: Ord>(
        &mut self,
        a: &Item<'a, N>,
        relation: Relation,
        b: &Item<'a, N>,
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
    pub fn contains<N: Ord>(&mut self, items: &[Item<'a, N>], value: &Item<'a, N>) -> Result<bool> {
        self.deadline()?;
        let mut found = false;
        for item in items {
            found |= self.compare(item, Relation::Eq, value)?;
        }
        Ok(found)
    }

    fn contains_indices<N: Ord>(
        &mut self,
        items: &[Item<'a, N>],
        indices: &[usize],
        value: &Item<'a, N>,
    ) -> Result<bool> {
        self.deadline()?;
        let mut found = false;
        for &index in indices {
            found |= self.compare(&items[index], Relation::Eq, value)?;
        }
        Ok(found)
    }

    fn scalar_index<N: Ord>(&mut self, items: &[Item<'a, N>]) -> Result<ScalarIndex> {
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
    fn pair_pass<N: Ord>(&mut self, items: &[Item<'a, N>], indices: &mut [usize]) -> Result<usize> {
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
    fn ordered_indices<N: Ord>(&mut self, items: &[Item<'a, N>]) -> Result<ScalarIndex> {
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

    pub fn distinct<N: Clone + Ord>(
        &mut self,
        items: Vec<Item<'a, N>>,
    ) -> Result<Vec<Item<'a, N>>> {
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
        items: &[Item<'a, N>],
        index: &ScalarIndex,
        value: &Item<'a, N>,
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
    fn missing<N>(
        &mut self,
        item: &Item<'a, N>,
        pointer: impl Display,
        locate: &impl Fn(usize) -> L,
    ) {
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
        let (expected_path, path_truncated) = if let Atom::Text(text) = &item.atom
            && text.is_path()
        {
            let path = text.as_str();
            let end = path
                .char_indices()
                .nth(1024)
                .map_or(path.len(), |(index, _)| index);
            (Some(path[..end].to_owned()), end < path.len())
        } else {
            (None, false)
        };
        details.samples.push(MissingItem {
            expression_path: pointer.to_string(),
            origin: item.origin.map(locate),
            expected_path,
            path_truncated,
        });
    }

    /// For a modest loop, reuse the projected values without sorting them.
    /// Sorting can charge long values against one another even when every
    /// needle is short. Build an index only if repeating just the source
    /// visits and linear comparisons would exhaust the remaining step budget.
    pub(crate) fn projected_column<N: Ord + 'a>(
        &mut self,
        items: Vec<Item<'a, N>>,
        queries: usize,
    ) -> Result<Membership<Vec<Item<'a, N>>>> {
        let comparisons = items.len().saturating_mul(queries);
        if comparisons <= MAX_STEPS.saturating_sub(self.operations) / 2 {
            return Ok(Membership {
                items,
                index: None,
                hint: None,
            });
        }
        self.membership(items, queries)
    }

    /// Build a search plan for the number of expected queries. Set operations
    /// borrow their right operand. A loop can instead own one projected column.
    fn membership<N: Ord + 'a, Items: AsRef<[Item<'a, N>]>>(
        &mut self,
        items: Items,
        queries: usize,
    ) -> Result<Membership<Items>> {
        let right = items.as_ref();
        // Keep direct scans for few lookups. Otherwise share the fallible
        // ordered index with distinct, including its bounded small-set probe.
        let scan_limit = 2 * right.len().max(1).ilog2() as usize + 1;
        let index = (queries > scan_limit)
            .then(|| self.scalar_index(right))
            .transpose()?;
        // Save the sort first. Start at the end (an empty probe window)
        // so the initial lookup does a normal binary search.
        let hint = match &index {
            Some(ScalarIndex::Presorted(_))
                if queries <= right.len() * NEIGHBOR_LIMIT
                    && right.len() <= queries * NEIGHBOR_LIMIT =>
            {
                Some(right.len())
            }
            _ => None,
        };
        Ok(Membership { items, index, hint })
    }

    pub(crate) fn lookup<N: Ord + 'a>(
        &mut self,
        membership: &mut Membership<impl AsRef<[Item<'a, N>]>>,
        value: &Item<'a, N>,
    ) -> Result<bool> {
        let items = membership.items.as_ref();
        match &membership.index {
            Some(index) => self.indexed_contains(items, index, value, &mut membership.hint),
            None => self.contains(items, value),
        }
    }

    /// Subset checks every left occurrence. Difference keeps the first origin
    /// per distinct value. Both evaluate the right operand even for an empty left.
    pub fn set_operation<N: Ord + Clone + 'a>(
        &mut self,
        mut left: Vec<Item<'a, N>>,
        right: &[Item<'a, N>],
        mode: SetOperation,
        current: Option<&Item<'a, N>>,
        pointer: impl Display + Copy,
        locate: impl Fn(usize) -> L,
    ) -> Result<Value<'a, N>> {
        self.deadline()?;
        let difference = matches!(mode, SetOperation::Difference);
        let mut missing = 0;
        let mut membership = self.membership(right, left.len())?;
        for index_left in 0..left.len() {
            let item = &left[index_left];
            if !self.lookup(&mut membership, item)? {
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
        mut item: Item<'a, N>,
        from: &str,
        to: &str,
        mode: Replacement,
    ) -> Result<Value<'a, N>> {
        let Atom::Text(text) = &item.atom else {
            bail!("Expected string")
        };
        let value = text.as_str();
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
        item.atom = Atom::Text(if text.is_path() {
            Text::ReplacedPath(Arc::from(output))
        } else {
            Text::Computed(Arc::from(output))
        });
        Ok(Value::Item(item))
    }
}

#[cfg(test)]
#[path = "scalar_collections_tests.rs"]
mod tests;
