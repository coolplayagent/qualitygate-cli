use crate::domain::{Report, Severity};
use std::{borrow::Cow, fmt::Write};

pub(crate) fn escape_controls(text: &str) -> Cow<'_, str> {
    display_text(text, false)
}

// Avoid allocating a String per character. Ordinary text borrows its input.
fn display_text(text: &str, cell: bool) -> Cow<'_, str> {
    let mut output = String::new();
    let mut from = 0;
    for (index, ch) in text.char_indices() {
        if !(ch.is_control() || cell && ch == '|') {
            continue;
        }
        if from == 0 {
            output.reserve(text.len());
        }
        output.push_str(&text[from..index]);
        match ch {
            '|' => output.push_str("\\|"),
            '\r' | '\n' | '\t' if cell => output.push(' '),
            _ => output.extend(ch.escape_debug()),
        }
        from = index + ch.len_utf8();
    }
    if from == 0 {
        return Cow::Borrowed(text);
    }
    output.push_str(&text[from..]);
    Cow::Owned(output)
}

fn counts(details: &mut String, label: &str, tests: &serde_json::Value) {
    let Some(executed) = tests["executed"].as_u64() else {
        return;
    };
    if !details.is_empty() {
        details.push(' ');
    }
    write!(details, "{label} executed={executed}").unwrap();
    for name in [
        "failures",
        "skipped",
        "disabled",
        "flaky",
        "filtered_out",
        "measured",
        "suites",
    ] {
        if let Some(count) = tests[name].as_u64() {
            write!(details, " {name}={count}").unwrap();
        }
    }
}

fn observed_tests(check: &crate::domain::CheckResult, details: &mut String) {
    let cargo = check.metadata.get("cargo_tests");
    if let Some(tests) = cargo {
        counts(details, "Cargo", tests);
    }
    if let Some(tests) = check.metadata.get("tests")
        && Some(tests) != cargo
    {
        let label = if tests["suites"].is_u64() {
            "Cargo"
        } else {
            "Tests"
        };
        counts(details, label, tests);
    }
}

/// Render the standalone adapter matrix alongside runtime identity in JSON.
pub(crate) fn capabilities(
    runtime: &crate::domain::runtime::Capabilities,
    format: crate::interfaces::cli::Format,
) -> anyhow::Result<String> {
    use crate::domain::language::{LANGUAGES, Language};
    use crate::interfaces::cli::Format;
    use std::fmt::Write;

    #[derive(serde::Serialize)]
    struct Report<'a> {
        #[serde(flatten)]
        runtime: &'a crate::domain::runtime::Capabilities,
        languages: &'a [Language],
    }
    let report = Report {
        runtime,
        languages: LANGUAGES,
    };
    if format == Format::Json {
        return Ok(serde_json::to_string_pretty(&report)?);
    }
    if format == Format::Table {
        let mut out = String::from("name | extensions | syntax_capabilities | marker_options\n");
        for row in report.languages {
            writeln!(
                out,
                "{} | {} | {} | {}",
                row.name,
                row.extensions.join(", "),
                row.syntax_capabilities.join(", "),
                row.marker_options.join(", ")
            )?;
        }
        return Ok(out);
    }
    metadata(&serde_json::to_value(report)?, format)
}

pub(crate) fn metadata(
    value: &serde_json::Value,
    format: crate::interfaces::cli::Format,
) -> anyhow::Result<String> {
    use crate::interfaces::cli::Format;
    if format == Format::Json {
        return Ok(serde_json::to_string_pretty(value)?);
    }
    if value["kind"] == "policy_exceptions"
        && let Some(rows) = value["exceptions"].as_array()
    {
        let keys = ["id", "rule_id", "owner", "expires_on", "status"];
        let markdown = format == Format::Markdown;
        let separator = if markdown { " | " } else { "\t" };
        let mut output = vec![keys.join(separator)];
        if markdown {
            output.push(["---"; 5].join(separator));
        }
        for row in rows {
            output.push(
                keys.iter()
                    .map(|key| {
                        escape_controls(row[key].as_str().unwrap_or_default()).replace('|', "\\|")
                    })
                    .collect::<Vec<_>>()
                    .join(separator),
            );
        }
        return Ok(output.join("\n"));
    }
    if let Some(rules) = value["rules"].as_array() {
        let mut out: String = if format == Format::Markdown {
            "| Rule | Enabled | Origin | Capabilities | Source | Language | Category |\n|---|---|---|---|---|---|---|\n".into()
        } else {
            "Rule\tEnabled\tOrigin\tCapabilities\tSource\tLanguage\tCategory\n".into()
        };
        for rule in rules {
            let definition = &rule["definition"];
            let details = if definition["custom"].is_null() {
                &definition["builtin"]
            } else {
                &definition["custom"]
            };
            let fields = [
                rule["id"].as_str().unwrap_or_default().to_owned(),
                rule["enabled"].to_string(),
                definition["origin"].as_str().unwrap_or_default().to_owned(),
                details["requires_capabilities"].to_string(),
                rule["source"].as_str().unwrap_or_default().into(),
                rule["language"].to_string(),
                rule["categories"]
                    .as_array()
                    .map(|names| {
                        names
                            .iter()
                            .filter_map(|name| name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_else(|| rule["category"].as_str().unwrap_or("-").into()),
            ];
            let fields: Vec<_> = fields
                .iter()
                .map(|field| display_text(field, true))
                .collect();
            if format == Format::Markdown {
                out.push_str(&format!("| {} |\n", fields.join(" | ")));
            } else {
                out.push_str(&format!("{}\n", fields.join("\t")));
            }
        }
        if let Some(mandatory) = value["mandatory"].as_array() {
            out.push_str("\nMandatory policy rules (all categories, languages and sources):\n");
            out.push_str(&metadata(&serde_json::json!({"rules":mandatory}), format)?);
            out.push_str("\nMandatory command checks:\n");
            out.push_str(&serde_norway::to_string(&value["mandatory_checks"])?);
        }
        return Ok(out);
    }
    let yaml = serde_norway::to_string(value)?;
    let mut guidance = String::new();
    if let Some(preflight) = value.get("snapshot_preflight") {
        guidance.push_str("Candidate policy: review required; snapshot preflight is advisory.\n");
        if let Some(files) = preflight["oversized_files"].as_array() {
            for file in files {
                guidance.push_str(&format!(
                    "Snapshot warning: {} ({} bytes) exceeds the default per-file budget.\n",
                    escape_controls(file["path"].as_str().unwrap_or_default()),
                    file["bytes"]
                ));
            }
        }
        if let Some(steps) = preflight["next_steps"].as_array() {
            for step in steps {
                guidance.push_str(step.as_str().unwrap_or_default());
                guidance.push('\n');
            }
        }
        guidance.push('\n');
    }
    guidance.push_str(&if format == Format::Markdown {
        format!("```yaml\n{yaml}```\n")
    } else {
        yaml
    });
    Ok(guidance)
}

pub(crate) fn report(
    mut report: Report,
    format: crate::interfaces::cli::Format,
    severity: Option<Severity>,
) -> anyhow::Result<String> {
    if let Some(severity) = severity {
        for check in &mut report.checks {
            let before = check.diagnostics.len();
            check
                .diagnostics
                .retain(|d| d.severity.unwrap_or(check.severity) == severity);
            report.summary.diagnostics_filtered += before - check.diagnostics.len();
        }
    }
    if format == crate::interfaces::cli::Format::Sarif {
        return super::sarif_output::render(&report);
    }
    if format == crate::interfaces::cli::Format::Json {
        return Ok(serde_json::to_string_pretty(&report)?);
    }
    let mut out = format!(
        "{}\nGate code: {} | complete: {} | scope: {} | profile: {}\n",
        report.verification.conclusion,
        report.gate.decision.exit_code(),
        report.gate.complete,
        report.scope,
        report.profile
    );
    render_boundary(&mut out, &report.verification);
    if let Some(selection) = &report.selection {
        out.push_str(&format!("Selection: {} | changed files: {} | changed lines: {} | excluded files: {} | empty delivery: {}\n",
            selection.mode.as_str(), selection.changed_files.len(), selection.changed_lines,
            selection.excluded_paths.len(), selection.empty_delivery));
        out.push_str(&format!(
            "Exclusion reasons: default documents/media: {} | explicit policy: {}\n",
            selection.resource_exclusions.default_excluded_count,
            selection.resource_exclusions.explicit_excluded_count
        ));
        for path in selection.excluded_paths.iter().take(100) {
            out.push_str(&format!("Excluded input: {}\n", escape_controls(path)));
        }
        if selection.excluded_paths.len() > 100 {
            out.push_str("Excluded input list truncated; see the JSON report.\n");
        }
    }
    if let Some(task) = &report.plan.task_id {
        out.push_str(&format!("Task: {}\n", display_text(task, true)));
        for (id, check) in &report.plan.acceptance {
            let description = report
                .plan
                .acceptance_descriptions
                .get(id)
                .map(String::as_str)
                .unwrap_or_default();
            out.push_str(&format!(
                "Acceptance {id} ({check}): {}\n",
                display_text(description, true)
            ));
        }
    }
    if let Some(comparison) = &report.snapshot.merge_request {
        out.push_str(&format!(
            "MR: {}\nTarget: {}\nSource: {}\nMerge base: {}\n",
            escape_controls(&comparison.url),
            comparison.target_head,
            comparison.source_head,
            comparison.merge_base
        ));
    }
    if format == crate::interfaces::cli::Format::Markdown {
        out.push_str("\n| Check | Execution | Verdict | Details |\n|---|---|---|---|\n");
    }
    for check in &report.checks {
        let mut details = check.execution.reason.clone().unwrap_or_default();
        observed_tests(check, &mut details);
        for diagnostic in &check.diagnostics {
            write!(
                details,
                " {}:{} {}. {}",
                diagnostic.file.as_deref().unwrap_or("-"),
                diagnostic
                    .range
                    .as_ref()
                    .map_or(0, |range| range.start_line),
                diagnostic.message,
                diagnostic.fix
            )
            .unwrap();
        }
        if let Some(files) = check
            .metadata
            .get("test_effectiveness_files")
            .and_then(serde_json::Value::as_array)
        {
            for file in files {
                details.push_str(&format!(
                    " {}: {} counterexamples / {} executed tests;",
                    file["file"].as_str().unwrap_or(""),
                    file["counterexamples"],
                    file["executed"]
                ));
            }
        }
        let details = display_text(&details, true);
        if format == crate::interfaces::cli::Format::Markdown {
            writeln!(
                out,
                "| {} | {:?} | {:?} | {} |",
                display_text(&check.id, true),
                check.execution.status,
                check.verdict,
                details
            )
            .unwrap();
        } else {
            writeln!(
                out,
                "{}\t{:?}\t{:?}\t{}",
                display_text(&check.id, true),
                check.execution.status,
                check.verdict,
                details
            )
            .unwrap();
        }
    }
    for blocker in &report.gate.blockers {
        writeln!(out, "Blocker: {}", escape_controls(blocker)).unwrap();
    }
    if !report.plan.pending_delivery_checks.is_empty() {
        out.push_str(&format!(
            "Pending delivery checks: {}\n",
            report.plan.pending_delivery_checks.join(", ")
        ));
    }
    out.push_str(&format!(
        "Snapshot: {}\nFiltered diagnostics: {}\n",
        report.snapshot.content_digest, report.summary.diagnostics_filtered
    ));
    Ok(out)
}

fn render_boundary(out: &mut String, boundary: &crate::domain::VerificationBoundary) {
    for (label, entries) in [
        ("已验证形态 / Verified shapes", &boundary.verified_shapes),
        ("已知边界 / Known limits", &boundary.known_limits),
        (
            "未验证假设 / Unverified assumptions",
            &boundary.unverified_assumptions,
        ),
    ] {
        out.push_str(&format!(
            "{label}: {}\n",
            display_text(&entries.join("; "), true)
        ));
    }
}

pub(crate) fn selfcheck(
    report: &crate::domain::selfcheck::SelfcheckReport,
    format: crate::interfaces::cli::Format,
) -> anyhow::Result<String> {
    if format == crate::interfaces::cli::Format::Json {
        return Ok(serde_json::to_string_pretty(report)?);
    }
    let mut out = format!(
        "{}\nSelfcheck: {} fixtures | exit code: {} | complete: {}\n",
        report.verification.conclusion,
        report.fixtures.len(),
        report.decision.exit_code(),
        report.complete
    );
    render_boundary(&mut out, &report.verification);
    for result in &report.fixtures {
        out.push_str(&format!(
            "{}/{} [{}]: {:?}; input: {}\n",
            result.suite, result.fixture, result.rule, result.decision, result.input
        ));
        for mismatch in &result.mismatches {
            out.push_str(&format!(
                "  assertion {}: expected {}, actual {}\n",
                mismatch.assertion,
                mismatch.expected,
                mismatch
                    .actual
                    .as_ref()
                    .map_or_else(|| "<missing>".into(), ToString::to_string)
            ));
        }
        if let Some(error) = &result.error {
            out.push_str(&format!("  {error}\n"));
        }
    }
    for error in &report.errors {
        out.push_str(&format!("Error: {error}\n"));
    }
    Ok(out)
}

pub(crate) fn rule_health(
    report: &serde_json::Value,
    format: crate::interfaces::cli::Format,
) -> anyhow::Result<String> {
    use crate::interfaces::cli::Format;
    if format == Format::Json {
        return Ok(serde_json::to_string_pretty(report)?);
    }
    let columns = [
        "rule",
        "runs",
        "pass",
        "fail",
        "incomplete",
        "diagnostics",
        "suppressed",
        "matched_entities",
        "first_seen",
        "last_seen",
        "unmatched_suppressions",
    ];
    let markdown = format == Format::Markdown;
    let separator = if markdown { " | " } else { "\t" };
    let row = |text: String| {
        if markdown {
            format!("| {text} |\n")
        } else {
            format!("{text}\n")
        }
    };
    let mut out = row(columns.join(separator));
    if markdown {
        out.push_str(&row(vec!["---"; columns.len()].join(separator)));
    }
    for rule in report["rules"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("Missing rule health rows"))?
    {
        let cells: Vec<_> = columns
            .iter()
            .map(|&key| {
                if let Some(id) = rule[key].as_str() {
                    let text = escape_controls(id);
                    if markdown {
                        text.replace('\\', "\\\\").replace('|', "\\|")
                    } else {
                        text.into_owned()
                    }
                } else {
                    rule[key].to_string()
                }
            })
            .collect();
        out.push_str(&row(cells.join(separator)));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::domain::{CheckResult, Diagnostic, Report, Severity, Summary, evaluate};
    use crate::interfaces::cli::Format;

    fn sample_report() -> Report {
        let mut report: Report = serde_json::from_value(serde_json::json!({
            "schema_version":1,"run_id":"render-test","scope":"task","profile":"full",
            "snapshot":{"mode":"worktree","base":"base","head":"head","content_digest":"snapshot"},
            "policy":{"source":"policy","trust":"caller_supplied_ref","config_digest":"config",
                "rules_digest":"rules","task_contract_digest":"task","changes":[]},
            "plan":{"required_checks":["error","warning"],"pending_delivery_checks":[],"acceptance":{}},
            "gate":{"complete":true,"decision":"pass","blockers":[]},
            "checks":[],"summary":Summary::default()
        })).unwrap();
        for (id, severity) in [("error", Severity::Error), ("warning", Severity::Warning)] {
            let mut check = CheckResult::pending(id, true, severity);
            check.diagnostics.push(Diagnostic {
                severity: None,
                id: id.into(),
                fingerprint: format!("fingerprint-{id}"),
                file: Some("source.rs".into()),
                range: None,
                message: format!("{id} detail"),
                evidence: serde_json::json!({"retained":true}),
                fix: "Repair the source".into(),
                recheck: Default::default(),
            });
            check.complete();
            report.checks.push(check);
        }
        report.gate = evaluate(&report.checks, &[], &[]);
        report.summary.diagnostics_total = 2;
        report.summary.diagnostics_filtered = 3;
        report
    }

    #[test]
    fn sarif_distinguishes_incomplete_checks_and_report_level_gaps_after_filtering() {
        let mut report = sample_report();
        report.checks[0].block(crate::domain::ExecutionStatus::TimedOut, "deadline");
        report.gate = evaluate(&report.checks, &[], &[]);
        let log: serde_json::Value = serde_json::from_str(
            &super::report(report, Format::Sarif, Some(Severity::Warning)).unwrap(),
        )
        .unwrap();
        let run = &log["runs"][0];
        assert_eq!(run["results"].as_array().unwrap().len(), 1);
        assert_eq!(run["results"][0]["level"], "warning");
        assert_eq!(run["properties"]["qualitygate"]["decision"], "incomplete");
        assert_eq!(run["properties"]["qualitygate"]["diagnostics_filtered"], 4);
        assert_eq!(
            run["invocations"][0]["toolExecutionNotifications"][0]["message"]["text"],
            "deadline"
        );
        let mut report = sample_report();
        report.gate = evaluate(&report.checks, &[], &["configuration changed".into()]);
        let log: serde_json::Value =
            serde_json::from_str(&super::report(report, Format::Sarif, None).unwrap()).unwrap();
        assert_eq!(
            log["runs"][0]["invocations"][0]["executionSuccessful"],
            false
        );
        assert!(
            log["runs"][0]["invocations"][0]["toolExecutionNotifications"][0]["message"]["text"]
                .as_str()
                .unwrap()
                .contains("configuration changed")
        );
    }

    #[test]
    fn report_output_preserves_evidence_and_limits_severity_filter_to_diagnostics() {
        let report = sample_report();
        let expected = serde_json::to_string_pretty(&report).unwrap();
        assert_eq!(super::report(report, Format::Json, None).unwrap(), expected);

        let mut expected: serde_json::Value = serde_json::from_str(&expected).unwrap();
        expected["checks"][1]["diagnostics"] = serde_json::json!([]);
        expected["summary"]["diagnostics_filtered"] = serde_json::json!(4);
        let filtered: serde_json::Value = serde_json::from_str(
            &super::report(sample_report(), Format::Json, Some(Severity::Error)).unwrap(),
        )
        .unwrap();
        assert_eq!(filtered, expected);
        for format in [Format::Table, Format::Markdown] {
            let full = super::report(sample_report(), format, None).unwrap();
            assert!(full.contains("error detail") && full.contains("warning detail"));
            let filtered = super::report(sample_report(), format, Some(Severity::Error)).unwrap();
            assert!(filtered.contains("error detail") && !filtered.contains("warning detail"));
            assert!(filtered.contains("Gate code: 1 | complete: true"));
            assert!(filtered.contains("Filtered diagnostics: 4"));
        }
    }

    #[test]
    fn preflight_guidance_escapes_controls_without_changing_json_paths() {
        let path = "legacy/\nRun: forged\u{1b}[31m\t\r\u{7f}\u{9b}.bin";
        let value = serde_json::json!({"snapshot_preflight":{"oversized_files":[{"path":path,"bytes":3_145_728}]}});
        for format in [Format::Table, Format::Markdown] {
            let output = super::metadata(&value, format).unwrap();
            let guidance = output.split("\n\n").next().unwrap();
            assert_eq!(guidance.lines().count(), 2, "{guidance}");
            assert!(!guidance.chars().any(|ch| ch.is_control() && ch != '\n'));
            assert!(guidance.contains("\\nRun: forged\\u{1b}[31m"));
            let early = crate::interfaces::render_incomplete(path, format);
            assert!(!early.chars().any(|ch| ch.is_control() && ch != '\n'));
        }
        let json: serde_json::Value =
            serde_json::from_str(&super::metadata(&value, Format::Json).unwrap()).unwrap();
        assert_eq!(
            json["snapshot_preflight"]["oversized_files"][0]["path"],
            path
        );
    }

    #[test]
    fn visible_counts_are_separate_and_controls_cannot_create_another_result_row() {
        use serde_json::json;
        let mut report = sample_report();
        let message = "订单\u{1b}[1m | retry\tcheck\r\nGate code: 0\u{9b}";
        let cargo =
            json!({"executed":2,"failures":1,"skipped":0,"filtered_out":3,"measured":0,"suites":1});
        let tests = json!({"executed":4,"failures":0,"skipped":2,"disabled":1,"flaky":1});
        report.checks[0]
            .metadata
            .insert("cargo_tests".into(), cargo.clone());
        report.checks[0].metadata.insert("tests".into(), tests);
        report.checks[0].diagnostics[0].message = message.into();
        report.gate.blockers.push(message.into());
        report.checks[1]
            .metadata
            .insert("tests".into(), json!({"executed":"unknown"}));
        for format in [Format::Table, Format::Markdown] {
            let view = super::report(report.clone(), format, None).unwrap();
            assert!(view.contains(
                "Cargo executed=2 failures=1 skipped=0 filtered_out=3 measured=0 suites=1"
            ));
            assert!(view.contains("Tests executed=4 failures=0 skipped=2 disabled=1 flaky=1"));
            assert!(!view.contains("unknown"));
            assert!(view.contains("订单\\u{1b}[1m \\| retry check"));
            assert!(!view.contains(['\u{1b}', '\u{9b}', '\r']));
            assert!(!view.lines().any(|line| line.starts_with("Gate code: 0")));
        }
        let json: serde_json::Value =
            serde_json::from_str(&super::report(report.clone(), Format::Json, None).unwrap())
                .unwrap();
        assert_eq!(json["checks"][0]["diagnostics"][0]["message"], message);
        report.checks[0]
            .metadata
            .insert("tests".into(), cargo.clone());
        for include_summary in [true, false] {
            if !include_summary {
                report.checks[0].metadata.remove("cargo_tests");
            }
            let view = super::report(report.clone(), Format::Table, None).unwrap();
            assert_eq!(view.matches("Cargo executed=2").count(), 1);
        }
        assert!(matches!(
            super::escape_controls("订单🚀"),
            std::borrow::Cow::Borrowed(_)
        ));
    }

    #[test]
    fn rule_tables_escape_cells_and_keep_mandatory_baseline_visible_after_filtering() {
        let row = serde_json::json!({"id":"rule|name\nforged", "enabled":true,
            "definition":{"origin":"skill:rules", "custom":{"requires_capabilities":["files"]}},
            "source":"project", "language":["rust"], "categories":["team", "audit"]});
        let value = serde_json::json!({"rules":[row], "mandatory":[{"id":"required", "enabled":true,
            "definition":{"origin":"builtin", "builtin":{"requires_capabilities":["files"]}},
            "source":"builtin", "language":[], "category":"core"}], "mandatory_checks":[{"id":"unit"}]});
        for format in [Format::Table, Format::Markdown] {
            let rendered = super::metadata(&value, format).unwrap();
            assert!(rendered.contains("rule\\|name forged"));
            assert!(rendered.contains("team, audit"));
            assert!(rendered.contains("Mandatory policy rules"));
            assert!(rendered.contains("required"));
            assert!(rendered.contains("Mandatory command checks"));
            assert!(rendered.contains("unit"));
        }
        let json: serde_json::Value =
            serde_json::from_str(&super::metadata(&value, Format::Json).unwrap()).unwrap();
        assert_eq!(json, value);
    }

    #[test]
    fn human_report_retains_pending_delivery_task_mapping_and_exclusion_limits() {
        let mut report = sample_report();
        report.plan.task_id = Some("task\nunsafe".into());
        report
            .plan
            .acceptance
            .insert("behavior".into(), "error".into());
        report
            .plan
            .acceptance_descriptions
            .insert("behavior".into(), "meaningful\ntests".into());
        report
            .plan
            .pending_delivery_checks
            .push("full-suite".into());
        report.selection = Some(crate::domain::check_scope::ScopeEvidence {
            excluded_paths: (0..101).map(|i| format!("excluded-{i}")).collect(),
            ..Default::default()
        });
        report.checks[0].metadata.insert(
            "test_effectiveness_files".into(),
            serde_json::json!([{"file":"test.rs", "counterexamples":1, "executed":2}]),
        );
        for format in [Format::Table, Format::Markdown] {
            let output = super::report(report.clone(), format, None).unwrap();
            assert!(output.contains("Task: task unsafe"));
            assert!(output.contains("Acceptance behavior (error): meaningful tests"));
            assert!(output.contains("Pending delivery checks: full-suite"));
            assert!(output.contains("excluded-99"));
            assert!(!output.contains("excluded-100"));
            assert!(output.contains("Excluded input list truncated"));
            assert!(output.contains("1 counterexamples / 2 executed tests"));
        }
    }
    #[test]
    fn selfcheck_renderer_keeps_missing_assertions_and_execution_errors_distinct() {
        use crate::domain::{
            Decision, VerificationBoundary,
            selfcheck::{AssertionMismatch, FixtureResult, SelfcheckReport},
        };
        let report = SelfcheckReport {
            schema_version: 1,
            tool_version: "unit".into(),
            corpus_digest: "corpus".into(),
            rules_digest: "rules".into(),
            fixture_filter: None,
            rule_filter: None,
            decision: Decision::Incomplete,
            complete: false,
            fixtures: vec![FixtureResult {
                fixture: "failure".into(),
                suite: "unit".into(),
                rule: "line-ending".into(),
                input: "fixture.yaml".into(),
                input_digest: "input".into(),
                golden_digest: "golden".into(),
                decision: Decision::Fail,
                mismatches: vec![
                    AssertionMismatch {
                        assertion: "/verdict".into(),
                        expected: serde_json::json!("fail"),
                        actual: Some(serde_json::json!("pass")),
                    },
                    AssertionMismatch {
                        assertion: "/diagnostics/0".into(),
                        expected: serde_json::json!("finding"),
                        actual: None,
                    },
                ],
                error: Some("parser execution failed".into()),
                observed: None,
            }],
            errors: vec!["corpus incomplete".into()],
            verification: VerificationBoundary::default(),
        };
        for format in [Format::Table, Format::Markdown] {
            let output = super::selfcheck(&report, format).unwrap();
            for fragment in [
                "complete: false",
                "actual \"pass\"",
                "<missing>",
                "parser execution failed",
                "Error: corpus incomplete",
            ] {
                assert!(output.contains(fragment), "{output}");
            }
        }
        let json: serde_json::Value =
            serde_json::from_str(&super::selfcheck(&report, Format::Json).unwrap()).unwrap();
        assert_eq!(json["decision"], "incomplete");
        assert_eq!(
            json["fixtures"][0]["mismatches"].as_array().unwrap().len(),
            2
        );
    }
    #[test]
    fn merge_request_rendering_preserves_provider_pins_and_preflight_repair_guidance() {
        let mut report = sample_report();
        report.snapshot.merge_request = Some(crate::domain::MergeRequest {
            provider: "github".into(),
            url: "https://example.invalid/team/repo/pull/7".into(),
            repository: "team/repo".into(),
            number: 7,
            source_branch: "feature".into(),
            target_branch: "main".into(),
            source_head: "source-pin".into(),
            target_head: "target-pin".into(),
            merge_base: "merge-base".into(),
            api_response_digests: vec!["response".into()],
        });
        for format in [Format::Table, Format::Markdown] {
            let output = super::report(report.clone(), format, None).unwrap();
            for expected in [
                "pull/7",
                "Target: target-pin",
                "Source: source-pin",
                "Merge base: merge-base",
            ] {
                assert!(output.contains(expected));
            }
            let output=super::metadata(&serde_json::json!({"snapshot_preflight":{"next_steps":["Review excluded dependencies","Retry with an explicit budget"]}}),format).unwrap();
            assert!(output.contains("Review excluded dependencies\nRetry with an explicit budget"));
        }
    }
}
