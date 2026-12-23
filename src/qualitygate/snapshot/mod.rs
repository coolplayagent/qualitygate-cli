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
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

/// Both hashes cover whole ordered trees. Once the readers have joined, a
/// spare reader slot can hash the base concurrently with a large target.
fn tree_digests(
    base: &BTreeMap<String, File>,
    target: &BTreeMap<String, File>,
    changes: &BTreeMap<String, Change>,
    acquisition: &limits::Acquisition,
) -> Result<(String, String)> {
    let deadline = Some(acquisition.deadline);
    if changes.is_empty() {
        // Change mapping already compared every path, mode and byte.
        let digest = content_digest_until(target, deadline)?;
        return Ok((digest.clone(), digest));
    }
    let large = |tree: &BTreeMap<String, File>| {
        tree.values().map(|file| file.bytes.len()).sum::<usize>() >= 4 * 1024 * 1024
    };
    if acquisition.options.jobs == 1 || !large(base) || !large(target) {
        return Ok((
            content_digest_until(base, deadline)?,
            content_digest_until(target, deadline)?,
        ));
    }
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .name("qualitygate-base-digest".into())
            .spawn_scoped(scope, || content_digest_until(base, deadline))?;
        let target = content_digest_until(target, deadline);
        let base = worker
            .join()
            .map_err(|_| anyhow::anyhow!("Snapshot digest worker panicked"))?;
        Ok((base?, target?))
    })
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
    tokio::time::timeout(options.timeout, async {
        let source = resolve_source(root, selection, &acquisition, comparison).await?;
        capture_inner(source, selection, &acquisition).await
    })
    .await
    .context("Snapshot acquisition timed out")?
}

struct Source {
    root: PathBuf,
    mode: &'static str,
    base: String,
    target: String,
    path_filter: Option<String>,
    merge_request: Option<crate::domain::MergeRequest>,
}

#[derive(Debug, Clone, Copy)]
enum Side {
    Base,
    Target,
}

/// The same bounded readers serve both acquisition and final verification.
/// A verifier consumes each body on the reading worker and retains only the
/// path and its comparison result for the final inventory check.
trait ReadFile: Clone + Send + 'static {
    type Output: Send + 'static;

    fn receive(
        &self,
        side: Side,
        path: &str,
        executable: bool,
        bytes: Cow<'_, [u8]>,
    ) -> Self::Output;
}

#[derive(Clone)]
struct Capture;

impl ReadFile for Capture {
    type Output = File;

    fn receive(&self, _: Side, _: &str, executable: bool, bytes: Cow<'_, [u8]>) -> File {
        File {
            bytes: bytes.into_owned(),
            executable,
        }
    }
}

#[derive(Clone)]
struct Compare(Arc<Snapshot>);

impl ReadFile for Compare {
    type Output = bool;

    fn receive(&self, side: Side, path: &str, executable: bool, bytes: Cow<'_, [u8]>) -> bool {
        let expected = match side {
            Side::Base => &self.0.base_files,
            Side::Target => &self.0.files,
        };
        expected.get(path).is_some_and(|original| {
            original.executable == executable && original.bytes == bytes.as_ref()
        })
    }
}

impl Source {
    async fn read_trees<R: ReadFile>(
        &self,
        selection: &Selection,
        acquisition: &limits::Acquisition,
        reader: R,
    ) -> Result<[BTreeMap<String, R::Output>; 2]> {
        let root = &self.root;
        match selection {
            Selection::Diff { .. } | Selection::MergeRequest { .. } => {
                git::read_pair(root, &self.base, Some(&self.target), acquisition, reader).await
            }
            Selection::Staged => git::read_pair(root, &self.base, None, acquisition, reader).await,
            _ => {
                let (base, files) = tokio::try_join!(
                    git::read_tree(root, &self.base, acquisition, reader.clone()),
                    worktree::read(root, acquisition, reader)
                )?;
                Ok([base, files])
            }
        }
    }
}

/// Compare freshly selected inputs with the immutable snapshot that was
/// captured for this run. The caller must supply the original capture.
pub async fn source_unchanged(
    root: &Path,
    selection: &Selection,
    options: &CaptureOptions,
    expected: Arc<Snapshot>,
) -> Result<bool> {
    let acquisition = limits::Acquisition::new(options)?;
    tokio::time::timeout(options.timeout, async {
        let source = resolve_source(root, selection, &acquisition, None).await?;
        let ([base, files], commits) = tokio::try_join!(
            source.read_trees(selection, &acquisition, Compare(Arc::clone(&expected))),
            messages::capture(&source.root, &source.base, &source.target)
        )?;
        tokio::task::spawn_blocking(move || {
            let deadline = Some(acquisition.deadline);
            changes::check_deadline(deadline)?;
            let options = &acquisition.options;
            let scope = &expected.scope_evidence;
            let identity = &expected.identity;
            // Equal path inventories, modes and bytes on *both* sides imply
            // the same deterministic line mapping and both framed digests.
            let unchanged = source.base == identity.base
                && source.target == identity.head
                && source.mode == identity.mode
                && source.path_filter == expected.path_filter
                && match (&source.merge_request, &identity.merge_request) {
                    (Some(current), Some(previous)) => current.same_comparison(previous),
                    (None, None) => true,
                    _ => false,
                }
                && commits == expected.commits
                && options.scope == scope.mode
                && options.exclude == scope.exclude
                && options.unstructured_documents == scope.resource_exclusions.policy
                && options.protected_paths == scope.resource_exclusions.protected_paths
                && acquisition.excluded_paths()? == scope.excluded_paths
                && base.len() == expected.base_files.len()
                && files.len() == expected.files.len()
                && base.values().chain(files.values()).all(|&same| same);
            changes::check_deadline(deadline)?;
            Ok(unchanged)
        })
        .await?
    })
    .await
    .context("Snapshot acquisition timed out")?
}

async fn resolve_source(
    root: &Path,
    selection: &Selection,
    acquisition: &limits::Acquisition,
    comparison: Option<crate::domain::MergeRequest>,
) -> Result<Source> {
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
    Ok(Source {
        root,
        mode,
        base,
        target,
        path_filter,
        merge_request,
    })
}

async fn capture_inner(
    source: Source,
    selection: &Selection,
    acquisition: &limits::Acquisition,
) -> Result<Snapshot> {
    let ([base_files, files], commits) = tokio::try_join!(
        source.read_trees(selection, acquisition, Capture),
        messages::capture(&source.root, &source.base, &source.target)
    )?;
    let Source {
        root,
        mode,
        base,
        target,
        path_filter,
        merge_request,
    } = source;
    // Diffing and hashing scale with snapshot contents and must not occupy an async worker.
    let deadline = Some(acquisition.deadline);
    let acquisition = acquisition.clone();
    tokio::task::spawn_blocking(move || {
        let options = &acquisition.options;
        let mut resource_exclusions = options.exclusion_evidence();
        let excluded_paths = acquisition.excluded_paths()?;
        if !excluded_paths.is_empty() {
            let classify = options.exclusion_classifier()?;
            for path in &excluded_paths {
                changes::check_deadline(deadline)?;
                if let Some(reason) = classify(path) {
                    resource_exclusions.record(path, reason, MAX_FILES);
                }
            }
        }
        let changes = changes::compare_until(&base_files, &files, deadline)?;
        let (base_context, context_digest) =
            tree_digests(&base_files, &files, &changes, &acquisition)?;
        let scope_evidence = crate::domain::check_scope::ScopeEvidence {
            mode: options.scope,
            exclude: options.exclude.clone(),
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
                base_context: &base_context,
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
