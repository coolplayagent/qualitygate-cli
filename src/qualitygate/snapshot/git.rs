use super::limits::Acquisition;
use super::{File, MAX_FILES};
use anyhow::{Context, Result, bail};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Only a small, literal policy/task bootstrap can restrict Git's listing.
/// Keep the selector and limits authoritative even for this smaller listing.
pub(super) fn inventory_args<'a>(
    mut args: Vec<&'a str>,
    options: &'a super::CaptureOptions,
) -> Vec<&'a str> {
    if let Some(include) = options.include.as_deref()
        && (1..=2).contains(&include.len())
        && include.iter().all(|name| {
            !name.is_empty()
                && name.len() <= 1024
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
                && crate::paths::relative(Path::new(name)).is_ok_and(|path| path == *name)
        })
    {
        args.push("--");
        args.extend(include.iter().map(String::as_str));
    }
    args
}

pub async fn run_git(root: &Path, args: &[&str], input: Option<Vec<u8>>) -> Result<Vec<u8>> {
    run_git_timeout(root, args, input, Duration::from_secs(30)).await
}

/// Git prints one record terminator. Other trailing whitespace belongs to
/// the directory name and removing it could select a different repository.
pub(super) async fn repository_root(root: &Path) -> Result<PathBuf> {
    let output = run_git(root, &["rev-parse", "--show-toplevel"], None).await?;
    let path = std::str::from_utf8(&output)?
        .strip_suffix('\n')
        .context("Git did not terminate the repository root")?;
    #[cfg(windows)]
    let path = path.strip_suffix('\r').unwrap_or(path);
    if !Path::new(path).is_absolute() || path.contains('\0') {
        bail!("Git did not return an absolute repository root");
    }
    Ok(PathBuf::from(path))
}

/// Pin each selected name once inside a single acquisition. A new capture,
/// including the final source recheck, always resolves the refs afresh.
pub(super) struct Revisions<'a> {
    root: &'a Path,
    ids: BTreeMap<String, String>,
}

impl<'a> Revisions<'a> {
    pub(super) fn new(root: &'a Path) -> Self {
        Self {
            root,
            ids: BTreeMap::new(),
        }
    }

    pub(super) async fn resolve(&mut self, reference: &str) -> Result<String> {
        if let Some(id) = self.ids.get(reference) {
            return Ok(id.clone());
        }
        let id = resolve_commit(self.root, reference).await?;
        self.ids.insert(reference.into(), id.clone());
        Ok(id)
    }
}

pub(super) async fn run_git_before(
    root: &Path,
    args: &[&str],
    input: Option<Vec<u8>>,
    deadline: Instant,
) -> Result<Vec<u8>> {
    super::changes::check_deadline(Some(deadline))?;
    let output = run_git_timeout(
        root,
        args,
        input,
        deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(30)),
    )
    .await?;
    super::changes::check_deadline(Some(deadline))?;
    Ok(output)
}

async fn run_git_timeout(
    root: &Path,
    args: &[&str],
    input: Option<Vec<u8>>,
    timeout: Duration,
) -> Result<Vec<u8>> {
    let argv: Vec<String> = [
        "git",
        "--no-replace-objects",
        "-c",
        "core.quotepath=false",
        "-c",
        "core.fsmonitor=false",
    ]
    .iter()
    .chain(args)
    .map(|arg| (*arg).into())
    .collect();
    let output = crate::runner::capture(&argv, root, input, timeout).await?;
    if output.timed_out {
        bail!("Git operation timed out: {}", args.first().unwrap_or(&""));
    }
    if let Some(error) = output.capture_error {
        bail!(
            "Git output capture failed ({}): {error}",
            args.first().unwrap_or(&"")
        );
    }
    if output.exit_code != Some(0) {
        bail!(
            "Git {} failed: {}",
            args.first().unwrap_or(&""),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

pub async fn resolve_commit(root: &Path, reference: &str) -> Result<String> {
    if reference.is_empty() || reference.starts_with('-') || reference.contains(['\0', '\n', '\r'])
    {
        bail!("Invalid Git reference");
    }
    let query = format!("{reference}^{{commit}}");
    let output = run_git(
        root,
        &["rev-parse", "--verify", "--end-of-options", &query],
        None,
    )
    .await?;
    let oid = std::str::from_utf8(&output)?.trim();
    if !valid_oid(oid) {
        bail!("Invalid resolved commit");
    }
    Ok(oid.into())
}

fn valid_oid(oid: &str) -> bool {
    [40, 64].contains(&oid.len()) && oid.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub async fn read_commit(root: &Path, reference: &str) -> Result<BTreeMap<String, File>> {
    read_commit_with_options(root, reference, &super::CaptureOptions::default()).await
}

pub async fn read_commit_with_options(
    root: &Path,
    reference: &str,
    options: &super::CaptureOptions,
) -> Result<BTreeMap<String, File>> {
    let acquisition = Acquisition::new(options)?;
    tokio::time::timeout(options.timeout, async {
        let id = resolve_commit(root, reference).await?;
        resolved_tree(root, &id, &acquisition).await
    })
    .await
    .context("Snapshot acquisition timed out")?
}

pub(super) async fn resolved_tree(
    root: &Path,
    id: &str,
    acquisition: &Acquisition,
) -> Result<BTreeMap<String, File>> {
    if !valid_oid(id) {
        bail!("Expected a resolved Git commit ID");
    }
    let args = inventory_args(vec!["ls-tree", "-r", "-z", id], &acquisition.options);
    let listing = run_git(root, &args, None).await?;
    read_entries(root, listing, false, acquisition).await
}

pub(super) async fn read_index(
    root: &Path,
    acquisition: &Acquisition,
) -> Result<BTreeMap<String, File>> {
    let args = inventory_args(vec!["ls-files", "--stage", "-z"], &acquisition.options);
    let listing = run_git(root, &args, None).await?;
    read_entries(root, listing, true, acquisition).await
}

#[derive(Debug)]
struct Entry {
    path: String,
    executable: bool,
    oid: String,
    size: usize,
}

fn entries(listing: &[u8], index: bool, acquisition: &Acquisition) -> Result<Vec<Entry>> {
    let selected = acquisition.selector()?;
    let mut entries = Vec::new();
    let mut visited = 0;
    for entry in listing
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        super::changes::check_deadline(Some(acquisition.deadline))?;
        visited += 1;
        if acquisition.options.include.is_none() && visited > MAX_FILES {
            bail!("Snapshot exceeds {MAX_FILES} files");
        }
        let entry = std::str::from_utf8(entry)?;
        let (metadata, path) = entry.split_once('\t').context("Malformed Git entry")?;
        let path = crate::paths::relative(Path::new(path))?;
        if !selected(&path)? {
            continue;
        }
        let fields: Vec<&str> = metadata.split_whitespace().collect();
        if fields.len() != 3 {
            bail!("Malformed Git entry metadata");
        }
        if !["100644", "100755"].contains(&fields[0]) {
            bail!("Unsupported Git mode {} at {path}", fields[0]);
        }
        if index && fields[2] != "0" {
            bail!("Unresolved index conflict: {path}");
        }
        let oid = fields[if index { 1 } else { 2 }];
        if ![40, 64].contains(&oid.len()) || !oid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            bail!("Invalid Git object identity at {path}");
        }
        entries.push(Entry {
            path,
            executable: fields[0] == "100755",
            oid: oid.into(),
            size: 0,
        });
    }
    if entries.len() > MAX_FILES {
        bail!("Snapshot exceeds {MAX_FILES} files");
    }
    super::changes::check_deadline(Some(acquisition.deadline))?;
    Ok(entries)
}

fn requests(entries: &[Entry]) -> Vec<u8> {
    entries
        .iter()
        .flat_map(|entry| entry.oid.bytes().chain(*b"\n"))
        .collect()
}

fn header<'a>(bytes: &'a [u8], entry: &Entry) -> Result<(&'a [u8], usize)> {
    let newline = bytes
        .iter()
        .position(|byte| *byte == b'\n')
        .context("Missing Git blob header")?;
    let fields: Vec<_> = std::str::from_utf8(&bytes[..newline])?
        .split_whitespace()
        .collect();
    if fields.len() != 3 || fields[1] != "blob" {
        bail!("Git object is not a blob: {}", entry.path);
    }
    if fields[0] != entry.oid {
        bail!("Git blob identity mismatch: {}", entry.path);
    }
    Ok((&bytes[newline + 1..], fields[2].parse()?))
}

// Normally 4 MiB plus 1024 bounded headers. An explicitly permitted larger blob
// gets its own batch (at most 8 MiB), below the runner's 16 MiB stream limit.
const BATCH_BYTES: usize = 4 * 1024 * 1024;
const BATCH_FILES: usize = 1024;

fn batches(
    mut entries: Vec<Entry>,
    sizes: &[u8],
    budget: usize,
    file_budget: usize,
    deadline: Option<Instant>,
) -> Result<Vec<Vec<Entry>>> {
    super::changes::check_deadline(deadline)?;
    let mut cursor = sizes;
    let mut total = 0;
    for entry in &mut entries {
        super::changes::check_deadline(deadline)?;
        let (rest, size) = header(cursor, entry)?;
        if size > file_budget {
            bail!(crate::domain::snapshot_budget::file_limit_message(
                &entry.path,
                size as u64,
                file_budget
            ));
        }
        total += size;
        if total > budget {
            bail!(
                "Snapshot exceeds {budget} bytes at {}; adjust --snapshot-max-mib",
                entry.path
            );
        }
        entry.size = size;
        cursor = rest;
    }
    if !cursor.is_empty() {
        bail!("Unexpected trailing Git object data");
    }
    let mut batches = Vec::new();
    let mut batch = Vec::new();
    let mut bytes = 0;
    for entry in entries {
        super::changes::check_deadline(deadline)?;
        if !batch.is_empty() && (batch.len() == BATCH_FILES || bytes + entry.size > BATCH_BYTES) {
            batches.push(std::mem::take(&mut batch));
            bytes = 0;
        }
        bytes += entry.size;
        batch.push(entry);
    }
    if !batch.is_empty() {
        batches.push(batch);
    }
    super::changes::check_deadline(deadline)?;
    Ok(batches)
}

fn blobs(
    entries: Vec<Entry>,
    output: &[u8],
    deadline: Option<Instant>,
) -> Result<BTreeMap<String, File>> {
    super::changes::check_deadline(deadline)?;
    let mut cursor = output;
    let mut files = BTreeMap::new();
    for entry in entries {
        super::changes::check_deadline(deadline)?;
        let (rest, size) = header(cursor, &entry)?;
        if size != entry.size || rest.len() <= size || rest[size] != b'\n' {
            bail!("Truncated or changed Git blob: {}", entry.path);
        }
        files.insert(
            entry.path,
            File {
                bytes: rest[..size].to_vec(),
                executable: entry.executable,
            },
        );
        cursor = &rest[size + 1..];
    }
    if !cursor.is_empty() {
        bail!("Unexpected trailing Git object data");
    }
    super::changes::check_deadline(deadline)?;
    Ok(files)
}

async fn read_entries(
    root: &Path,
    listing: Vec<u8>,
    index: bool,
    acquisition: &Acquisition,
) -> Result<BTreeMap<String, File>> {
    let parsing = acquisition.clone();
    let entries = tokio::task::spawn_blocking(move || entries(&listing, index, &parsing)).await??;
    if entries.is_empty() {
        return Ok(BTreeMap::new());
    }
    let input = requests(&entries);
    let sizes = {
        let _permit = acquisition.permits.acquire().await?;
        // The runner writes the complete bounded request and closes stdin.
        // No caller waits for individual header or blob round trips.
        run_git(
            root,
            &["cat-file", "--batch-check", "--buffer"],
            Some(input),
        )
        .await?
    };
    let budget = acquisition.options.max_bytes;
    let file_budget = acquisition.options.max_file_bytes;
    let deadline = Some(acquisition.deadline);
    let batches = tokio::task::spawn_blocking(move || {
        batches(entries, &sizes, budget, file_budget, deadline)
    })
    .await??;
    let mut pending = batches.into_iter();
    let mut tasks = tokio::task::JoinSet::new();
    let mut files = BTreeMap::new();
    loop {
        while tasks.len() < acquisition.options.jobs {
            let Some(batch) = pending.next() else { break };
            let root = root.to_owned();
            let permits = acquisition.permits.clone();
            tasks.spawn(async move {
                let _permit = permits.acquire_owned().await?;
                let output = run_git(
                    &root,
                    &["cat-file", "--batch", "--buffer"],
                    Some(requests(&batch)),
                )
                .await?;
                tokio::task::spawn_blocking(move || blobs(batch, &output, deadline)).await?
            });
        }
        let Some(result) = tasks.join_next().await else {
            break;
        };
        files.extend(result??);
    }
    Ok(files)
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
