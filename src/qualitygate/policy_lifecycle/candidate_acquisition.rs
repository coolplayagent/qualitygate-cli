//! Pin the immutable parent before resolving and archiving its policy-owned inputs.

use crate::config::MAX_CONFIG_BYTES;
use crate::{
    config::policy_candidates::{self, Proposal},
    snapshot,
};
use anyhow::Result;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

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
    let (mut files, paths) = tokio::try_join!(
        read_paths(
            &root,
            &commit,
            vec![globset::escape(&config_path)],
            MAX_CONFIG_BYTES
        ),
        snapshot::preflight::commit_paths(&root, &commit),
    )?;
    let file = files.remove(&config_path).ok_or_else(|| {
        crate::domain::PolicyInputError::SnapshotConfigurationMissing {
            path: config_path.clone(),
        }
    })?;
    let (config, file) = tokio::task::spawn_blocking(move || -> Result<_> {
        Ok((crate::config::parse(&file.bytes)?, file))
    })
    .await??;
    files.insert(config_path.clone(), file);
    let definitions =
        policy_candidates::project_definitions(&config, paths.iter().map(String::as_str))?
            .into_iter()
            .filter(|path| !files.contains_key(*path))
            .map(globset::escape)
            .collect();
    files.extend(read_paths(&root, &commit, definitions, MAX_CONFIG_BYTES).await?);
    let (package, mut files) = tokio::task::spawn_blocking(move || -> Result<_> {
        // Implicit project discovery historically observes the default resource exclusions.
        // Declared sources are mandatory and are added independently of this inventory.
        let mut protected = config.verification_assets.clone();
        if let Some(directory) = &config.custom_rules {
            protected.push(format!("{}/**", globset::escape(directory)));
        }
        let eligible = snapshot::CaptureOptions {
            protected_paths: protected,
            ..Default::default()
        }
        .selector()?;
        let package = policy_candidates::PackageInputs::resolve(
            &config_path,
            config,
            files
                .iter()
                .map(|(path, file)| (path.as_str(), file.bytes.as_slice())),
            paths
                .iter()
                .map(String::as_str)
                .filter(|path| eligible(path)),
        )?;
        Ok((package, files))
    })
    .await??;
    let remaining = package
        .paths()
        .iter()
        .filter(|path| !files.contains_key(*path))
        .map(|path| globset::escape(path))
        .collect();
    files.extend(
        read_paths(
            &root,
            &commit,
            remaining,
            policy_candidates::MAX_PACKAGE_BYTES,
        )
        .await?,
    );
    tokio::task::spawn_blocking(move || {
        let inputs = files
            .iter()
            .map(|(path, file)| (path.as_str(), (file.bytes.as_slice(), file.executable)))
            .collect();
        package.create(&root, &commit, &inputs, proposal)
    })
    .await?
}

async fn read_paths(
    root: &Path,
    commit: &str,
    patterns: Vec<String>,
    max_bytes: usize,
) -> Result<BTreeMap<String, snapshot::File>> {
    if patterns.is_empty() {
        return Ok(Default::default());
    }
    let options = snapshot::CaptureOptions {
        include: Some(patterns),
        max_bytes,
        ..Default::default()
    };
    snapshot::read_commit_with_options(root, commit, &options).await
}
