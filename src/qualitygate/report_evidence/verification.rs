//! Bounded claims shared by repository checks and fixture regression reports.

use crate::domain::CheckResult;
use crate::domain::Decision;
use crate::domain::ExecutionStatus;
use crate::domain::Gate;
use crate::domain::check_scope::{CheckScope, ScopeEvidence};
use serde::{Deserialize, Serialize};

const DELIVERY: &str = "Delivery scope selects changed lines and changed-file findings; unlocated command failures and incomplete evidence remain blocking. This is not repository-wide approval.";
const PROJECT: &str = "Delivery scope normally selects changed lines and changed-file findings. Reports with mode project can also retain unchanged locations within the selected paths and analyzer targets. Inspect each producer's execution and scope. Unlocated command failures and incomplete evidence remain blocking. This is not repository-wide approval.";
const EMPTY: &str = "The selected delivery contains no unexcluded changed files.";
const EXCLUSIONS: &str = "Explicit and default resource exclusions removed ";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationBoundary {
    pub conclusion: String,
    pub verified_shapes: Vec<String>,
    pub known_limits: Vec<String>,
    pub unverified_assumptions: Vec<String>,
}

impl VerificationBoundary {
    pub fn record_selection(&mut self, scope: &ScopeEvidence, project_reports: bool) {
        if scope.mode == CheckScope::Delivery {
            self.known_limits
                .push(if project_reports { PROJECT } else { DELIVERY }.into());
            if scope.empty_delivery {
                self.known_limits.push(EMPTY.into());
            }
        }
        if !scope.excluded_paths.is_empty() {
            self.known_limits.push(format!("{EXCLUSIONS}{} paths from acquisition, execution inputs and verification; excluded resources are not verified.", scope.excluded_paths.len()));
        }
    }

    pub(crate) fn matches_selection(&self, scope: &ScopeEvidence, checks: &[CheckResult]) -> bool {
        // A configured project report can be pending. Its mode in a completed
        // report is sufficient to require the wider disclaimer.
        let project = self.known_limits.iter().any(|note| note == PROJECT)
            || (scope.mode == CheckScope::Delivery
                && checks.iter().any(|check| {
                    check
                        .metadata
                        .iter()
                        .any(|(key, value)| key.ends_with(":mode") && value == "project")
                }));
        let mut expected = Self::default();
        expected.record_selection(scope, project);
        self.known_limits
            .iter()
            .filter(|note| {
                matches!(note.as_str(), DELIVERY | PROJECT | EMPTY) || note.starts_with(EXCLUSIONS)
            })
            .eq(&expected.known_limits)
    }

    pub fn for_check(gate: &Gate, checks: &[CheckResult], profile: &str, scoped: bool) -> Self {
        let mut boundary = Self::check_basis(gate, checks, profile, scoped);
        boundary.verified_shapes = Self::shapes(checks).collect();
        boundary
    }

    fn shapes(checks: &[CheckResult]) -> impl Iterator<Item = String> {
        checks
            .iter()
            .filter(|check| check.execution.status == ExecutionStatus::Completed)
            .map(|check| {
                format!(
                    "{}: {} matched entities; verdict {:?}",
                    check.id, check.matched_entities, check.verdict
                )
            })
    }

    /// A producer may append limits specific to the plan. The mandatory
    /// claims and ordered completed-check inventory must remain reproducible.
    pub(crate) fn matches_check(
        &self,
        gate: &Gate,
        checks: &[CheckResult],
        profile: &str,
        scoped: bool,
    ) -> bool {
        let basis = Self::check_basis(gate, checks, profile, scoped);
        self.conclusion == basis.conclusion
            && self.known_limits.starts_with(&basis.known_limits)
            && self
                .unverified_assumptions
                .starts_with(&basis.unverified_assumptions)
            && Self::shapes(checks).eq(self.verified_shapes.iter().map(String::as_str))
    }

    fn check_basis(gate: &Gate, checks: &[CheckResult], profile: &str, scoped: bool) -> Self {
        let mut boundary = Self {
            conclusion: Self::conclusion(gate.decision).into(),
            verified_shapes: Vec::new(),
            known_limits: vec![
                "Results cover only the selected snapshot, policy, configured tools and observed inputs.".into(),
                "Warning findings remain review signals even when the blocking gate is satisfied.".into(),
                "Fixture regression can falsify known behavior; it cannot prove correctness on a real deployment.".into(),
            ],
            unverified_assumptions: vec![
                "Unrepresented frameworks, runtime configuration delivery, reflection and production environments are not verified.".into(),
                "Custom rules and external tool versions require their own representative regression evidence.".into(),
            ],
        };
        if profile == "quick" || scoped {
            boundary
                .known_limits
                .push("Quick/path checks do not establish full delivery readiness.".into());
        }
        if gate.decision == Decision::Pass
            && checks.iter().any(|check| !check.diagnostics.is_empty())
        {
            boundary.conclusion = "在已验证形态下未发现阻塞问题，仍有待检视诊断 / No blocking problems found; review findings remain".into();
        }
        boundary
    }

    pub fn conclusion(decision: Decision) -> &'static str {
        match decision {
            Decision::Pass => "在已验证形态下未发现问题 / No problems found in the verified shapes",
            Decision::Fail => "在已验证形态下发现问题 / Problems found in the verified shapes",
            Decision::Incomplete => {
                "验证未完成，不能形成无问题结论 / Validation incomplete; no absence-of-problems claim"
            }
        }
    }
}
