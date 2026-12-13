//! Versioned, typed command decisions. Construction and validation have no I/O.

use crate::domain::Artifact;
use crate::domain::Decision;
use crate::domain::DeliveryEligibility;
use crate::domain::ExecutionStatus;
use crate::domain::Report;
use crate::domain::RuleValidationReport;
use crate::domain::VerificationBoundary;
use crate::domain::selfcheck::SelfcheckReport;
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const SCHEMA_URI: &str = "urn:qualitygate:decision:1";
pub const PROTOCOL_VERSION: &str = "1.1.0";
pub const ELIGIBILITY_VERSION: &str = "1.2.0";
const FEEDBACK_SECTIONS: [&str; 5] = [
    "findings",
    "execution_gaps",
    "blockers",
    "pending_delivery_checks",
    "acceptance",
];

#[cfg(test)]
#[path = "decision_envelope_tests.rs"]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandKind {
    Check,
    RuleValidation,
    Selfcheck,
    Feedback,
    PolicyTransition,
    Pilot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    Accept,
    Review,
    Block,
    InspectGap,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionSubject {
    pub snapshot_digest: Option<String>,
    pub task_digest: Option<String>,
    pub source_digest: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionPolicy {
    pub reference: Option<String>,
    pub digest: Option<String>,
    pub trust: String,
    pub evaluator_digest: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionExecution {
    pub complete: bool,
    pub omissions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionGate {
    pub outcome: Decision,
    pub route: Route,
    pub warning_count: usize,
    pub execution_gap_count: usize,
    pub pending_check_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionSummary {
    pub suppressed: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionEnvelope {
    pub schema_uri: String,
    pub protocol_version: String,
    pub decision_id: String,
    pub command_kind: CommandKind,
    pub subject: DecisionSubject,
    pub policy: DecisionPolicy,
    pub execution: DecisionExecution,
    pub gate: DecisionGate,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub summary: Option<DecisionSummary>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub delivery_eligibility: Option<DeliveryEligibility>,
    pub evidence_refs: Vec<Artifact>,
    pub verification: VerificationBoundary,
    pub payload: Value,
}

fn present<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(input).map(Some)
}

fn digest(bytes: &[u8]) -> String {
    crate::domain::digest::sha256(bytes)
}

fn valid_digest(value: &str) -> bool {
    crate::domain::digest::is_sha256(value)
}

fn invalid_artifact(artifact: &Artifact) -> bool {
    artifact.path.is_empty() || !valid_digest(&artifact.digest)
}

fn artifacts(report: &Report) -> impl Iterator<Item = &Artifact> {
    report
        .checks
        .iter()
        .flat_map(|check| &check.execution.artifacts)
}

fn identity(envelope: &DecisionEnvelope) -> Result<String> {
    let mut bound = envelope.clone();
    bound.decision_id.clear();
    Ok(digest(&serde_json::to_vec(&bound)?))
}

fn route(
    decision: Decision,
    warning_count: usize,
    pending_count: usize,
    gap_count: usize,
) -> Route {
    match decision {
        Decision::Incomplete => Route::InspectGap,
        Decision::Fail => Route::Block,
        Decision::Pass if warning_count > 0 || pending_count > 0 || gap_count > 0 => Route::Review,
        Decision::Pass => Route::Accept,
    }
}

fn metadata_string(payload: &Value, key: &str) -> Result<Option<String>> {
    match payload.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        _ => bail!("Metadata field {key} must be a string when present"),
    }
}

impl DecisionEnvelope {
    pub fn from_metadata(kind: CommandKind, payload: Value, code: u8) -> Result<Self> {
        if !matches!(kind, CommandKind::PolicyTransition | CommandKind::Pilot)
            || !payload.is_object()
        {
            bail!("Metadata envelope requires a policy transition or pilot object");
        }
        let outcome = match code {
            0 => Decision::Pass,
            1 => Decision::Fail,
            2 => Decision::Incomplete,
            _ => bail!("Unknown command exit status"),
        };
        let complete = outcome != Decision::Incomplete;
        let source_digest = digest(&serde_json::to_vec(&payload)?);
        let evidence_refs = payload
            .get("artifacts")
            .map(|value| serde_json::from_value::<Vec<Artifact>>(value.clone()))
            .transpose()?
            .unwrap_or_default();
        let omissions = payload
            .get("omissions")
            .map(|value| serde_json::from_value::<Vec<String>>(value.clone()))
            .transpose()?
            .unwrap_or_default();
        let snapshot_digest = metadata_string(&payload, "snapshot_digest")?;
        let task_digest = metadata_string(&payload, "task_digest")?;
        let policy_ref = metadata_string(&payload, "policy_ref")?;
        let policy_digest = metadata_string(&payload, "policy_digest")?;
        let evaluator_digest = metadata_string(&payload, "evaluator_digest")?;
        let trust =
            metadata_string(&payload, "review_trust")?.unwrap_or_else(|| "local_candidate".into());
        let envelope = Self {
            schema_uri: SCHEMA_URI.into(),
            protocol_version: PROTOCOL_VERSION.into(),
            decision_id: String::new(),
            command_kind: kind,
            subject: DecisionSubject {
                snapshot_digest,
                task_digest,
                source_digest: Some(source_digest),
            },
            policy: DecisionPolicy {
                reference: policy_ref,
                digest: policy_digest,
                trust,
                evaluator_digest,
            },
            execution: DecisionExecution { complete, omissions },
            gate: DecisionGate {
                outcome,
                route: route(outcome, 0, 0, usize::from(!complete)),
                warning_count: 0,
                execution_gap_count: usize::from(!complete),
                pending_check_count: 0,
            },
            summary: None,
            delivery_eligibility: None,
            evidence_refs,
            verification: VerificationBoundary {
                conclusion: VerificationBoundary::conclusion(outcome).into(),
                verified_shapes: Vec::new(),
                known_limits: vec!["This command's outcome is interpreted within its command kind; it is not a repository check gate.".into()],
                unverified_assumptions: Vec::new(),
            },
            payload,
        };
        envelope.seal(None)
    }
    pub fn from_check(report: &Report) -> Result<Self> {
        Self::from_check_with_eligibility(report, false)
    }

    pub fn from_check_with_eligibility(report: &Report, include_eligibility: bool) -> Result<Self> {
        let mut envelope = Self::base(
            report,
            include_eligibility,
            CommandKind::Check,
            serde_json::to_value(report)?,
        );
        envelope.evidence_refs = artifacts(report).cloned().collect();
        envelope.seal(Some(report))
    }

    // A feedback envelope must not materialize a second full check payload.
    fn base(
        report: &Report,
        include_eligibility: bool,
        command_kind: CommandKind,
        payload: Value,
    ) -> Self {
        let warning_count = report
            .checks
            .iter()
            .map(|check| check.finding_count(crate::domain::Severity::Warning))
            .sum();
        let execution_gap_count = report
            .checks
            .iter()
            .filter(|check| {
                check.execution.status != ExecutionStatus::Completed
                    && check.verdict != Some(crate::domain::Verdict::Skipped)
            })
            .count();
        let pending_check_count = report.plan.pending_delivery_checks.len();
        Self {
            schema_uri: SCHEMA_URI.into(),
            protocol_version: if include_eligibility {
                ELIGIBILITY_VERSION
            } else {
                PROTOCOL_VERSION
            }
            .into(),
            delivery_eligibility: include_eligibility.then(|| report.delivery_eligibility()),
            decision_id: String::new(),
            command_kind,
            subject: DecisionSubject {
                snapshot_digest: Some(
                    report
                        .snapshot
                        .verification_digest
                        .as_ref()
                        .unwrap_or(&report.snapshot.content_digest)
                        .clone(),
                ),
                task_digest: report.policy.task_contract_digest.clone(),
                source_digest: None,
            },
            policy: DecisionPolicy {
                reference: Some(report.policy.source.clone()),
                digest: Some(report.policy.config_digest.clone()),
                trust: report.policy.trust.clone(),
                evaluator_digest: Some(report.evaluator_digest.clone()),
            },
            execution: DecisionExecution {
                complete: report.gate.complete,
                omissions: Vec::new(),
            },
            gate: DecisionGate {
                outcome: report.gate.decision,
                route: route(
                    report.gate.decision,
                    warning_count,
                    pending_check_count,
                    execution_gap_count,
                ),
                warning_count,
                execution_gap_count,
                pending_check_count,
            },
            summary: Some(DecisionSummary {
                suppressed: report.summary.suppressed,
            }),
            evidence_refs: Vec::new(),
            verification: report.verification.clone(),
            payload,
        }
    }

    pub fn from_rule_validation(report: &RuleValidationReport) -> Result<Self> {
        let payload = serde_json::to_value(report)?;
        let envelope = Self {
            schema_uri: SCHEMA_URI.into(), protocol_version: PROTOCOL_VERSION.into(),
            decision_id: String::new(), command_kind: CommandKind::RuleValidation,
            subject: DecisionSubject { snapshot_digest: None, task_digest: None, source_digest: Some(digest(&serde_json::to_vec(&report.files)?)) },
            policy: DecisionPolicy { reference: Some(report.schema_id.clone()), digest: Some(report.schema_digest.clone()), trust: report.review_trust.clone(), evaluator_digest: None },
            execution: DecisionExecution { complete: report.complete, omissions: Vec::new() },
            gate: DecisionGate { outcome: report.decision, route: route(report.decision, 0, 0, usize::from(!report.complete)), warning_count: 0, execution_gap_count: usize::from(!report.complete), pending_check_count: 0 },
            summary: None,
            delivery_eligibility: None,
            evidence_refs: Vec::new(),
            verification: VerificationBoundary { conclusion: VerificationBoundary::conclusion(report.decision).into(), verified_shapes: vec![format!("{} rule files validated", report.files.len())], known_limits: vec!["Rule validation checks declarations and local bindings; it does not execute the proposed rule on a project.".into()], unverified_assumptions: Vec::new() }, payload,
        };
        envelope.seal(None)
    }

    pub fn from_selfcheck(report: &SelfcheckReport) -> Result<Self> {
        let payload = serde_json::to_value(report)?;
        let envelope = Self {
            schema_uri: SCHEMA_URI.into(),
            protocol_version: PROTOCOL_VERSION.into(),
            decision_id: String::new(),
            command_kind: CommandKind::Selfcheck,
            subject: DecisionSubject {
                snapshot_digest: None,
                task_digest: None,
                source_digest: Some(report.corpus_digest.clone()),
            },
            policy: DecisionPolicy {
                reference: Some("shipped_selfcheck_corpus".into()),
                digest: Some(report.rules_digest.clone()),
                trust: "bundled".into(),
                evaluator_digest: None,
            },
            execution: DecisionExecution {
                complete: report.complete,
                omissions: Vec::new(),
            },
            gate: DecisionGate {
                outcome: report.decision,
                route: route(report.decision, 0, 0, report.errors.len()),
                warning_count: 0,
                execution_gap_count: report.errors.len(),
                pending_check_count: 0,
            },
            summary: None,
            delivery_eligibility: None,
            evidence_refs: Vec::new(),
            verification: report.verification.clone(),
            payload,
        };
        envelope.seal(None)
    }

    pub fn from_feedback(report: &Report, payload: Value) -> Result<Self> {
        Self::from_feedback_with_eligibility(report, payload, false)
    }

    pub fn from_feedback_with_eligibility(
        report: &Report,
        payload: Value,
        include_eligibility: bool,
    ) -> Result<Self> {
        if artifacts(report).any(invalid_artifact) {
            bail!("Decision digest or evidence reference is invalid");
        }
        let snapshot = &payload["snapshot"];
        let policy = &payload["policy"];
        let artifact = Artifact::deserialize(&payload["full_report"])?;
        let findings: usize = report
            .checks
            .iter()
            .filter(|check| check.has_confirmed_findings())
            .map(|check| check.diagnostics.len())
            .sum();
        if payload["run_id"] != report.run_id
            || !crate::domain::feedback::matches_context(report, &payload)
            || payload["profile"] != report.profile
            || payload["scope"] != report.scope
            || snapshot["mode"] != report.snapshot.mode
            || snapshot["base"] != report.snapshot.base
            || snapshot["head"] != report.snapshot.head
            || snapshot["content_digest"] != report.snapshot.content_digest
            || metadata_string(snapshot, "verification_digest")?
                != report.snapshot.verification_digest
            || policy["rules_digest"] != report.policy.rules_digest
            || metadata_string(policy, "resolved_commit")? != report.policy.resolved_commit
            || policy["changes"] != report.policy.changes.len()
            || payload["findings"]["total"] != findings
            || payload["acceptance"]["total"] != report.plan.acceptance.len()
            || payload["blockers"]["total"] != report.gate.blockers.len()
            || report
                .context
                .as_ref()
                .is_some_and(|ctx| artifact.path != ctx.report_path)
        {
            bail!("Feedback does not match its full check report");
        }
        let mut envelope = Self::base(report, include_eligibility, CommandKind::Feedback, payload);
        envelope.evidence_refs = vec![artifact];
        envelope.execution.omissions = FEEDBACK_SECTIONS
            .into_iter()
            .filter(|key| {
                envelope.payload[*key]["omitted"]
                    .as_u64()
                    .is_some_and(|count| count > 0)
            })
            .map(str::to_owned)
            .collect();
        envelope.seal(None)
    }

    /// Fit the whole wire document, including its newline. Prefer one actionable
    /// finding and gap over repeated details. Never shorten executable arguments.
    pub fn bounded_feedback_json(&mut self, max_bytes: usize) -> Result<String> {
        if self.command_kind != CommandKind::Feedback {
            bail!("Only feedback can use the feedback byte budget");
        }
        let original = serde_json::to_string(self)?;
        if original.len() < max_bytes {
            return Ok(original);
        }
        let mut bytes = original.len() + 1;
        drop(original);
        // Large check inventories should not crowd out the repair itself.
        if self.verification.verified_shapes.len() > 1 && bytes > max_bytes {
            self.omit_shapes();
            bytes = serde_json::to_vec(self)?.len() + 1;
        }
        for key in [
            "blockers",
            "pending_delivery_checks",
            "acceptance",
            "execution_gaps",
            "findings",
        ] {
            self.trim_items(key, 1, max_bytes, &mut bytes)?;
        }
        for key in ["delivery_recheck", "recheck"] {
            if bytes > max_bytes && self.payload[key]["argv"].is_array() {
                self.payload[key]["argv"] = Value::Null;
                self.payload[key]["omitted"] = Value::Bool(true);
                self.payload["truncated"] = Value::Bool(true);
                bytes = serde_json::to_vec(self)?.len() + 1;
            }
        }
        if bytes > max_bytes && !self.verification.verified_shapes.is_empty() {
            self.omit_shapes();
            bytes = serde_json::to_vec(self)?.len() + 1;
        }
        for key in ["blockers", "pending_delivery_checks", "acceptance"] {
            self.trim_items(key, 0, max_bytes, &mut bytes)?;
        }
        let priority = if self.gate.outcome == Decision::Incomplete {
            ["findings", "execution_gaps"]
        } else {
            ["execution_gaps", "findings"]
        };
        for key in priority {
            self.trim_items(key, 0, max_bytes, &mut bytes)?;
        }
        self.reseal(None)?;
        let output = serde_json::to_string(self)?;
        if output.len() >= max_bytes {
            bail!(
                "Feedback envelope exceeds byte limit. Inspect the retained full report at {}",
                self.payload["full_report"]["path"]
            );
        }
        Ok(output)
    }

    // Charge each removed item once, accounting for separators, decimal
    // counters and the first reference to this section in the omissions list.
    fn trim_items(
        &mut self,
        key: &str,
        keep: usize,
        limit: usize,
        bytes: &mut usize,
    ) -> Result<()> {
        if *bytes <= limit {
            return Ok(());
        }
        // Only a real omission can change false to true. Spending the saved
        // byte in advance would falsely mark an intact preview as truncated.
        let mut flag_saving = usize::from(self.payload["truncated"] == false);
        let section = &mut self.payload[key];
        let mut omitted = section["omitted"]
            .as_u64()
            .ok_or_else(|| anyhow::anyhow!("Invalid feedback omission count"))?;
        let items = section["items"]
            .as_array_mut()
            .ok_or_else(|| anyhow::anyhow!("Invalid feedback inventory"))?;
        if items.len() <= keep {
            return Ok(());
        }
        while *bytes > limit && items.len() > keep {
            let item = items.pop().expect("nonempty inventory");
            let cost = serde_json::to_vec(&item)?.len() + usize::from(!items.is_empty());
            *bytes -= cost + std::mem::take(&mut flag_saving);
            if omitted == 0 {
                *bytes += key.len() + 2 + usize::from(!self.execution.omissions.is_empty());
                self.execution.omissions.push(key.into());
            }
            omitted = omitted
                .checked_add(1)
                .ok_or_else(|| anyhow::anyhow!("Feedback omission count overflow"))?;
            if omitted > 1 && omitted.ilog10() > (omitted - 1).ilog10() {
                *bytes += 1;
            }
        }
        section["omitted"] = Value::from(omitted);
        self.payload["truncated"] = Value::Bool(true);
        Ok(())
    }

    fn omit_shapes(&mut self) {
        if !self.verification.verified_shapes.is_empty() {
            self.payload["truncated"] = Value::Bool(true);
            self.execution.omissions.push("verification_shapes".into());
            self.verification.verified_shapes.clear();
        }
    }

    /// Explicitly remove all preview rows while preserving full-report pointers.
    pub fn compact_feedback(&mut self) -> Result<()> {
        if self.command_kind != CommandKind::Feedback {
            bail!("Only feedback previews can be compacted");
        }
        for key in FEEDBACK_SECTIONS {
            let section = &mut self.payload[key];
            let retained = section["items"].as_array().map_or(0, Vec::len);
            if retained > 0 {
                section["items"] = serde_json::json!([]);
                section["omitted"] = Value::from(
                    section["omitted"]
                        .as_u64()
                        .and_then(|n| n.checked_add(retained as u64))
                        .ok_or_else(|| anyhow::anyhow!("Invalid feedback omission count"))?,
                );
                if !self.execution.omissions.iter().any(|item| item == key) {
                    self.execution.omissions.push(key.into());
                }
            }
        }
        self.payload["truncated"] = serde_json::json!(true);
        self.omit_shapes();
        self.reseal(None)
    }

    // Only constructors that just serialized this exact report can reuse it.
    // Imported documents must always deserialize and validate their own payload.
    fn seal(mut self, report: Option<&Report>) -> Result<Self> {
        self.reseal(report)?;
        Ok(self)
    }

    fn reseal(&mut self, report: Option<&Report>) -> Result<()> {
        self.validate_content(report)?;
        self.decision_id.clear();
        self.decision_id = digest(&serde_json::to_vec(self)?);
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        if self.decision_id != identity(self)? {
            bail!("Decision identity does not match envelope");
        }
        self.validate_content(None)
    }

    fn validate_content(&self, original: Option<&Report>) -> Result<()> {
        if self.schema_uri != SCHEMA_URI
            || !matches!(
                self.protocol_version.as_str(),
                "1.0.0" | PROTOCOL_VERSION | ELIGIBILITY_VERSION
            )
        {
            bail!("Unknown decision schema or protocol version");
        }
        let check_or_feedback = matches!(
            self.command_kind,
            CommandKind::Check | CommandKind::Feedback
        );
        let eligibility_version = self.protocol_version == ELIGIBILITY_VERSION;
        if self.delivery_eligibility.is_some() != eligibility_version
            || eligibility_version && !check_or_feedback
        {
            bail!("Delivery eligibility conflicts with command kind or protocol version");
        }
        let needs_summary = self.protocol_version != "1.0.0" && check_or_feedback;
        if self.summary.is_some() != needs_summary {
            bail!("Decision summary conflicts with command kind or protocol version");
        }
        if [
            self.subject.snapshot_digest.as_deref(),
            self.subject.task_digest.as_deref(),
            self.subject.source_digest.as_deref(),
            self.policy.digest.as_deref(),
            self.policy.evaluator_digest.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|value| !valid_digest(value))
            || self.evidence_refs.iter().any(invalid_artifact)
        {
            bail!("Decision digest or evidence reference is invalid");
        }
        if self.execution.complete != (self.gate.outcome != Decision::Incomplete) {
            bail!("Incomplete execution cannot claim a complete decision");
        }
        if self.gate.route
            != route(
                self.gate.outcome,
                self.gate.warning_count,
                self.gate.pending_check_count,
                self.gate.execution_gap_count,
            )
        {
            bail!("Decision route conflicts with gate outcome or review signals");
        }
        match self.command_kind {
            CommandKind::Check => {
                let decoded;
                let report = if let Some(report) = original {
                    report
                } else {
                    decoded = Report::deserialize(&self.payload)?;
                    &decoded
                };
                if self
                    .delivery_eligibility
                    .is_some_and(|eligibility| eligibility != report.delivery_eligibility())
                {
                    bail!("Delivery eligibility conflicts with check report");
                }
                if self
                    .summary
                    .as_ref()
                    .is_some_and(|summary| summary.suppressed != report.summary.suppressed)
                    || report.summary.suppressed
                        != report
                            .checks
                            .iter()
                            .map(|check| check.suppressed_diagnostics.as_ref().map_or(0, Vec::len))
                            .sum::<usize>()
                    || report.gate.decision != self.gate.outcome
                    || report.gate.complete != self.execution.complete
                    || self.subject.snapshot_digest.as_deref()
                        != Some(
                            report
                                .snapshot
                                .verification_digest
                                .as_deref()
                                .unwrap_or(&report.snapshot.content_digest),
                        )
                    || self.subject.task_digest != report.policy.task_contract_digest
                    || self.policy.reference.as_deref() != Some(&report.policy.source)
                    || self.policy.digest.as_deref() != Some(&report.policy.config_digest)
                    || self.policy.trust != report.policy.trust
                    || self.policy.evaluator_digest.as_deref() != Some(&report.evaluator_digest)
                    || !self.execution.omissions.is_empty()
                    || self.gate.warning_count
                        != report
                            .checks
                            .iter()
                            .map(|check| check.finding_count(crate::domain::Severity::Warning))
                            .sum::<usize>()
                    || self.gate.execution_gap_count
                        != report
                            .checks
                            .iter()
                            .filter(|check| {
                                check.execution.status != ExecutionStatus::Completed
                                    && check.verdict != Some(crate::domain::Verdict::Skipped)
                            })
                            .count()
                    || self.gate.pending_check_count != report.plan.pending_delivery_checks.len()
                    || self.evidence_refs.iter().ne(artifacts(report))
                    || self.verification != report.verification
                {
                    bail!("Check payload conflicts with envelope identity or outcome");
                }
            }
            CommandKind::RuleValidation => {
                let report = RuleValidationReport::deserialize(&self.payload)?;
                if report.decision != self.gate.outcome
                    || report.complete != self.execution.complete
                    || self.subject.source_digest.as_deref()
                        != Some(&digest(&serde_json::to_vec(&report.files)?))
                    || self.policy.reference.as_deref() != Some(&report.schema_id)
                    || self.policy.digest.as_deref() != Some(&report.schema_digest)
                    || self.policy.trust != report.review_trust
                    || self.gate.execution_gap_count != usize::from(!report.complete)
                {
                    bail!("Rule validation payload conflicts with envelope");
                }
            }
            CommandKind::Selfcheck => {
                let report = SelfcheckReport::deserialize(&self.payload)?;
                if report.decision != self.gate.outcome
                    || report.complete != self.execution.complete
                    || self.subject.source_digest.as_deref() != Some(&report.corpus_digest)
                    || self.policy.digest.as_deref() != Some(&report.rules_digest)
                    || self.gate.execution_gap_count != report.errors.len()
                {
                    bail!("Selfcheck payload conflicts with envelope");
                }
            }
            CommandKind::Feedback => {
                if let Some(eligibility) = self.delivery_eligibility {
                    let profile = self.payload["profile"]
                        .as_str()
                        .ok_or_else(|| anyhow::anyhow!("Missing feedback profile"))?;
                    let scope = self.payload["scope"]
                        .as_str()
                        .ok_or_else(|| anyhow::anyhow!("Missing feedback scope"))?;
                    if self.payload["pending_delivery_checks"]["total"].as_u64()
                        != Some(self.gate.pending_check_count as u64)
                        || eligibility
                            != DeliveryEligibility::assess(
                                profile,
                                scope,
                                eligibility.selection_mode,
                                self.gate.outcome,
                                self.execution.complete,
                                self.gate.pending_check_count,
                            )
                    {
                        bail!("Delivery eligibility conflicts with feedback");
                    }
                }
                if self.payload["kind"] != "agent_feedback"
                    || self.payload["gate"]["decision"] != serde_json::to_value(self.gate.outcome)?
                    || self.payload["gate"]["complete"] != self.execution.complete
                    || self.payload["pending_delivery_checks"]["total"]
                        != self.gate.pending_check_count
                    || self.payload["execution_gaps"]["total"] != self.gate.execution_gap_count
                    || self.payload["policy"]["trust"] != self.policy.trust
                    || metadata_string(&self.payload["policy"], "config_digest")?
                        != self.policy.digest
                    || metadata_string(&self.payload["policy"], "task_contract_digest")?
                        != self.subject.task_digest
                    || self.evidence_refs.len() != 1
                    || serde_json::to_value(&self.evidence_refs[0])? != self.payload["full_report"]
                    || self.subject.snapshot_digest.as_deref()
                        != metadata_string(&self.payload["snapshot"], "verification_digest")?
                            .or(metadata_string(
                                &self.payload["snapshot"],
                                "content_digest",
                            )?)
                            .as_deref()
                {
                    bail!("Feedback payload conflicts with envelope identity or outcome");
                }
                self.validate_feedback_inventory()?;
            }
            CommandKind::PolicyTransition | CommandKind::Pilot => {
                if !self.payload.is_object()
                    || self.subject.source_digest.as_deref()
                        != Some(&digest(&serde_json::to_vec(&self.payload)?))
                    || self.subject.snapshot_digest
                        != metadata_string(&self.payload, "snapshot_digest")?
                    || self.subject.task_digest != metadata_string(&self.payload, "task_digest")?
                    || self.policy.reference != metadata_string(&self.payload, "policy_ref")?
                    || self.policy.digest != metadata_string(&self.payload, "policy_digest")?
                    || self.policy.evaluator_digest
                        != metadata_string(&self.payload, "evaluator_digest")?
                    || self.policy.trust
                        != metadata_string(&self.payload, "review_trust")?
                            .unwrap_or_else(|| "local_candidate".into())
                    || self.execution.omissions
                        != self
                            .payload
                            .get("omissions")
                            .map(|value| serde_json::from_value::<Vec<String>>(value.clone()))
                            .transpose()?
                            .unwrap_or_default()
                    || serde_json::to_value(&self.evidence_refs)?
                        != serde_json::to_value(
                            self.payload
                                .get("artifacts")
                                .map(|value| serde_json::from_value::<Vec<Artifact>>(value.clone()))
                                .transpose()?
                                .unwrap_or_default(),
                        )?
                {
                    bail!("Metadata source digest conflicts with payload");
                }
            }
        }
        Ok(())
    }

    fn validate_feedback_inventory(&self) -> Result<()> {
        let omissions = &self.execution.omissions;
        if !self.payload["truncated"].is_boolean()
            || (!omissions.is_empty() && self.payload["truncated"] != true)
        {
            bail!("Feedback truncation conflicts with omissions");
        }
        let omitted_shapes = omissions.iter().any(|key| key == "verification_shapes");
        let mut expected = usize::from(omitted_shapes);
        for key in FEEDBACK_SECTIONS {
            let section = &self.payload[key];
            let omitted = section["omitted"].as_u64();
            if omitted.is_none_or(|n| (n > 0) != omissions.iter().any(|item| item == key)) {
                bail!("Feedback omission count conflicts with envelope: {key}");
            }
            let filtered = section["filtered"].as_u64();
            let calculated = section["items"]
                .as_array()
                .and_then(|items| omitted?.checked_add(items.len() as u64))
                .and_then(|n| n.checked_add(filtered?));
            if calculated.is_none()
                || calculated != section["total"].as_u64()
                || (key != "findings" && filtered != Some(0))
            {
                bail!("Feedback inventory total conflicts with retained rows: {key}");
            }
            expected += usize::from(omitted != Some(0));
        }
        if expected != omissions.len()
            || (omitted_shapes && !self.verification.verified_shapes.is_empty())
        {
            bail!(
                "Feedback omission inventory contains inconsistent, unknown or duplicate entries"
            );
        }
        self.validate_feedback_context()
    }

    fn validate_feedback_context(&self) -> Result<()> {
        let ready = &self.payload["delivery_ready"];
        let task = &self.payload["task"];
        if !ready.is_boolean()
            || task["report_pointer"] != "/plan"
            || task.get("id").is_none()
            || ready == true
                && (self.gate.outcome != Decision::Pass
                    || self.gate.pending_check_count != 0
                    || self.payload["scope"] != "task"
                    || self.payload["profile"] != "full"
                    || self.subject.task_digest.is_none()
                    || task["id"]["text"].as_str().is_none_or(str::is_empty)
                    || self.delivery_eligibility.is_some_and(|eligibility| {
                        eligibility.selection_mode.is_some() && !eligibility.eligible
                    }))
        {
            bail!("Feedback task readiness conflicts with the decision");
        }
        for (key, pointer) in [
            ("recheck", "/context/recheck"),
            ("delivery_recheck", "/context/delivery_recheck"),
        ] {
            let replay = &self.payload[key];
            let valid = match replay["omitted"].as_bool() {
                Some(true) => {
                    replay.get("argv") == Some(&Value::Null) && self.payload["truncated"] == true
                }
                Some(false) => replay["argv"].as_array().is_some_and(|args| {
                    args.first()
                        .and_then(Value::as_str)
                        .is_some_and(|s| !s.is_empty())
                        && args.iter().all(Value::is_string)
                }),
                None => false,
            };
            if !valid || replay["report_pointer"] != pointer {
                bail!("Feedback replay arguments or pointer are inconsistent: {key}");
            }
        }
        Ok(())
    }

    pub fn parse(bytes: &[u8]) -> Result<Self> {
        // Track parse positions as the input is consumed, including on malformed envelopes.
        let mut envelope: Self = serde_json::from_reader(bytes)?;
        let expected = std::mem::take(&mut envelope.decision_id);
        if expected != digest(&serde_json::to_vec(&envelope)?) {
            bail!("Decision identity does not match envelope");
        }
        envelope.decision_id = expected;
        envelope.validate_content(None)?;
        Ok(envelope)
    }
}
