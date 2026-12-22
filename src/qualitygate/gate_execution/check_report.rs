//! Bind replay commands and bounded diagnostics to the exact report persisted for a run.
use crate::{
    adapters::diagnostic_budget,
    application::constraint_coverage,
    check_planning::check_request::CheckOptions,
    config::{ExecutionCatalog, IncrementMode},
    domain::{
        CheckResult, PlanSummary, PolicyEvidence, Recheck, Report, ReportContext, Summary,
        VerificationBoundary, check_scope::CheckScope, evaluate,
    },
    policy_lifecycle::policy_loading::Loaded,
    quality_ledger::evaluation::PendingExpiries,
    snapshot::{Selection, Snapshot},
};
use anyhow::{Context, Result};
use std::path::PathBuf;

/// The unfiltered report and its exact representation written by this run.
/// Consumers can emit the JSON directly or bind feedback to these same bytes.
pub struct PersistedCheck {
    pub report: Report,
    pub json: String,
}

pub(crate) enum Replay {
    ContentDigest(String),
    Command(Vec<String>),
}

pub(crate) struct ReportTarget {
    pub options: CheckOptions,
    pub directory: PathBuf,
    pub evaluator_digest: String,
    pub environment_digest: String,
}

impl ReportTarget {
    /// Keep normalization, clause evaluation, serialization and file I/O on a blocking worker.
    pub(crate) fn persist(
        self,
        snapshot: &Snapshot,
        loaded: Loaded,
        replay: Option<Replay>,
        mut checks: Vec<CheckResult>,
        mut invalid: Vec<String>,
        expiries: PendingExpiries,
    ) -> Result<PersistedCheck> {
        let Self {
            options,
            directory,
            evaluator_digest,
            environment_digest,
        } = self;
        let Loaded {
            catalog,
            evidence: policy,
            plan,
            constraint_bindings,
            ..
        } = loaded;
        let path = directory.join("report.json");
        let run_id = directory
            .file_name()
            .context("Missing run directory name")?
            .to_string_lossy()
            .into_owned();
        let context = replay_context(
            &options,
            snapshot,
            &policy,
            replay,
            path.display().to_string(),
        );
        attach_rechecks(&mut checks, &catalog, &context.recheck.argv);

        // A diagnostic budget or a revoked producer can invalidate clause evidence.
        if !plan.constraints.is_empty() {
            let mut coverage = constraint_coverage::evaluate(
                &plan.constraints,
                &constraint_bindings,
                snapshot,
                &policy,
                &checks,
            )?;
            diagnostic_budget::attach_recheck(&mut coverage, &context.recheck.argv);
            checks.push(coverage);
        }
        invalid.extend(expiries.finish(&plan.suppressions, &mut checks)?);
        let summary = Summary::from_checks(&checks);
        let gate = evaluate(&checks, &plan.required, &invalid);
        let mut report = Report {
            selection: Some(snapshot.scope_evidence.clone()),
            context: Some(context),
            verification: VerificationBoundary::for_check(
                &gate,
                &checks,
                &options.profile,
                snapshot.path_filter.is_some(),
            ),
            schema_version: 1,
            run_id,
            scope: if snapshot.path_filter.is_some() {
                "path"
            } else if plan.task_id.is_some() {
                "task"
            } else {
                options.snapshot_options.scope.as_str()
            }
            .into(),
            profile: options.profile,
            evaluator_digest,
            environment_digest,
            snapshot: snapshot.identity.clone(),
            policy,
            plan: PlanSummary {
                task_id: plan.task_id,
                execution_order: plan.order,
                required_checks: plan.required,
                pending_delivery_checks: plan.pending_delivery,
                acceptance: plan.acceptance,
                acceptance_descriptions: plan.acceptance_descriptions,
            },
            gate,
            checks,
            summary,
        };
        if !plan.agent_obligations.is_empty() {
            report.verification.known_limits.push("Agent obligations require a current agent-contract projection and consuming-host evidence; this code check does not establish instruction delivery or behavioral compliance.".into());
        }
        let project_reports = plan.commands.iter().any(|check| {
            check
                .reports
                .iter()
                .any(|spec| spec.mode == IncrementMode::Project)
        });
        report
            .verification
            .record_selection(&snapshot.scope_evidence, project_reports);

        // The CLI can emit these same bytes without serializing the report twice.
        let json = serde_json::to_string_pretty(&report)?;
        std::fs::write(&path, json.as_bytes())
            .with_context(|| format!("Cannot persist check report at {}", path.display()))?;
        Ok(PersistedCheck { report, json })
    }
}

fn attach_rechecks(checks: &mut [CheckResult], catalog: &ExecutionCatalog, argv: &[String]) {
    for result in checks {
        let graph = catalog
            .entries
            .get(&result.id)
            .and_then(|entry| entry.builtin.as_ref())
            .is_some_and(|builtin| builtin.implementation == "dependency-graph");
        if graph {
            diagnostic_budget::attach_atomic_recheck(result, argv);
        } else {
            diagnostic_budget::attach_recheck(result, argv);
        }
    }
}

fn replay_context(
    options: &CheckOptions,
    snapshot: &Snapshot,
    policy: &PolicyEvidence,
    replay: Option<Replay>,
    report_path: String,
) -> ReportContext {
    let (expected_content_digest, command) = match replay {
        Some(Replay::ContentDigest(digest)) => (Some(digest), None),
        Some(Replay::Command(argv)) => (None, Some(argv)),
        None => (None, None),
    };
    let policy_commit = if policy.trust == "signed_active_policy" {
        Some(policy.source.as_str())
    } else {
        policy.resolved_commit.as_deref()
    };
    let replay_check = |options: &CheckOptions| {
        recheck(
            options,
            &snapshot.identity.base,
            policy_commit,
            expected_content_digest.as_deref(),
        )
    };
    let recheck = command.unwrap_or_else(|| replay_check(options));

    let mut delivery_options = options.clone();
    delivery_options.snapshot_options.scope = CheckScope::Delivery;
    delivery_options.profile = "full".into();
    delivery_options.snapshot_options.path_filter = None;
    if let Selection::Path { base, .. } = &options.selection {
        delivery_options.selection = Selection::Worktree { base: base.clone() };
    }
    let delivery_recheck = replay_check(&delivery_options);

    ReportContext {
        report_path,
        recheck: Recheck { argv: recheck },
        delivery_recheck: Recheck {
            argv: delivery_recheck,
        },
    }
}

pub(crate) fn recheck(
    options: &CheckOptions,
    base: &str,
    policy_commit: Option<&str>,
    expected_content_digest: Option<&str>,
) -> Vec<String> {
    // Repository-wide core evaluations cannot be replayed by the delivery-only CLI.
    // Protected callers may supply their own replay command to check_prepared.
    if options.snapshot_options.scope == CheckScope::Repository {
        return Vec::new();
    }
    let mut argv = vec![
        "qualitygate".into(),
        "--root".into(),
        options.root.display().to_string(),
        "check".into(),
    ];
    match &options.selection {
        Selection::Worktree { .. } => {
            argv.extend(["--worktree".into(), "--base".into(), base.into()])
        }
        Selection::Staged => argv.push("--staged".into()),
        Selection::Diff { head, .. } => argv.extend(["--diff".into(), format!("{base}..{head}")]),
        Selection::Path { path, .. } => {
            argv.extend(["--path".into(), path.clone(), "--base".into(), base.into()])
        }
        Selection::MergeRequest { url, api_base } => {
            argv.extend(["--mr".into(), url.clone()]);
            if let Some(base) = api_base {
                argv.extend(["--mr-api-base".into(), base.clone()]);
            }
        }
    }
    argv.extend([
        "--expect-base".into(),
        base.into(),
        "--snapshot-max-mib".into(),
        (options.snapshot_options.max_bytes / (1024 * 1024)).to_string(),
        "--snapshot-max-file-mib".into(),
        options
            .snapshot_options
            .max_file_bytes
            .div_ceil(1024 * 1024)
            .to_string(),
        "--snapshot-jobs".into(),
        options.snapshot_options.jobs.to_string(),
        "--snapshot-timeout-secs".into(),
        options.snapshot_options.timeout.as_secs().to_string(),
        "--config".into(),
        options.config.clone(),
        "--profile".into(),
        options.profile.clone(),
        "--format".into(),
        "json".into(),
    ]);
    if let Some(expected) = expected_content_digest {
        argv.extend(["--expect-content-digest".into(), expected.into()]);
    }
    if let Some(path) = &options.snapshot_options.path_filter {
        argv.extend(["--path".into(), path.clone()]);
    }
    if let Some(task) = &options.task {
        argv.extend(["--task".into(), task.clone()]);
    }
    if let Some(reference) = policy_commit.or(options.policy_ref.as_deref()) {
        argv.extend(["--policy-ref".into(), reference.into()]);
    }
    if let Some(path) = &options.trust_store {
        argv.extend(["--trust-store".into(), path.display().to_string()]);
    }
    if let Some(path) = &options.evidence_dir {
        argv.extend(["--evidence-dir".into(), path.display().to_string()]);
    }
    argv
}
