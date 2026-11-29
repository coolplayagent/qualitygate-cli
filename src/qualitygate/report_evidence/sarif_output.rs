//! SARIF 2.1.0 projection of the active diagnostics in a check report.
use crate::domain::{CheckResult, Diagnostic, Report, Severity};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};

fn result(check: &CheckResult, diagnostic: &Diagnostic) -> Value {
    let level = match check.finding_severity(diagnostic) {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "note",
    };
    let mut result = json!({
        "ruleId":check.id,"level":level,"message":{"text":diagnostic.message},
        "partialFingerprints":{"qualitygate/v1":diagnostic.fingerprint}
    });
    if let Some(file) = &diagnostic.file {
        const URI_ENCODE: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
            .remove(b'/')
            .remove(b'.')
            .remove(b'-')
            .remove(b'_')
            .remove(b'~');
        let uri = utf8_percent_encode(file, URI_ENCODE).to_string();
        let mut physical = json!({"artifactLocation":{"uri":uri}});
        if let Some(range) = &diagnostic.range {
            physical["region"] = json!({"startLine":range.start_line,"endLine":range.end_line});
        }
        result["locations"] = json!([{"physicalLocation":physical}]);
    }
    result
}

fn document(rules: Vec<Value>, results: Vec<Value>, notifications: Vec<Value>) -> Value {
    json!({
        "$schema":"https://json.schemastore.org/sarif-2.1.0.json","version":"2.1.0",
        "runs":[{
            "tool":{"driver":{"name":"qualitygate","version":env!("CARGO_PKG_VERSION"),"rules":rules}},
            "results":results,"invocations":[{
                "executionSuccessful":notifications.is_empty(),"toolExecutionNotifications":notifications
            }]
        }]
    })
}

pub(crate) fn incomplete(message: &str) -> String {
    document(
        vec![],
        vec![],
        vec![json!({"level":"error","message":{"text":message}})],
    )
    .to_string()
}

pub(crate) fn render(report: &Report) -> anyhow::Result<String> {
    let mut rules = Vec::new();
    let mut results = Vec::new();
    let mut notifications = Vec::new();
    for check in &report.checks {
        rules.push(json!({"id":check.id}));
        results.extend(check.diagnostics.iter().map(|d| result(check, d)));
        if check.verdict.is_none() {
            notifications.push(json!({"level":"error","descriptor":{"id":check.id},
                "message":{"text":check.execution.reason.as_deref().unwrap_or("Incomplete check")}}));
        }
    }
    if !report.gate.complete && notifications.is_empty() {
        notifications.push(json!({"level":"error","message":{"text":format!("Incomplete gate: {}",report.gate.blockers.join(", "))}}));
    }
    Ok(serde_json::to_string_pretty(&document(
        rules,
        results,
        notifications,
    ))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn levels_ranges_and_unlocated_findings_follow_diagnostic_evidence() {
        for (severity, level) in [
            (Severity::Error, "error"),
            (Severity::Warning, "warning"),
            (Severity::Info, "note"),
        ] {
            let check = CheckResult::pending("x", true, severity);
            let mut d = crate::report_evidence::report::diagnostic(
                "x",
                None,
                None,
                "review".into(),
                json!({}),
                "fix",
                "identity",
            );
            assert!(result(&check, &d).get("locations").is_none());
            d.file = Some("src/main.rs".into());
            d.range = Some(crate::domain::Range {
                start_line: 2,
                end_line: 4,
            });
            let rendered = result(&check, &d);
            assert_eq!(rendered["level"], level);
            assert_eq!(
                rendered["locations"][0]["physicalLocation"]["region"],
                json!({"startLine":2,"endLine":4})
            );
            assert_eq!(
                rendered["partialFingerprints"]["qualitygate/v1"],
                d.fingerprint
            );
        }
    }
}
