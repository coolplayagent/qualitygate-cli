//! Gate execution entry points.

#[cfg(test)]
#[path = "fact_workflow_tests.rs"]
mod fact_workflow_tests;

pub use super::check_report::PersistedCheck;
pub(crate) use super::check_report::Replay;
#[cfg(test)]
pub(crate) use super::check_report::recheck;
use super::{
    check_report::ReportTarget,
    plan_execution::{Execution, Schedule},
    rule_dispatch,
};
use crate::{
    application::{external, git_trailers, manual, policy, policy_active},
    check_inputs,
    check_planning::check_request::CheckOptions,
    config::Plan,
    domain::{ExecutionStatus, Report, SnapshotIdentity},
    external_acceptance::provenance_preparation as provenance,
    rule_engine::evaluation_facts::{ArchitectureFacts, LocalGraphPolicy},
    snapshot::{self, Snapshot},
};
use anyhow::Result;
use std::sync::Arc;

/// Persist the requested SARIF projection next to this run's retained report.
pub async fn persist_sarif(path: &std::path::Path, content: &str) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let mut file = tokio::fs::File::create_new(path).await?;
    file.write_all(content.as_bytes()).await?;
    file.flush().await?;
    Ok(())
}

pub async fn check(options: CheckOptions) -> Result<Report> {
    check_with_expected_base(options, None).await
}

/// Replays may require selectors with an implicit base to retain its identity.
pub async fn check_with_expected_base(
    options: CheckOptions,
    expected_base: Option<&str>,
) -> Result<Report> {
    check_with_expected_content(options, expected_base, None).await
}

/// Require a previously selected candidate while retaining the check's own
/// scope, policy selection and final source revalidation.
pub async fn check_with_expected_content(
    options: CheckOptions,
    expected_base: Option<&str>,
    expected_content_digest: Option<&str>,
) -> Result<Report> {
    Ok(
        check_persisted(options, expected_base, expected_content_digest)
            .await?
            .report,
    )
}

pub async fn check_persisted(
    options: CheckOptions,
    expected_base: Option<&str>,
    expected_content_digest: Option<&str>,
) -> Result<PersistedCheck> {
    Ok(
        check_and_snapshot(options, expected_base, expected_content_digest)
            .await?
            .0,
    )
}

pub(crate) async fn check_and_snapshot(
    mut options: CheckOptions,
    expected_base: Option<&str>,
    expected_content_digest: Option<&str>,
) -> Result<(PersistedCheck, Arc<Snapshot>)> {
    if let Some(expected) = expected_content_digest {
        anyhow::ensure!(
            crate::domain::digest::is_sha256(expected),
            "--expect-content-digest requires sha256: followed by 64 lowercase hexadecimal digits"
        );
    }
    let active = policy_active::load(options.root.clone()).await?;
    // Hashing this executable and reading repository inputs are independent.
    // Await both before executing any checks, retaining input error precedence.
    let capture = async {
        let (comparison, _) =
            check_inputs::prepare(&mut options, active.as_ref().map(|active| &active.active))
                .await?;
        let snapshot = snapshot::capture_resolved(
            &options.root,
            &options.selection,
            &options.snapshot_options,
            comparison,
        )
        .await?;
        Ok::<_, anyhow::Error>(Arc::new(snapshot))
    };
    let (snapshot, evaluator) = tokio::join!(capture, evaluator_digest());
    let snapshot = snapshot?;
    if expected_base.is_some_and(|expected| expected != snapshot.identity.base) {
        anyhow::bail!(
            "Snapshot base differs from the expected base; select a new comparison explicitly"
        );
    }
    if let Some(expected) = expected_content_digest {
        anyhow::ensure!(
            expected == snapshot.identity.content_digest,
            "Snapshot content digest differs: expected {expected}, captured {}",
            snapshot.identity.content_digest
        );
    }
    let evaluator = evaluator?;
    let mut invalid = Vec::new();
    let (loaded, active) = if let Some(active) = active {
        if active.active.evaluator_digest() != evaluator {
            anyhow::bail!("Active policy requires revalidation with this evaluator executable");
        }
        let (snapshot, options) = (Arc::clone(&snapshot), options.clone());
        let (loaded, errors, active) = tokio::task::spawn_blocking(move || {
            let mut errors = Vec::new();
            Ok::<_, anyhow::Error>((
                policy_active::prepare(&active.active, &snapshot, &options, &mut errors)?,
                errors,
                active,
            ))
        })
        .await??;
        invalid.extend(errors);
        (loaded, Some(active))
    } else {
        (policy::load(&snapshot, &options, &mut invalid).await?, None)
    };
    // Keep the execution future off the snapshot and CLI dispatch stacks.
    let checked = Box::pin(run_prepared(
        options,
        Arc::clone(&snapshot),
        loaded,
        invalid,
        true,
        active,
        expected_content_digest.map(|digest| Replay::ContentDigest(digest.to_owned())),
    ))
    .await?;
    Ok((checked, snapshot))
}

pub(crate) async fn evaluator_digest() -> Result<String> {
    static IDENTITY: tokio::sync::OnceCell<String> = tokio::sync::OnceCell::const_new();
    Ok(IDENTITY
        .get_or_try_init(|| async {
            Ok::<_, anyhow::Error>(crate::runner::identity::evaluator().await?.digest)
        })
        .await?
        .clone())
}

pub(crate) async fn check_prepared(
    options: CheckOptions,
    snapshot: Arc<Snapshot>,
    loaded: policy::Loaded,
    invalid: Vec<String>,
    revalidate_source: bool,
    active: Option<policy_active::Authenticated>,
    replay: Option<Replay>,
) -> Result<Report> {
    Ok(run_prepared(
        options,
        snapshot,
        loaded,
        invalid,
        revalidate_source,
        active,
        replay,
    )
    .await?
    .report)
}

async fn run_prepared(
    options: CheckOptions,
    snapshot: Arc<Snapshot>,
    mut loaded: policy::Loaded,
    mut invalid: Vec<String>,
    revalidate_source: bool,
    active: Option<policy_active::Authenticated>,
    replay: Option<Replay>,
) -> Result<PersistedCheck> {
    let evaluator_digest = evaluator_digest().await?;
    let environment_digest = crate::env::environment_digest()?;
    let git_facts = git_trailers::load(
        &loaded.plan,
        &loaded.catalog,
        &snapshot,
        &options.snapshot_options,
    )
    .await;
    let external = load_external(&options, &loaded.plan, &mut invalid).await?;
    let output = options.output_dir.clone();
    let directory =
        tokio::task::spawn_blocking(move || crate::paths::run_directory(output.as_deref()))
            .await??;

    let mut facts = rule_dispatch::Context::new(Arc::clone(&snapshot));
    facts.architecture = loaded.architecture.take().map(|model| {
        Arc::new(ArchitectureFacts {
            model,
            local_config: (loaded.evidence.trust == "local_candidate").then(|| LocalGraphPolicy {
                path: options.config.clone(),
                digest: loaded.evidence.config_digest.clone(),
                profile: options.profile.clone(),
            }),
        })
    });
    let mut execution = Schedule {
        options: &options,
        snapshot: &snapshot,
        loaded: &loaded,
        directory: &directory,
        external: external.as_ref(),
        git_facts: git_facts.as_ref(),
        policy_valid: invalid.is_empty(),
    }
    .run(facts)
    .await?;

    if let Some((_, guard)) = &execution.workspace
        && let Err(error) = guard.verify_all().await
    {
        invalid.push(format!("Execution inputs are invalid: {error:#}"));
    }
    if let Some(inputs) = external {
        revalidate_external(inputs, &loaded, &snapshot, &mut execution, &mut invalid).await;
    }
    if revalidate_source {
        revalidate_snapshot(&options, &snapshot.identity, &mut invalid).await;
    }
    if crate::env::environment_digest()? != environment_digest {
        invalid.push("Process environment changed during evaluation".into());
    }
    if let Some(active) = active
        && let Err(error) = policy_active::revalidate(options.root.clone(), active).await
    {
        invalid.push(format!("Active policy authorization is invalid: {error:#}"));
    }
    super::fact_revalidation::finalize(
        &loaded.plan,
        &execution.facts,
        execution
            .workspace
            .as_ref()
            .map(|(workspace, _)| workspace.path()),
        &mut execution.checks,
        !invalid.is_empty(),
    )
    .await;

    let target = ReportTarget {
        options,
        directory,
        evaluator_digest,
        environment_digest,
    };
    tokio::task::spawn_blocking(move || {
        target.persist(
            &snapshot,
            loaded,
            replay,
            execution.checks,
            invalid,
            execution.expiries,
        )
    })
    .await?
}

async fn load_external(
    options: &CheckOptions,
    plan: &Plan,
    invalid: &mut Vec<String>,
) -> Result<Option<Arc<external::Inputs>>> {
    Ok(match (&options.trust_store, &options.evidence_dir) {
        (Some(store), Some(directory)) => {
            let (root, store, directory, requests) = (
                options.root.clone(),
                store.clone(),
                directory.clone(),
                external::requests(plan),
            );
            match tokio::task::spawn_blocking(move || {
                external::load(&root, &store, &directory, &requests)
            })
            .await?
            {
                Ok(inputs) => Some(Arc::new(inputs)),
                Err(error) => {
                    invalid.push(format!("External acceptance inputs are invalid: {error:#}"));
                    None
                }
            }
        }
        (None, None) => None,
        _ => {
            invalid.push("External acceptance requires both trust_store and evidence_dir".into());
            None
        }
    })
}

async fn revalidate_external(
    inputs: Arc<external::Inputs>,
    loaded: &policy::Loaded,
    snapshot: &Snapshot,
    execution: &mut Execution,
    invalid: &mut Vec<String>,
) {
    let verified = manual::revalidate(
        Arc::clone(&inputs),
        &loaded.plan,
        snapshot,
        &loaded.evidence,
        &mut execution.checks,
    )
    .await
    .and_then(|()| provenance::revalidate(&inputs, &execution.proofs, &mut execution.checks));
    let Err(error) = verified else {
        return;
    };
    invalid.push(format!(
        "External acceptance evidence is invalid: {error:#}"
    ));
    for result in &mut execution.checks {
        let mut affected = false;
        for name in ["manual_acceptance", "external_provenance"] {
            if let Some(evidence) = result.metadata.get_mut(name) {
                evidence["valid_at_completion"] = serde_json::json!(false);
                affected = true;
            }
        }
        if affected {
            result.block(
                ExecutionStatus::Blocked,
                format!(
                    "External acceptance evidence changed or could not be revalidated: {error:#}"
                ),
            );
        }
    }
}

async fn revalidate_snapshot(
    options: &CheckOptions,
    expected: &SnapshotIdentity,
    invalid: &mut Vec<String>,
) {
    match snapshot::capture_with_options(
        &options.root,
        &options.selection,
        &options.snapshot_options,
    )
    .await
    {
        Ok(current) if !same_snapshot(&current.identity, expected) => {
            invalid.push("Source snapshot changed during checks; recheck the final state".into())
        }
        Ok(_) => {}
        Err(error) => invalid.push(format!("Cannot revalidate the source snapshot: {error:#}")),
    }
}

fn same_snapshot(current: &SnapshotIdentity, expected: &SnapshotIdentity) -> bool {
    current.verification_digest == expected.verification_digest
        && current.content_digest == expected.content_digest
        && current.base == expected.base
        && current.head == expected.head
        && match (&current.merge_request, &expected.merge_request) {
            (Some(current), Some(previous)) => current.same_comparison(previous),
            (None, None) => true,
            _ => false,
        }
}
