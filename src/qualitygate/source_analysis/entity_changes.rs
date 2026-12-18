//! Multiset matching preserves moves while distinguishing newly copied entities.

use crate::domain::language::require_syntax_capabilities;
use crate::snapshot::{self, File, Snapshot};
use crate::source_analysis::syntax;
use crate::source_analysis::syntax::Entity;
use crate::source_analysis::syntax::Structure;
use anyhow::{Result, bail};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::{sync::Arc, time::Instant};

/// Matched tests keep their path and the exact syntax used for matching together.
/// A move can originate in a different file from the current file's baseline.
#[derive(Clone)]
pub(crate) struct PreviousTest {
    pub path: Arc<str>,
    pub view: Arc<Structure>,
    index: usize,
}

impl PreviousTest {
    pub fn entity(&self) -> &Entity {
        &self.view.tests[self.index]
    }
}

pub(crate) struct TestChange {
    pub entity: Entity,
    pub previous: Option<PreviousTest>,
    pub kind: &'static str,
    pub ambiguous: bool,
}

impl TestChange {
    pub fn previous_identity(&self) -> Option<(&Entity, &str)> {
        self.previous
            .as_ref()
            .map(|old| (old.entity(), old.path.as_ref()))
    }
}

pub(crate) struct FileView {
    pub path: String,
    pub view: Arc<Structure>,
    pub previous: Option<Arc<Structure>>,
    pub tests: Vec<TestChange>,
}

pub(crate) enum Discovery {
    Tests,
    Local,
}

/// Every source inherits its acquisition deadline. Named selectors bypass feedback filtering.
pub(crate) fn collect_before(
    snapshot: &Snapshot,
    paths: &[String],
    languages: &[String],
    independent: bool,
    discovery: Discovery,
    deadline: Instant,
    cache: Option<&syntax::Cache>,
) -> Result<Vec<FileView>> {
    crate::adapters::parallel::check_deadline(deadline)?;
    let mut filters = globset::GlobSetBuilder::new();
    for path in paths {
        filters.add(globset::Glob::new(path)?);
    }
    collect_filtered(
        snapshot,
        &filters.build()?,
        languages,
        independent,
        discovery,
        deadline,
        cache,
    )
}

pub(crate) fn collect_filtered(
    snapshot: &Snapshot,
    filters: &globset::GlobSet,
    languages: &[String],
    independent: bool,
    discovery: Discovery,
    deadline: Instant,
    cache: Option<&syntax::Cache>,
) -> Result<Vec<FileView>> {
    analyze(
        (&snapshot.base_files, &snapshot.files),
        &snapshot.changes,
        languages,
        discovery,
        |path| {
            (independent || snapshot.includes(path))
                && (filters.is_empty() || filters.is_match(path))
        },
        deadline,
        cache,
    )
}

pub(crate) fn collect_between(
    base: &BTreeMap<String, File>,
    head: &BTreeMap<String, File>,
) -> Result<Vec<FileView>> {
    analyze(
        (base, head),
        &snapshot::compare_files(base, head),
        &[],
        Discovery::Tests,
        |_| true,
        crate::adapters::parallel::deadline(),
        None,
    )
}

fn analyze(
    inputs: (&BTreeMap<String, File>, &BTreeMap<String, File>),
    changes: &BTreeMap<String, snapshot::Change>,
    languages: &[String],
    discovery: Discovery,
    includes: impl Fn(&str) -> bool,
    deadline: Instant,
    cache: Option<&syntax::Cache>,
) -> Result<Vec<FileView>> {
    let (base_files, files) = inputs;
    crate::adapters::parallel::check_deadline(deadline)?;
    for language in languages {
        require_syntax_capabilities(language, &[])?;
    }
    let mut head = BTreeMap::new();
    let mut base = BTreeMap::new();
    let mut entity_count = 0;
    // Match across the complete change before filtering; moving into a selected
    // path must not turn an existing entity into a new one.
    let selected: Vec<_> = changes
        .iter()
        .filter(|(path, _)| {
            syntax::language(path).is_some_and(|language| {
                languages.is_empty() || languages.iter().any(|value| value == language)
            })
        })
        .collect();
    let current_sources = syntax::TestSources::new(files, cache);
    let previous_sources = syntax::TestSources::new(base_files, cache);
    let parse = |sources: &syntax::TestSources<'_>, path: &str, bytes: &[u8]| match discovery {
        Discovery::Tests => sources.parse(path, bytes, deadline),
        Discovery::Local => syntax::parse_cached(cache, path, bytes, deadline),
    };
    for chunk in selected.chunks(64) {
        let parsed = crate::adapters::parallel::map(chunk, deadline, |(path, change)| {
            // Missing inputs cannot establish an addition or the absence of
            // tests. Both sides are needed for matching across file moves.
            let current = change
                .current_file(path, files)?
                .map(|file| parse(&current_sources, path, &file.bytes))
                .transpose()?
                .flatten();
            let previous = change
                .previous_file(path, base_files)?
                .map(|(old_path, file)| parse(&previous_sources, old_path, &file.bytes))
                .transpose()?
                .flatten();
            Ok(((*path).clone(), change.old_path.clone(), current, previous))
        })?;
        for (path, old_path, current, previous) in parsed {
            crate::adapters::parallel::check_deadline(deadline)?;
            if let Some(view) = current {
                entity_count += view.tests.len();
                head.insert(path, view);
            }
            if let Some(path) = old_path
                && let Some(view) = previous
            {
                entity_count += view.tests.len();
                base.insert(path, view);
            }
            if entity_count > 50_000 {
                bail!("Rule structure collection exceeded 50000 test entities");
            }
        }
    }
    let old: Vec<_> = base
        .iter()
        .flat_map(|(path, view)| {
            let path = Arc::<str>::from(path.as_str());
            (0..view.tests.len()).map(move |index| PreviousTest {
                path: Arc::clone(&path),
                view: Arc::clone(view),
                index,
            })
        })
        .collect();
    let mut used = BTreeSet::new();
    let mut matches = BTreeMap::new();
    let mut symbols: BTreeMap<_, VecDeque<_>> = BTreeMap::new();
    for (index, previous) in old.iter().enumerate() {
        crate::adapters::parallel::check_deadline(deadline)?;
        symbols
            .entry((
                previous.path.as_ref(),
                previous.view.language.as_str(),
                previous.entity().symbol.as_str(),
            ))
            .or_default()
            .push_back(index);
    }
    // Reserve every surviving symbol before assigning a removed body to a move.
    for (path, view) in &head {
        for (index, test) in view.tests.iter().enumerate() {
            crate::adapters::parallel::check_deadline(deadline)?;
            if let Some(candidates) =
                symbols.get_mut(&(path.as_str(), view.language.as_str(), test.symbol.as_str()))
            {
                let ambiguous = candidates.len() > 1;
                if let Some(old_index) = candidates.pop_front() {
                    used.insert(old_index);
                    matches.insert((path, index), (old_index, ambiguous));
                }
            }
        }
    }
    // Preserve named entities across file moves before falling back to body-only
    // matching; repeated trivial bodies otherwise exchange identities on reorder.
    let mut named_bodies: BTreeMap<_, VecDeque<_>> = BTreeMap::new();
    for (index, previous) in old.iter().enumerate() {
        crate::adapters::parallel::check_deadline(deadline)?;
        if !used.contains(&index) {
            named_bodies
                .entry((
                    previous.view.language.as_str(),
                    previous.entity().symbol.as_str(),
                    previous.entity().body_digest.as_str(),
                ))
                .or_default()
                .push_back(index);
        }
    }
    let mut moved = BTreeMap::new();
    for (path, view) in &head {
        for (index, entity) in view.tests.iter().enumerate() {
            crate::adapters::parallel::check_deadline(deadline)?;
            if matches.contains_key(&(path, index)) {
                continue;
            }
            if let Some(candidates) = named_bodies.get_mut(&(
                view.language.as_str(),
                entity.symbol.as_str(),
                entity.body_digest.as_str(),
            )) {
                let ambiguous = candidates.len() > 1;
                if let Some(previous) = candidates.pop_front() {
                    used.insert(previous);
                    moved.insert((path, index), (previous, ambiguous));
                }
            }
        }
    }
    let mut bodies: BTreeMap<_, VecDeque<_>> = BTreeMap::new();
    for (index, previous) in old.iter().enumerate() {
        crate::adapters::parallel::check_deadline(deadline)?;
        if !used.contains(&index) {
            bodies
                .entry((
                    previous.view.language.as_str(),
                    previous.entity().body_digest.as_str(),
                ))
                .or_default()
                .push_back(index);
        }
    }
    let mut result = Vec::new();
    for (path, view) in &head {
        crate::adapters::parallel::check_deadline(deadline)?;
        let mut tests = Vec::new();
        for (index, entity) in view.tests.iter().enumerate() {
            crate::adapters::parallel::check_deadline(deadline)?;
            let direct = matches.get(&(path, index)).copied();
            let matched = direct
                .or_else(|| moved.get(&(path, index)).copied())
                .or_else(|| {
                    let candidates =
                        bodies.get_mut(&(view.language.as_str(), entity.body_digest.as_str()))?;
                    let ambiguous = candidates.len() > 1;
                    candidates
                        .pop_front()
                        .map(|candidate| (candidate, ambiguous))
                });
            let ambiguous = matched.is_some_and(|(_, ambiguous)| ambiguous);
            let previous = matched.map(|(old_index, _)| old[old_index].clone());
            let kind = match &previous {
                None => "added",
                Some(_) if direct.is_none() => "renamed",
                Some(old)
                    if old.entity().body_digest != entity.body_digest
                        || old.entity().annotations != entity.annotations =>
                {
                    "modified"
                }
                Some(_) => "unchanged",
            };
            tests.push(TestChange {
                entity: entity.clone(),
                previous,
                kind,
                ambiguous,
            });
        }
        if includes(path) {
            let previous = changes[path]
                .old_path
                .as_ref()
                .and_then(|path| base.get(path))
                .cloned();
            result.push(FileView {
                path: path.clone(),
                view: Arc::clone(view),
                previous,
                tests,
            });
        }
    }
    crate::adapters::parallel::check_deadline(deadline)?;
    Ok(result)
}
