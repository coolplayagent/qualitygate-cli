//! Immutable Git inputs and independently mapped change ranges.

mod changes;
pub mod delivery;
mod git;
pub mod history;
#[cfg(target_os = "linux")]
mod input_events;
mod input_guard;
mod io_workers;
mod limits;
mod merge_request;
mod messages;
pub mod preflight;
mod scope_index;
pub mod selected_preflight;
pub mod test_overlay;
mod worktree;
pub use changes::{Change, compare as compare_files};
pub use git::{read_commit, read_commit_with_options, resolve_commit, run_git};
pub use input_guard::{CommandBoundary, InputGuard};
pub use limits::CaptureOptions;
pub use scope_index::ScopeIndex;

pub use crate::domain::SnapshotIdentity as Identity;
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const MAX_FILE_BYTES: usize = crate::domain::snapshot_budget::DEFAULT_FILE_BYTES;
pub const MAX_SNAPSHOT_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_FILES: usize = 100_000;

#[derive(Debug, Clone)]
pub enum Selection {
    Worktree {
        base: String,
    },
    Staged,
    Diff {
        base: String,
        head: String,
    },
    Path {
        path: String,
        base: String,
    },
    MergeRequest {
        url: String,
        api_base: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct File {
    pub bytes: Vec<u8>,
    pub executable: bool,
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub scope_evidence: crate::domain::check_scope::ScopeEvidence,
    pub root: PathBuf,
    pub identity: Identity,
    pub files: BTreeMap<String, File>,
    pub base_files: BTreeMap<String, File>,
    pub changes: BTreeMap<String, Change>,
    pub path_filter: Option<String>,
    pub commits: Vec<(String, String)>,
}

/// Derives execution inputs from the captured base without copying current files.
/// Preserve the parent's scope binding, but clear target change/history context.
/// Copying and hashing stay off the asynchronous orchestration thread.
pub async fn baseline(snapshot: std::sync::Arc<Snapshot>) -> Result<Snapshot> {
    tokio::task::spawn_blocking(move || {
        let mut identity = snapshot.identity.clone();
        identity.head = identity.base.clone();
        identity.mode = "baseline".into();
        identity.merge_request = None;
        bind_derived(&mut identity, content_digest(&snapshot.base_files));
        Snapshot {
            scope_evidence: snapshot.scope_evidence.clone(),
            root: snapshot.root.clone(),
            identity,
            files: snapshot.base_files.clone(),
            base_files: snapshot.base_files.clone(),
            changes: BTreeMap::new(),
            path_filter: snapshot.path_filter.clone(),
            commits: Vec::new(),
        }
    })
    .await
    .map_err(Into::into)
}

pub fn digest(bytes: &[u8]) -> String {
    crate::domain::digest::sha256(bytes)
}

/// Includes path, executable bit and length framing, not only concatenated bytes.
pub fn content_digest(files: &BTreeMap<String, File>) -> String {
    content_digest_until(files, None).expect("hashing without a deadline cannot time out")
}

/// Derived execution inputs retain their parent's scope binding as well as bytes.
pub fn bind_derived(identity: &mut Identity, context_digest: String) {
    if let Some(parent) = &identity.verification_digest {
        identity.verification_digest = Some(digest(&serde_json::to_vec(&serde_json::json!({
            "parent":parent,"mode":identity.mode,"base":identity.base,"head":identity.head,"context":context_digest
        })).expect("serializable derived identity")));
    }
    identity.content_digest = context_digest;
}

fn content_digest_until(
    files: &BTreeMap<String, File>,
    deadline: Option<std::time::Instant>,
) -> Result<String> {
    changes::check_deadline(deadline)?;
    let mut hash = Sha256::new();
    for (path, file) in files {
        changes::check_deadline(deadline)?;
        hash.update((path.len() as u64).to_le_bytes());
        hash.update(path.as_bytes());
        hash.update([u8::from(file.executable)]);
        hash.update((file.bytes.len() as u64).to_le_bytes());
        hash.update(&file.bytes);
    }
    changes::check_deadline(deadline)?;
    Ok(format!("sha256:{:x}", hash.finalize()))
}

/// Preserve the exact field order of the original JSON object, including
/// builds that unify serde_json's preserve_order feature (e.g. Bazel).
#[derive(serde::Serialize)]
struct Verification<'a> {
    context: &'a str,
    base_context: &'a str,
    scope: &'a crate::domain::check_scope::ScopeEvidence,
    path_filter: Option<&'a str>,
    changes: &'a BTreeMap<String, Change>,
}

/// Default serde_json maps sort keys recursively. Stream the expensive line
/// sets by reference while using the same ordering for nested scope fields.
#[derive(serde::Serialize)]
struct SortedVerification<'a> {
    base_context: &'a str,
    #[serde(serialize_with = "serialize_changes")]
    changes: &'a BTreeMap<String, Change>,
    context: &'a str,
    path_filter: Option<&'a str>,
    scope: serde_json::Value,
}

fn serialize_changes<S: serde::Serializer>(
    changes: &BTreeMap<String, Change>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    #[derive(serde::Serialize)]
    struct Ordered<'a> {
        added_lines: &'a std::collections::BTreeSet<usize>,
        kind: &'a str,
        old_path: &'a Option<String>,
        removed_lines: &'a std::collections::BTreeSet<usize>,
    }
    serializer.collect_map(changes.iter().map(|(name, change)| {
        let Change {
            kind,
            old_path,
            added_lines,
            removed_lines,
        } = change;
        (
            name,
            Ordered {
                added_lines,
                kind,
                old_path,
                removed_lines,
            },
        )
    }))
}

impl Verification<'_> {
    fn digest(&self, deadline: Option<std::time::Instant>) -> Result<String> {
        use std::io::{BufWriter, Write};
        changes::check_deadline(deadline)?;
        let mut hash = Sha256::new();
        {
            let mut writer = BufWriter::with_capacity(64 * 1024, &mut hash);
            let order = serde_json::Map::from_iter([
                ("context".to_owned(), serde_json::Value::Null),
                ("base_context".to_owned(), serde_json::Value::Null),
            ]);
            if order.keys().next().is_some_and(|key| key == "context") {
                serde_json::to_writer(&mut writer, self)?;
            } else {
                serde_json::to_writer(
                    &mut writer,
                    &SortedVerification {
                        base_context: self.base_context,
                        changes: self.changes,
                        context: self.context,
                        path_filter: self.path_filter,
                        scope: serde_json::to_value(self.scope)?,
                    },
                )?;
            }
            writer.flush()?;
        }
        changes::check_deadline(deadline)?;
        Ok(format!("sha256:{:x}", hash.finalize()))
    }
}

pub async fn capture(root: &Path, selection: &Selection) -> Result<Snapshot> {
    capture_with_options(root, selection, &CaptureOptions::default()).await
}

pub async fn capture_with_options(
    root: &Path,
    selection: &Selection,
    options: &CaptureOptions,
) -> Result<Snapshot> {
    capture_resolved(root, selection, options, None).await
}

pub async fn capture_resolved(
    root: &Path,
    selection: &Selection,
    options: &CaptureOptions,
    comparison: Option<crate::domain::MergeRequest>,
) -> Result<Snapshot> {
    let acquisition = limits::Acquisition::new(options)?;
    tokio::time::timeout(
        options.timeout,
        capture_inner(root, selection, &acquisition, comparison),
    )
    .await
    .context("Snapshot acquisition timed out")?
}

async fn capture_inner(
    root: &Path,
    selection: &Selection,
    acquisition: &limits::Acquisition,
    comparison: Option<crate::domain::MergeRequest>,
) -> Result<Snapshot> {
    let root = git::repository_root(root).await?;
    let mut revisions = git::Revisions::new(&root);
    revisions.resolve("HEAD").await?;
    let merge_request = if let Selection::MergeRequest { url, api_base } = selection {
        Some(match comparison {
            Some(comparison) => comparison,
            None => merge_request::resolve(&root, url, api_base.as_deref()).await?,
        })
    } else {
        None
    };
    let (mode, base, target, path_filter) = match selection {
        Selection::Worktree { base } => ("worktree", base.as_str(), "HEAD", None),
        Selection::Staged => ("staged", "HEAD", "HEAD", None),
        Selection::Diff { base, head } => ("diff", base.as_str(), head.as_str(), None),
        Selection::Path { path, base } => (
            "path",
            base.as_str(),
            "HEAD",
            Some(crate::paths::relative(Path::new(path))?),
        ),
        Selection::MergeRequest { .. } => {
            let comparison = merge_request.as_ref().expect("resolved MR selection");
            (
                "mr",
                comparison.merge_base.as_str(),
                comparison.source_head.as_str(),
                None,
            )
        }
    };
    let base = revisions.resolve(base).await?;
    let target = revisions.resolve(target).await?;
    let path_filter = acquisition
        .options
        .path_filter
        .as_ref()
        .map(|path| crate::paths::relative(Path::new(path)))
        .transpose()?
        .or(path_filter);
    let read_target = async {
        match selection {
            Selection::Diff { .. } | Selection::MergeRequest { .. } => {
                git::resolved_tree(&root, &target, acquisition).await
            }
            Selection::Staged => git::read_index(&root, acquisition).await,
            _ => worktree::read(&root, acquisition).await,
        }
    };
    let (base_files, files, commits) = tokio::try_join!(
        git::resolved_tree(&root, &base, acquisition),
        read_target,
        messages::capture(&root, &base, &target)
    )?;
    let scope = acquisition.options.scope;
    let exclude = acquisition.options.exclude.clone();
    let mut resource_exclusions = acquisition.options.exclusion_evidence();
    let classify = acquisition.options.exclusion_classifier()?;
    // Diffing and hashing scale with snapshot contents and must not occupy an async worker.
    let deadline = Some(acquisition.deadline);
    let acquisition = acquisition.clone();
    tokio::task::spawn_blocking(move || {
        let excluded_paths = acquisition.excluded_paths()?;
        for path in &excluded_paths {
            if let Some(reason) = classify(path) {
                resource_exclusions.record(path, reason, MAX_FILES);
            }
        }
        let changes = changes::compare_until(&base_files, &files, deadline)?;
        let context_digest = content_digest_until(&files, deadline)?;
        let scope_evidence = crate::domain::check_scope::ScopeEvidence {
            mode: scope,
            exclude,
            excluded_paths,
            resource_exclusions,
            changed_files: changes.keys().cloned().collect(),
            changed_lines: changes
                .values()
                .map(|change| change.added_lines.len())
                .sum(),
            execution_context_digest: context_digest.clone(),
            empty_delivery: changes.is_empty(),
        };
        let verification_digest = Some(
            Verification {
                context: &context_digest,
                base_context: &content_digest_until(&base_files, deadline)?,
                scope: &scope_evidence,
                path_filter: path_filter.as_deref(),
                changes: &changes,
            }
            .digest(deadline)?,
        );
        Ok(Snapshot {
            scope_evidence,
            root,
            identity: Identity {
                mode: mode.into(),
                base,
                head: target,
                content_digest: context_digest,
                verification_digest,
                merge_request,
            },
            files,
            base_files,
            changes,
            path_filter,
            commits,
        })
    })
    .await?
}

/// Owns the disposable directory while exposing its physical execution path.
pub struct Materialized {
    _directory: tempfile::TempDir,
    root: PathBuf,
}

impl Materialized {
    fn new(directory: tempfile::TempDir) -> Result<Self> {
        let root = dunce::canonicalize(directory.path())?;
        Ok(Self {
            _directory: directory,
            root,
        })
    }

    pub fn path(&self) -> &Path {
        &self.root
    }
}

/// Materializes checked bytes without exposing the user's working tree to tools.
pub async fn materialize(snapshot: &Snapshot) -> Result<Materialized> {
    let files = snapshot.files.clone();
    tokio::task::spawn_blocking(move || materialize_files(&files)).await?
}

/// Concurrent evaluators share immutable bytes instead of cloning the entire source tree.
pub async fn materialize_shared(snapshot: std::sync::Arc<Snapshot>) -> Result<Materialized> {
    tokio::task::spawn_blocking(move || materialize_files(&snapshot.files)).await?
}

fn materialize_files(files: &BTreeMap<String, File>) -> Result<Materialized> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let timeout = "Snapshot materialization exceeded its 30-second budget";
    if files.len() > MAX_FILES {
        anyhow::bail!("Snapshot I/O exceeds the file-count limit");
    }
    let mut builder = tempfile::Builder::new();
    builder.prefix("qualitygate-snapshot-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let directory = Materialized::new(builder.tempdir()?)?;
    let mut parents = std::collections::BTreeSet::new();
    for name in files.keys() {
        if std::time::Instant::now() >= deadline {
            anyhow::bail!("{timeout}");
        }
        crate::paths::relative(Path::new(name))?;
        parents.insert(Path::new(name).parent().context("File has no parent")?);
    }
    for parent in parents {
        if std::time::Instant::now() >= deadline {
            anyhow::bail!("{timeout}");
        }
        std::fs::create_dir_all(crate::paths::confined(directory.path(), parent)?)?;
    }
    io_workers::map(files, deadline, timeout, |name, file| {
        use std::io::Write;
        // Names and parents were confined above. This fresh workspace remains
        // private until all writers join; no command can create symlink parents.
        // Exclusive creation also rejects leaf symlinks and native path aliases.
        let path = directory.path().join(name);
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?
            .write_all(&file.bytes)?;
        #[cfg(unix)]
        if file.executable {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    })?;
    Ok(directory)
}

impl Snapshot {
    /// Build once for loops over complete inventories or many diagnostics.
    /// The borrow prevents the public snapshot from changing while indexed.
    pub fn scope_index(&self) -> ScopeIndex<'_> {
        ScopeIndex::new(self)
    }

    pub fn delivery(&self) -> bool {
        self.scope_evidence.mode == crate::domain::check_scope::CheckScope::Delivery
    }

    pub fn selects_diagnostic(
        &self,
        file: Option<&str>,
        range: Option<&crate::domain::Range>,
    ) -> bool {
        let Some(file) = file else {
            return true;
        };
        if !self.includes(file) {
            return false;
        }
        if !self.delivery() {
            return true;
        }
        let Some(change) = self.changes.get(file).or_else(|| {
            self.changes
                .values()
                .find(|c| c.old_path.as_deref() == Some(file))
        }) else {
            return false;
        };
        range.is_none_or(|range| {
            change
                .added_lines
                .range(range.start_line..=range.end_line)
                .next()
                .is_some()
        })
    }

    pub fn includes(&self, file: &str) -> bool {
        if self.delivery()
            && !self.changes.contains_key(file)
            && !self
                .changes
                .values()
                .any(|change| change.old_path.as_deref() == Some(file))
        {
            return false;
        }
        self.feedback_includes(file)
    }

    pub fn feedback_includes(&self, file: &str) -> bool {
        self.path_filter.as_ref().is_none_or(|filter| {
            file == filter
                || file
                    .strip_prefix(filter)
                    .is_some_and(|tail| tail.starts_with('/'))
        })
    }
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod tests;
