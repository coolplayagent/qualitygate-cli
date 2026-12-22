use super::*;
use crate::domain::evolution::{ActorKind, valid_digest, validate_text};
use anyhow::{Result, bail};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

fn text(value: &str) -> Result<()> {
    validate_text(value, 4096).map_err(anyhow::Error::msg)
}
fn digest(value: &str) -> Result<()> {
    if !valid_digest(value) {
        bail!("Invalid observation digest");
    }
    Ok(())
}
fn fraction(value: f64) -> Result<()> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        bail!("Invalid fraction threshold");
    }
    Ok(())
}
fn names(values: &[String]) -> Result<()> {
    if values.len() > 4096 || values.iter().collect::<BTreeSet<_>>().len() != values.len() {
        bail!("Observation identities must be distinct and bounded");
    }
    for value in values {
        text(value)?;
    }
    Ok(())
}

#[derive(Serialize)]
struct Plan<'a> {
    schema_version: u32,
    id: &'a str,
    protocol: &'a Protocol,
    assignments: Vec<Assignment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sources: Option<&'a [TaskSource]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    run_order: Option<&'a [String]>,
}

fn plan_digest(manifest: &Manifest) -> Result<String> {
    let mut assignments = manifest.assignments.clone();
    for assignment in &mut assignments {
        // Providers may disclose the actual routed model only after execution.
        // The pre-observation plan binds the requested model and every other
        // cohort input while allowing that observation to be added later.
        assignment.cohort.actual_model = None;
    }
    let plan = Plan {
        schema_version: manifest.schema_version,
        id: &manifest.id,
        protocol: &manifest.protocol,
        assignments,
        sources: (manifest.schema_version >= 4).then_some(&manifest.sources),
        run_order: (manifest.schema_version >= 5).then_some(&manifest.run_order),
    };
    Ok(crate::domain::digest::sha256(&serde_json::to_vec(&plan)?))
}

fn planned_cohort(assignment: &Assignment) -> Result<String> {
    let mut cohort = assignment.cohort.clone();
    cohort.actual_model = None;
    Ok(serde_json::to_string(&cohort)?)
}

fn seal_blockers(manifest: &Manifest, now: u64) -> Result<Vec<&'static str>> {
    let p = &manifest.protocol;
    let mut blockers = Vec::new();
    if [&p.owner, &p.reviewer, &p.archive]
        .iter()
        .any(|value| value.is_none())
        || (manifest.schema_version == 1 && p.monetary_cap.is_none())
        || ((2..=9).contains(&manifest.schema_version) && p.budget.is_none())
    {
        blockers.push(
            "owner, reviewer, durable archive and any version-required monetary budget must be declared",
        );
    }
    if p.owner.is_some() && p.owner == p.reviewer {
        blockers.push("pilot owner and reviewer must be distinct");
    }
    if p.sealed_at
        .zip(p.start_at)
        .zip(p.end_at)
        .is_none_or(|((sealed, start), end)| {
            sealed > now
                || now > start
                || sealed > start
                || end.saturating_sub(start) < u64::from(p.days) * 86_400
        })
    {
        blockers.push("the declared seal and observation window are not ready");
    }
    if !manifest.observations.is_empty() {
        blockers.push("a pilot plan must be sealed before observations are recorded");
    }
    let inputs: BTreeSet<_> = manifest
        .assignments
        .iter()
        .map(|assignment| assignment.input_id.as_str())
        .collect();
    if inputs.len() != p.task_count {
        blockers.push("assigned distinct tasks differ from the declared sample size");
    }
    if manifest.assignments.iter().any(|assignment| {
        assignment.origin != Origin::Real
            || assignment.exclusion.is_some()
            || assignment.expected_issues.is_none()
    }) {
        blockers.push(
            "sealed assignments require real inputs, declared ground truth and no post-hoc exclusion",
        );
    }
    let models: BTreeSet<_> = manifest
        .assignments
        .iter()
        .map(|assignment| assignment.cohort.requested_model.as_str())
        .collect();
    let workflows: BTreeSet<_> = manifest
        .assignments
        .iter()
        .map(|assignment| &assignment.cohort.workflow)
        .collect();
    if models.len() < 2
        || !workflows.contains(&Workflow::ExistingTools)
        || !workflows.contains(&Workflow::Qualitygate)
    {
        blockers.push("the pilot requires at least two model groups and both comparison workflows");
    }
    let expected_pairs: BTreeSet<_> = models
        .iter()
        .flat_map(|model| {
            [&Workflow::ExistingTools, &Workflow::Qualitygate]
                .into_iter()
                .map(move |workflow| (*model, workflow))
        })
        .collect();
    let actual_pairs: BTreeSet<_> = manifest
        .assignments
        .iter()
        .map(|assignment| {
            (
                assignment.cohort.requested_model.as_str(),
                &assignment.cohort.workflow,
            )
        })
        .collect();
    if actual_pairs != expected_pairs {
        blockers.push("the model-by-workflow comparison matrix is incomplete");
    }
    let mut matrix = BTreeMap::<&str, BTreeSet<String>>::new();
    for assignment in &manifest.assignments {
        if !matrix
            .entry(&assignment.input_id)
            .or_default()
            .insert(planned_cohort(assignment)?)
        {
            blockers.push("an input has a duplicate planned cohort");
            break;
        }
    }
    if matrix
        .values()
        .next()
        .is_some_and(|first| matrix.values().any(|cohorts| cohorts != first))
    {
        blockers.push("each input must use the same planned cohort matrix");
    }
    Ok(blockers)
}

/// Produces an integrity seal over the pre-observation plan. The digest is not
/// an identity signature; external archive and reviewer authority remain caller-owned.
pub fn seal(mut manifest: Manifest, now: u64) -> Result<Manifest> {
    validate(&manifest)?;
    let blockers = seal_blockers(&manifest, now)?;
    if !blockers.is_empty() {
        bail!("Pilot plan is not sealable: {}", blockers.join("; "));
    }
    manifest.plan_seal = Some(PlanSeal {
        algorithm: "sha256".into(),
        digest: plan_digest(&manifest)?,
    });
    validate(&manifest)?;
    Ok(manifest)
}

/// The exact pre-observation plan and governance identity that an external
/// owner signs. Signature and trust-store verification belong to adapters.
pub fn authorization_subject(manifest: &Manifest) -> Result<PlanAuthorizationSubject> {
    validate(manifest)?;
    let p = &manifest.protocol;
    let subject = PlanAuthorizationSubject {
        repository: p.project.clone(),
        pilot_id: manifest.id.clone(),
        plan_seal: manifest
            .plan_seal
            .clone()
            .ok_or_else(|| anyhow::anyhow!("Pilot start authorization requires a plan seal"))?,
        owner: p
            .owner
            .clone()
            .ok_or_else(|| anyhow::anyhow!("Pilot start authorization requires an owner"))?,
        reviewer: p
            .reviewer
            .clone()
            .ok_or_else(|| anyhow::anyhow!("Pilot start authorization requires a reviewer"))?,
        sealed_at: p
            .sealed_at
            .ok_or_else(|| anyhow::anyhow!("Pilot start authorization requires sealed_at"))?,
        start_at: p
            .start_at
            .ok_or_else(|| anyhow::anyhow!("Pilot start authorization requires start_at"))?,
        end_at: p
            .end_at
            .ok_or_else(|| anyhow::anyhow!("Pilot start authorization requires end_at"))?,
        task_count: p.task_count,
        assignment_count: manifest.assignments.len(),
    };
    if subject.owner == subject.reviewer {
        bail!("Pilot owner and reviewer must be distinct");
    }
    Ok(subject)
}

pub fn validate(manifest: &Manifest) -> Result<()> {
    validated_assignments(manifest).map(drop)
}

pub(super) struct AssignmentIndex<'a> {
    pub(super) by_id: Assignments<'a>,
    pub(super) by_input: Assignments<'a>,
}

pub(super) fn validated_assignments(manifest: &Manifest) -> Result<AssignmentIndex<'_>> {
    validate_protocol(manifest)?;
    // Digests must be unique across initial, model, execution and attempt evidence.
    let mut artifacts = BTreeSet::new();
    let assigned = validate_assignments(manifest, &mut artifacts)?;
    validate_run_order(manifest, &assigned.by_id)?;
    validate_observations(manifest, &assigned.by_id, &mut artifacts)?;
    if let Some(seal) = &manifest.plan_seal {
        if seal.algorithm != "sha256" || !valid_digest(&seal.digest) {
            bail!("Invalid pilot plan seal");
        }
        if plan_digest(manifest)? != seal.digest {
            bail!("Pilot plan differs from its pre-observation seal");
        }
    }
    Ok(assigned)
}

fn validate_protocol(manifest: &Manifest) -> Result<()> {
    let protocol = &manifest.protocol;
    if !(1..=10).contains(&manifest.schema_version)
        || manifest.assignments.len() > 512
        || manifest.observations.len() > 512
        || protocol.task_count == 0
        || protocol.task_count > 512
        || protocol.days == 0
        || protocol.days > 366
        || !(1..=10).contains(&protocol.max_attempts)
        || !(1..=86400).contains(&protocol.max_seconds)
    {
        bail!("Invalid pilot version, inventory or budget");
    }
    text(&manifest.id)?;
    text(&protocol.project)?;
    text(&protocol.sampling)?;
    for value in [
        &protocol.owner,
        &protocol.reviewer,
        &protocol.archive,
        &protocol.monetary_cap,
    ]
    .into_iter()
    .flatten()
    {
        text(value)?;
    }
    validate_budget(manifest.schema_version, protocol)?;
    validate_task_limits(manifest.schema_version, protocol)?;
    validate_thresholds(manifest.schema_version, protocol)?;
    if [protocol.sealed_at, protocol.start_at, protocol.end_at]
        .into_iter()
        .flatten()
        .any(|v| v == 0)
        || protocol
            .sealed_at
            .zip(protocol.start_at)
            .is_some_and(|(a, b)| a > b)
        || protocol
            .start_at
            .zip(protocol.end_at)
            .is_some_and(|(a, b)| a > b)
    {
        bail!("Invalid protocol chronology");
    }
    Ok(())
}

fn validate_budget(version: u32, protocol: &Protocol) -> Result<()> {
    match (version, &protocol.budget, &protocol.monetary_cap) {
        (1, None, _) => {}
        (2..=9, Some(budget), None) => {
            if budget.currency.len() != 3
                || !budget.currency.bytes().all(|c| c.is_ascii_uppercase())
                || budget.priced_at == 0
                || !(1..=1_000_000_000_000_000).contains(&budget.max_total_micros)
                || !(1..=1_000_000_000_000).contains(&budget.human_hourly_micros)
            {
                bail!("Invalid structured pilot budget");
            }
            text(&budget.source)?;
        }
        (10, None, None) => {}
        _ => bail!(
            "Pilot v1 uses monetary_cap text; v2-v9 require a structured budget; v10 has no monetary budget"
        ),
    }
    Ok(())
}

fn validate_task_limits(version: u32, protocol: &Protocol) -> Result<()> {
    match (version, &protocol.task_mix) {
        (1 | 2, None) => {}
        (3..=10, Some(mix))
            if !mix.is_empty()
                && mix
                    .values()
                    .all(|count| *count > 0 && *count <= protocol.task_count)
                && mix
                    .values()
                    .try_fold(0_usize, |total, count| total.checked_add(*count))
                    == Some(protocol.task_count) => {}
        _ => bail!("Pilot v3+ requires a bounded task mix; v1/v2 cannot declare one"),
    }
    match (version, protocol.no_progress_limit) {
        (1..=5, None) => {}
        (6..=10, Some(limit)) if limit > 0 && limit <= protocol.max_attempts => {}
        _ => bail!(
            "Pilot v6 requires a bounded no-progress limit; older versions cannot declare one"
        ),
    }
    Ok(())
}

fn validate_thresholds(version: u32, protocol: &Protocol) -> Result<()> {
    let thresholds = &protocol.thresholds;
    for value in [
        thresholds.detection_min,
        thresholds.false_positive_max,
        thresholds.repair_min,
        thresholds.completion_min,
        thresholds.review_reduction_min,
        protocol.review_fraction_min,
    ] {
        fraction(value)?;
    }
    for value in [thresholds.full_p95_ratio_max]
        .into_iter()
        .chain(thresholds.cost_ratio_max)
    {
        if !value.is_finite() || value <= 0.0 || value > 1000.0 {
            bail!("Invalid cost/time ratio threshold");
        }
    }
    if (version == 10) != thresholds.cost_ratio_max.is_none() {
        bail!("Pilot v1-v9 require cost_ratio_max; v10 omits it");
    }
    Ok(())
}

pub(super) type Assignments<'a> = BTreeMap<&'a str, &'a Assignment>;

fn validate_assignments<'a>(
    manifest: &'a Manifest,
    artifacts: &mut BTreeSet<&'a str>,
) -> Result<AssignmentIndex<'a>> {
    let mut assigned = Assignments::new();
    let mut inputs = Assignments::new();
    for assignment in &manifest.assignments {
        text(&assignment.id)?;
        text(&assignment.task_id)?;
        text(&assignment.input_id)?;
        if assigned.insert(&assignment.id, assignment).is_some() {
            bail!("Duplicate assignment");
        }
        validate_assignment(assignment, manifest.schema_version, artifacts)?;
        // Replicas must agree on every field used by the sampling audit and ground truth.
        if let Some(first) = inputs.insert(&assignment.input_id, assignment)
            && !same_task(first, assignment)
        {
            bail!("Task identity differs across assigned groups");
        }
    }
    validate_task_mix(&manifest.protocol, &inputs)?;
    validate_sources(manifest, &inputs)?;
    Ok(AssignmentIndex {
        by_id: assigned,
        by_input: inputs,
    })
}

fn same_task(left: &Assignment, right: &Assignment) -> bool {
    left.task_id == right.task_id
        && left.task_kind == right.task_kind
        && left.origin == right.origin
        && left.base == right.base
        && left.initial_snapshot == right.initial_snapshot
        && left.task_digest == right.task_digest
        && left.expected_issues == right.expected_issues
}

fn validate_assignment<'a>(
    assignment: &'a Assignment,
    version: u32,
    artifacts: &mut BTreeSet<&'a str>,
) -> Result<()> {
    if ![40, 64].contains(&assignment.base.len())
        || !assignment
            .base
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        bail!("Expected full Git base");
    }
    for d in [
        &assignment.initial_snapshot,
        &assignment.config_digest,
        &assignment.task_digest,
        &assignment.cohort.harness_digest,
        &assignment.cohort.environment_digest,
        &assignment.cohort.tools_digest,
    ] {
        digest(d)?;
    }
    match (version, &assignment.initial_report) {
        (1..=5, None) => {}
        (6..=10, Some(artifact)) => {
            text(&artifact.path)?;
            digest(&artifact.digest)?;
            if artifact.bytes == 0
                || artifact.bytes > 16 * 1024 * 1024
                || !artifacts.insert(&artifact.digest)
            {
                bail!("Invalid or repeated initial report artifact");
            }
        }
        _ => bail!(
            "Pilot v6 requires one initial report per assignment; older versions cannot declare one"
        ),
    }
    for s in [
        &assignment.cohort.agent_version,
        &assignment.cohort.requested_model,
        &assignment.cohort.reasoning_effort,
        &assignment.cohort.cache,
        &assignment.cohort.permissions,
    ] {
        text(s)?;
    }
    if let Some(model) = &assignment.cohort.actual_model {
        text(model)?;
    }
    if let Some(reason) = &assignment.exclusion {
        text(reason)?;
    }
    names(&assignment.required_checks)?;
    if assignment.required_checks.is_empty() {
        bail!("Expected required check inventory cannot be empty");
    }
    if let Some(issues) = &assignment.expected_issues {
        names(issues)?;
    }

    Ok(())
}

fn validate_task_mix(protocol: &Protocol, inputs: &Assignments<'_>) -> Result<()> {
    let Some(expected_mix) = &protocol.task_mix else {
        return Ok(());
    };
    let mut observed_mix = BTreeMap::<TaskKind, usize>::new();
    let mut task_ids = BTreeSet::new();
    let mut task_digests = BTreeSet::new();
    for assignment in inputs.values() {
        *observed_mix
            .entry(assignment.task_kind.clone())
            .or_default() += 1;
        if !task_ids.insert(assignment.task_id.as_str()) {
            bail!("Distinct pilot inputs cannot reuse a task ID");
        }
        if !task_digests.insert(assignment.task_digest.as_str()) {
            bail!("Distinct pilot inputs cannot reuse a task contract digest");
        }
    }
    if &observed_mix != expected_mix {
        bail!("Pilot task mix differs from the predeclared independent-task strata");
    }
    Ok(())
}

fn validate_sources(manifest: &Manifest, inputs: &Assignments<'_>) -> Result<()> {
    let protocol = &manifest.protocol;
    if manifest.schema_version < 4 {
        if !manifest.sources.is_empty() {
            bail!("Pilot task source records require schema v4");
        }
        return Ok(());
    }
    if manifest.sources.len() != protocol.task_count {
        bail!("Pilot v4 needs one source record per independent task");
    }
    let mut source_inputs = BTreeSet::new();
    let mut source_ids = BTreeSet::new();
    let mut source_paths = BTreeSet::new();
    let mut source_digests = BTreeSet::new();
    let mut total_bytes = 0_u64;
    for source in &manifest.sources {
        text(&source.input_id)?;
        validate_text(&source.source_id, 256).map_err(anyhow::Error::msg)?;
        text(&source.path)?;
        digest(&source.digest)?;
        if source.source_id.chars().any(char::is_whitespace)
            || source.bytes == 0
            || source.bytes > 64 * 1024
            || source.selected_at == 0
            || protocol
                .sealed_at
                .is_none_or(|sealed| source.selected_at > sealed)
        {
            bail!("Invalid pilot task source identity, size or selection time");
        }
        total_bytes = total_bytes
            .checked_add(source.bytes)
            .ok_or_else(|| anyhow::anyhow!("Pilot task source inventory overflows"))?;
        if total_bytes > 8 * 1024 * 1024 {
            bail!("Pilot task source inventory exceeds 8 MiB");
        }
        if !source_inputs.insert(source.input_id.as_str())
            || !source_ids.insert(source.source_id.as_str())
            || !source_paths.insert(source.path.as_str())
            || !source_digests.insert(source.digest.as_str())
        {
            bail!("Pilot independent tasks cannot reuse source identity or artifact");
        }
    }
    if source_inputs != inputs.keys().copied().collect() {
        bail!("Pilot task sources differ from assigned independent inputs");
    }
    Ok(())
}

fn validate_observations<'a>(
    manifest: &'a Manifest,
    assigned: &Assignments<'a>,
    artifacts: &mut BTreeSet<&'a str>,
) -> Result<()> {
    let mut observed = BTreeSet::new();
    let mut start_sequences = BTreeSet::new();
    for observation in &manifest.observations {
        let Some(assignment) = assigned.get(observation.assignment_id.as_str()) else {
            bail!("Unknown or repeated observed assignment");
        };
        if !observed.insert(&observation.assignment_id) {
            bail!("Unknown or repeated observed assignment");
        }
        if observation.observed_at == 0
            || observation.attempts.len() > 10
            || observation.findings.len() > 4096
        {
            bail!("Invalid observation time or inventory");
        }
        match (manifest.schema_version, observation.start_sequence) {
            (1..=4, Some(_)) => bail!("Observed start sequence requires schema v5"),
            (5..=10, Some(sequence))
                if sequence == 0
                    || usize::from(sequence) > manifest.run_order.len()
                    || !start_sequences.insert(sequence) =>
            {
                bail!("Invalid or repeated observed start sequence");
            }
            _ => {}
        }
        let run = ObservedRun {
            version: manifest.schema_version,
            protocol: &manifest.protocol,
            assignment,
            observation,
        };
        if let Some(evidence) = &observation.model_evidence {
            if manifest.schema_version != 7 {
                bail!("Pilot run-level model evidence requires schema v7");
            }
            run.validate_model(evidence, None, artifacts)?;
        }
        if [
            observation.review_active_ms,
            observation.review_comments,
            observation.rework_rounds,
        ]
        .into_iter()
        .flatten()
        .any(|v| v > 1_000_000_000)
        {
            bail!("Human observations exceed bounds");
        }
        run.validate_attempts(artifacts)?;
        for finding in &observation.findings {
            validate_finding(finding)?;
        }
    }
    if manifest.schema_version >= 8
        && manifest.assignments.iter().any(|assignment| {
            !observed.contains(&assignment.id) && assignment.cohort.actual_model.is_some()
        })
    {
        bail!("Unobserved pilot assignments cannot claim an actual model");
    }
    Ok(())
}

struct ObservedRun<'a> {
    version: u32,
    protocol: &'a Protocol,
    assignment: &'a Assignment,
    observation: &'a Observation,
}

impl<'a> ObservedRun<'a> {
    fn validate_attempts(&self, artifacts: &mut BTreeSet<&'a str>) -> Result<()> {
        let attempts = &self.observation.attempts;
        let mut previous_end = None;
        for (index, attempt) in attempts.iter().enumerate() {
            if usize::from(attempt.number) != index + 1
                || !["quick", "full"].contains(&attempt.profile.as_str())
                || attempt.elapsed_ms > 86_400_000
                || attempt
                    .check_elapsed_ms
                    .is_some_and(|ms| ms > attempt.elapsed_ms)
            {
                bail!("Invalid attempt sequence, profile or duration");
            }
            digest(&attempt.snapshot_digest)?;
            if let Some(evidence) = &attempt.model_evidence {
                if self.version < 8 {
                    bail!("Pilot attempt model evidence requires schema v8");
                }
                self.validate_model(evidence, Some(attempt.number), artifacts)?;
            }
            if let Some(evidence) = &attempt.execution_evidence {
                if self.version < 9 {
                    bail!("Pilot attempt execution evidence requires schema v9");
                }
                previous_end =
                    Some(self.validate_execution(attempt, evidence, previous_end, artifacts)?);
            }
            validate_usage_and_report(attempt, artifacts)?;
        }
        if self.version >= 8
            && self.assignment.cohort.actual_model.as_deref() != reported_model(attempts)
        {
            bail!("Pilot actual model must match complete attempt captures");
        }
        Ok(())
    }

    /// V7 binds the actual model once per observation. V8+ binds each attempt
    /// and derives the cohort identity only when all captures agree.
    fn validate_model(
        &self,
        evidence: &'a ModelEvidence,
        attempt: Option<u16>,
        artifacts: &mut BTreeSet<&'a str>,
    ) -> Result<()> {
        let ModelEvidence { artifact, capture } = evidence;
        text(&artifact.path)?;
        digest(&artifact.digest)?;
        if artifact.bytes == 0
            || artifact.bytes > 64 * 1024
            || !artifacts.insert(&artifact.digest)
            || capture.attempt_number != attempt
            || capture.captured_at == 0
            || capture.captured_at > self.observation.observed_at
            || self
                .protocol
                .start_at
                .is_some_and(|start| capture.captured_at < start)
            || self
                .protocol
                .end_at
                .is_some_and(|end| capture.captured_at > end)
        {
            if attempt.is_some() {
                bail!("Invalid pilot attempt model capture artifact, number or time");
            }
            bail!("Invalid pilot model capture artifact or time");
        }
        let cohort = &self.assignment.cohort;
        if capture.assignment_id != self.assignment.id
            || capture.agent_version != cohort.agent_version
            || capture.harness_digest != cohort.harness_digest
            || capture.requested_model != cohort.requested_model
            || capture.reasoning_effort != cohort.reasoning_effort
            || (attempt.is_none() && capture.actual_model != cohort.actual_model)
        {
            if attempt.is_some() {
                bail!("Pilot attempt model capture differs from its sealed assignment");
            }
            bail!("Pilot model capture differs from its sealed assignment");
        }
        for value in [
            &capture.assignment_id,
            &capture.agent_version,
            &capture.requested_model,
            &capture.reasoning_effort,
        ] {
            text(value)?;
        }
        digest(&capture.harness_digest)?;
        match (
            &capture.status,
            &capture.actual_model,
            &capture.unknown_reason,
        ) {
            (ModelIdentityStatus::Reported, Some(model), None) => text(model),
            (ModelIdentityStatus::Unknown, None, Some(reason)) => text(reason),
            _ => bail!("Pilot model identity must be reported or explicitly unknown"),
        }
    }

    fn validate_execution(
        &self,
        attempt: &Attempt,
        evidence: &'a ExecutionEvidence,
        previous_end: Option<u64>,
        artifacts: &mut BTreeSet<&'a str>,
    ) -> Result<u64> {
        let ExecutionEvidence { artifact, capture } = evidence;
        text(&artifact.path)?;
        digest(&artifact.digest)?;
        digest(&capture.harness_digest)?;
        digest(&capture.snapshot_digest)?;
        if let Some(report) = &capture.report_digest {
            digest(report)?;
        }
        let window_start = self.protocol.start_at.and_then(|s| s.checked_mul(1000));
        let window_end = self.protocol.end_at.and_then(last_millisecond);
        let observed_end = last_millisecond(self.observation.observed_at);
        if artifact.bytes == 0
            || artifact.bytes > 64 * 1024
            || !artifacts.insert(&artifact.digest)
            || capture.assignment_id != self.assignment.id
            || capture.attempt_number != attempt.number
            || capture.harness_digest != self.assignment.cohort.harness_digest
            || capture.status != attempt.status
            || capture.snapshot_digest != attempt.snapshot_digest
            || capture.report_digest.as_deref()
                != attempt.report.as_ref().map(|r| r.digest.as_str())
            || capture.started_at_ms == 0
            || capture.ended_at_ms.checked_sub(capture.started_at_ms) != Some(attempt.elapsed_ms)
            || window_start.is_none_or(|start| capture.started_at_ms < start)
            || window_end.is_none_or(|end| capture.ended_at_ms > end)
            || observed_end.is_none_or(|end| capture.ended_at_ms > end)
            || previous_end.is_some_and(|end| capture.started_at_ms < end)
        {
            bail!("Invalid pilot execution capture, duration or chronology");
        }
        text(&capture.assignment_id)?;
        Ok(capture.ended_at_ms)
    }
}

fn last_millisecond(seconds: u64) -> Option<u64> {
    seconds.checked_mul(1000)?.checked_add(999)
}

fn reported_model(attempts: &[Attempt]) -> Option<&str> {
    let mut models = attempts.iter().map(|attempt| {
        let capture = &attempt.model_evidence.as_ref()?.capture;
        capture.actual_model.as_deref()
    });
    let first = models.next()??;
    models.all(|model| model == Some(first)).then_some(first)
}

fn validate_usage_and_report<'a>(
    attempt: &'a Attempt,
    artifacts: &mut BTreeSet<&'a str>,
) -> Result<()> {
    if let Some(report) = &attempt.report {
        text(&report.path)?;
        digest(&report.digest)?;
        if report.bytes > 16 * 1024 * 1024 || !artifacts.insert(&report.digest) {
            bail!("Report references must be bounded and cannot be reused as independent attempts");
        }
    }
    if let Some(usage) = &attempt.usage
        && (usage.input_tokens > 1_000_000_000_000
            || usage.output_tokens > 1_000_000_000_000
            || usage
                .cached_input_tokens
                .is_some_and(|v| v > usage.input_tokens)
            || usage
                .reasoning_output_tokens
                .is_some_and(|v| v > usage.output_tokens)
            || usage
                .cache_write_input_tokens
                .is_some_and(|v| v > 1_000_000_000_000))
    {
        bail!("Invalid token usage observation");
    }
    if let Some(cost) = &attempt.cost {
        text(&cost.currency)?;
        text(&cost.source)?;
        if cost.priced_at == 0
            || [cost.model_micros, cost.infrastructure_micros]
                .into_iter()
                .flatten()
                .any(|v| v > 1_000_000_000_000)
        {
            bail!("Invalid cost observation");
        }
    }
    Ok(())
}

fn validate_finding(finding: &Finding) -> Result<()> {
    text(&finding.diagnostic_id)?;
    text(&finding.check_id)?;
    text(&finding.fingerprint)?;
    digest(&finding.report_digest)?;
    if let Some(issue) = &finding.issue_id {
        text(issue)?;
    }
    if let Some(review) = &finding.review {
        review.actor.validate().map_err(anyhow::Error::msg)?;
        if review.actor.kind != ActorKind::Human
            || review.label == Label::Confirmed && finding.issue_id.is_none()
        {
            bail!("Confirmed findings require human review and canonical issue identity");
        }
    }
    Ok(())
}

fn validate_run_order(manifest: &Manifest, assigned: &Assignments<'_>) -> Result<()> {
    if manifest.schema_version < 5 {
        if !manifest.run_order.is_empty() {
            bail!("Pilot run order requires schema v5");
        }
        return Ok(());
    }
    if manifest.run_order.len() != assigned.len() || manifest.run_order.len() > 512 {
        bail!("Pilot v5 needs one ordered position per assignment");
    }
    let mut seen = BTreeSet::new();
    let mut previous = None;
    let mut pairs = BTreeMap::<(TaskKind, &str, &str), [Option<usize>; 2]>::new();
    for (position, id) in manifest.run_order.iter().enumerate() {
        let assignment = assigned
            .get(id.as_str())
            .ok_or_else(|| anyhow::anyhow!("Pilot run order contains an unknown assignment"))?;
        if !seen.insert(id.as_str()) {
            bail!("Pilot run order repeats an assignment");
        }
        let workflow = match assignment.cohort.workflow {
            Workflow::ExistingTools => 0,
            Workflow::Qualitygate => 1,
        };
        if previous == Some(workflow) {
            bail!("Pilot run order must alternate workflows");
        }
        previous = Some(workflow);
        let slots = pairs
            .entry((
                assignment.task_kind.clone(),
                assignment.cohort.requested_model.as_str(),
                assignment.input_id.as_str(),
            ))
            .or_default();
        if slots[workflow].replace(position).is_some() {
            bail!("Pilot run order repeats a workflow for one input and model");
        }
    }
    let mut strata = BTreeMap::<(TaskKind, &str), [usize; 2]>::new();
    for ((kind, model, _), [existing, qualitygate]) in pairs {
        let (Some(existing), Some(qualitygate)) = (existing, qualitygate) else {
            bail!("Pilot run order lacks a workflow pair for one input and model");
        };
        let first = usize::from(qualitygate < existing);
        strata.entry((kind, model)).or_default()[first] += 1;
    }
    if strata
        .values()
        .any(|counts| counts[0].abs_diff(counts[1]) > 1)
    {
        bail!("Pilot run order is not counterbalanced within task kind and model strata");
    }
    Ok(())
}
