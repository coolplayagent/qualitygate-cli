use super::*;
use serde_json::json;

#[test]
fn report_contracts_reject_ambiguous_producers_missing_denominators_and_test_ratchets() {
    let check =
        json!({"id":"verify","argv":["tool"],"tools":[{"id":"tool","argv":["tool","--version"]}]});
    for report in [
        json!({"path":"clippy.json","format":"cargo_clippy"}),
        json!({"path":"tests.xml","format":"junit","minimum_tests":0}),
        json!({"path":"tests.xml","format":"junit","ratchet":true}),
        json!({"path":"coverage.json","format":"coverage","coverage_paths":[]}),
        json!({"path":"coverage.json","format":"coverage","coverage_paths":["src/**"],"coverage_mode":"invalid"}),
        json!({"path":"../report.json","format":"diagnostics"}),
    ] {
        let mut selected = check.clone();
        selected["reports"] = json!([report]);
        let config = serde_json::from_value(json!({"schema_version":1,"checks":[selected]}));
        assert!(config.is_err() || validate(&config.unwrap()).is_err());
    }
    let mut selected = check;
    selected["reports"] = json!([{"path":"one.json","format":"diagnostics","from_stdout":true},{"path":"two.json","format":"diagnostics","from_stdout":true}]);
    let config = serde_json::from_value(json!({"schema_version":1,"checks":[selected]})).unwrap();
    assert!(
        validate(&config)
            .unwrap_err()
            .to_string()
            .contains("one stdout")
    );
}

#[test]
fn project_mode_accepts_diagnostics_and_rejects_baselines_tests_and_coverage() {
    let make_config = |report| {
        serde_json::from_value(json!({
            "schema_version": 1,
            "checks": [{"id": "verify", "argv": ["tool"], "reports": [report]}],
        }))
        .unwrap()
    };
    validate(&make_config(json!({
        "path": "diagnostics.json", "format": "diagnostics", "mode": "project"
    })))
    .unwrap();
    for invalid in [
        json!({"path":"report.json","format":"diagnostics","mode":"project","baseline":"base.json"}),
        json!({"path":"test.xml","format":"junit","mode":"project"}),
        json!({"path":"report.json","format":"diagnostics","mode":"project","minimum_tests":1}),
        json!({"path":"coverage.json","format":"lcov","mode":"project","coverage_paths":["src/**"]}),
    ] {
        assert!(validate(&make_config(invalid)).is_err());
    }
}

#[test]
fn manual_and_provenance_evidence_must_be_confined_and_cannot_hide_executable_work() {
    for check in [
        json!({"id":"review","kind":"manual","argv":["execute"]}),
        json!({"id":"review","kind":"manual","cwd":"subdir"}),
        json!({"id":"review","kind":"manual","evidence_file":"../outside.json"}),
        json!({"id":"review","argv":["tool"],"evidence_file":"review.json"}),
    ] {
        let config = serde_json::from_value(json!({"schema_version":1,"checks":[check]})).unwrap();
        assert!(validate(&config).is_err());
    }
    for path in ["", "../outside.json", "/external.json"] {
        let config=serde_json::from_value(json!({"schema_version":1,"rules":{"line-ending":{"provenance":{"evidence_file":path}}}})).unwrap();
        assert!(validate(&config).is_err());
    }
    let config=serde_json::from_value(json!({"schema_version":1,"rules":{"line-ending":{"provenance":{"evidence_file":"provenance.json"}}}})).unwrap();
    validate(&config).unwrap();
}

#[test]
fn language_allowlist_requires_unique_registered_names_and_a_distinct_check_id() {
    let config = |names| {
        serde_json::from_value::<Config>(json!({"schema_version":1,"languages":names})).unwrap()
    };
    for (names, expected) in [(json!([]), false), (json!(["rust"]), true)] {
        let policy = config(names);
        for profile in ["quick", "full"] {
            let plan = Plan::build(&policy, None, profile).unwrap();
            let id = crate::domain::language::ALLOW_LIST_CHECK.to_owned();
            assert_eq!(plan.order.contains(&id), expected);
            assert_eq!(plan.required.contains(&id), expected);
        }
    }
    assert!(
        validate(&config(json!(["rust", "rust"])))
            .unwrap_err()
            .to_string()
            .contains("Duplicate language")
    );
    let error = validate(&config(json!(["kotlin"])))
        .unwrap_err()
        .to_string();
    for row in crate::domain::language::LANGUAGES {
        assert!(error.contains(row.name), "{error}");
    }
    let mut collision = config(json!(["rust"]));
    collision.checks.push(
        serde_json::from_value(json!({"id":"language-allow-list","argv":["git","--version"]}))
            .unwrap(),
    );
    assert!(
        validate(&collision)
            .unwrap_err()
            .to_string()
            .contains("reserved")
    );
}

#[test]
fn explicitly_null_command_or_task_severity_is_invalid() {
    assert!(
        serde_json::from_value::<CommandCheck>(
            json!({"id":"check","argv":["tool"],"severity":null})
        )
        .is_err()
    );
    assert!(serde_json::from_value::<Acceptance>(json!({"id":"verify","description":"condition","verification":{"check_id":"unit","argv":["tool"]},"severity":null})).is_err());
}

#[test]
fn coverage_target_requires_an_ordered_pair_within_the_percentage_range() {
    for (floor, target, valid) in [
        (Some(0.), 0., true),
        (Some(100.), 100., true),
        (Some(95.), 90., false),
        (Some(0.), 101., false),
        (Some(0.), -1., false),
        (None, 95., false),
    ] {
        let config = serde_json::from_value(json!({"schema_version":1,"checks":[{
            "id":"coverage","argv":["tool"],"reports":[{"path":"cov","format":"lcov",
            "coverage_paths":["src/**"],"minimum_coverage":floor,"target_coverage":target}]
        }]}))
        .unwrap();
        assert_eq!(validate(&config).is_ok(), valid, "{floor:?}/{target}");
    }
}
