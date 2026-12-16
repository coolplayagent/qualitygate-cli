//! Multiset matching preserves moves while distinguishing newly copied entities.

use crate::domain::language::require_syntax_capabilities;
use crate::snapshot::{self, File, Snapshot};
use crate::source_analysis::syntax;
use crate::source_analysis::syntax::Entity;
use crate::source_analysis::syntax::Structure;
use anyhow::{Result, bail};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::{sync::Arc, time::Instant};

pub(crate) struct TestChange {
    pub entity: Entity,
    pub previous: Option<Entity>,
    pub previous_path: Option<String>,
    pub kind: &'static str,
    pub ambiguous: bool,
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
    analyze(
        (&snapshot.base_files, &snapshot.files),
        &snapshot.changes,
        (paths, languages),
        discovery,
        |path| independent || snapshot.includes(path),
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
        (&[], &[]),
        Discovery::Tests,
        |_| true,
        crate::adapters::parallel::deadline(),
        None,
    )
}

fn analyze(
    inputs: (&BTreeMap<String, File>, &BTreeMap<String, File>),
    changes: &BTreeMap<String, snapshot::Change>,
    (paths, languages): (&[String], &[String]),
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
    let mut filters = globset::GlobSetBuilder::new();
    for path in paths {
        filters.add(globset::Glob::new(path)?);
    }
    let filters = filters.build()?;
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
            view.tests
                .iter()
                .map(move |test| (path, &view.language, test))
        })
        .collect();
    let mut used = BTreeSet::new();
    let mut matches = BTreeMap::new();
    let mut ambiguous_matches = BTreeSet::new();
    let mut symbols: BTreeMap<_, VecDeque<_>> = BTreeMap::new();
    for (index, (path, language, test)) in old.iter().enumerate() {
        crate::adapters::parallel::check_deadline(deadline)?;
        symbols
            .entry((path.as_str(), language.as_str(), test.symbol.as_str()))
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
                    matches.insert((path.clone(), index), old_index);
                    if ambiguous {
                        ambiguous_matches.insert((path.clone(), index));
                    }
                }
            }
        }
    }
    // Preserve named entities across file moves before falling back to body-only
    // matching; repeated trivial bodies otherwise exchange identities on reorder.
    let mut named_bodies: BTreeMap<_, VecDeque<_>> = BTreeMap::new();
    for (index, (_, language, entity)) in old.iter().enumerate() {
        crate::adapters::parallel::check_deadline(deadline)?;
        if !used.contains(&index) {
            named_bodies
                .entry((
                    language.to_string(),
                    entity.symbol.clone(),
                    entity.body_digest.clone(),
                ))
                .or_default()
                .push_back(index);
        }
    }
    let mut moved = BTreeMap::new();
    for (path, view) in &head {
        for (index, entity) in view.tests.iter().enumerate() {
            crate::adapters::parallel::check_deadline(deadline)?;
            if matches.contains_key(&(path.clone(), index)) {
                continue;
            }
            if let Some(candidates) = named_bodies.get_mut(&(
                view.language.clone(),
                entity.symbol.clone(),
                entity.body_digest.clone(),
            )) {
                let ambiguous = candidates.len() > 1;
                if let Some(previous) = candidates.pop_front() {
                    used.insert(previous);
                    moved.insert((path.clone(), index), (previous, ambiguous));
                }
            }
        }
    }
    let mut bodies: BTreeMap<_, VecDeque<_>> = BTreeMap::new();
    for (index, (_, language, entity)) in old.iter().enumerate() {
        crate::adapters::parallel::check_deadline(deadline)?;
        if !used.contains(&index) {
            bodies
                .entry((language.to_string(), entity.body_digest.clone()))
                .or_default()
                .push_back(index);
        }
    }
    let mut result = Vec::new();
    for (path, view) in head {
        crate::adapters::parallel::check_deadline(deadline)?;
        let mut tests = Vec::new();
        for (index, entity) in view.tests.iter().enumerate() {
            crate::adapters::parallel::check_deadline(deadline)?;
            let direct = matches.get(&(path.clone(), index)).copied();
            let named = moved.get(&(path.clone(), index)).copied();
            let mut ambiguous = named.is_some_and(|(_, ambiguous)| ambiguous)
                || ambiguous_matches.contains(&(path.clone(), index));
            let matched = direct.or(named.map(|(index, _)| index)).or_else(|| {
                let candidates =
                    bodies.get_mut(&(view.language.clone(), entity.body_digest.clone()))?;
                ambiguous = candidates.len() > 1;
                candidates.pop_front()
            });
            let previous = matched.map(|old_index| {
                used.insert(old_index);
                old[old_index].2.clone()
            });
            let kind = match &previous {
                None => "added",
                Some(_) if direct.is_none() => "renamed",
                Some(old)
                    if old.body_digest != entity.body_digest
                        || old.annotations != entity.annotations =>
                {
                    "modified"
                }
                Some(_) => "unchanged",
            };
            tests.push(TestChange {
                entity: entity.clone(),
                previous,
                previous_path: matched.map(|index| old[index].0.clone()),
                kind,
                ambiguous,
            });
        }
        if includes(&path) && (filters.is_empty() || filters.is_match(&path)) {
            let previous = changes[&path]
                .old_path
                .as_ref()
                .and_then(|path| base.get(path))
                .cloned();
            result.push(FileView {
                path,
                view,
                previous,
                tests,
            });
        }
    }
    crate::adapters::parallel::check_deadline(deadline)?;
    Ok(result)
}
