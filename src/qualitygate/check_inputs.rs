//! Load bounded policy inputs before acquiring repository content.
use crate::check_planning::{check_request::CheckOptions, snapshot_inputs};
use crate::snapshot_scope::exclusions;
use crate::{config, domain::PolicyInputError, snapshot};
use anyhow::{Context, Result, ensure};

/// Init's advisory metadata view uses the same resolved source protection as check.
pub async fn initialization_preflight(
    root: &std::path::Path,
    config: &config::Config,
    configuration: &str,
) -> Result<crate::domain::snapshot_budget::Preflight> {
    let mut inputs = std::collections::BTreeMap::new();
    if let Some(directory) = config::catalog::project_rules_directory(config) {
        inputs = snapshot::capture_with_options(
            root,
            &snapshot::Selection::Worktree {
                base: "HEAD".into(),
            },
            &snapshot::CaptureOptions {
                include: Some(vec![format!("{}/**", globset::escape(directory))]),
                ..Default::default()
            },
        )
        .await?
        .files;
    }
    let config = config.clone();
    let configuration = configuration.to_owned();
    let options = tokio::task::spawn_blocking(move || -> Result<_> {
        let catalog = config::catalog::Catalog::load(
            &config,
            inputs
                .iter()
                .map(|(path, file)| (path.as_str(), file.bytes.as_slice())),
        )?;
        let config = catalog.resolve(&config)?;
        Ok(snapshot::CaptureOptions {
            protected_paths: snapshot_inputs::resolved(&config, &catalog, &configuration, None),
            exclude: config.exclude,
            unstructured_documents: config.unstructured_documents,
            ..Default::default()
        })
    })
    .await??;
    snapshot::preflight::inspect_options(root, &options).await
}

pub(crate) async fn prepare(
    options: &mut CheckOptions,
    active: Option<&config::policy_active::Active>,
) -> Result<(Option<crate::domain::MergeRequest>, config::Config)> {
    let mut comparison = None;
    let mut bootstrap = options.snapshot_options.clone();
    let mut include = vec![globset::escape(&options.config)];
    include.extend(options.task.as_deref().map(globset::escape));
    bootstrap.include = Some(include);
    bootstrap.exclude.clear();
    // Read the selected task in the same bounded bootstrap as the policy.
    // Its tool inputs can themselves have default-excluded suffixes.
    let (config, contract) = if let Some(active) = active {
        let contract = if let Some(path) = &options.task {
            let selected = active.retained_task(path)?;
            let root = options.root.clone();
            Some(
                tokio::task::spawn_blocking(move || config::parse_task(&selected.read(&root)?))
                    .await??,
            )
        } else {
            None
        };
        (active.config.clone(), contract)
    } else {
        let files = if let Some(reference) = &options.policy_ref {
            snapshot::read_commit_with_options(&options.root, reference, &bootstrap).await?
        } else {
            let captured =
                snapshot::capture_with_options(&options.root, &options.selection, &bootstrap)
                    .await?;
            comparison = captured.identity.merge_request;
            captured.files
        };
        let configuration = options.config.clone();
        let task = options.task.clone();
        tokio::task::spawn_blocking(move || -> Result<_> {
            let file = files.get(&configuration).ok_or(
                PolicyInputError::SnapshotConfigurationMissing {
                    path: configuration,
                },
            )?;
            let config = config::parse(&file.bytes)?;
            let contract = task
                .as_ref()
                .map(|path| {
                    let file = files.get(path).with_context(|| {
                        format!("Task contract missing from selected policy snapshot: {path}")
                    })?;
                    config::parse_task(&file.bytes)
                })
                .transpose()?;
            Ok((config, contract))
        })
        .await??
    };
    let matcher = exclusions::matcher(&config.exclude)?;
    ensure!(
        !matcher.is_match(&options.config),
        "exclude matches the selected configuration"
    );
    if let Some(task) = &options.task {
        ensure!(
            !matcher.is_match(task),
            "exclude matches the task contract: {task}"
        );
    }
    // Resolve custom rule sources before applying default resource exclusions.
    // These bounded inputs cannot be filtered by suffix during bootstrap.
    let catalog = if let Some(active) = active {
        let frozen = active.frozen.clone();
        let configuration = config.clone();
        tokio::task::spawn_blocking(move || {
            frozen.resolve(&configuration).map(|(_, catalog)| catalog)
        })
        .await??
    } else {
        let mut inputs = std::collections::BTreeMap::new();
        if let Some(directory) = config::catalog::project_rules_directory(&config) {
            bootstrap.include = Some(vec![format!("{}/**", globset::escape(directory))]);
            inputs = if let Some(reference) = &options.policy_ref {
                snapshot::read_commit_with_options(&options.root, reference, &bootstrap).await?
            } else {
                snapshot::capture_resolved(
                    &options.root,
                    &options.selection,
                    &bootstrap,
                    comparison.clone(),
                )
                .await?
                .files
            };
        }
        let configuration = config.clone();
        tokio::task::spawn_blocking(move || {
            config::catalog::Catalog::load(
                &configuration,
                inputs
                    .iter()
                    .map(|(path, file)| (path.as_str(), file.bytes.as_slice())),
            )
        })
        .await??
    };
    let configuration = active
        .map_or(&options.config, |active| &active.version.config_path)
        .clone();
    let task = options.task.clone();
    let (config, protected_paths) = tokio::task::spawn_blocking(move || {
        let config = catalog.resolve(&config)?;
        let protected = snapshot_inputs::resolved_with_task(
            &config,
            &catalog,
            &configuration,
            task.as_deref(),
            contract.as_ref(),
        );
        Ok::<_, anyhow::Error>((config, protected))
    })
    .await??;
    options.snapshot_options.protected_paths = protected_paths;
    options.snapshot_options.unstructured_documents = config.unstructured_documents.clone();
    options.snapshot_options.exclude = config.exclude.clone();
    options.snapshot_options.include = None;
    Ok((comparison, config))
}
