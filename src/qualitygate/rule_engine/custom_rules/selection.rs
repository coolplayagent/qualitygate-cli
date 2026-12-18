//! Acquire bounded rule subjects, sharing one allowance across every named source.
use super::{Result, Snapshot, Subject, file_inventory};
use crate::{
    adapters::{entity_changes, syntax},
    domain::{
        Range,
        language::require_syntax_capabilities,
        operator::{MAX_ENTITIES, MAX_FACT_BYTES},
    },
    rule_catalog::custom_validation::{Scope, Selector},
    rule_engine::{evaluation_facts::BorrowedRuleFacts, markers},
};
use anyhow::{bail, ensure};
use std::{collections::BTreeMap, time::Instant};

pub(super) struct Budget {
    deadline: Instant,
    entities: usize,
    bytes: usize,
}

impl Budget {
    pub(super) fn new() -> Self {
        Self::until(crate::adapters::parallel::deadline())
    }

    pub(super) fn until(deadline: Instant) -> Self {
        Self {
            deadline,
            entities: 0,
            bytes: 0,
        }
    }

    pub(super) fn deadline(&self) -> Instant {
        self.deadline
    }

    pub(super) fn check(&self) -> Result<()> {
        ensure!(
            Instant::now() < self.deadline,
            "Named source acquisition exceeded its 30-second deadline"
        );
        Ok(())
    }

    // Reserve normalized name/text/path bytes before retaining an owned subject.
    // Marker declarations count as retained text, even when assertions inspect
    // only their fields and the expression does not expose their contents.
    pub(super) fn reserve(&mut self, name: usize, text: usize, path: usize) -> Result<()> {
        self.check()?;
        let bytes = self
            .bytes
            .saturating_add(name)
            .saturating_add(text)
            .saturating_add(path);
        ensure!(
            self.entities < MAX_ENTITIES && bytes <= MAX_FACT_BYTES,
            "Named sources exceed 50000 entities or 32 MiB facts"
        );
        self.entities += 1;
        self.bytes = bytes;
        Ok(())
    }

    pub(super) fn reserve_bytes(&mut self, retained: usize) -> Result<()> {
        self.check()?;
        let bytes = self.bytes.saturating_add(retained);
        ensure!(bytes <= MAX_FACT_BYTES, "Named sources exceed 32 MiB facts");
        self.bytes = bytes;
        Ok(())
    }
}

/// File inventory and retained dependency checks apply the same path and language filters.
pub(super) struct FileFilter<'a> {
    paths: std::borrow::Cow<'a, globset::GlobSet>,
    languages: &'a [String],
}

impl<'a> FileFilter<'a> {
    pub(super) fn new(selector: Selector<'a>) -> Result<Self> {
        Ok(Self {
            paths: selector.paths()?,
            languages: selector.language,
        })
    }

    pub(super) fn matches(&self, path: &str) -> bool {
        (self.paths.is_empty() || self.paths.is_match(path))
            && (self.languages.is_empty()
                || syntax::language(path)
                    .is_some_and(|language| self.languages.iter().any(|value| value == language)))
    }
}

fn requirements(
    selector: Selector<'_>,
    snapshot: &Snapshot,
    facts: &BorrowedRuleFacts<'_>,
) -> Result<()> {
    selector.validate()?;
    if selector.requires("external_provenance") && facts.provenance.is_none() {
        bail!("Required project capability unavailable: external_provenance");
    }
    if selector.applies_to.provenance_scope.as_deref() == Some("ai_only")
        && facts.provenance.is_none()
    {
        bail!("AI-only scope requires verified external execution provenance");
    }
    if selector
        .marker
        .is_some_and(|marker| marker.kind == "git_trailer")
        && facts.git_trailers.is_none()
    {
        bail!("Commit-to-entity provenance is required for git_trailer binding");
    }
    if selector.requires("dependency_resolution") {
        require_projects(facts, snapshot)?;
    }
    Ok(())
}

pub(super) fn require_projects(facts: &BorrowedRuleFacts<'_>, snapshot: &Snapshot) -> Result<()> {
    ensure!(
        !facts.projects.is_empty(),
        "Required project capability unavailable: dependency_resolution; declare depends_on for a project facts command"
    );
    if facts.projects.iter().any(|project| {
        project.schema_version != 1
            || !matches!(project.ecosystem.as_str(), "maven" | "python")
            || project.snapshot_digest != snapshot.identity.content_digest
    }) {
        bail!("Required project facts are unsupported or belong to another snapshot");
    }
    Ok(())
}

pub(super) fn collect(
    selector: Selector<'_>,
    snapshot: &Snapshot,
    facts: &BorrowedRuleFacts<'_>,
    budget: &mut Budget,
) -> Result<Vec<Subject>> {
    budget.check()?;
    requirements(selector, snapshot, facts)?;
    let provenance = facts.provenance;
    let change = selector.change();
    if selector.when.entity == "commit" {
        let mut subjects = Vec::new();
        for (oid, message) in &snapshot.commits {
            let name = message.lines().next().unwrap_or_default();
            budget.reserve(name.len(), message.len(), 0)?;
            subjects.push(Subject {
                file: None,
                range: None,
                identity: oid.clone(),
                name: name.into(),
                text: message.clone(),
                declaration: None,
                triggered: true,
            });
        }
        budget.check()?;
        return Ok(subjects);
    }
    if selector.when.entity == "file" {
        return file_inventory::selected_subjects(selector, snapshot, budget);
    }
    let files = entity_changes::collect_filtered(
        snapshot,
        selector.paths()?.as_ref(),
        selector.language,
        selector.scope == Scope::Named,
        if selector.when.entity == "test_method" {
            entity_changes::Discovery::Tests
        } else {
            entity_changes::Discovery::Local
        },
        budget.deadline(),
        facts.syntax,
    )?;
    let mut subjects = Vec::new();
    for file in files {
        budget.check()?;
        require_syntax_capabilities(&file.view.language, selector.requires_capabilities)?;
        match selector.when.entity.as_str() {
            "test_method" => {
                let bytes = &snapshot.files[&file.path].bytes;
                for test in &file.tests {
                    budget.check()?;
                    let in_scope = selector.applies_to.provenance_scope.as_deref()
                        != Some("ai_only")
                        || provenance
                            .is_some_and(|facts| facts.participated(&file.path, &test.entity));
                    let triggered = (change == "any" || test.kind == change) && in_scope;
                    let (previous_declaration, declaration) = match selector.marker {
                        Some(marker) => (
                            markers::previous_declaration(marker, test, facts.git_trailers)?,
                            markers::bound_declaration(
                                marker,
                                &test.entity,
                                &file.view,
                                &file.path,
                                false,
                                facts.git_trailers,
                            )?,
                        ),
                        None => (None, None),
                    };
                    let retained = previous_declaration.is_some();
                    if !triggered && !retained && declaration.is_none() {
                        continue;
                    }
                    let entity = &test.entity;
                    let text = &bytes[entity.byte_range.clone()];
                    budget.reserve(
                        entity.name.len(),
                        text.len()
                            .saturating_add(declaration.as_ref().map_or(0, String::len)),
                        file.path.len(),
                    )?;
                    subjects.push(Subject {
                        triggered,
                        file: Some(file.path.clone()),
                        range: if snapshot.delivery()
                            && retained
                            && previous_declaration != declaration
                        {
                            None
                        } else {
                            Some(entity.range.clone())
                        },
                        identity: entity.symbol.clone(),
                        name: entity.name.clone(),
                        text: std::str::from_utf8(text)?.into(),
                        declaration,
                    });
                }
            }
            "comment" | "import" => {
                let mut counts = BTreeMap::new();
                if let Some(previous) = &file.previous {
                    for (text, _) in text_entities(previous, &selector.when.entity) {
                        budget.check()?;
                        *counts.entry(text).or_insert(0usize) += 1;
                    }
                }
                for (text, range) in text_entities(&file.view, &selector.when.entity) {
                    budget.check()?;
                    if change != "any"
                        && let Some(count) = counts.get_mut(text)
                        && *count > 0
                    {
                        *count -= 1;
                        continue;
                    }
                    budget.reserve(text.len(), text.len(), file.path.len())?;
                    subjects.push(Subject {
                        triggered: true,
                        file: Some(file.path.clone()),
                        range: Some(range.clone()),
                        identity: text.into(),
                        name: text.into(),
                        text: text.into(),
                        declaration: None,
                    });
                }
            }
            other => bail!("Unsupported DSL entity: {other}"),
        }
    }
    budget.check()?;
    Ok(subjects)
}

fn text_entities<'a>(
    view: &'a syntax::Structure,
    kind: &str,
) -> Box<dyn Iterator<Item = (&'a str, &'a Range)> + 'a> {
    if kind == "comment" {
        Box::new(
            view.comments
                .iter()
                .map(|value| (value.text.as_str(), &value.range)),
        )
    } else {
        Box::new(
            view.imports
                .iter()
                .map(|value| (value.text.as_str(), &value.range)),
        )
    }
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;
