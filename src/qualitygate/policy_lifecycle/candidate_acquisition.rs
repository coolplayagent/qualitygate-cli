//! Pin the immutable parent before resolving and archiving its policy-owned inputs.

use crate::{
    config::policy_candidates::{self, Proposal},
    snapshot,
};
use anyhow::Result;
use std::path::PathBuf;

pub async fn create(
    root: PathBuf,
    config_path: String,
    reference: String,
    proposal: Proposal,
) -> Result<serde_json::Value> {
    if reference.starts_with("sha256:") {
        return tokio::task::spawn_blocking(move || {
            policy_candidates::create_from_version(&root, &reference, proposal)
        })
        .await?;
    }
    let commit = snapshot::resolve_commit(&root, &reference).await?;
    let bootstrap = snapshot::CaptureOptions {
        include: Some(vec![globset::escape(&config_path)]),
        ..Default::default()
    };
    let mut configuration = snapshot::read_commit_with_options(&root, &commit, &bootstrap).await?;
    let file = configuration.remove(&config_path).ok_or_else(|| {
        crate::domain::PolicyInputError::SnapshotConfigurationMissing {
            path: config_path.clone(),
        }
    })?;
    let config = tokio::task::spawn_blocking(move || crate::config::parse(&file.bytes)).await??;
    let acquisition = snapshot::CaptureOptions {
        protected_paths: crate::check_planning::snapshot_inputs::protected_paths(
            &config,
            &config_path,
            None,
        ),
        ..Default::default()
    };
    let files = snapshot::read_commit_with_options(&root, &commit, &acquisition).await?;
    tokio::task::spawn_blocking(move || {
        policy_candidates::create_from_snapshot(
            &root,
            &config_path,
            &commit,
            files
                .iter()
                .map(|(name, file)| (name.as_str(), file.bytes.as_slice(), file.executable)),
            proposal,
        )
    })
    .await?
}
