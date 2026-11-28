use super::*;
use crate::{
    application::test_support,
    architecture_model::model::Settings,
    domain::{MAX_DIAGNOSTICS, Verdict},
    snapshot::Change,
};
use std::path::Path;

fn model(require_mapping: bool) -> Compiled {
    Compiled::load(
        &Settings {
            path: "architecture.yaml".into(),
            source_paths: vec!["src/**".into()],
            require_mapping,
        },
        br#"
schema_version: 1
elements:
  - {id: billing, kind: module, paths: ['src/billing/**', 'src/**/charge.rs']}
  - {id: api, kind: module, paths: ['src/api/**']}
interfaces:
  - {id: charges, direction: provided, element: billing}
edges:
  - {from: api, to: billing, kind: calls}
"#,
    )
    .unwrap()
}

fn change(kind: &str, old_path: Option<&str>) -> Change {
    Change {
        kind: kind.into(),
        old_path: old_path.map(str::to_owned),
        added_lines: Default::default(),
        removed_lines: Default::default(),
    }
}

#[test]
fn mapped_changes_and_document_only_edits_complete_without_findings() {
    let mut snapshot = test_support::snapshot(Path::new("."));
    snapshot
        .changes
        .insert("docs/guide.md".into(), change("added", None));
    let model = model(true);
    let docs = evaluate(&model, &snapshot);
    assert_eq!(docs.verdict, Some(Verdict::Pass));
    assert_eq!(docs.matched_entities, 0);
    assert_eq!(
        docs.metadata["architecture"],
        json!({"elements": 2,"interfaces": 1})
    );
    snapshot.changes.insert(
        "src/billing/charge.rs".into(),
        change("renamed", Some("src/previous.rs")),
    );
    let mapped = evaluate(&model, &snapshot);
    assert_eq!(mapped.verdict, Some(Verdict::Pass));
    assert_eq!(mapped.matched_entities, 1);
}

#[test]
fn mixed_gaps_block_on_ambiguity_and_path_scope_selects_the_deleted_path() {
    let mut snapshot = test_support::snapshot(Path::new("."));
    snapshot.changes.insert(
        "src/retired/mod.rs".into(),
        change("deleted", Some("src/retired/mod.rs")),
    );
    snapshot
        .changes
        .insert("src/api/charge.rs".into(), change("modified", None));
    for strict in [false, true] {
        let model = model(strict);
        snapshot.path_filter = None;
        let mixed = evaluate(&model, &snapshot);
        assert!(mixed.required);
        assert_eq!(mixed.execution.status, ExecutionStatus::Blocked);
        assert_eq!(
            mixed.execution.reason.as_deref(),
            Some("ambiguous element mapping")
        );
        assert_eq!(mixed.diagnostics.len(), if strict { 2 } else { 1 });
        assert_eq!(
            mixed.diagnostics[0].evidence["matched_elements"],
            json!(["api", "billing"])
        );
        snapshot.path_filter = Some("src/retired".into());
        let filtered = evaluate(&model, &snapshot);
        if strict {
            assert_eq!(filtered.verdict, Some(Verdict::Fail));
            let d = &filtered.diagnostics[0];
            assert_eq!(d.file.as_deref(), Some("src/retired/mod.rs"));
            assert_eq!(
                d.evidence,
                json!({"code":"unmapped_element","path":"src/retired/mod.rs","matched_elements":[]})
            );
            assert_eq!(d.fingerprint, mixed.diagnostics[1].fingerprint);
        } else {
            assert_eq!(filtered.verdict, Some(Verdict::Pass));
        }
    }
}

#[test]
fn exhausted_time_or_diagnostic_budget_cannot_produce_a_complete_verdict() {
    let mut snapshot = test_support::snapshot(Path::new("."));
    let model = model(true);
    for index in 0..=MAX_DIAGNOSTICS {
        snapshot
            .changes
            .insert(format!("src/file{index}"), change("added", None));
    }
    let timed = evaluate_until(&model, &snapshot, Instant::now());
    assert_eq!(timed.execution.status, ExecutionStatus::TimedOut);
    assert!(timed.diagnostics.is_empty());
    let exhausted = evaluate(&model, &snapshot);
    assert_eq!(exhausted.execution.status, ExecutionStatus::Blocked);
    assert_eq!(exhausted.metadata["diagnostic_output"]["complete"], false);
    assert!(exhausted.verdict.is_none());
}
