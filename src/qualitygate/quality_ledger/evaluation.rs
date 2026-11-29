//! Apply policy decisions to immutable changed paths or to individual findings.
use crate::{
    config::{
        RuleSetting,
        catalog::Entry,
        ledger::{Exception, Suppression},
    },
    domain::{CheckResult, ExecutionStatus, Verdict},
    snapshot::Snapshot,
};
use anyhow::{Result, ensure};
use globset::{Glob, GlobSetBuilder};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(crate) struct Coverage {
    partial: Vec<String>,
    full: Option<String>,
    blocker: Option<String>,
}
impl Coverage {
    pub(crate) fn incomplete(error: anyhow::Error) -> Self {
        Self {
            blocker: Some(format!("Cannot evaluate exception coverage: {error:#}")),
            ..Self::default()
        }
    }

    pub(crate) fn outcome(&self, result: &mut CheckResult) -> bool {
        if let Some(reason) = &self.blocker {
            result.block(ExecutionStatus::Blocked, reason);
        } else if let Some(reason) = &self.full {
            result.skip(reason);
        } else {
            return false;
        }
        true
    }
    pub(crate) fn annotate(&self, result: &mut CheckResult) {
        if !self.partial.is_empty() {
            result
                .metadata
                .insert("exceptions".into(), json!({"partial":self.partial}));
        }
    }
    pub(crate) fn blocker(&self) -> Option<&str> {
        self.blocker.as_deref()
    }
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
    let mut paths = GlobSetBuilder::new();
    let mut languages: Vec<&str> = Vec::new();
    if let Some(rule) = &entry.custom {
        // Named sources may contribute paths outside the primary selector. Use the
        // entire change in that case, so a narrow primary source cannot hide another.
        if rule.sources.is_empty() && rule.fact_sources.is_empty() {
            for pattern in &rule.applies_to.paths {
                paths.add(Glob::new(pattern)?);
            }
            languages.extend(rule.language.iter().map(String::as_str));
        }
    } else if entry.builtin.is_some() {
        // The package language describes an ecosystem. Only explicit selectors
        // constrain the changed paths of an executable built-in rule.
        if let Some(patterns) = setting.parameters.get("paths").and_then(|v| v.as_array()) {
            for pattern in patterns.iter().filter_map(|v| v.as_str()) {
                paths.add(Glob::new(pattern)?);
            }
        }
        if let Some(names) = setting
            .parameters
            .get("languages")
            .and_then(|v| v.as_array())
        {
            languages.extend(names.iter().filter_map(|v| v.as_str()));
        }
    }
    let paths = paths.build()?;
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
            if !snapshot.feedback_includes(name) || !paths.is_empty() && !paths.is_match(name) {
                continue;
            }
            let language =
                crate::domain::language::for_text_source(name, file.map_or(&[][..], |f| &f.bytes));
            if languages.is_empty() || language.is_some_and(|name| languages.contains(&name)) {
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
                result.full.get_or_insert(reason);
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
        assert!(evaluate(&snapshot).full.is_none());
        snapshot
            .changes
            .insert("legacy/A.java".into(), change.clone());
        assert!(evaluate(&snapshot).full.is_some());
        change.kind = "renamed".into();
        change.old_path = Some("new/pom.xml".into());
        snapshot.changes.insert("legacy/pom.xml".into(), change);
        let partial = evaluate(&snapshot);
        assert!(partial.full.is_none());
        assert_eq!(partial.partial, ["old"]);
    }

    #[test]
    fn a_suppressed_finding_cannot_repair_an_execution_gap() {
        let mut result = CheckResult::pending("rule", true, crate::domain::Severity::Error);
        let diagnostic: crate::domain::Diagnostic=serde_json::from_value(json!({
            "id":"finding","fingerprint":"key","message":"review","evidence":{},"fix":"repair","recheck":{"argv":[]}
        })).unwrap();
        result.diagnostics.push(diagnostic);
        result.block(ExecutionStatus::TimedOut, "deadline");
        let entry =
            serde_json::from_value(json!({"id":"waive","rule_id":"rule","fingerprint":"key",
            "category":"accepted_risk","reason":"known"}))
            .unwrap();
        suppress(&mut result, &[&entry], 0);
        assert_eq!(result.suppressed_diagnostics.unwrap().len(), 1);
        assert_eq!(result.execution.status, ExecutionStatus::TimedOut);
        assert_eq!(result.verdict, None);
    }
}
