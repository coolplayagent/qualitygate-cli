//! Decide once which completed checks can supply typed evidence to dependents.

use crate::domain::{CheckResult, ProjectFacts};
use crate::tool_evidence::contracts::ToolFacts;

#[derive(Default)]
pub(crate) struct ProducedEvidence {
    pub projects: Vec<ProjectFacts>,
    pub tool_facts: Option<ToolFacts>,
    pub coverage: Option<crate::tool_evidence::contracts::CoverageEvidence>,
    pub receipt: Option<super::fact_execution::Receipt>,
}

pub(crate) struct ExecutionOutcome {
    pub check_result: CheckResult,
    evidence: ProducedEvidence,
}

impl From<CheckResult> for ExecutionOutcome {
    fn from(check_result: CheckResult) -> Self {
        Self::new(check_result, ProducedEvidence::default())
    }
}

impl ExecutionOutcome {
    pub(crate) fn new(check_result: CheckResult, evidence: ProducedEvidence) -> Self {
        Self {
            check_result,
            evidence,
        }
    }

    /// Always retain the verdict and diagnostics. A usable prerequisite can
    /// have no typed facts, or a failed verdict with only explicit advisories.
    pub(crate) fn into_result_and_prerequisite(self) -> (CheckResult, Option<ProducedEvidence>) {
        let prerequisite = self
            .check_result
            .satisfies_prerequisite()
            .then_some(self.evidence);
        (self.check_result, prerequisite)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::{Diagnostic, ExecutionStatus, Severity, Verdict},
        tool_evidence::contracts::CoverageEvidence,
    };
    use std::collections::BTreeMap;

    fn finding(message: &str, severity: Option<Severity>) -> Diagnostic {
        let mut diagnostic = crate::report_evidence::report::diagnostic(
            "coverage",
            None,
            None,
            message.into(),
            serde_json::Value::Null,
            "Add coverage",
            message,
        );
        diagnostic.severity = severity;
        diagnostic
    }

    fn coverage_with_advisory(severity: Severity) -> ExecutionOutcome {
        let mut result = CheckResult::pending("coverage", true, Severity::Error);
        result
            .diagnostics
            .push(finding("Below target", Some(severity)));
        result.complete();
        let coverage = CoverageEvidence {
            producer: result.id.clone(),
            snapshot_digest: "snapshot".into(),
            artifact_digests: vec!["report".into()],
            lines: BTreeMap::from([("src/a.rs".into(), BTreeMap::from([(1, 2)]))]),
            inputs: BTreeMap::new(),
        };
        ExecutionOutcome::new(
            result,
            ProducedEvidence {
                coverage: Some(coverage),
                ..Default::default()
            },
        )
    }

    #[test]
    fn explicit_advisories_preserve_the_failed_verdict_and_measured_coverage() {
        for severity in [Severity::Warning, Severity::Info] {
            let (result, prerequisite) =
                coverage_with_advisory(severity).into_result_and_prerequisite();
            assert_eq!(result.verdict, Some(Verdict::Fail));
            assert_eq!(result.diagnostics[0].severity, Some(severity));
            let coverage = prerequisite.unwrap().coverage.unwrap();
            assert_eq!(coverage.lines["src/a.rs"][&1], 2);
        }
    }

    #[test]
    fn blocking_or_incomplete_results_withhold_previously_collected_evidence() {
        for severity in [Some(Severity::Error), None] {
            let mut outcome = coverage_with_advisory(Severity::Warning);
            outcome
                .check_result
                .diagnostics
                .push(finding("Blocking finding", severity));
            let (result, prerequisite) = outcome.into_result_and_prerequisite();
            assert_eq!(result.diagnostics.len(), 2);
            assert_eq!(result.verdict, Some(Verdict::Fail));
            assert!(prerequisite.is_none());
        }

        let mut outcome = coverage_with_advisory(Severity::Warning);
        outcome
            .check_result
            .block(ExecutionStatus::TimedOut, "Deadline expired");
        let (result, prerequisite) = outcome.into_result_and_prerequisite();
        assert_eq!(result.execution.status, ExecutionStatus::TimedOut);
        assert_eq!(result.verdict, None);
        assert!(prerequisite.is_none());
    }
}
