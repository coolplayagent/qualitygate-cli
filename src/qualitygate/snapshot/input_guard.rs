//! Protect execution inputs and detect changes, including restored writes.

use super::{File, content_digest};
use crate::paths::InputPath;
use anyhow::{Context, Result, bail};
use std::{
    collections::BTreeMap,
    io::Read,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

#[derive(Debug, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    readonly: bool,
    #[cfg(unix)]
    unix: (u64, u64, i64, i64),
    #[cfg(windows)]
    file_id: file_id::FileId,
}

impl Stamp {
    fn from(metadata: &std::fs::Metadata, _path: &Path) -> Result<Self> {
        Ok(Self {
            modified: metadata.modified().ok(),
            created: metadata.created().ok(),
            readonly: metadata.permissions().readonly(),
            #[cfg(windows)]
            file_id: file_id::get_file_id(_path)
                .context("Cannot establish Windows input file identity")?,
            #[cfg(unix)]
            unix: {
                use std::os::unix::fs::MetadataExt;
                (
                    metadata.dev(),
                    metadata.ino(),
                    metadata.ctime(),
                    metadata.ctime_nsec(),
                )
            },
        })
    }
}

struct GuardedInput {
    path: InputPath,
    stamp: Stamp,
}

const TIMEOUT: &str = "Input validation exceeded its 30-second work budget";

struct Inputs {
    jobs: usize,
    files: ExpectedFiles,
    // Parallel to the immutable BTreeMap in files. Only path syntax and
    // original identity are retained. Each verification opens fresh handles.
    guarded: Vec<GuardedInput>,
    state: Mutex<Validation>,
    #[cfg(windows)]
    _read_handles: Vec<std::fs::File>,
}

struct Validation {
    invalid: Option<String>,
    completed: Option<Instant>,
    #[cfg(target_os = "linux")]
    events: Option<super::input_events::Observation>,
}

const HANDOFF: Duration = Duration::from_millis(50);

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Boundary {
    External,
    Adjacent(Instant),
    Final,
}

impl Boundary {
    fn at_worker(self, last: Option<Instant>, now: Instant) -> Self {
        match self {
            Self::Adjacent(checked)
                if last != Some(checked) || now.duration_since(checked) >= HANDOFF =>
            {
                Self::External
            }
            boundary => boundary,
        }
    }
}

enum ExpectedFiles {
    Owned(BTreeMap<String, File>),
    Snapshot(Arc<super::Snapshot>),
}
impl ExpectedFiles {
    fn files(&self) -> &BTreeMap<String, File> {
        match self {
            Self::Owned(files) => files,
            Self::Snapshot(snapshot) => &snapshot.files,
        }
    }

    fn digest(&self) -> String {
        match self {
            Self::Owned(files) => content_digest(files),
            Self::Snapshot(snapshot) => snapshot.identity.content_digest.clone(),
        }
    }
}

pub struct InputGuard {
    inputs: Arc<Inputs>,
    pub digest: String,
}

/// Single-use evidence of the immediately preceding command's post-check.
/// It cannot outlive the workspace's input state or certify a different one.
pub struct CommandBoundary {
    inputs: std::sync::Weak<Inputs>,
    checked: Instant,
}

impl InputGuard {
    pub async fn new(root: &Path, files: BTreeMap<String, File>) -> Result<Self> {
        Self::create(root, ExpectedFiles::Owned(files), false).await
    }

    pub async fn for_snapshot(root: &Path, snapshot: Arc<super::Snapshot>) -> Result<Self> {
        Self::create(root, ExpectedFiles::Snapshot(snapshot), false).await
    }

    pub async fn materialize(
        snapshot: Arc<super::Snapshot>,
    ) -> Result<(super::Materialized, Self)> {
        let workspace = super::materialize_shared(Arc::clone(&snapshot)).await?;
        let guard = Self::create(workspace.path(), ExpectedFiles::Snapshot(snapshot), true).await?;
        Ok((workspace, guard))
    }

    async fn create(root: &Path, files: ExpectedFiles, _private: bool) -> Result<Self> {
        let root = root.to_owned();
        tokio::task::spawn_blocking(move || {
            let deadline = Instant::now() + Duration::from_secs(30);
            let digest = files.digest();
            #[cfg(windows)]
            let read_handles = protect_windows_inputs(&root, files.files(), deadline)?;
            #[cfg(target_os = "linux")]
            let setup = if _private {
                super::input_events::Setup::begin(
                    &root,
                    files.files(),
                    deadline.min(Instant::now() + Duration::from_secs(5)),
                )
            } else {
                None
            };
            let guarded =
                super::io_workers::map(files.files(), deadline, TIMEOUT, |name, expected| {
                    let path = InputPath::new(&root, name)?;
                    let stamp = inspect(name, expected, &path)?;
                    Ok(GuardedInput { path, stamp })
                })?;
            let state = Validation {
                invalid: None,
                completed: None,
                #[cfg(target_os = "linux")]
                events: setup.and_then(|pending| pending.finish(deadline)),
            };
            anyhow::ensure!(Instant::now() < deadline, "{TIMEOUT}");
            Ok(Self {
                inputs: Arc::new(Inputs {
                    jobs: std::thread::available_parallelism().map_or(1, |jobs| jobs.get().min(4)),
                    files,
                    guarded,
                    state: Mutex::new(state),
                    #[cfg(windows)]
                    _read_handles: read_handles,
                }),
                digest,
            })
        })
        .await?
    }

    /// The first failure is permanent for this materialization. A later command
    /// cannot restore bytes to turn earlier invalid evidence into a valid result.
    pub async fn verify(&self) -> Result<()> {
        self.check(Boundary::External).await.map(|_| ())
    }

    pub async fn after_command(&self) -> Result<CommandBoundary> {
        let checked = self.check(Boundary::External).await?;
        Ok(CommandBoundary {
            inputs: Arc::downgrade(&self.inputs),
            checked,
        })
    }

    /// An intervening operation must discard this token. A delayed handoff
    /// uses the ordinary boundary even when observation remains healthy.
    pub async fn before_command(&self, previous: Option<CommandBoundary>) -> Result<()> {
        let boundary = previous
            .filter(|proof| proof.inputs.ptr_eq(&Arc::downgrade(&self.inputs)))
            .map_or(Boundary::External, |proof| {
                Boundary::Adjacent(proof.checked)
            });
        self.check(boundary).await.map(|_| ())
    }

    pub async fn verify_all(&self) -> Result<()> {
        self.check(Boundary::Final).await.map(|_| ())
    }

    async fn check(&self, boundary: Boundary) -> Result<Instant> {
        let inputs = Arc::clone(&self.inputs);
        tokio::task::spawn_blocking(move || {
            let mut state = inputs
                .state
                .lock()
                .map_err(|_| anyhow::anyhow!("Input validation state unavailable"))?;
            if let Some(reason) = state.invalid.as_ref() {
                bail!("{reason}");
            }
            // Account for both executor queues and time waiting for this lock.
            let boundary = boundary.at_worker(state.completed.take(), Instant::now());
            let check = inputs.verify_until(
                &mut state,
                boundary,
                Instant::now() + Duration::from_secs(30),
            );
            if let Err(error) = &check {
                state.invalid = Some(format!("{error:#}"));
            }
            check?;
            let completed = Instant::now();
            state.completed = Some(completed);
            Ok(completed)
        })
        .await?
    }
}

impl Inputs {
    fn verify_until(
        &self,
        _state: &mut Validation,
        _boundary: Boundary,
        deadline: Instant,
    ) -> Result<()> {
        #[cfg(target_os = "linux")]
        if let Some(mut events) = _state.events.take()
            && !matches!(_boundary, Boundary::Final)
            && events.drain(deadline, matches!(_boundary, Boundary::Adjacent(_)))
        {
            // The preceding command's post-check has just verified the
            // active bytes. Only a synchronous transition may share it.
            if matches!(_boundary, Boundary::External) {
                self.inspect_all(deadline, Some(&events.opened))?;
            }
            if events.drain(deadline, true)
                && !matches!(_boundary, Boundary::Adjacent(time) if time.elapsed() >= HANDOFF)
            {
                _state.events = Some(events);
                return Ok(());
            }
        }
        self.inspect_all(deadline, None)
    }

    fn inspect_all(&self, deadline: Instant, opened: Option<&[bool]>) -> Result<()> {
        super::io_workers::map_indexed(
            self.files.files(),
            deadline,
            TIMEOUT,
            self.jobs,
            |index| opened.is_none_or(|seen| seen[index]),
            |index, name, expected| {
                let original = &self.guarded[index];
                if inspect_mode(name, expected, &original.path, opened.is_some())? != original.stamp
                {
                    bail!(
                        "Checked input changed during execution, even if its bytes were restored: {name}"
                    );
                }
                Ok(())
            },
        )?;
        Ok(())
    }
}

#[cfg(windows)]
fn protect_windows_inputs(
    root: &Path,
    files: &BTreeMap<String, File>,
    deadline: Instant,
) -> Result<Vec<std::fs::File>> {
    use std::os::windows::fs::OpenOptionsExt;

    // FILE_SHARE_READ permits readers while denying data writers and deletion
    // until these handles close. Windows modification times can be restored,
    // and the stable Metadata API does not expose its change timestamp.
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    super::io_workers::map(
        files,
        deadline,
        "Windows input protection exceeded its 30-second work budget",
        |name, _| {
            let path = crate::paths::confined(root, Path::new(name))?;
            if !std::fs::metadata(&path)?.is_file() {
                bail!("Checked input is not a regular file: {name}");
            }
            let file = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(&path)
                .with_context(|| format!("Cannot protect Windows checked input: {name}"))?;
            if !file.metadata()?.is_file() {
                bail!("Checked input is not a regular file: {name}");
            }
            Ok(file)
        },
    )
}

fn inspect(name: &str, expected: &File, path: &InputPath) -> Result<Stamp> {
    inspect_mode(name, expected, path, false)
}

fn inspect_mode(name: &str, expected: &File, path: &InputPath, observed: bool) -> Result<Stamp> {
    let (file, metadata) = path
        .open()
        .with_context(|| format!("Checked input removed or replaced during execution: {name}"))?;
    if metadata.len() != expected.bytes.len() as u64 {
        bail!("Checked input modified during execution: {name}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if (metadata.permissions().mode() & 0o111 != 0) != expected.executable {
            bail!("Checked input executable mode changed during execution: {name}");
        }
    }
    let before = Stamp::from(&metadata, path.path())?;
    let limit = expected.bytes.len() + 1;
    let mut bytes = Vec::with_capacity(limit);
    // With the mutation watch covering this handle, the size is also
    // checked after reading. Direct opens retain the bounded EOF probe.
    let read_limit = if observed {
        expected.bytes.len()
    } else {
        limit
    };
    (&file).take(read_limit as u64).read_to_end(&mut bytes)?;
    if bytes != expected.bytes {
        bail!("Checked input modified during execution: {name}");
    }
    let current = if observed {
        file.metadata()?
    } else {
        std::fs::symlink_metadata(path.path())?
    };
    if !current.is_file()
        || current.len() != metadata.len()
        || before != Stamp::from(&current, path.path())?
    {
        bail!("Checked input changed while being validated: {name}");
    }
    Ok(before)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn fixture() -> (tempfile::TempDir, InputGuard) {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("source.txt"), "initial\n").unwrap();
        let guard = InputGuard::new(
            root.path(),
            BTreeMap::from([(
                "source.txt".into(),
                File {
                    bytes: b"initial\n".to_vec(),
                    executable: false,
                },
            )]),
        )
        .await
        .unwrap();
        (root, guard)
    }

    #[cfg(target_os = "linux")]
    async fn private_fixture() -> (super::super::Materialized, InputGuard) {
        let files: BTreeMap<_, _> = (0..1024)
            .map(|i| {
                (
                    format!("src/lib/item-{i:04}"),
                    File {
                        bytes: b"visible\n".to_vec(),
                        executable: false,
                    },
                )
            })
            .collect();
        let workspace = super::super::materialize_files(&files).unwrap();
        let guard = InputGuard::create(workspace.path(), ExpectedFiles::Owned(files), true)
            .await
            .unwrap();
        (workspace, guard)
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn private_workspace_guards_retain_accesses_and_verify_every_input_at_completion() {
        use std::os::unix::fs::PermissionsExt;
        let (workspace, guard) = private_fixture().await;
        let root = workspace.path();
        assert_eq!(
            std::fs::metadata(root).unwrap().permissions().mode() & 0o077,
            0
        );
        let observed = guard.inputs.state.lock().unwrap().events.is_some();
        guard.before_command(None).await.unwrap();
        std::fs::write(root.join("report.txt"), "new output\n").unwrap();
        std::fs::read(root.join("src/lib/item-0007")).unwrap();
        let boundary = guard.after_command().await.unwrap();
        guard.before_command(Some(boundary)).await.unwrap();
        for _ in 0..2 {
            guard.verify().await.unwrap();
            if observed {
                let state = guard.inputs.state.lock().unwrap();
                let seen = &state.events.as_ref().unwrap().opened;
                assert!(seen[7]);
                assert_eq!(seen.iter().filter(|&&yes| yes).count(), 1);
            }
        }
        guard.verify_all().await.unwrap();
        assert!(guard.inputs.state.lock().unwrap().events.is_none());
        let cold = root.join("src/lib/item-1000");
        std::fs::write(&cold, b"changed\n").unwrap();
        assert!(guard.verify_all().await.is_err());
        std::fs::write(cold, b"visible\n").unwrap();
        assert!(guard.verify().await.is_err());
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn adjacent_commands_reject_replacements_and_writes_through_external_aliases() {
        use std::os::unix::fs::symlink;
        for action in ["alias", "same bytes", "symlink", "mode"] {
            let (workspace, guard) = private_fixture().await;
            let root = workspace.path();
            let input = root.join("src/lib/item-0021");
            let proof = guard.after_command().await.unwrap();
            match action {
                "alias" => {
                    let outside = tempfile::tempdir_in(root.parent().unwrap()).unwrap();
                    let alias = outside.path().join("other");
                    std::fs::hard_link(&input, &alias).unwrap();
                    std::fs::write(&alias, b"changed\n").unwrap();
                    std::fs::write(&alias, b"visible\n").unwrap();
                }
                "same bytes" => {
                    std::fs::rename(&input, root.join("prior")).unwrap();
                    std::fs::write(&input, b"visible\n").unwrap();
                }
                "symlink" => {
                    std::fs::rename(root.join("src"), root.join("moved")).unwrap();
                    symlink("moved", root.join("src")).unwrap();
                }
                "mode" => {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&input, std::fs::Permissions::from_mode(0o755))
                        .unwrap();
                }
                _ => unreachable!(),
            }
            let err = guard.before_command(Some(proof)).await.unwrap_err();
            assert!(format!("{err:#}").contains("item-"), "{action}: {err:#}");
            assert!(guard.verify_all().await.is_err());
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn an_access_during_handoff_discards_observation_and_future_verification_is_direct() {
        let (workspace, guard) = private_fixture().await;
        let proof = guard.after_command().await.unwrap();
        let path = workspace.path().join("src/lib/item-0000");
        std::fs::read(&path).unwrap();
        {
            let mut state = guard.inputs.state.lock().unwrap();
            guard
                .inputs
                .verify_until(
                    &mut state,
                    Boundary::Adjacent(proof.checked),
                    Instant::now() + Duration::from_secs(5),
                )
                .unwrap();
        }
        assert!(guard.inputs.state.lock().unwrap().events.is_none());
        std::fs::remove_file(&path).unwrap();
        assert!(guard.before_command(Some(proof)).await.is_err());
        assert!(guard.after_command().await.is_err());
    }

    #[test]
    fn handoff_age_includes_worker_wait_and_intervening_checks_cancel_reuse() {
        let last = Instant::now();
        let next = last + Duration::from_millis(1);
        let proof = Boundary::Adjacent(last);
        assert_eq!(proof.at_worker(Some(last), next), proof);
        assert_eq!(proof.at_worker(Some(next), next), Boundary::External);
        assert_eq!(proof.at_worker(None, next), Boundary::External);
        assert_eq!(
            proof.at_worker(Some(last), last + HANDOFF),
            Boundary::External
        );
    }

    #[tokio::test]
    async fn invalid_or_expired_handoffs_never_skip_input_verification() {
        let (_first, original) = fixture().await;
        let (root, second) = fixture().await;
        let mut stale = second.after_command().await.unwrap();
        stale.checked -= Duration::from_secs(1);
        second.before_command(Some(stale)).await.unwrap();
        let other = original.after_command().await.unwrap();
        let path = root.path().join("source.txt");
        let saved = std::fs::metadata(&path).unwrap().permissions();
        let mut permissions = saved.clone();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions).unwrap();
        assert!(second.before_command(Some(other)).await.is_err());
        std::fs::set_permissions(&path, saved).unwrap();
        assert!(
            second
                .inputs
                .verify_until(
                    &mut second.inputs.state.lock().unwrap(),
                    Boundary::Final,
                    Instant::now()
                )
                .is_err()
        );
    }

    #[tokio::test]
    async fn data_writes_are_prevented_or_permanently_invalidate_inputs() {
        let (root, guard) = fixture().await;
        guard.verify().await.unwrap();
        let path = root.path().join("source.txt");
        let write = std::fs::write(&path, "changed\n");
        #[cfg(windows)]
        {
            assert_sharing_violation(write);
            assert_eq!(std::fs::read(&path).unwrap(), b"initial\n");
            guard.verify().await.unwrap();
        }
        #[cfg(not(windows))]
        {
            write.unwrap();
            assert!(
                guard
                    .verify()
                    .await
                    .unwrap_err()
                    .to_string()
                    .contains("modified")
            );
            std::fs::write(&path, "initial\n").unwrap();
            assert!(guard.verify().await.is_err());
        }
    }

    #[tokio::test]
    async fn attribute_changes_remain_invalid_after_restoration() {
        let (root, guard) = fixture().await;
        let path = root.path().join("source.txt");
        let permissions = std::fs::metadata(&path).unwrap().permissions();
        let mut changed = permissions.clone();
        changed.set_readonly(true);
        std::fs::set_permissions(&path, changed).unwrap();
        let invalid = guard.verify().await;
        std::fs::set_permissions(&path, permissions).unwrap();
        assert!(invalid.is_err());
        assert!(guard.verify().await.is_err());
    }

    #[tokio::test]
    async fn replaced_or_deleted_inputs_cannot_reuse_the_original_evidence() {
        let (root, guard) = fixture().await;
        let path = root.path().join("source.txt");
        #[cfg(windows)]
        {
            assert_sharing_violation(std::fs::remove_file(&path));
            assert_sharing_violation(std::fs::rename(&path, root.path().join("replaced.txt")));
            guard.verify().await.unwrap();
            drop(guard);
            std::fs::remove_file(&path).unwrap();
        }
        #[cfg(not(windows))]
        {
            std::fs::remove_file(&path).unwrap();
            std::fs::write(&path, "initial\n").unwrap();
            assert!(
                guard
                    .verify()
                    .await
                    .unwrap_err()
                    .to_string()
                    .contains("changed during execution")
            );
            let (root, guard) = fixture().await;
            std::fs::remove_file(root.path().join("source.txt")).unwrap();
            assert!(guard.verify().await.is_err());
        }
    }

    #[test]
    fn preserving_contents_and_modification_time_does_not_preserve_file_identity() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("source.txt");
        std::fs::write(&path, "initial\n").unwrap();
        let metadata = std::fs::metadata(&path).unwrap();
        let original = Stamp::from(&metadata, &path).unwrap();
        let modified = metadata.modified().unwrap();
        std::fs::rename(&path, root.path().join("original.txt")).unwrap();
        std::fs::write(&path, "initial\n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(modified))
            .unwrap();
        let replacement = Stamp::from(&std::fs::metadata(&path).unwrap(), &path).unwrap();
        assert_eq!(replacement.modified, original.modified);
        #[cfg(windows)]
        assert_ne!(replacement.file_id, original.file_id);
        assert_ne!(replacement, original);
    }

    #[tokio::test]
    async fn in_place_writes_cannot_be_hidden_by_restoring_contents_and_modified_time() {
        use std::io::{Seek, SeekFrom, Write};

        let (root, guard) = fixture().await;
        let path = root.path().join("source.txt");
        let original = std::fs::metadata(&path).unwrap();
        let writer = std::fs::File::options().write(true).open(&path);
        #[cfg(windows)]
        if let Err(error) = &writer {
            assert_eq!(error.raw_os_error(), Some(32), "{error}");
            guard.verify().await.unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), b"initial\n");
            return;
        }
        {
            let mut file = writer.unwrap();
            file.write_all(b"changed\n").unwrap();
            file.seek(SeekFrom::Start(0)).unwrap();
            file.write_all(b"initial\n").unwrap();
            file.flush().unwrap();
        }
        // Close the writer before restoring its timestamp, and close that
        // handle too before observing metadata or validating the guard.
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(std::fs::FileTimes::new().set_modified(original.modified().unwrap()))
            .unwrap();
        let restored = std::fs::metadata(&path).unwrap();
        assert_eq!(restored.modified().unwrap(), original.modified().unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"initial\n");
        assert!(
            guard.verify().await.is_err(),
            "in-place writes with restored bytes and modification time reused input evidence"
        );
    }

    #[cfg(windows)]
    fn assert_sharing_violation<T>(result: std::io::Result<T>) {
        let error = result
            .err()
            .expect("checked input operation must be prevented");
        assert_eq!(error.raw_os_error(), Some(32), "{error}");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_handles_allow_readers_and_release_after_drop_or_construction_failure() {
        let (root, guard) = fixture().await;
        let path = root.path().join("source.txt");
        assert_eq!(std::fs::read(&path).unwrap(), b"initial\n");
        let second = InputGuard::new(root.path(), guard.inputs.files.files().clone())
            .await
            .unwrap();
        drop(guard);
        assert_sharing_violation(std::fs::write(&path, "changed\n"));
        drop(second);
        std::fs::write(&path, "changed\n").unwrap();

        let first = root.path().join("a.txt");
        let last = root.path().join("z.txt");
        std::fs::write(&first, "first\n").unwrap();
        std::fs::write(&last, "last\n").unwrap();
        let files = BTreeMap::from([
            (
                "a.txt".into(),
                File {
                    bytes: b"first\n".to_vec(),
                    executable: false,
                },
            ),
            (
                "z.txt".into(),
                File {
                    bytes: b"last\n".to_vec(),
                    executable: false,
                },
            ),
        ]);
        let writer = std::fs::File::options().write(true).open(&last).unwrap();
        assert!(
            InputGuard::new(root.path(), files.clone())
                .await
                .err()
                .unwrap()
                .to_string()
                .contains("Cannot protect Windows checked input")
        );
        std::fs::write(&first, "first\n").unwrap();
        drop(writer);
        std::fs::write(&last, "different\n").unwrap();
        assert!(InputGuard::new(root.path(), files).await.is_err());
        std::fs::write(&first, "restored\n").unwrap();
        std::fs::write(&last, "restored\n").unwrap();
        root.close().unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn executable_bit_and_symlink_replacement_are_invalid() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let (root, guard) = fixture().await;
        std::fs::set_permissions(
            root.path().join("source.txt"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        assert!(
            guard
                .verify()
                .await
                .unwrap_err()
                .to_string()
                .contains("executable mode")
        );
        let (root, guard) = fixture().await;
        std::fs::rename(
            root.path().join("source.txt"),
            root.path().join("other.txt"),
        )
        .unwrap();
        symlink("other.txt", root.path().join("source.txt")).unwrap();
        assert!(guard.verify().await.is_err());
    }
}
