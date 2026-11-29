//! Evaluate the configured syntax languages over added paths in snapshot scope.

use crate::adapters::diagnostic_budget::BuiltinResult;
use crate::domain::{CheckResult, ExecutionStatus, Severity, language};
use crate::report_evidence::report::diagnostic;
use crate::snapshot::Snapshot;
use serde_json::json;

pub fn evaluate(snapshot: &Snapshot, allowlist: &[String]) -> CheckResult {
    let id = language::ALLOW_LIST_CHECK;
    let mut result = BuiltinResult::new(CheckResult::pending(id, true, Severity::Error));
    let mut undetected = 0usize;
    let scan = (|| -> anyhow::Result<()> {
        for (path, change) in &snapshot.changes {
            result.check_deadline()?;
            if change.kind != "added" || !snapshot.feedback_includes(path) {
                continue;
            }
            let Some(language) = language::for_path(path) else {
                undetected += 1;
                continue;
            };
            result.matched_entities += 1;
            if allowlist.iter().any(|name| name == language.name) {
                continue;
            }
            let code = "language-not-allowed";
            result.push(diagnostic(
                code,
                Some(path),
                None,
                format!(
                    "Added file uses {} outside the configured language allowlist",
                    language.name
                ),
                json!({"code": code, "language": language.name, "path": path}),
                "Use an allowed language or review the policy allowlist.",
                language.name,
            ))?;
        }
        Ok(())
    })();
    result.metadata.insert("check_id".into(), json!(id));
    result.metadata.insert("allowlist".into(), json!(allowlist));
    result
        .metadata
        .insert("undetected_languages".into(), json!(undetected));
    match scan {
        Ok(()) => result.complete(),
        Err(cause) => result.block(ExecutionStatus::Blocked, cause.to_string()),
    }
    result.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{domain::Verdict, snapshot::Change};

    fn snapshot() -> Snapshot {
        Snapshot {
            root: ".".into(),
            identity: crate::snapshot::Identity {
                mode: "worktree".into(),
                base: "base".into(),
                head: "head".into(),
                content_digest: "fixture".into(),
                verification_digest: None,
                merge_request: None,
            },
            scope_evidence: Default::default(),
            changes: Default::default(),
            files: Default::default(),
            base_files: Default::default(),
            commits: Vec::new(),
            path_filter: Some("src".into()),
        }
    }

    #[test]
    fn allowlist_compares_classified_additions_inside_feedback_scope() {
        let mut snapshot = snapshot();
        for (path, kind) in [
            ("src/main.rs", "added"),
            ("src/module.ts", "added"),
            ("src/README.md", "added"),
            ("src/A.java", "modified"),
            ("outside.py", "added"),
        ] {
            snapshot.changes.insert(
                path.into(),
                Change {
                    kind: kind.into(),
                    old_path: None,
                    added_lines: Default::default(),
                    removed_lines: Default::default(),
                },
            );
        }
        let result = evaluate(&snapshot, &["rust".into(), "typescript".into()]);
        assert_eq!(result.verdict, Some(Verdict::Pass));
        assert_eq!(result.matched_entities, 2);
        assert_eq!(result.metadata["undetected_languages"], 1);
        let rejected = evaluate(&snapshot, &["rust".into()]);
        assert_eq!(rejected.verdict, Some(Verdict::Fail));
        assert_eq!(rejected.diagnostics.len(), 1);
        assert_eq!(rejected.diagnostics[0].evidence["path"], "src/module.ts");
    }
    #[test]
    fn overflowing_added_language_findings_keeps_the_check_incomplete() {
        let mut snapshot = snapshot();
        let change = Change {
            kind: "added".into(),
            old_path: None,
            added_lines: Default::default(),
            removed_lines: Default::default(),
        };
        for index in 0..=crate::domain::MAX_DIAGNOSTICS {
            snapshot
                .changes
                .insert(format!("src/Module{index}.java"), change.clone());
        }
        let result = evaluate(&snapshot, &["rust".into()]);
        assert_eq!(result.verdict, None);
        assert_eq!(result.execution.status, ExecutionStatus::Blocked);
        assert_eq!(result.metadata["diagnostic_output"]["complete"], false);
        assert!(result.diagnostics.len() <= crate::domain::MAX_DIAGNOSTICS);
    }
}
