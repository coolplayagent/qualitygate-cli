//! Versioned execution results; a successful tool exit alone is not a gate pass.

use crate::domain::check_scope::CheckScope;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// Retained diagnostics per check; byte size uses compact UTF-8 JSON with replay arguments.
pub const MAX_DIAGNOSTICS: usize = 10_000;
pub const MAX_DIAGNOSTIC_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotIdentity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification_digest: Option<String>,
    pub mode: String,
    pub base: String,
    pub head: String,
    pub content_digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_request: Option<MergeRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MergeRequest {
    pub provider: String,
    pub url: String,
    pub repository: String,
    pub number: u64,
    pub source_branch: String,
    pub target_branch: String,
    pub source_head: String,
    pub target_head: String,
    pub merge_base: String,
    pub api_response_digests: Vec<String>,
}

impl MergeRequest {
    pub fn same_comparison(&self, other: &Self) -> bool {
        self.provider == other.provider
            && self.repository == other.repository
            && self.number == other.number
            && self.source_head == other.source_head
            && self.target_head == other.target_head
            && self.merge_base == other.merge_base
            && self.source_branch == other.source_branch
            && self.target_branch == other.target_branch
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolicyEvidence {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_commit: Option<String>,
    pub config_digest: String,
    pub rules_digest: String,
    pub task_contract_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_contract_source: Option<String>,
    pub trust: String,
    pub changes: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub source_reviews: BTreeMap<String, crate::domain::SourceReviewEvidence>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanSummary {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default)]
    pub execution_order: Vec<String>,
    pub required_checks: Vec<String>,
    pub pending_delivery_checks: Vec<String>,
    pub acceptance: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub acceptance_descriptions: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<crate::domain::check_scope::ScopeEvidence>,
    pub run_id: String,
    pub scope: String,
    pub profile: String,
    #[serde(default)]
    pub evaluator_digest: String,
    #[serde(default)]
    pub environment_digest: String,
    pub snapshot: SnapshotIdentity,
    pub policy: PolicyEvidence,
    pub plan: PlanSummary,
    pub gate: crate::domain::Gate,
    pub checks: Vec<CheckResult>,
    pub summary: Summary,
    #[serde(default)]
    pub verification: crate::domain::VerificationBoundary,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ReportContext>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryReason {
    Eligible,
    FullProfileRequired,
    DeliveryScopeRequired,
    Incomplete,
    BlockingFindings,
    PendingChecks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryEligibility {
    pub eligible: bool,
    pub reason: DeliveryReason,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub selection_mode: Option<CheckScope>,
}

impl DeliveryEligibility {
    pub(crate) fn assess(
        profile: &str,
        scope: &str,
        selection_mode: Option<CheckScope>,
        decision: crate::domain::Decision,
        complete: bool,
        pending_checks: usize,
    ) -> Self {
        use crate::domain::Decision;
        let reason = if profile != "full" {
            DeliveryReason::FullProfileRequired
        } else if selection_mode != Some(CheckScope::Delivery)
            || !matches!(scope, "delivery" | "task")
        {
            DeliveryReason::DeliveryScopeRequired
        } else if !complete || decision == Decision::Incomplete {
            DeliveryReason::Incomplete
        } else if decision == Decision::Fail {
            DeliveryReason::BlockingFindings
        } else if pending_checks > 0 {
            DeliveryReason::PendingChecks
        } else {
            DeliveryReason::Eligible
        };
        Self {
            eligible: reason == DeliveryReason::Eligible,
            reason,
            selection_mode,
        }
    }
}

impl Report {
    /// Check a persisted, unfiltered result before using it across a process
    /// boundary. Acquisition or policy gaps can only prefix the blockers that
    /// can be independently recovered from the planned results.
    pub fn validate_recorded_results(&self) -> anyhow::Result<()> {
        use anyhow::ensure;
        let plan = &self.plan;
        let required: HashSet<_> = plan.required_checks.iter().collect();
        let mut seen = HashSet::with_capacity(self.checks.len());
        let mut mapped = HashSet::with_capacity(plan.acceptance.len());
        ensure!(
            required.len() == plan.required_checks.len()
                && plan.task_id.is_none() == plan.acceptance.is_empty()
                && plan
                    .execution_order
                    .iter()
                    .eq(self.checks.iter().map(|check| &check.id))
                && self.checks.iter().all(|check| {
                    !check.id.trim().is_empty()
                        && seen.insert(&check.id)
                        && required.contains(&check.id) == check.required
                })
                && required.is_subset(&seen)
                // All task checks (including optional ones) enter the full
                // plan. Quick profiles may omit them while keeping the map.
                && plan.acceptance.iter().all(|(criterion, check)| {
                    !criterion.trim().is_empty()
                        && !check.trim().is_empty()
                        && mapped.insert(check)
                        && (self.profile == "quick" || seen.contains(check))
                })
                && (plan.acceptance_descriptions.is_empty()
                    || (plan.acceptance_descriptions.keys().eq(plan.acceptance.keys())
                        && plan.acceptance_descriptions.values().all(|text| !text.trim().is_empty())))
                && plan
                    .pending_delivery_checks
                    .iter()
                    .all(|id| !id.trim().is_empty() && seen.insert(id))
                && self.summary == Summary::from_checks(&self.checks),
            "Report summary or planned check inventory does not match the unfiltered results"
        );
        let recovered = crate::domain::evaluate(&self.checks, &plan.required_checks, &[]);
        let gate = &self.gate;
        let exact = gate.decision == recovered.decision && gate.blockers == recovered.blockers;
        let extra_gaps = gate.decision == crate::domain::Decision::Incomplete
            && gate.blockers.len() > recovered.blockers.len()
            && gate.blockers.ends_with(&recovered.blockers)
            && gate
                .blockers
                .iter()
                .all(|blocker| !blocker.trim().is_empty());
        ensure!(
            gate.complete == (gate.decision != crate::domain::Decision::Incomplete)
                && (!gate.complete || self.policy.changes.is_empty())
                && (exact || extra_gaps),
            "Report gate contradicts the recorded check results"
        );
        ensure!(
            self.selection.as_ref().is_some_and(|selection| selection
                .matches_context(&self.snapshot.content_digest)
                && self.verification.matches_selection(selection, &self.checks)),
            "Report selection or limits contradict the recorded snapshot"
        );
        ensure!(
            self.verification.matches_check(
                gate,
                &self.checks,
                &self.profile,
                self.scope == "path"
            ),
            "Report verification claims contradict the recorded checks, gate or scope"
        );
        Ok(())
    }

    /// Task-specific feedback flag. Explicit repository or path selection
    /// cannot satisfy delivery. Legacy reports may lack selection evidence.
    pub fn task_delivery_ready(&self) -> bool {
        self.scope == "task"
            && self
                .plan
                .task_id
                .as_ref()
                .is_some_and(|id| !id.trim().is_empty())
            && self
                .policy
                .task_contract_digest
                .as_ref()
                .is_some_and(|digest| !digest.is_empty())
            && DeliveryEligibility::assess(
                &self.profile,
                &self.scope,
                Some(
                    self.selection
                        .as_ref()
                        .map_or(CheckScope::Delivery, |s| s.mode),
                ),
                self.gate.decision,
                self.gate.complete,
                self.plan.pending_delivery_checks.len(),
            )
            .eligible
    }

    /// Whether the verified delivery exporter can use this exact check.
    pub fn delivery_eligibility(&self) -> DeliveryEligibility {
        DeliveryEligibility::assess(
            &self.profile,
            &self.scope,
            self.selection.as_ref().map(|s| s.mode),
            self.gate.decision,
            self.gate.complete,
            self.plan.pending_delivery_checks.len(),
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportContext {
    pub report_path: String,
    pub recheck: Recheck,
    pub delivery_recheck: Recheck,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    #[default]
    Error,
    Warning,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Applicability {
    Applicable,
    NotApplicable,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionStatus {
    Completed,
    NotRun,
    Blocked,
    TimedOut,
    ToolError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Fail,
    Skipped,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub start_line: usize,
    pub end_line: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Recheck {
    pub argv: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Diagnostic {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<Severity>,
    pub id: String,
    pub fingerprint: String,
    pub file: Option<String>,
    pub range: Option<Range>,
    pub message: String,
    pub evidence: serde_json::Value,
    pub fix: String,
    pub recheck: Recheck,
}

pub fn diagnostic(
    rule: &str,
    file: Option<&str>,
    range: Option<Range>,
    message: String,
    evidence: serde_json::Value,
    fix: &str,
    identity: &str,
) -> Diagnostic {
    let fingerprint = crate::content_digest::sha256(
        format!("{rule}\0{}\0{identity}", file.unwrap_or("")).as_bytes(),
    );
    Diagnostic {
        severity: None,
        id: format!("{rule}:{}", &fingerprint[7..23]),
        fingerprint,
        file: file.map(Into::into),
        range,
        message,
        evidence,
        fix: fix.into(),
        recheck: Recheck::default(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Execution {
    pub status: ExecutionStatus,
    pub reason: Option<String>,
    pub argv: Vec<String>,
    pub cwd: Option<String>,
    pub started_at_ms: Option<u64>,
    #[serde(default)]
    pub ended_at_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    pub exit_code: Option<i32>,
    pub artifacts: Vec<Artifact>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    pub path: String,
    pub digest: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckResult {
    pub id: String,
    pub rule_version: u32,
    pub required: bool,
    pub severity: Severity,
    pub applicability: Applicability,
    pub execution: Execution,
    pub verdict: Option<Verdict>,
    /// Retained findings were classified independently of the missing evidence.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub independent_findings: bool,
    pub matched_entities: usize,
    pub diagnostics: Vec<Diagnostic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppressed_diagnostics: Option<Vec<Diagnostic>>,
    pub metadata: BTreeMap<String, serde_json::Value>,
}

impl CheckResult {
    pub fn is_completed(&self) -> bool {
        self.execution.status == ExecutionStatus::Completed
            && self.applicability == Applicability::Applicable
            && matches!(self.verdict, Some(Verdict::Pass | Verdict::Fail))
    }

    pub fn has_confirmed_findings(&self) -> bool {
        self.is_completed()
            || self.independent_findings
                && self.execution.status == ExecutionStatus::Blocked
                && self.applicability != Applicability::NotApplicable
                && self
                    .execution
                    .reason
                    .as_deref()
                    .is_some_and(|reason| !reason.trim().is_empty())
                && self.verdict.is_none()
                && !self.diagnostics.is_empty()
    }

    pub fn finding_severity(&self, diagnostic: &Diagnostic) -> Severity {
        diagnostic.severity.unwrap_or(self.severity)
    }

    pub fn finding_count(&self, severity: Severity) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| self.finding_severity(d) == severity)
            .count()
    }

    /// Coverage target advisories leave the measured evidence usable by consumers.
    pub fn satisfies_prerequisite(&self) -> bool {
        self.applicability == Applicability::Applicable
            && self.execution.status == ExecutionStatus::Completed
            && match self.verdict {
                Some(Verdict::Pass) => self.diagnostics.is_empty(),
                Some(Verdict::Fail) => {
                    !self.diagnostics.is_empty()
                        && self.diagnostics.iter().all(|finding| {
                            matches!(finding.severity, Some(Severity::Warning | Severity::Info))
                        })
                }
                _ => false,
            }
    }

    /// Creates an unexecuted result. Callers must supply evidence before passing.
    pub fn pending(id: impl Into<String>, required: bool, severity: Severity) -> Self {
        Self {
            id: id.into(),
            rule_version: 1,
            required,
            severity,
            applicability: Applicability::Unknown,
            execution: Execution {
                status: ExecutionStatus::NotRun,
                reason: Some("Check has not run".into()),
                argv: Vec::new(),
                cwd: None,
                started_at_ms: None,
                ended_at_ms: None,
                duration_ms: None,
                exit_code: None,
                artifacts: Vec::new(),
            },
            verdict: None,
            independent_findings: false,
            matched_entities: 0,
            diagnostics: Vec::new(),
            suppressed_diagnostics: None,
            metadata: BTreeMap::new(),
        }
    }

    /// A completed check may still fail its acceptance conditions.
    pub fn complete(&mut self) {
        self.independent_findings = false;
        self.applicability = Applicability::Applicable;
        self.execution.status = ExecutionStatus::Completed;
        self.execution.reason = None;
        self.verdict = Some(if self.diagnostics.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Fail
        });
    }

    /// Capability or execution gaps never become a skipped/pass verdict.
    pub fn block(&mut self, status: ExecutionStatus, reason: impl Into<String>) {
        self.independent_findings = false;
        self.execution.status = status;
        self.execution.reason = Some(reason.into());
        self.verdict = None;
    }

    /// Only for a coverage gap after classification of all available inputs.
    pub fn block_with_findings(&mut self, reason: impl Into<String>) {
        self.block(ExecutionStatus::Blocked, reason);
        self.independent_findings = !self.diagnostics.is_empty();
    }

    /// A skip requires a positive non-applicability explanation.
    pub fn skip(&mut self, reason: impl Into<String>) {
        self.independent_findings = false;
        self.applicability = Applicability::NotApplicable;
        self.execution.status = ExecutionStatus::NotRun;
        self.execution.reason = Some(reason.into());
        self.verdict = Some(Verdict::Skipped);
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub checks_total: usize,
    pub pass: usize,
    pub fail: usize,
    pub skipped: usize,
    pub incomplete: usize,
    pub diagnostics_total: usize,
    pub diagnostics_filtered: usize,
    #[serde(default)]
    pub suppressed: usize,
}

impl Summary {
    pub fn from_checks(checks: &[CheckResult]) -> Self {
        let mut summary = Self {
            checks_total: checks.len(),
            ..Self::default()
        };
        for check in checks {
            match check.verdict {
                Some(Verdict::Pass) => summary.pass += 1,
                Some(Verdict::Fail) => summary.fail += 1,
                Some(Verdict::Skipped) => summary.skipped += 1,
                None => summary.incomplete += 1,
            }
            summary.suppressed += check.suppressed_diagnostics.as_ref().map_or(0, Vec::len);
            summary.diagnostics_total += check.diagnostics.len();
        }
        summary
    }
}

#[cfg(test)]
mod comparison_tests {
    use super::*;
    #[test]
    fn provider_refresh_preserves_comparison_only_when_all_repository_and_branch_pins_match() {
        let original = MergeRequest {
            provider: "github".into(),
            url: "https://example.invalid/a/b/pull/1".into(),
            repository: "a/b".into(),
            number: 1,
            source_branch: "feature".into(),
            target_branch: "main".into(),
            source_head: "source".into(),
            target_head: "target".into(),
            merge_base: "base".into(),
            api_response_digests: vec!["first-response".into()],
        };
        let mut refreshed = original.clone();
        refreshed.url = "https://example.invalid/a/b/pull/1?refresh".into();
        refreshed.api_response_digests = vec!["refreshed-response".into()];
        assert!(original.same_comparison(&refreshed));
        for field in [
            "provider",
            "repository",
            "number",
            "source_head",
            "target_head",
            "merge_base",
            "source_branch",
            "target_branch",
        ] {
            let mut changed = serde_json::to_value(&original).unwrap();
            changed[field] = if field == "number" {
                serde_json::json!(2)
            } else {
                serde_json::json!("other")
            };
            let changed: MergeRequest = serde_json::from_value(changed).unwrap();
            assert!(!original.same_comparison(&changed), "{field}");
        }
    }
}
