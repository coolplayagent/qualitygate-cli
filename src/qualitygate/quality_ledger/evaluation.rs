//! Apply policy decisions to immutable changed paths or to individual findings.
use crate::{
    config::{
        Plan, RuleSetting,
        catalog::Entry,
        ledger::{Exception, Expiry, Suppression},
    },
    domain::{CheckResult, ExecutionStatus, Verdict},
    snapshot::Snapshot,
};
use anyhow::{Result, ensure};
use globset::{Glob, GlobSetBuilder};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, Instant},
};

/// Per-run indexes keep exceptions and suppressions tied to their own rule.
/// Check expiry again after the last producer and diagnostic have been verified.
pub(crate) struct RunLedger<'a> {
    exceptions: BTreeMap<&'a str, Vec<Exception>>,
    suppressions: BTreeMap<&'a str, Vec<&'a Suppression>>,
    pub(crate) pending: PendingExpiries,
}

pub(crate) struct PendingExpiries {
    started_at: u64,
    exceptions: Vec<(Expiry, String)>,
    gaps: Vec<String>,
}

impl<'a> RunLedger<'a> {
    pub(crate) fn new(plan: &'a Plan) -> Result<Self> {
        let mut ledger = Self {
            exceptions: BTreeMap::new(),
            suppressions: BTreeMap::new(),
            pending: PendingExpiries {
                started_at: crate::config::policy_store::now()?,
                exceptions: Vec::new(),
                gaps: Vec::new(),
            },
        };
        for entry in &plan.suppressions {
            ledger
                .suppressions
                .entry(&entry.rule_id)
                .or_default()
                .push(entry);
        }
        for entry in &plan.exceptions {
            ledger
                .exceptions
                .entry(&entry.rule_id)
                .or_default()
                .push(entry.clone());
        }
        Ok(ledger)
    }

    pub(crate) async fn exception(
        &mut self,
        id: &str,
        entry: &Entry,
        setting: &RuleSetting,
        snapshot: &Arc<Snapshot>,
    ) -> Result<Coverage> {
        let Some(entries) = self.exceptions.remove(id) else {
            return Ok(Coverage::default());
        };
        let now = self.pending.started_at;
        let entry = entry.clone();
        let setting = setting.clone();
        let snapshot = Arc::clone(snapshot);
        Ok(tokio::task::spawn_blocking(move || {
            coverage(&entries, &entry, &setting, &snapshot, now)
                .unwrap_or_else(Coverage::incomplete)
        })
        .await?)
    }

    pub(crate) fn apply(&mut self, result: &mut CheckResult, coverage: Coverage) {
        coverage.annotate(result);
        if let Some(reason) = coverage.blocker {
            self.pending.gaps.push(reason);
        }
        self.pending.exceptions.extend(coverage.full);
        if let Some(entries) = self.suppressions.remove(result.id.as_str()) {
            suppress(result, &entries, self.pending.started_at);
        }
    }
}

impl PendingExpiries {
    pub(crate) fn finish(
        mut self,
        suppressions: &[Suppression],
        results: &mut [CheckResult],
    ) -> Result<Vec<String>> {
        if !suppressions.is_empty() {
            for result in results {
                result.suppressed_diagnostics.get_or_insert_with(Vec::new);
            }
        }
        if suppressions.is_empty() && self.exceptions.is_empty() {
            return Ok(self.gaps);
        }
        let completed_at = crate::config::policy_store::now()?.max(self.started_at);
        self.gaps.extend(
            suppressions
                .iter()
                .filter_map(|entry| entry.expired_reason(completed_at)),
        );
        for (expiry, reason) in self.exceptions {
            if expiry.expired(completed_at) {
                self.gaps.push(format!("expired {reason} during the check"));
            }
        }
        Ok(self.gaps)
    }
}

#[derive(Default)]
pub(crate) struct Coverage {
    partial: Vec<String>,
    full: Vec<(Expiry, String)>,
    blocker: Option<String>,
}
impl Coverage {
    fn incomplete(error: anyhow::Error) -> Self {
        Self {
            blocker: Some(format!("Cannot evaluate exception coverage: {error:#}")),
            ..Self::default()
        }
    }

    pub(crate) fn outcome(&self, result: &mut CheckResult) -> bool {
        if let Some(reason) = &self.blocker {
            result.block(ExecutionStatus::Blocked, reason);
        } else if let Some((_, reason)) = self.full.first() {
            result.skip(reason);
        } else {
            return false;
        }
        true
    }
    fn annotate(&self, result: &mut CheckResult) {
        if !self.partial.is_empty() {
            result
                .metadata
                .insert("exceptions".into(), json!({"partial":self.partial}));
        }
    }
}

struct Selector {
    paths: globset::GlobSet,
    languages: Vec<String>,
    independent: bool,
}

impl Selector {
    fn new(paths: &[String], languages: &[String], independent: bool) -> Result<Self> {
        let mut globs = GlobSetBuilder::new();
        for path in paths {
            globs.add(Glob::new(path)?);
        }
        Ok(Self {
            paths: globs.build()?,
            languages: languages.to_vec(),
            independent,
        })
    }
}

fn selectors(entry: &Entry, setting: &RuleSetting) -> Result<Vec<Selector>> {
    if let Some(rule) = &entry.custom {
        // Producer facts can depend on inputs outside every syntax selector.
        if !rule.fact_sources.is_empty() {
            return Ok(vec![Selector::new(&[], &[], true)?]);
        }
        let mut result = vec![Selector::new(
            &rule.applies_to.paths,
            &rule.language,
            false,
        )?];
        for source in rule.sources.values() {
            result.push(Selector::new(
                &source.applies_to.paths,
                &source.language,
                true,
            )?);
        }
        return Ok(result);
    }
    // An ecosystem label cannot narrow manifest or whole-graph changes.
    // Only configured file selectors constrain a built-in rule's changed paths.
    let strings = |key| -> Result<Vec<String>> {
        setting
            .parameters
            .get(key)
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map(Option::unwrap_or_default)
            .map_err(Into::into)
    };
    Ok(vec![Selector::new(
        &strings("paths")?,
        &strings("languages")?,
        false,
    )?])
}

pub(crate) fn coverage(
    entries: &[Exception],
    entry: &Entry,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    now: u64,
) -> Result<Coverage> {
    let mut result = Coverage::default();
    if entries.is_empty() {
        return Ok(result);
    }
    let selectors = selectors(entry, setting)?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut range = Vec::new();
    for (path, delta) in &snapshot.changes {
        for (name, file) in std::iter::once((
            path,
            snapshot
                .files
                .get(path)
                .or_else(|| snapshot.base_files.get(path)),
        ))
        .chain(
            delta
                .old_path
                .as_ref()
                .map(|old| (old, snapshot.base_files.get(old))),
        ) {
            ensure!(
                Instant::now() < deadline,
                "Exception scope evaluation exceeded its deadline"
            );
            let language =
                crate::domain::language::for_text_source(name, file.map_or(&[][..], |f| &f.bytes));
            if selectors.iter().any(|selector| {
                (selector.independent || snapshot.feedback_includes(name))
                    && (selector.paths.is_empty() || selector.paths.is_match(name))
                    && (selector.languages.is_empty()
                        || language
                            .is_some_and(|lang| selector.languages.iter().any(|item| item == lang)))
            }) {
                range.push((name, language));
            }
        }
    }
    for exception in entries {
        let paths = crate::snapshot_scope::exclusions::matcher(&exception.scope.paths)?;
        let mut count = 0;
        for &(name, language) in &range {
            ensure!(
                Instant::now() < deadline,
                "Exception scope evaluation exceeded its deadline"
            );
            if (paths.is_empty() || paths.is_match(name))
                && (exception.scope.languages.is_empty()
                    || language
                        .is_some_and(|lang| exception.scope.languages.iter().any(|n| n == lang)))
            {
                count += 1;
            }
        }
        if count == 0 {
            continue;
        }
        if count < range.len() {
            result.partial.push(exception.id.clone());
        } else {
            let reason = format!(
                "exception {} (owner {}, expires_on {})",
                exception.id,
                exception.owner,
                exception.expires_on.date()
            );
            if exception.expires_on.expired(now) {
                result
                    .blocker
                    .get_or_insert_with(|| format!("expired {reason}"));
            } else {
                result.full.push((exception.expires_on.clone(), reason));
            }
        }
    }
    Ok(result)
}

/// Partition findings from one rule, preserving the independently recorded execution state.
pub(crate) fn suppress(result: &mut CheckResult, entries: &[&Suppression], now: u64) {
    let entries: BTreeMap<_, _> = entries
        .iter()
        .map(|entry| (entry.fingerprint.as_str(), entry))
        .collect();
    let mut matched = BTreeSet::new();
    let mut suppressed = Vec::new();
    let expired = entries.values().find_map(|s| s.expired_reason(now));
    let mut records = Vec::new();
    for diagnostic in std::mem::take(&mut result.diagnostics) {
        if let Some(entry) = entries.get(diagnostic.fingerprint.as_str()) {
            let first = matched.insert(&entry.id);
            if !entry
                .expires_on
                .as_ref()
                .is_some_and(|date| date.expired(now))
            {
                if first {
                    records.push(entry);
                }
                suppressed.push(diagnostic);
                continue;
            }
        }
        result.diagnostics.push(diagnostic);
    }
    if !suppressed.is_empty()
        && result.execution.status == ExecutionStatus::Completed
        && result.verdict == Some(Verdict::Fail)
        && result.diagnostics.is_empty()
    {
        result.complete();
    }
    result.suppressed_diagnostics = Some(suppressed);
    result
        .metadata
        .insert("suppressions".into(), json!(records));
    result.metadata.insert(
        "unmatched_suppressions".into(),
        json!(entries.len() - matched.len()),
    );
    if let Some(reason) = &expired {
        let message = result
            .execution
            .reason
            .as_ref()
            .map_or_else(|| reason.clone(), |other| format!("{other}; {reason}"));
        result.block(ExecutionStatus::Blocked, message);
    }
}

/// List entries from the same authenticated policy authority as the check command.
pub async fn list(root: std::path::PathBuf, path: String) -> Result<serde_json::Value> {
    let active = crate::application::policy_active::load(root.clone()).await?;
    if let Some(active) = &active {
        ensure!(
            active.active.evaluator_digest() == crate::application::evaluator_digest().await?,
            "Active policy requires revalidation with this evaluator executable"
        );
    }
    tokio::task::spawn_blocking(move || {
        let (policy, source) = if let Some(active) = active {
            (
                active.active.frozen.resolve(&active.active.config)?.0,
                active.active.reference,
            )
        } else {
            let config = crate::config::read(&root, path.as_ref())?;
            let catalog = crate::config::catalog::read(&root, &config)?;
            (catalog.resolve(&config)?, path)
        };
        let now = crate::config::policy_store::now()?;
        let rows = policy
            .exceptions
            .iter()
            .map(|entry| {
                let mut row = serde_json::to_value(entry)?;
                row["status"] = json!(if entry.expires_on.expired(now) {
                    "expired"
                } else {
                    "active"
                });
                Ok(row)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(json!({"kind":"policy_exceptions","policy_source":source,"exceptions":rows}))
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ecosystem_languages_do_not_hide_manifest_changes_or_rename_sources() {
        let mut snapshot = crate::application::test_support::snapshot(std::path::Path::new("unit"));
        let entry: Entry = serde_json::from_value(json!({"origin":"builtin","package":"lang-java","builtin":{
            "id":"module-boundary","version":1,"description":"Dependency boundaries","implementation":"module-boundary",
            "language":["java"],"requires_capabilities":[],"defaults":{}}})).unwrap();
        let settings = entry.defaults();
        let exception = serde_json::from_value(
            json!({"id":"old","rule_id":"module-boundary","scope":{"paths":["legacy/**"]},
            "expires_on":"2099-01-01","reason":"migration","owner":"team"}),
        )
        .unwrap();
        let exceptions = [exception];
        let evaluate =
            |snapshot: &Snapshot| coverage(&exceptions, &entry, &settings, snapshot, 0).unwrap();
        let mut change = crate::snapshot::Change {
            kind: "added".into(),
            old_path: None,
            added_lines: Default::default(),
            removed_lines: Default::default(),
        };
        assert!(evaluate(&snapshot).full.is_empty());
        snapshot
            .changes
            .insert("legacy/A.java".into(), change.clone());
        assert!(!evaluate(&snapshot).full.is_empty());
        change.kind = "renamed".into();
        change.old_path = Some("new/pom.xml".into());
        snapshot.changes.insert("legacy/pom.xml".into(), change);
        let partial = evaluate(&snapshot);
        assert!(partial.full.is_empty());
        assert_eq!(partial.partial, ["old"]);
    }

    #[test]
    fn a_suppressed_finding_cannot_repair_an_execution_gap() {
        let mut result = CheckResult::pending("rule", true, crate::domain::Severity::Error);
        let diagnostic: crate::domain::Diagnostic=serde_json::from_value(json!({
            "id":"finding","fingerprint":format!("sha256:{}", "a".repeat(64)),"message":"review","evidence":{},"fix":"repair","recheck":{"argv":[]}
        })).unwrap();
        result.diagnostics.push(diagnostic);
        result.block(ExecutionStatus::TimedOut, "deadline");
        let entry = serde_json::from_value(
            json!({"id":"waive","rule_id":"rule","fingerprint":format!("sha256:{}", "a".repeat(64)),
            "category":"accepted_risk","reason":"known"}),
        )
        .unwrap();
        suppress(&mut result, &[&entry], 0);
        assert_eq!(result.suppressed_diagnostics.unwrap().len(), 1);
        assert_eq!(result.execution.status, ExecutionStatus::TimedOut);
        assert_eq!(result.verdict, None);
    }
    #[test]
    fn named_sources_keep_their_independent_scope_without_including_unrelated_changes() {
        let mut snapshot =
            crate::application::test_support::snapshot(std::path::Path::new("fixture"));
        snapshot.path_filter = Some("legacy".into());
        let entry:Entry=serde_json::from_value(json!({"origin":"fixture","package":"project","custom":{
            "schema_version":3,"id":"files","version":1,"source":{"document":"docs.md","section":"test","content_hash":"unit"},
            "when":{"entity":"file"},"fix":"review","applies_to":{"paths":["legacy/**"]},"sources":{"tests":{
                "when":{"entity":"file"},"applies_to":{"paths":["tests/**"]},"requires_capabilities":["files"]
            }}
        }})).unwrap();
        let exceptions = [serde_json::from_value(
            json!({"id":"e","rule_id":"files","owner":"team","reason":"migration",
            "scope":{"paths":["legacy/**"],"languages":["rust"]},"expires_on":"2099-01-01"}),
        )
        .unwrap()];
        let change = crate::snapshot::Change {
            kind: "added".into(),
            old_path: None,
            added_lines: Default::default(),
            removed_lines: Default::default(),
        };
        snapshot
            .changes
            .insert("legacy/a.rs".into(), change.clone());
        snapshot
            .changes
            .insert("docs/notes.md".into(), change.clone());
        let eval = |s: &Snapshot| coverage(&exceptions, &entry, &entry.defaults(), s, 0).unwrap();
        assert!(!eval(&snapshot).full.is_empty());
        snapshot.changes.insert("tests/a.rs".into(), change);
        let c = eval(&snapshot);
        assert!(c.full.is_empty());
        assert_eq!(c.partial, ["e"]);
    }
}
