//! Explicit file contracts over captured inputs, including unchanged files.

use super::{Report, Result, Snapshot, Subject, selection};
use crate::domain::operator::{MAX_ENTITIES, MAX_FACT_BYTES};
use crate::rule_catalog::custom_validation::{Scope, Selector};
use anyhow::bail;
use serde_json::json;
use std::time::Instant;

fn deadline_check(deadline: Instant) -> Result<()> {
    if Instant::now() >= deadline {
        bail!("File rule exceeded its 30-second analysis budget");
    }
    Ok(())
}

pub(super) fn selected_subjects(
    selector: Selector<'_>,
    snapshot: &Snapshot,
    budget: &mut selection::Budget,
) -> Result<Vec<Subject>> {
    let deadline = budget.deadline();
    deadline_check(deadline)?;
    let filters = selection::FileFilter::new(selector)?;
    let change = selector.change();
    let mut bytes = 0usize;
    let mut subjects = Vec::new();
    type Candidate<'a> = (&'a String, Result<Option<&'a crate::snapshot::File>>);
    let files: Box<dyn Iterator<Item = Candidate<'_>>> = if change == "all" {
        Box::new(
            snapshot
                .files
                .iter()
                .map(|(path, file)| (path, Ok(Some(file)))),
        )
    } else {
        Box::new(
            snapshot
                .changes
                .iter()
                .filter(|(_, delta)| change == "any" || delta.kind == change)
                .map(|(path, delta)| (path, delta.current_file(path, &snapshot.files))),
        )
    };
    let scope = snapshot.scope_index();
    for (path, file) in files {
        deadline_check(deadline)?;
        let included = match selector.scope {
            Scope::Named => true,
            Scope::FileAggregate => snapshot.feedback_includes(path),
            Scope::Selected => scope.includes(path),
        };
        if !included || !filters.matches(path) {
            continue;
        }
        // Consume the lookup only after path/language filtering. A selected
        // non-deletion with no bytes must not disappear from the inventory.
        let Some(file) = file? else { continue };
        bytes = bytes
            .checked_add(file.bytes.len())
            .ok_or_else(|| anyhow::anyhow!("File rule byte count overflow"))?;
        if subjects.len() >= MAX_ENTITIES || bytes > MAX_FACT_BYTES {
            bail!("File rule exceeds 50,000 files or 32 MiB of selected text");
        }
        budget.reserve(path.len(), file.bytes.len(), path.len())?;
        subjects.push(Subject {
            file: Some(path.clone()),
            range: None,
            identity: path.clone(),
            name: path.clone(),
            text: std::str::from_utf8(&file.bytes)?.into(),
            declaration: None,
            triggered: true,
        });
    }
    deadline_check(deadline)?;
    Ok(subjects)
}

pub(super) fn measure(
    snapshot: &Snapshot,
    subjects: &[Subject],
    deadline: Instant,
    report: &mut Report<'_>,
) -> Result<()> {
    let rule = report.rule;
    deadline_check(deadline)?;
    let mut words = 0usize;
    let mut lines = 0usize;
    for subject in subjects {
        deadline_check(deadline)?;
        let count = subject.text.lines().count();
        lines += count;
        words += subject.text.split_whitespace().count();
        if let Some(maximum) = rule.then.max_lines
            && count > maximum
        {
            report.violation(
                subject.file.as_deref(),
                None,
                format!("File has {count} lines; max_lines is {maximum}"),
                json!({"assertion":"max_lines", "count":count,"maximum":maximum}),
                "max_lines",
            )?;
        }
    }
    let files = subjects.len();
    for (assertion, count, violation) in [
        (
            "min_count",
            files,
            rule.then.min_count.filter(|minimum| files < *minimum),
        ),
        (
            "max_total_words",
            words,
            rule.then.max_total_words.filter(|maximum| words > *maximum),
        ),
    ] {
        if let Some(limit) = violation {
            report.violation(
                None,
                None,
                format!("File inventory {assertion} failed: observed {count}, limit {limit}"),
                json!({"assertion":assertion,"count":count,"limit":limit}),
                assertion,
            )?;
        }
    }
    for path in &rule.then.required_paths {
        if !snapshot.files.contains_key(path) {
            report.violation(
                Some(path),
                None,
                format!("Required file is missing from the selected snapshot: {path}"),
                json!({"assertion":"required_paths","path":path}),
                "required_paths",
            )?;
        }
    }
    report.result.metadata.insert("file_inventory".into(), json!({
        "files":subjects.len(),"lines":lines,"words":words,
        "word_unit":"Unicode whitespace-separated segments",
        "required_paths":rule.then.required_paths,"snapshot_digest":snapshot.identity.content_digest
    }));
    deadline_check(deadline)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        config::CustomRule,
        domain::{CheckResult, Severity},
        snapshot::{File, Identity},
    };

    #[test]
    fn complete_file_inventory_refuses_expired_and_oversized_work_without_partial_success() {
        let rule: CustomRule = serde_json::from_value(json!({
            "id":"inventory","version":1,"source":{"document":"AGENTS.md","section":"Files","content_hash":format!("sha256:{}", "0".repeat(64))},
            "requires_capabilities":["files"],"when":{"entity":"file","change":"all"},
            "then":{"min_count":1},"fix":"Restore the required files"
        })).unwrap();
        let mut snapshot = Snapshot {
            scope_evidence: Default::default(),
            root: "/repo".into(),
            identity: Identity {
                verification_digest: None,
                mode: "worktree".into(),
                base: "base".into(),
                head: "head".into(),
                content_digest: "digest".into(),
                merge_request: None,
            },
            files: Default::default(),
            base_files: Default::default(),
            changes: Default::default(),
            path_filter: None,
            commits: vec![],
        };
        let expired = Instant::now();
        assert!(
            selected_subjects(
                Selector::primary(&rule),
                &snapshot,
                &mut selection::Budget::until(expired)
            )
            .is_err()
        );
        assert!(
            measure(
                &snapshot,
                &[],
                expired,
                &mut Report::new(
                    &rule,
                    &mut CheckResult::pending("inventory", true, Severity::Error)
                ),
            )
            .is_err()
        );
        for index in 0..3 {
            snapshot.files.insert(
                format!("{index}.txt"),
                File {
                    bytes: vec![b'a'; 11 * 1024 * 1024],
                    executable: false,
                },
            );
        }
        assert!(
            selected_subjects(
                Selector::primary(&rule),
                &snapshot,
                &mut selection::Budget::new()
            )
            .err()
            .unwrap()
            .to_string()
            .contains("32 MiB")
        );
        snapshot.files.clear();
        for index in 0..50_001 {
            snapshot.files.insert(
                format!("{index}.txt"),
                File {
                    bytes: vec![],
                    executable: false,
                },
            );
        }
        assert!(
            selected_subjects(
                Selector::primary(&rule),
                &snapshot,
                &mut selection::Budget::new()
            )
            .err()
            .unwrap()
            .to_string()
            .contains("50,000 files")
        );
    }
}
