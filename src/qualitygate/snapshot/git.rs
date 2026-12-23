use super::{
    Capture, File, MAX_FILES, ReadFile, Side, changes::check_deadline, limits::Acquisition,
};
use anyhow::{Context, Result, bail};
use std::{
    collections::{BTreeMap, HashMap},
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
    run_git_timeout(root, args, input, Duration::from_secs(30), 0).await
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
        0,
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
    stdout_capacity: usize,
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
    let output = crate::runner::capture_with_stdout_capacity(
        &argv,
        root,
        input,
        timeout,
        &BTreeMap::new(),
        stdout_capacity,
    )
    .await?;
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
        read_tree(root, &id, &acquisition, Capture).await
    })
    .await
    .context("Snapshot acquisition timed out")?
}

async fn tree_listing(root: &Path, id: &str, acquisition: &Acquisition) -> Result<Vec<u8>> {
    if !valid_oid(id) {
        bail!("Expected a resolved Git commit ID");
    }
    let args = inventory_args(vec!["ls-tree", "-r", "-z", id], &acquisition.options);
    run_git(root, &args, None).await
}

async fn index_listing(root: &Path, acquisition: &Acquisition) -> Result<Vec<u8>> {
    let args = inventory_args(vec!["ls-files", "--stage", "-z"], &acquisition.options);
    run_git(root, &args, None).await
}

pub(super) async fn read_tree<R: ReadFile>(
    root: &Path,
    id: &str,
    acquisition: &Acquisition,
    reader: R,
) -> Result<BTreeMap<String, R::Output>> {
    let listing = tree_listing(root, id, acquisition).await?;
    let [files, _] = read_entries(root, [listing, Vec::new()], false, acquisition, reader).await?;
    Ok(files)
}

/// Both listings are fresh. Only immutable object IDs in this acquisition
/// may share a read. A missing target commit selects the current index.
pub(super) async fn read_pair<R: ReadFile>(
    root: &Path,
    base: &str,
    target: Option<&str>,
    acquisition: &Acquisition,
    reader: R,
) -> Result<[BTreeMap<String, R::Output>; 2]> {
    let (base, head) = tokio::try_join!(tree_listing(root, base, acquisition), async {
        match target {
            Some(id) => tree_listing(root, id, acquisition).await,
            None => index_listing(root, acquisition).await,
        }
    })?;
    read_entries(root, [base, head], target.is_none(), acquisition, reader).await
}

#[derive(Debug)]
struct Entry<'a> {
    path: String,
    executable: bool,
    oid: &'a str,
}

fn entries<'a>(
    listing: &'a [u8],
    index: bool,
    acquisition: &Acquisition,
    selected: &impl Fn(&str) -> Result<bool>,
) -> Result<Vec<Entry<'a>>> {
    let mut entries = Vec::new();
    let mut visited = 0;
    for entry in listing
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        check_deadline(Some(acquisition.deadline))?;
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
        let mut fields = metadata.split_whitespace();
        let (Some(mode), Some(second), Some(third), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            bail!("Malformed Git entry metadata");
        };
        if !matches!(mode, "100644" | "100755") {
            bail!("Unsupported Git mode {mode} at {path}");
        }
        if index && third != "0" {
            bail!("Unresolved index conflict: {path}");
        }
        let oid = if index { second } else { third };
        if !valid_oid(oid) {
            bail!("Invalid Git object identity at {path}");
        }
        entries.push(Entry {
            path,
            executable: mode == "100755",
            oid,
        });
    }
    if entries.len() > MAX_FILES {
        bail!("Snapshot exceeds {MAX_FILES} files");
    }
    check_deadline(Some(acquisition.deadline))?;
    Ok(entries)
}

#[derive(Debug, Clone)]
struct Object {
    oid: String,
    locations: Vec<Location>,
    size: usize,
}

#[derive(Debug, Clone)]
struct Location {
    side: Side,
    path: String,
    executable: bool,
}

struct Position {
    object: usize,
    location: usize,
}

/// The object order is first use in base, then target. Each tree keeps its
/// own complete list for path-ordered budget checks and expansion.
struct Inventory {
    objects: Vec<Object>,
    trees: [Vec<Position>; 2],
}

impl Inventory {
    fn new(trees: [Vec<Entry<'_>>; 2], deadline: Option<Instant>) -> Result<Self> {
        let sides = 1 + usize::from(!trees[1].is_empty());
        let mut objects = Vec::new();
        let mut positions = HashMap::new();
        let mut paths = [Vec::new(), Vec::new()];
        for ((entries, order), side) in trees
            .into_iter()
            .zip(&mut paths)
            .zip([Side::Base, Side::Target])
        {
            order.reserve(entries.len());
            for Entry {
                path,
                executable,
                oid,
            } in entries
            {
                check_deadline(deadline)?;
                let object = *positions.entry(oid).or_insert_with(|| {
                    let slot = objects.len();
                    objects.push(Object {
                        oid: oid.to_owned(),
                        locations: Vec::with_capacity(sides),
                        size: 0,
                    });
                    slot
                });
                let locations = &mut objects[object].locations;
                order.push(Position {
                    object,
                    location: locations.len(),
                });
                locations.push(Location {
                    side,
                    path,
                    executable,
                });
            }
        }
        check_deadline(deadline)?;
        Ok(Self {
            objects,
            trees: paths,
        })
    }
}

fn requests(objects: &[Object]) -> Vec<u8> {
    let width = objects.first().map_or(0, |object| object.oid.len() + 1);
    let mut input = Vec::with_capacity(objects.len() * width);
    for object in objects {
        input.extend_from_slice(object.oid.as_bytes());
        input.push(b'\n');
    }
    input
}

fn header<'a>(bytes: &'a [u8], object: &Object) -> Result<(&'a [u8], usize)> {
    let newline = bytes
        .iter()
        .position(|byte| *byte == b'\n')
        .context("Missing Git blob header")?;
    let mut fields = std::str::from_utf8(&bytes[..newline])?.split_whitespace();
    let (Some(oid), Some("blob"), Some(size), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        bail!("Git object is not a blob: {}", object.locations[0].path);
    };
    if oid != object.oid {
        bail!("Git blob identity mismatch: {}", object.locations[0].path);
    }
    Ok((&bytes[newline + 1..], size.parse()?))
}

fn sizes(
    mut objects: Vec<Object>,
    mut output: &[u8],
    deadline: Option<Instant>,
) -> Result<Vec<Object>> {
    for object in &mut objects {
        check_deadline(deadline)?;
        (output, object.size) = header(output, object)?;
    }
    if !output.is_empty() {
        bail!("Unexpected trailing Git object data");
    }
    check_deadline(deadline)?;
    Ok(objects)
}

// Normally 4 MiB plus 1024 bounded headers. An explicitly permitted larger blob
// gets its own batch (at most 8 MiB), below the runner's 16 MiB stream limit.
const BATCH_BYTES: usize = 4 * 1024 * 1024;
const BATCH_FILES: usize = 1024;
const SIZE_QUERY_FILES: usize = 4096;

fn batches(
    objects: Vec<Object>,
    trees: &[Vec<Position>; 2],
    budget: usize,
    file_budget: usize,
    deadline: Option<Instant>,
) -> Result<Vec<Vec<Object>>> {
    // Charge every occurrence, including aliases, before requesting any data.
    for tree in trees {
        let mut total = 0;
        for position in tree {
            check_deadline(deadline)?;
            let object = &objects[position.object];
            let size = object.size;
            let location = &object.locations[position.location];
            if size > file_budget {
                bail!(crate::domain::snapshot_budget::file_limit_message(
                    &location.path,
                    size as u64,
                    file_budget
                ));
            }
            total += size;
            if total > budget {
                bail!(
                    "Snapshot exceeds {budget} bytes at {}; adjust --snapshot-max-mib",
                    location.path
                );
            }
        }
    }
    let mut batches = Vec::new();
    let mut batch = Vec::new();
    let mut bytes = 0;
    for object in objects {
        check_deadline(deadline)?;
        if !batch.is_empty() && (batch.len() == BATCH_FILES || bytes + object.size > BATCH_BYTES) {
            batches.push(std::mem::take(&mut batch));
            bytes = 0;
        }
        bytes += object.size;
        batch.push(object);
    }
    if !batch.is_empty() {
        batches.push(batch);
    }
    check_deadline(deadline)?;
    Ok(batches)
}

fn blobs<R: ReadFile>(
    objects: Vec<Object>,
    mut output: &[u8],
    deadline: Option<Instant>,
    reader: &R,
) -> Result<Vec<(Side, String, R::Output)>> {
    let mut contents = Vec::with_capacity(objects.iter().map(|o| o.locations.len()).sum());
    for object in objects {
        check_deadline(deadline)?;
        let (rest, size) = header(output, &object)?;
        if size != object.size || rest.len() <= size || rest[size] != b'\n' {
            bail!(
                "Truncated or changed Git blob: {}",
                object.locations[0].path
            );
        }
        for Location {
            side,
            path,
            executable,
        } in object.locations
        {
            check_deadline(deadline)?;
            let result = reader.receive(side, &path, executable, (&rest[..size]).into());
            contents.push((side, path, result));
        }
        output = &rest[size + 1..];
    }
    if !output.is_empty() {
        bail!("Unexpected trailing Git object data");
    }
    check_deadline(deadline)?;
    Ok(contents)
}

/// Bound both size and content requests by the same reader permits. Restore
/// the original order before associating results with inventory positions.
async fn read_batches<T: Send + 'static>(
    root: &Path,
    batches: Vec<Vec<Object>>,
    acquisition: &Acquisition,
    mode: &'static str,
    parse: impl Fn(Vec<Object>, &[u8], Option<Instant>) -> Result<Vec<T>> + Clone + Send + 'static,
) -> Result<Vec<Vec<T>>> {
    let mut results = Vec::with_capacity(batches.len());
    let mut pending = batches.into_iter().enumerate();
    let mut tasks = tokio::task::JoinSet::new();
    let deadline = Some(acquisition.deadline);
    loop {
        while tasks.len() < acquisition.options.jobs {
            let Some((index, batch)) = pending.next() else {
                break;
            };
            let root = root.to_owned();
            let permits = acquisition.permits.clone();
            let parse = parse.clone();
            tasks.spawn(async move {
                let permit = permits.acquire_owned().await?;
                // Size queries have zero-length bodies. Content batches are
                // already bounded by preflight. Include framing and EOF space.
                let capacity = batch.iter().map(|o| o.oid.len() + 32 + o.size).sum();
                let output = run_git_timeout(
                    &root,
                    &["cat-file", mode, "--buffer"],
                    Some(requests(&batch)),
                    Duration::from_secs(30),
                    capacity,
                )
                .await?;
                tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    Ok::<_, anyhow::Error>((index, parse(batch, &output, deadline)?))
                })
                .await?
            });
        }
        let Some(result) = tasks.join_next().await else {
            break;
        };
        results.push(result??);
    }
    results.sort_unstable_by_key(|(index, _)| *index);
    check_deadline(deadline)?;
    Ok(results.into_iter().map(|(_, batch)| batch).collect())
}

fn assemble<T>(
    inputs: impl IntoIterator<Item = (Side, String, T)>,
    deadline: Option<Instant>,
) -> Result<[BTreeMap<String, T>; 2]> {
    let mut base = BTreeMap::new();
    let mut target = BTreeMap::new();
    for (side, path, value) in inputs {
        check_deadline(deadline)?;
        let output = match side {
            Side::Base => &mut base,
            Side::Target => &mut target,
        };
        if output.insert(path, value).is_some() {
            bail!("Duplicate Git input path");
        }
    }
    check_deadline(deadline)?;
    Ok([base, target])
}

async fn read_entries<R: ReadFile>(
    root: &Path,
    listings: [Vec<u8>; 2],
    index: bool,
    acquisition: &Acquisition,
    reader: R,
) -> Result<[BTreeMap<String, R::Output>; 2]> {
    let parsing = acquisition.clone();
    let deadline = Some(acquisition.deadline);
    let (queries, trees) = tokio::task::spawn_blocking(move || -> Result<_> {
        let [base, head] = listings;
        let selected = parsing.selector()?;
        let inventory = Inventory::new(
            [
                entries(&base, false, &parsing, &selected)?,
                entries(&head, index, &parsing, &selected)?,
            ],
            deadline,
        )?;
        let mut queries = Vec::new();
        let mut objects = inventory.objects.into_iter();
        while objects.len() != 0 {
            check_deadline(deadline)?;
            queries.push(objects.by_ref().take(SIZE_QUERY_FILES).collect());
        }
        Ok((queries, inventory.trees))
    })
    .await??;
    let sizes = read_batches(root, queries, acquisition, "--batch-check", sizes).await?;
    let budget = acquisition.options.max_bytes;
    let file_budget = acquisition.options.max_file_bytes;
    let batches = tokio::task::spawn_blocking(move || {
        let objects = sizes.into_iter().flatten().collect();
        batches(objects, &trees, budget, file_budget, deadline)
    })
    .await??;
    let contents = read_batches(
        root,
        batches,
        acquisition,
        "--batch",
        move |batch, output, deadline| blobs(batch, output, deadline, &reader),
    )
    .await?;
    tokio::task::spawn_blocking(move || assemble(contents.into_iter().flatten(), deadline)).await?
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
