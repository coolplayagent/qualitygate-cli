use super::*;

#[test]
fn junit_counts_executed_tests_instead_of_skipped_and_surfaces_assertions() {
    let data = parse(ReportFormat::Junit, br#"<testsuite tests="3"><testcase name="ok"/><testcase name="skip"><skipped/></testcase><testcase name="bad"><failure message="assertion failed"/></testcase></testsuite>"#).unwrap();
    let tests = data.tests.unwrap();
    assert_eq!((tests.executed, tests.skipped, tests.failures), (2, 1, 1));
    assert_eq!(data.issues[0].message, "assertion failed");
    assert!(parse(ReportFormat::Junit, br#"<testsuite tests="1"/>"#).is_err());
    assert_eq!(
        parse(ReportFormat::Junit, b"<testsuite/>")
            .unwrap()
            .tests
            .unwrap()
            .executed,
        0
    );
}

#[test]
fn junit_empty_failure_messages_keep_the_case_identity_or_assertion_text() {
    let xml = br#"<testsuite>
      <testcase classname="Orders" name="dedup"><failure type="assert"/><failure/></testcase>
      <testcase name="retry"><error message="   " /></testcase>
      <testcase classname="Storage"><failure>  </failure></testcase>
      <testcase><failure message="">expected one commit</failure></testcase>
      <testcase><error/></testcase>
    </testsuite>"#;
    let data = parse(ReportFormat::Junit, xml).unwrap();
    assert_eq!(data.tests.unwrap().failures, 5);
    assert_eq!(
        data.issues
            .iter()
            .map(|issue| issue.message.as_str())
            .collect::<Vec<_>>(),
        [
            "Test Orders#dedup failed",
            "Test retry failed",
            "Test in Storage failed",
            "expected one commit",
            "Test failed",
        ]
    );
}

#[test]
fn named_junit_evidence_keeps_selector_order_and_exact_decoded_identities() {
    let selectors: Vec<ExpectedJUnitCase> = ["err", "absent", "A&B", "retry", "skip", "pass"]
        .map(|name| ExpectedJUnitCase {
            classname: "group".into(),
            name: name.into(),
        })
        .into();
    let xml = br#"<testsuites><testsuite>
        <testcase classname="group" name="pass"/><testcase/><testcase classname="group"/>
        <testcase classname="group" name="skip"><skipped/></testcase>
        <testcase classname="group" name="retry"><failure/></testcase>
        <testcase classname="group" name="A&amp;B"/>
        <testcase classname="group" name="err"><error/></testcase>
        <testcase name="absent"/>
        </testsuite><testsuite><testcase classname="group" name="retry"/></testsuite></testsuites>"#;
    assert!(parse_with_expected_cases(ReportFormat::Diagnostics, b"{}", &selectors).is_err());
    assert!(
        parse_with_expected_cases(ReportFormat::Junit, xml, &vec![selectors[0].clone(); 257])
            .is_err()
    );
    assert!(
        parse_with_expected_cases(
            ReportFormat::Junit,
            xml,
            &[selectors[0].clone(), selectors[0].clone()]
        )
        .is_err()
    );
    let (data, matches) = parse_with_expected_cases(ReportFormat::Junit, xml, &selectors).unwrap();
    assert_eq!(data.tests.unwrap().failures, 2);
    let (evidence, gap) = matches.evidence("report.xml");
    assert!(gap.unwrap().contains("group#absent is missing"));
    for ((row, selector), outcome) in evidence.as_array().unwrap().iter().zip(selectors).zip([
        "failed",
        "missing",
        "passed",
        "ambiguous",
        "skipped",
        "passed",
    ]) {
        assert_eq!(row["name"], selector.name);
        assert_eq!(row["outcome"], outcome);
    }
}

#[test]
fn junit_separates_non_execution_from_completed_and_retried_cases() {
    let xml = br#"<testsuites tests="6" skipped="1" disabled="1" failures="1" errors="0">
        <testsuite tests="2" disabled="1" skipped="0">
            <testcase classname="T" name="disabled" status="notrun" result="suppressed"/>
            <testcase classname="T" name="ordinary" status="run" result="completed"/>
        </testsuite>
        <testsuite tests="4" skipped="1" disabled="0">
            <testcase classname="T" name="skip" status="run" result="skipped"><skipped/></testcase>
            <testcase classname="T" name="retry"><flakyFailure/><flakyError/></testcase>
            <testcase classname="T" name="flaky"><flakyError><system-err>trace</system-err></flakyError></testcase>
            <testcase classname="T" name="failed"><failure message="bad"/><rerunError/></testcase>
        </testsuite>
    </testsuites>"#;
    let selectors = ["disabled", "skip", "ordinary", "flaky", "retry", "failed"].map(|name| {
        ExpectedJUnitCase {
            classname: "T".into(),
            name: name.into(),
        }
    });
    let (data, observed) = parse_with_expected_cases(ReportFormat::Junit, xml, &selectors).unwrap();
    let t = data.tests.unwrap();
    assert_eq!(
        (t.executed, t.failures, t.skipped, t.disabled, t.flaky),
        (4, 1, 2, 1, 2)
    );
    assert_eq!(data.issues.len(), 1);
    let (cases, gap) = observed.evidence("case.xml");
    assert!(gap.unwrap().contains("T#disabled is disabled"));
    assert_eq!(
        cases
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["outcome"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["disabled", "skipped", "passed", "flaky", "flaky", "failed"]
    );
    // A disabled-by-default GoogleTest may actually be run by explicit request.
    let xml = b"<testsuite disabled='1'><testcase name='DISABLED_case' status='run' result='completed'/></testsuite>";
    assert_eq!(
        parse(ReportFormat::Junit, xml)
            .unwrap()
            .tests
            .unwrap()
            .executed,
        1
    );
    for attr in [
        "status='notrun'",
        "result='suppressed'",
        "result='skipped'",
        "status='ignored'",
    ] {
        let xml = format!("<testsuite><testcase {attr}/></testsuite>");
        let t = parse(ReportFormat::Junit, xml.as_bytes())
            .unwrap()
            .tests
            .unwrap();
        assert_eq!((t.executed, t.skipped), (0, 1));
    }
}

#[test]
fn junit_rejects_unresolved_attempts_and_conflicting_execution_records() {
    for records in [
        "<testcase status='notrun' result='completed'/>",
        "<testcase status='run' result='suppressed'/>",
        "<testcase status='skipped'><failure/></testcase>",
        "<testcase status='failed'/>",
        "<testcase result='unknown'/>",
        "<testcase result='passed'><error/></testcase>",
        "<testcase result='completed'><skipped/></testcase>",
        "<testcase><rerunFailure/></testcase>",
        "<testcase><rerunError/><skipped/></testcase>",
        "<testcase><flakyError/><failure/></testcase>",
        "<testcase><flakyFailure/><skipped/></testcase>",
        "<flakyFailure/>",
        "<testcase><system-out><rerunError/></system-out></testcase>",
        "<testsuite disabled='1'><testcase/></testsuite>",
        "<testsuite disabled='0'><testcase status='notrun'/></testsuite>",
        "<testsuite disabled='1'><testsuite disabled='0'><testcase status='run'/></testsuite></testsuite>",
    ] {
        let xml = format!("<testsuite>{records}</testsuite>");
        assert!(
            parse(ReportFormat::Junit, xml.as_bytes()).is_err(),
            "{records}"
        );
    }
    for counts in [
        r#"{"executed":3,"skipped":0,"failures":2,"flaky":2}"#,
        r#"{"executed":3,"skipped":0,"failures":0,"disabled":1}"#,
    ] {
        let data = format!(r#"{{"issues":[],"tests":{counts}}}"#);
        assert!(parse(ReportFormat::Diagnostics, data.as_bytes()).is_err());
    }
}

#[test]
fn junit_retry_headers_reconcile_cases_and_attempts_per_suite() {
    for (outcomes, failed, errors, extra_failures, extra_errors) in [
        ("<flakyFailure/><flakyFailure/>", 0, 0, 2, 0),
        ("<flakyError/>", 0, 0, 0, 1),
        ("<flakyFailure/><flakyError/>", 0, 0, 1, 1),
        ("<failure/><rerunFailure/><rerunFailure/>", 1, 0, 2, 0),
        ("<error/><rerunFailure/><rerunFailure/>", 0, 1, 2, 0),
        ("<error/><rerunError/><rerunError/>", 0, 1, 0, 2),
    ] {
        let cases = format!("tests='3' failures='{failed}' errors='{errors}' skipped='1'");
        let attempts = format!(
            "tests='{}' failures='{}' errors='{}' skipped='1'",
            3 + extra_failures + extra_errors,
            failed + extra_failures,
            errors + extra_errors
        );
        for (outer, inner, sets) in [
            (&cases, &cases, 0),
            (&cases, &attempts, 1),
            (&attempts, &cases, 1),
            (&attempts, &attempts, 2),
        ] {
            let xml = format!(
                "<testsuites {outer}><testsuite {inner}><testcase/><testcase><skipped/></testcase><testcase>{outcomes}</testcase></testsuite></testsuites>"
            );
            let data = parse(ReportFormat::Junit, xml.as_bytes()).unwrap();
            let tests = data.tests.unwrap();
            assert_eq!((tests.executed, tests.skipped), (2, 1));
            assert_eq!(tests.failures, failed + errors);
            assert_eq!(tests.flaky, 1 - tests.failures);
            assert_eq!(data.issues.len(), tests.failures);
            let retries = data.junit_retries.unwrap();
            assert_eq!(retries.extra_failures, extra_failures);
            assert_eq!(retries.extra_errors, extra_errors);
            assert_eq!(retries.attempt_counter_sets, sets);
        }
    }
}

#[test]
fn junit_rejects_partial_or_mixed_attempt_headers_and_forged_retry_metadata() {
    for attrs in [
        "tests='5' failures='1'",
        "tests='5' errors='1'",
        "tests='5' failures='0' errors='0'",
        "tests='5' failures='2' errors='0'",
        "tests='5' failures='1' errors='1' skipped='0'",
        "tests='4' failures='1' errors='0'",
        "tests='3' failures='1' errors='1'",
        "failures='1' errors='1'",
    ] {
        let xml = format!(
            "<testsuite {attrs}><testcase/><testcase><skipped/></testcase><testcase><flakyFailure/><flakyError/></testcase></testsuite>"
        );
        assert!(
            parse(ReportFormat::Junit, xml.as_bytes()).is_err(),
            "{attrs}"
        );
    }
    let ordinary = parse(ReportFormat::Junit, b"<testsuite><testcase/></testsuite>").unwrap();
    assert!(ordinary.junit_retries.is_none());
    assert!(
        parse(
            ReportFormat::Diagnostics,
            br#"{"issues":[],"junit_retries":{}}"#
        )
        .is_err()
    );
}

#[test]
fn junit_validates_optional_counters_in_every_suite() {
    let cases = "<testcase/><testcase><failure message='first'/><failure message='second'/></testcase><testcase><error/></testcase><testcase><skipped/></testcase>";
    let counters = "tests='4' failures='1' errors='1' skipped='1'";
    let valid = format!(
        "<testsuites {counters}><testsuite tests='0'/><testsuite {counters}>{cases}</testsuite></testsuites>"
    );
    let data = parse(ReportFormat::Junit, valid.as_bytes()).unwrap();
    let tests = data.tests.unwrap();
    assert_eq!((tests.executed, tests.failures, tests.skipped), (3, 2, 1));
    assert_eq!(data.issues.len(), 2);
    assert_eq!(data.issues[0].message, "first; second");
    assert!(data.issues.iter().all(|issue| issue.file.is_none()));

    for (attribute, count) in [("tests", 4), ("failures", 1), ("errors", 1), ("skipped", 1)] {
        for declared in [
            (count - 1).to_string(),
            (count + 1).to_string(),
            "invalid".into(),
            "-1".into(),
            "18446744073709551616".into(),
        ] {
            let suite = format!("<testsuite {attribute}='{declared}'>{cases}</testsuite>");
            for input in [
                suite.clone(),
                format!("<testsuites {counters}>{suite}</testsuites>"),
                format!(
                    "<testsuites {attribute}='{declared}'><testsuite>{cases}</testsuite></testsuites>"
                ),
            ] {
                let error = parse(ReportFormat::Junit, input.as_bytes())
                    .unwrap_err()
                    .to_string();
                assert!(error.contains(attribute), "{input}: {error}");
                if let Ok(value) = declared.parse::<usize>() {
                    assert!(error.contains(&format!("declared {value}, observed {count}")));
                }
            }
        }
    }
}

#[test]
fn junit_rejects_contradictory_outcomes_and_detached_records() {
    for outcomes in [
        "<failure/><skipped/>",
        "<skipped/><error/>",
        "<failure/><error/>",
        "<error/><error/>",
        "<skipped/><skipped/>",
    ] {
        let input = format!("<testsuite><testcase>{outcomes}</testcase></testsuite>");
        assert!(
            parse(ReportFormat::Junit, input.as_bytes())
                .unwrap_err()
                .to_string()
                .contains("contradictory outcomes"),
            "{input}"
        );
    }
    for input in [
        "<testsuite><failure/></testsuite>",
        "<testsuite><error/></testsuite>",
        "<testsuite><skipped/></testsuite>",
        "<testsuite><testcase><testcase/></testcase></testsuite>",
        "<testsuites><testcase/></testsuites>",
        "<testsuite><properties><testsuite/></properties></testsuite>",
        "<testsuite><testcase><properties><failure/></properties></testcase></testsuite>",
    ] {
        assert!(
            parse(ReportFormat::Junit, input.as_bytes()).is_err(),
            "{input}"
        );
    }
    // Producer extension records describe earlier attempts, not the final outcome.
    let rerun = b"<testsuite tests='1' failures='0'><testcase><flakyFailure/><rerunFailure/><system-out>retry succeeded</system-out></testcase></testsuite>";
    let data = parse(ReportFormat::Junit, rerun).unwrap();
    assert_eq!(data.tests.unwrap().failures, 0);
    assert!(data.issues.is_empty());
}

#[test]
fn junit_nested_summaries_count_each_case_once() {
    let input = |element_depth: usize| {
        format!(
            "{}<testcase/>{}",
            "<testsuite tests='1' failures='0' errors='0' skipped='0'>".repeat(element_depth - 1),
            "</testsuite>".repeat(element_depth - 1)
        )
    };
    let tests = parse(ReportFormat::Junit, input(32).as_bytes())
        .unwrap()
        .tests
        .unwrap();
    assert_eq!((tests.executed, tests.failures, tests.skipped), (1, 0, 0));
    // Preserve the macOS abort case and the original 2,000-suite abort case.
    for depth in [33, 128, 2_001] {
        assert!(
            parse(ReportFormat::Junit, input(depth).as_bytes())
                .unwrap_err()
                .to_string()
                .contains("nesting exceeds")
        );
    }
}

#[test]
fn xml_reports_reject_excessive_nesting_before_tree_parsing() {
    for (format, root) in [
        (ReportFormat::Junit, "testsuite"),
        (ReportFormat::Checkstyle, "checkstyle"),
        (ReportFormat::Pmd, "pmd"),
        (ReportFormat::Spotbugs, "BugCollection"),
        (ReportFormat::Cobertura, "coverage"),
        (ReportFormat::Jacoco, "report"),
    ] {
        let input = format!(
            "<{root}>{}{}</{root}>",
            "<nested>".repeat(2_000),
            "</nested>".repeat(2_000)
        );
        assert!(
            parse(format, input.as_bytes())
                .unwrap_err()
                .to_string()
                .contains("nesting exceeds"),
            "{format:?}"
        );
        let attributes = (0..1_025).map(|i| format!("a{i}='v' ")).collect::<String>();
        let declarations = (0..1_000)
            .map(|i| format!("xmlns:p{i}='urn:{i}' "))
            .collect::<String>();
        for (input, reason) in [
            (
                format!(
                    "<{root} {declarations}>{}</{root}>",
                    "<n xmlns:q='urn:q'/>".repeat(10)
                ),
                "namespace resolution exceeds",
            ),
            (
                format!("<{root} {attributes}/>"),
                "element exceeds 1024 attributes",
            ),
            (
                format!("<{root}>{}</{root}>", "<n a='1' b='2'/>".repeat(50_001)),
                "document exceeds 100000 attributes",
            ),
        ] {
            assert!(
                parse(format, input.as_bytes())
                    .unwrap_err()
                    .to_string()
                    .contains(reason),
                "{format:?}"
            );
        }
    }
}

#[test]
fn static_xml_formats_keep_real_locations_and_reject_analyzer_errors() {
    let checkstyle = parse(ReportFormat::Checkstyle, br#"<checkstyle><file name="src/A.java"><error line="12" source="Naming" message="bad name"/></file></checkstyle>"#).unwrap();
    assert_eq!(checkstyle.issues[0].line, Some(12));
    let pmd = parse(ReportFormat::Pmd, br#"<pmd><file name="A.java"><violation beginline="3" rule="Unused"> unused </violation></file></pmd>"#).unwrap();
    assert_eq!(pmd.issues[0].message, "unused");
    assert!(parse(ReportFormat::Pmd, b"<pmd><error/></pmd>").is_err());
    let bugs = parse(ReportFormat::Spotbugs, br#"<BugCollection><BugInstance type="NP_NULL"><LongMessage>null access</LongMessage><SourceLine sourcepath="A.java" start="5"/></BugInstance></BugCollection>"#).unwrap();
    assert_eq!(bugs.issues[0].line, Some(5));
    assert!(
        parse(
            ReportFormat::Spotbugs,
            b"<BugCollection><Error/></BugCollection>"
        )
        .is_err()
    );
}

#[test]
fn coverage_parsers_preserve_uncovered_lines_and_branches() {
    let lcov = parse(
        ReportFormat::Lcov,
        b"SF:src/lib.rs\nDA:1,0\nDA:2,3\nBRDA:2,0,0,2\nBRDA:2,0,1,-\nend_of_record\n",
    )
    .unwrap();
    assert_eq!(lcov.coverage[0].hits, 0);
    assert_eq!(
        (
            lcov.coverage[1].branches_hit,
            lcov.coverage[1].branches_found
        ),
        (1, 2)
    );
    let counters = r#"<counter type="INSTRUCTION" missed="1" covered="2"/><counter type="LINE" missed="0" covered="1"/><counter type="BRANCH" missed="1" covered="1"/>"#;
    let jacoco = parse(ReportFormat::Jacoco, format!(r#"<report><package name="com/acme"><sourcefile name="A.java"><line nr="2" mi="1" ci="2" mb="1" cb="1"/>{counters}</sourcefile>{counters}</package>{counters}</report>"#).as_bytes()).unwrap();
    assert_eq!(jacoco.coverage[0].file, "com/acme/A.java");
    let cobertura = parse(ReportFormat::Cobertura, br#"<coverage><class filename="x.py"><lines><line number="3" hits="1" branch="true" condition-coverage="50% (1/2)"/></lines></class></coverage>"#).unwrap();
    assert_eq!(cobertura.coverage[0].branches_hit, 1);
    assert!(parse(ReportFormat::Lcov, b"SF:file\nDA:1,1").is_err());
}

#[test]
fn sarif_and_generic_diagnostics_validate_shape() {
    let sarif = parse(ReportFormat::Sarif, br#"{"version":"2.1.0","runs":[{"tool":{"driver":{"name":"fixture"}},"results":[{"ruleId":"r","message":{"text":"bad"},"locations":[{"physicalLocation":{"artifactLocation":{"uri":"src/x.rs"},"region":{"startLine":5}}}]}]}]}"#).unwrap();
    assert_eq!(sarif.issues[0].file.as_deref(), Some("src/x.rs"));
    assert!(parse(ReportFormat::Sarif, br#"{"version":"2.1.0","runs":[]}"#).is_err());
    assert!(parse(ReportFormat::Diagnostics, b"{}").is_err());
    assert!(parse(ReportFormat::Diagnostics, br#"{"issues":[],"extra":true}"#).is_err());
    assert!(parse(ReportFormat::Diagnostics, br#"{"issues":[]}"#).is_ok());
    assert!(parse(ReportFormat::Checkstyle, b"<wrong/>").is_err());
    assert!(
        parse(
            ReportFormat::Checkstyle,
            b"<!DOCTYPE checkstyle><checkstyle/>"
        )
        .is_err()
    );
    assert!(parse(ReportFormat::Junit, b" ").is_err());
}

#[test]
fn lcov_sections_merge_by_identity_and_validate_source_summaries() {
    let first = "SF:src/a.rs\nDA:1,1\nBRDA:1,0,0,1\nBRDA:1,0,1,-\nLF:1\nLH:1\nBRF:2\nBRH:1\nend_of_record\n";
    let second = first
        .replace("BRDA:1,0,0,1", "BRDA:1,0,0,-")
        .replace("BRDA:1,0,1,-", "BRDA:1,0,1,1");
    let merged = parse(
        ReportFormat::Lcov,
        format!("TN:first\n{first}TN:second\n{second}").as_bytes(),
    )
    .unwrap();
    assert_eq!(merged.coverage.len(), 1);
    assert_eq!(merged.coverage[0].branches_found, 2);
    assert_eq!(merged.coverage[0].branches_hit, 2);
    assert!(merged.branch_coverage);
    for (key, declared, observed) in [("LF", 2, 1), ("LH", 0, 1), ("BRF", 3, 2), ("BRH", 2, 1)] {
        let inconsistent = first.replace("src/a.rs", "src/b.rs").replace(
            &format!("{key}:{observed}\n"),
            &format!("{key}:{declared}\n"),
        );
        let error = parse(
            ReportFormat::Lcov,
            format!("{first}{inconsistent}").as_bytes(),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains(&format!("LCOV {key} does not match source records")));
        assert!(error.contains("\"src/b.rs\""), "{error}");
        assert!(error.contains(&format!("declared {declared}, observed {observed}")));
    }
    for broken in [
        first.replace("DA:1,1", "DA:1,1\nDA:1,1"),
        first.replace("BRDA:1,0,1,-", "BRDA:1,0,0,1"),
        first.replace("DA:1,1", "DA:2,1"),
        "end_of_record\n".into(),
        "DA:1,1\n".into(),
        "SF:src/a.rs\nend_of_record\n".into(),
    ] {
        assert!(
            parse(ReportFormat::Lcov, broken.as_bytes()).is_err(),
            "{broken}"
        );
    }
    let empty = parse(
        ReportFormat::Lcov,
        b"SF:src/empty.rs\nLF:0\nLH:0\nBRF:0\nBRH:0\nend_of_record\n",
    )
    .unwrap();
    assert!(empty.coverage.is_empty());
    assert_eq!(empty.coverage_files, ["src/empty.rs"]);
    assert!(!empty.branch_coverage);
}

#[test]
fn coverage_and_test_summary_counters_cannot_disagree_with_detail_records() {
    let xml = br#"<coverage lines-valid="2" lines-covered="1" branches-valid="0" branches-covered="0"><class filename="a.py"><lines><line number="1" hits="1"/></lines></class></coverage>"#;
    assert!(parse(ReportFormat::Cobertura, xml).is_err());
    assert!(
        parse(
            ReportFormat::Diagnostics,
            br#"{"issues":[],"tests":{"executed":0,"failures":1,"skipped":0}}"#
        )
        .is_err()
    );
    assert!(parse(ReportFormat::Diagnostics, br#"{"issues":[],"coverage":[{"file":"a.rs","line":0,"hits":0,"branches_found":0,"branches_hit":0}]}"#).is_err());
}

#[test]
fn generic_location_inventory_preserves_ranges_and_cannot_contradict_primary_location() {
    use serde_json::json;
    let mut report = json!({"issues":[{"rule":"R","message":"A violation","file":"src/a.rs","line":2,"symbol":"fn",
        "tool":"scan","locations":[{"file":"src/a.rs","line":2,"end_line":3,"symbol":"fn"}]}]});
    let read = |value: &serde_json::Value| {
        parse(
            ReportFormat::Diagnostics,
            &serde_json::to_vec(value).unwrap(),
        )
    };
    assert_eq!(
        read(&report).unwrap().issues[0].locations[0].end_line,
        Some(3)
    );
    for (key, value) in [
        ("file", json!("different.rs")),
        ("line", json!(1)),
        ("symbol", json!("different")),
    ] {
        let mut broken = report.clone();
        broken["issues"][0]["locations"][0][key] = value;
        assert!(read(&broken).is_err());
    }
    report["issues"][0]["locations"]
        .as_array_mut()
        .unwrap()
        .push(json!({"file":"src/b.rs","line":0}));
    assert!(read(&report).is_err());
    report["issues"][0]["locations"][1] = json!({"file":"src/b.rs","line":2,"end_line":1});
    assert!(read(&report).is_err());
    report["issues"][0]["locations"][1] = json!({"file":"src/b.rs","end_line":1});
    assert!(read(&report).is_err());
}
#[test]
fn pmd_suppressed_mode_retains_file_evidence_and_validates_required_fields() {
    let report = br#"<pmd><file name="src/A.java"><violation beginline="3" rule="ForbiddenAnnotation">replace it</violation></file><suppressedviolation filename="src/B.java" suppressiontype="//nopmd" msg="replace it" usermsg="temporary" /></pmd>"#;
    assert_eq!(parse(ReportFormat::Pmd, report).unwrap().issues.len(), 1);
    let data = parse(ReportFormat::PmdWithSuppressed, report).unwrap();
    assert_eq!(data.issues.len(), 2);
    assert_eq!(data.issues[0].rule, "ForbiddenAnnotation");
    let suppressed = &data.issues[1];
    assert_eq!(suppressed.rule, "pmd-suppressed");
    assert_eq!(suppressed.file.as_deref(), Some("src/B.java"));
    assert_eq!(suppressed.line, None);
    assert_eq!(
        suppressed.message,
        "PMD suppressed finding (//nopmd): replace it"
    );

    for malformed in [
        br#"<pmd><suppressedviolation suppressiontype="//nopmd" msg="replace it" /></pmd>"#.as_slice(),
        br#"<pmd><suppressedviolation filename="src/B.java" msg="replace it" /></pmd>"#,
        br#"<pmd><suppressedviolation filename="src/B.java" suppressiontype="//nopmd" msg=" " /></pmd>"#,
        br#"<pmd><error filename="src/B.java" msg="failed" /></pmd>"#,
    ] {
        assert!(parse(ReportFormat::PmdWithSuppressed, malformed).is_err());
    }
}
