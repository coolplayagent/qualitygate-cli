use super::*;
use crate::{
    domain::{CheckResult, Severity, check_scope::CheckScope},
    snapshot::{Change, File, Identity},
};
use std::time::Duration;

fn snapshot(files: &[(&str, &str)]) -> Snapshot {
    Snapshot {
        scope_evidence: Default::default(),
        root: ".".into(),
        identity: Identity {
            verification_digest: None,
            merge_request: None,
            mode: "diff".into(),
            base: "base".into(),
            head: "head".into(),
            content_digest: "digest".into(),
        },
        files: files
            .iter()
            .map(|&(path, text)| {
                (
                    path.into(),
                    File {
                        bytes: text.into(),
                        executable: false,
                    },
                )
            })
            .collect(),
        base_files: BTreeMap::new(),
        changes: BTreeMap::new(),
        path_filter: None,
        commits: Vec::new(),
    }
}

fn model(edges: Value) -> Compiled {
    Compiled::load(
        &serde_json::from_value(json!({"path":"architecture.yaml","source_paths":["src/**"]}))
            .unwrap(),
        &serde_json::to_vec(&json!({"schema_version":1,"elements":[
            {"id":"B","kind":"module","paths":["src/B*"]},
            {"id":"A","kind":"module","paths":["src/A*"]},
            {"id":"C","kind":"module","paths":["src/C*"]}], "edges":edges}))
        .unwrap(),
    )
    .unwrap()
}

fn params() -> DependencyGraphParameters {
    DependencyGraphParameters {
        layers: BTreeMap::new(),
        undeclared: GraphUndeclared::Report,
        max_unresolved_percent: 0,
    }
}

fn run(
    snapshot: &Snapshot,
    model: &Compiled,
    params: &DependencyGraphParameters,
    anchor: Option<&str>,
    limits: Limits,
) -> CheckResult {
    let mut output = BuiltinResult::new(CheckResult::pending(
        "dependency-graph",
        true,
        Severity::Error,
    ));
    match evaluate_with(
        &mut output,
        snapshot,
        model,
        anchor,
        params,
        limits,
        Instant::now() + Duration::from_secs(15),
    ) {
        Err(error) => output.block(ExecutionStatus::Blocked, format!("{error:#}")),
        Ok(()) if output.execution.status != ExecutionStatus::Blocked => output.complete(),
        Ok(()) => {}
    }
    output.finish()
}

#[test]
fn observed_cycles_require_actual_source_edges_and_explicit_uses_takes_precedence() {
    let files = snapshot(&[
        ("src/A.ts", "import './B.ts';\nimport './A.ts';"),
        ("src/B.ts", "import './A.ts';"),
    ]);
    let both = json!([{"from":"A","to":"B","kind":"uses"},{"from":"B","to":"A","kind":"uses"}]);
    let mut params = params();
    params.layers = [("A".into(), 0), ("B".into(), 1)].into();
    let result = run(&files, &model(both.clone()), &params, None, LIMITS);
    assert_eq!(result.diagnostics.len(), 1, "{result:?}");
    let cycle = &result.diagnostics[0];
    assert_eq!(cycle.evidence["cycle"], json!(["A", "B", "A"]));
    assert_eq!(cycle.evidence["hops"][1]["file"], "src/B.ts");
    assert_eq!(cycle.evidence["hops"][0]["range"]["start_line"], 1);
    assert_eq!(result.metadata["resolved_internal_imports"], 3);
    assert_eq!(
        cycle.fingerprint,
        run(&files, &model(both.clone()), &params, None, LIMITS).diagnostics[0].fingerprint
    );
    let clean = snapshot(&[
        ("src/A.ts", "import './B.ts'"),
        ("src/B.ts", "export const b=1;"),
    ]);
    assert!(
        run(&clean, &model(both), &params, None, LIMITS)
            .diagnostics
            .is_empty()
    );
}

#[test]
fn reverse_and_undeclared_use_actual_permission_kind_and_keep_evidence_in_incomplete_mode() {
    let files = snapshot(&[
        ("src/A.ts", "import './B.ts';"),
        ("src/B.ts", "import './A.ts';"),
    ]);
    let wrong_kind = model(json!([{"from":"A","to":"B","kind":"sends_data"}]));
    let mut params = params();
    params.layers = [("A".into(), 0), ("B".into(), 1)].into();
    params.undeclared = GraphUndeclared::Incomplete;
    let result = run(&files, &wrong_kind, &params, None, LIMITS);
    assert_eq!(result.execution.status, ExecutionStatus::Blocked);
    let classes: Vec<_> = result
        .diagnostics
        .iter()
        .map(|r| r.evidence["classification"].as_str().unwrap())
        .collect();
    assert_eq!(classes, ["undeclared", "reverse_dependency", "cycle"]);
    assert_eq!(result.diagnostics[0].evidence["target_file"], "src/B.ts");
    assert_eq!(result.diagnostics[1].evidence["from"], "B");
}

#[test]
fn delivery_chooses_a_changed_hop_even_after_an_unchanged_duplicate_and_supports_policy_anchor() {
    let mut files = snapshot(&[
        ("src/A.ts", "import './B.ts';"),
        ("src/B.ts", "import './A.ts';\nimport './A.ts';"),
    ]);
    files.scope_evidence.mode = CheckScope::Delivery;
    files.changes.insert(
        "src/B.ts".into(),
        Change {
            kind: "modified".into(),
            old_path: None,
            added_lines: [2].into(),
            removed_lines: Default::default(),
        },
    );
    let declared =
        model(json!([{"from":"A","to":"B","kind":"uses"},{"from":"B","to":"A","kind":"uses"}]));
    let params = params();
    let result = run(&files, &declared, &params, None, LIMITS);
    let witness = &result.diagnostics[0];
    assert_eq!(witness.file.as_deref(), Some("src/B.ts"));
    assert_eq!(witness.range.as_ref().unwrap().start_line, 2);
    assert_eq!(witness.evidence["hops"][1]["occurrences"], 2);
    files.path_filter = Some("docs".into());
    assert!(
        run(&files, &declared, &params, None, LIMITS)
            .diagnostics
            .is_empty()
    );
    let anchored = run(
        &files,
        &declared,
        &params,
        Some("architecture.yaml"),
        LIMITS,
    );
    assert_eq!(
        anchored.diagnostics[0].file.as_deref(),
        Some("architecture.yaml")
    );
    assert!(anchored.diagnostics[0].range.is_none());
}

#[test]
fn graph_limit_boundaries_and_output_overflow_leave_no_partial_findings() {
    let files = snapshot(&[
        ("src/A.ts", "import './B.ts';"),
        ("src/B.ts", "import './A.ts';"),
    ]);
    let graph = model(json!([]));
    let limits = Limits {
        files: 2,
        observations: 2,
        nodes: 3,
        edges: 2,
        diagnostics: 3,
    };
    let good = run(&files, &graph, &params(), None, limits);
    assert_eq!(good.diagnostics.len(), 3, "{good:?}");
    for limit in [
        Limits { files: 1, ..limits },
        Limits {
            observations: 1,
            ..limits
        },
        Limits { nodes: 2, ..limits },
        Limits { edges: 1, ..limits },
        Limits {
            diagnostics: 2,
            ..limits
        },
    ] {
        let output = run(&files, &graph, &params(), None, limit);
        assert_eq!(output.execution.status, ExecutionStatus::Blocked);
        assert!(
            output
                .execution
                .reason
                .as_deref()
                .unwrap()
                .contains("graph budget exceeded")
        );
        assert!(output.diagnostics.is_empty());
    }
    let mut output = BuiltinResult::new(CheckResult::pending(
        "dependency-graph",
        true,
        Severity::Error,
    ));
    assert!(
        evaluate_with(
            &mut output,
            &files,
            &graph,
            None,
            &params(),
            limits,
            Instant::now()
        )
        .is_err()
    );
}

#[test]
fn unresolved_threshold_counts_unknowns_and_excludes_external_imports() {
    let files = snapshot(&[
        (
            "src/A.ts",
            "import './B.ts';\nimport './missing.ts';\nimport 'node:fs';",
        ),
        ("src/B.ts", ""),
    ]);
    let graph = model(json!([{"from":"A","to":"B","kind":"uses"}]));
    let mut params = params();
    params.max_unresolved_percent = 50;
    let exact = run(&files, &graph, &params, None, LIMITS);
    assert_eq!(
        exact.execution.status,
        ExecutionStatus::Completed,
        "{exact:?}"
    );
    assert_eq!(exact.metadata["unresolved_imports"], 1);
    assert_eq!(exact.metadata["external_imports"], 1);
    assert_eq!(exact.metadata["unresolved_denominator"], 2);
    params.max_unresolved_percent = 49;
    let failed = run(&files, &graph, &params, None, LIMITS);
    assert!(failed.diagnostics.is_empty());
    assert!(
        failed
            .execution
            .reason
            .as_deref()
            .unwrap()
            .contains("unresolved import ratio")
    );
}

#[test]
fn package_target_needs_one_owner_and_distinct_files_do_not_create_element_self_loops() {
    let files = snapshot(&[
        ("src/A.go", ""),
        ("src/B.go", ""),
        ("src/Bmore.go", ""),
        ("src/C.go", ""),
        ("src/unknown.go", ""),
    ]);
    let model = model(json!([]));
    let mut graph = Graph::new(&files, &model);
    let end = Instant::now() + Duration::from_secs(3);
    for (source, target) in [
        (
            "src/A.go",
            Resolution::Package(&["src/B.go", "src/Bmore.go"]),
        ),
        ("src/B.go", Resolution::Internal("src/Bmore.go")),
        (
            "src/A.go",
            Resolution::Package(&["src/Bmore.go", "src/C.go"]),
        ),
        ("src/A.go", Resolution::Internal("src/unknown.go")),
    ] {
        graph
            .observe(
                ImportEvent {
                    source,
                    range: Range {
                        start_line: 1,
                        end_line: 1,
                    },
                    target,
                },
                LIMITS,
                end,
            )
            .unwrap();
    }
    assert_eq!(
        (graph.resolved, graph.unresolved, graph.edges.len()),
        (2, 2, 1)
    );
}

#[test]
fn outside_targets_unmapped_sources_and_ambiguous_files_report_their_evidence_limits() {
    let files = snapshot(&[
        ("src/A.ts", "import '../outside.ts';"),
        ("src/unknown.ts", "import './A.ts';"),
        ("outside.ts", "export const external = false;"),
    ]);
    let outcome = run(&files, &model(json!([])), &params(), None, LIMITS);
    assert_eq!(outcome.metadata["unmapped_source_files"], 1);
    assert_eq!(outcome.metadata["unresolved_imports"], 2);
    assert_eq!(
        outcome.metadata["unresolved_examples"][0]["reason"],
        "target_outside_source_paths"
    );
    assert!(outcome.diagnostics.is_empty());
    let ambiguous = Compiled::load(
        &serde_json::from_value(json!({"path":"model.yaml","source_paths":["src/**"]})).unwrap(),
        br#"{"schema_version":1,"elements":[{"id":"A","kind":"module","paths":["src/**"]},{"id":"B","kind":"module","paths":["src/A.ts"]}]}"#,
    ).unwrap();
    let partial = run(&files, &ambiguous, &params(), None, LIMITS);
    assert_eq!(partial.metadata["import_collection_complete"], false);
    assert!(
        partial
            .execution
            .reason
            .unwrap()
            .contains("ambiguous element mapping")
    );
    assert!(partial.diagnostics.is_empty());
    let docs = snapshot(&[("docs/guide.md", "# Guide")]);
    let empty = run(&docs, &ambiguous, &params(), None, LIMITS);
    assert_eq!(empty.execution.status, ExecutionStatus::Completed);
    assert_eq!(empty.metadata["unresolved_denominator"], 0);
}
