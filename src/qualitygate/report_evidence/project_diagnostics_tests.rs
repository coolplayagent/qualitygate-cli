use super::*;

#[test]
fn project_mode_keeps_unchanged_callers_and_checks_all_locations_before_filtering() {
    let mut snapshot = snapshot();
    snapshot.scope_evidence.mode = crate::domain::check_scope::CheckScope::Delivery;
    let mut global = issue("src/b.rs", 1);
    global.file = None;
    global.line = None;
    let mut related = issue("src/b.rs", 1);
    related.locations = ["src/b.rs", "src/a.rs"]
        .map(|file| IssueLocation {
            file: Some(file.into()),
            line: Some(1),
            end_line: None,
            symbol: related.symbol.clone(),
        })
        .into();
    let current = || {
        data(vec![
            issue("b.rs", 1),
            issue("src/a.rs", 3),
            related.clone(),
            global.clone(),
        ])
    };
    let run = |input, snapshot: &Snapshot| {
        let mut result = pending();
        apply(
            &mut result,
            &spec("project"),
            input,
            None,
            snapshot,
            Path::new("/checked"),
        )?;
        Ok::<_, anyhow::Error>(result)
    };
    let whole = run(current(), &snapshot).unwrap();
    assert_eq!(whole.metadata["report:mode"], "project");
    assert_eq!(whole.metadata["report:filtered"], 0);
    assert!(!whole.metadata.contains_key("report:delivery_filtered"));
    assert_eq!(
        whole
            .diagnostics
            .iter()
            .map(|d| d.file.as_deref())
            .collect::<Vec<_>>(),
        [Some("src/b.rs"), Some("src/a.rs"), Some("src/b.rs"), None]
    );
    snapshot.path_filter = Some("src/a.rs".into());
    let local = run(current(), &snapshot).unwrap();
    assert_eq!(local.metadata["report:filtered"], 1);
    assert_eq!(
        local
            .diagnostics
            .iter()
            .map(|d| d.file.as_deref())
            .collect::<Vec<_>>(),
        [Some("src/a.rs"), Some("src/a.rs"), None]
    );
    assert_eq!(
        whole.diagnostics[2].fingerprint,
        local.diagnostics[1].fingerprint
    );
    let mut invalid = current();
    invalid.issues[0].line = Some(4);
    assert!(run(invalid, &snapshot).is_err());
    let mut missing = current();
    missing.issues[2].locations[0].file = Some("missing.rs".into());
    assert!(run(missing, &snapshot).is_err());
}

#[test]
fn project_mode_requires_diagnostics_in_both_policy_and_actual_input() {
    use serde_json::json;
    let parse = |report| {
        crate::config::parse(
            &serde_json::to_vec(&json!({
                "schema_version":1,"checks":[{
                    "id":"lint", "argv":["scan"],
                    "tools":[{"id":"scanner","argv":["scan","--version"]}],
                    "reports":[report]
                }]
            }))
            .unwrap(),
        )
    };
    let valid = json!({"path":"report","mode":"project","format":"diagnostics"});
    let config = parse(valid.clone()).unwrap();
    assert!(!config.checks[0].reports[0].mode.needs_baseline());
    for extra in [
        json!({"baseline":"old"}),
        json!({"format":"junit"}),
        json!({"minimum_tests":1}),
        json!({"maximum_flaky_tests":0}),
        json!({"format":"lcov","coverage_paths":["src/*.rs"]}),
        json!({"coverage_paths":["src/*.rs"],"minimum_coverage":80.0}),
    ] {
        let mut report = valid.clone();
        report
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        assert!(parse(report.clone()).is_err(), "{report}");
    }
    for actual in [
        Data {
            tests: Some(Tests {
                executed: 2,
                ..Default::default()
            }),
            ..Default::default()
        },
        coverage(&[("src/a.rs", 2, 1, 0, 0)]),
        Data {
            branch_coverage: true,
            ..Default::default()
        },
        Data {
            coverage_roots: vec!["src".into()],
            ..Default::default()
        },
    ] {
        let mut result = pending();
        let error = apply_data(&mut result, &spec("project"), actual, None).unwrap_err();
        assert!(error.to_string().contains("project requires diagnostic"));
        assert_eq!(result.matched_entities, 0);
        assert!(result.metadata.is_empty());
    }
}

#[test]
fn affected_membership_preserves_finding_order_and_duplicate_occurrences() {
    let mut input = data(vec![
        issue("b.rs", 1),
        issue("a.rs", 3),
        issue("b.rs", 1),
        issue("b.rs", 2),
    ]);
    input.affected_files = Some(vec!["b.rs".into(), "src/b.rs".into(), "b.rs".into()]);
    let mut result = pending();
    apply_data(&mut result, &spec("affected_scope"), input, None).unwrap();
    assert_eq!(result.metadata["report:filtered"], 1);
    assert_eq!(
        result
            .diagnostics
            .iter()
            .map(|d| d.range.as_ref().unwrap().start_line)
            .collect::<Vec<_>>(),
        [1, 1, 2]
    );
    assert_eq!(
        result.diagnostics[0].fingerprint,
        result.diagnostics[1].fingerprint
    );
}
