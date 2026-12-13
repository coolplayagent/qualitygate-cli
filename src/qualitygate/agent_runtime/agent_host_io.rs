//! Bounded host I/O; called from the controller blocking worker.
use crate::agent_runtime::host_controller::Options;
use crate::{domain::Artifact, runner, snapshot};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    fmt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Debug)]
pub(crate) struct TimeBudgetExpired;

impl fmt::Display for TimeBudgetExpired {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Task time budget exhausted")
    }
}

impl std::error::Error for TimeBudgetExpired {}

pub(crate) fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
    use std::io::Read;
    let metadata = std::fs::metadata(path)?;
    if !metadata.is_file() || metadata.len() > limit as u64 {
        bail!(
            "Input must be a regular file within {limit} bytes: {}",
            path.display()
        );
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        bail!("File exceeds {limit} byte budget: {}", path.display());
    }
    Ok(bytes)
}

pub(crate) fn save(root: &Path, name: &str, bytes: &[u8]) -> Result<Value> {
    Ok(serde_json::to_value(save_artifact(root, name, bytes)?)?)
}

pub(crate) fn save_artifact(root: &Path, name: &str, bytes: &[u8]) -> Result<Artifact> {
    use std::io::Write;
    let mut temporary = tempfile::NamedTempFile::new_in(root)?;
    temporary.write_all(bytes)?;
    temporary.persist(root.join(name))?;
    Ok(Artifact {
        path: name.into(),
        bytes: bytes.len() as u64,
        digest: snapshot::digest(bytes),
    })
}

pub(crate) async fn command(
    argv: &[String],
    root: &Path,
    input: Option<Vec<u8>>,
    deadline: Instant,
) -> Result<runner::Output> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(TimeBudgetExpired.into());
    }
    tokio::select! {
        output = runner::capture(argv,root,input,remaining) => output,
        _ = tokio::signal::ctrl_c() => bail!("Interrupted; running process group cancelled"),
    }
}

pub(crate) async fn resolve(root: &Path, reference: &str) -> Result<String> {
    let output = command(
        &[
            "git".into(),
            "rev-parse".into(),
            "--verify".into(),
            "--end-of-options".into(),
            format!("{reference}^{{commit}}"),
        ],
        root,
        None,
        Instant::now() + Duration::from_secs(15),
    )
    .await?;
    if output.exit_code != Some(0) || output.timed_out || output.capture_error.is_some() {
        bail!("Cannot resolve Git input {reference}");
    }
    let resolved = String::from_utf8(output.stdout)?.trim().to_string();
    if ![40, 64].contains(&resolved.len()) || !resolved.bytes().all(|c| c.is_ascii_hexdigit()) {
        bail!("Git did not return a full object identity");
    }
    Ok(resolved)
}

pub(crate) async fn changes(options: &Options, evidence: &Path, label: &str) -> Result<Value> {
    // A separate, bounded cleanup window retains edits even after agent timeout.
    let deadline = Instant::now() + Duration::from_secs(10);
    let patch = command(
        &[
            "git".into(),
            "diff".into(),
            "--binary".into(),
            options.base.clone(),
        ],
        &options.root,
        None,
        deadline,
    )
    .await?;
    let patch_ref = save(evidence, &format!("{label}.patch"), &patch.stdout)?;
    if patch.exit_code != Some(0) || patch.timed_out || patch.capture_error.is_some() {
        bail!("Cannot completely preserve tracked changes");
    }
    let untracked = command(
        &[
            "git".into(),
            "ls-files".into(),
            "--others".into(),
            "--exclude-standard".into(),
            "-z".into(),
        ],
        &options.root,
        None,
        deadline,
    )
    .await?;
    if untracked.exit_code != Some(0) || untracked.timed_out || untracked.capture_error.is_some() {
        bail!("Cannot enumerate untracked changes");
    }
    let root = options.root.clone();
    let evidence = evidence.to_path_buf();
    let label = label.to_owned();
    tokio::task::spawn_blocking(move || -> Result<Value> {
        let mut files = Vec::new();
        let mut total = 0;
        for name in untracked
            .stdout
            .split(|byte| *byte == 0)
            .filter(|name| !name.is_empty())
        {
            if files.len() >= 1024 {
                bail!("Untracked file count exceeds 1024");
            }
            let name = std::str::from_utf8(name)?;
            let relative = Path::new(name);
            if relative
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_)))
            {
                bail!("Untracked path is not confined");
            }
            let path = root.join(relative);
            let metadata = std::fs::symlink_metadata(&path)?;
            let (kind, bytes) = if metadata.file_type().is_symlink() {
                (
                    "symlink",
                    std::fs::read_link(&path)?
                        .into_os_string()
                        .into_string()
                        .map_err(|_| anyhow::anyhow!("Non-UTF-8 symlink target"))?
                        .into_bytes(),
                )
            } else {
                if !metadata.is_file() || !path.canonicalize()?.starts_with(&root) {
                    bail!("Untracked input is not a confined regular file");
                }
                ("file", read(&path, 2 * 1024 * 1024)?)
            };
            total += bytes.len();
            if total > runner::MAX_OUTPUT_BYTES {
                bail!("Untracked changes exceed 16 MiB");
            }
            let artifact = save(
                &evidence,
                &format!("{label}-untracked-{}", files.len()),
                &bytes,
            )?;
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::PermissionsExt;
                Some(metadata.permissions().mode())
            };
            #[cfg(not(unix))]
            let mode: Option<u32> = None;
            files.push(json!({"path":name,"kind":kind,"mode":mode,"artifact":artifact}));
        }
        Ok(json!({"tracked_patch":patch_ref,"untracked":files}))
    })
    .await?
}

pub(crate) fn replacement_target(root: &Path, relative: &Path) -> Result<PathBuf> {
    if !relative.starts_with("src")
        || relative.components().count() < 2
        || relative
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        bail!("Replacement target must be a relative file under src/");
    }
    let mut path = root.to_path_buf();
    for part in relative.components() {
        path.push(part);
        if std::fs::symlink_metadata(&path)?.file_type().is_symlink() {
            bail!("Replacement target cannot traverse symlinks");
        }
    }
    if !path.is_file() {
        bail!("Replacement target must be an existing regular file");
    }
    Ok(path)
}

/// Usage is a preview of externally reported telemetry. The original output
/// remains available even if a very large event must stay out of the ledger.
pub(crate) fn latest_usage(bytes: &[u8]) -> (Option<Value>, &'static str) {
    #[derive(serde::Deserialize)]
    struct Header<'a> {
        #[serde(borrow, rename = "type")]
        kind: std::borrow::Cow<'a, str>,
    }
    #[derive(serde::Deserialize)]
    struct Usage {
        usage: Option<Value>,
    }
    for line in bytes.rsplit(|byte| *byte == b'\n') {
        if !line.trim_ascii_start().starts_with(b"{") {
            continue;
        }
        let Ok(header) = serde_json::from_slice::<Header<'_>>(line) else {
            continue;
        };
        match header.kind.as_ref() {
            "turn.started" | "turn.failed" => return (None, "not_completed"),
            "turn.completed" => {
                if line.len() > 64 * 1024 {
                    return (None, "event_too_large");
                }
                return match serde_json::from_slice::<Usage>(line) {
                    Ok(Usage { usage: Some(value) }) if value.is_object() => {
                        (Some(value), "reported")
                    }
                    Ok(Usage { usage: None }) => (None, "not_reported"),
                    _ => (None, "invalid"),
                };
            }
            _ => {}
        }
    }
    (None, "not_reported")
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Replacement {
    path: String,
    content: String,
}

#[derive(serde::Deserialize)]
struct Item {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

// Derived structs also accept positional arrays. Require the named fields
// even inside an event, without materializing a second copy of its payload.
fn event_item<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<Item>, D::Error> {
    use serde::de::{Deserialize, MapAccess, Visitor, value::MapAccessDeserializer};
    struct Object;
    impl<'de> Visitor<'de> for Object {
        type Value = Item;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an agent item object")
        }
        fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Item, M::Error> {
            Item::deserialize(MapAccessDeserializer::new(map))
        }
    }
    input.deserialize_map(Object).map(Some)
}

fn reject_mixed<'de, D: serde::Deserializer<'de>>(_: D) -> Result<(), D::Error> {
    Err(serde::de::Error::custom("Ambiguous replacement event"))
}

/// Deserialize directly to the closed proposal contract. A generic JSON map
/// would silently replace duplicate path or content fields before validation.
fn replacement(message: &str) -> Result<Replacement> {
    if message.trim_start().starts_with('{')
        && let Ok(proposal) = serde_json::from_str::<Replacement>(message)
    {
        return Ok(proposal);
    }
    #[derive(serde::Deserialize)]
    struct Event {
        #[serde(rename = "type")]
        kind: String,
        #[serde(default, deserialize_with = "event_item")]
        item: Option<Item>,
        #[serde(
            default,
            rename = "content",
            alias = "path",
            deserialize_with = "reject_mixed"
        )]
        _mixed: (),
    }
    // A stream may omit turn markers entirely. Once a turn closes, only
    // another start can authorize a new replacement message.
    enum Turn {
        Implicit,
        Open,
        Closed,
    }
    let mut last = None;
    let mut turn = Turn::Implicit;
    for line in message.lines().filter(|line| !line.trim().is_empty()) {
        if !line.trim_start().starts_with('{') {
            bail!("Expected a replacement object or a complete agent event stream");
        }
        let event: Event = serde_json::from_str(line)
            .context("Expected a replacement object or a complete agent event stream")?;
        if event.kind.trim().is_empty() {
            bail!("Missing replacement event type");
        }
        match event.kind.as_str() {
            "turn.started" if matches!(turn, Turn::Open) => bail!("Overlapping agent turns"),
            "turn.started" => {
                turn = Turn::Open;
                last = None;
            }
            "turn.completed" if matches!(turn, Turn::Closed) => {
                bail!("Duplicate agent turn completion");
            }
            "turn.completed" => turn = Turn::Closed,
            "turn.failed" => bail!("Agent turn failed before replacement"),
            "item.completed" => {
                let item = event.item.context("Incomplete replacement event")?;
                if item.kind.trim().is_empty() {
                    bail!("Missing replacement item type");
                }
                if item.kind == "agent_message" {
                    if matches!(turn, Turn::Closed) {
                        bail!("Agent replacement message after turn completion");
                    }
                    last = item.text;
                }
            }
            _ => {}
        }
    }
    if matches!(turn, Turn::Open) {
        bail!("Agent turn did not complete");
    }
    let text = last.context("No final agent replacement message")?;
    if !text.trim_start().starts_with('{') {
        bail!("Agent did not return a replacement object");
    }
    serde_json::from_str(&text).context("Agent did not return a replacement object")
}

pub(crate) fn apply_replacement(
    root: &Path,
    relative: &Path,
    original: &[u8],
    message: &str,
) -> Result<Value> {
    use std::io::Write;
    let proposal = replacement(message)?;
    if Path::new(&proposal.path) != relative || proposal.content.len() > 1024 * 1024 {
        bail!("Agent replacement violates the fixed path or 1 MiB limit");
    }
    let path = replacement_target(root, relative)?;
    if read(&path, 1024 * 1024)? != original {
        bail!("Replacement input changed while agent was running");
    }
    let mut temporary = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    temporary
        .as_file()
        .set_permissions(std::fs::metadata(&path)?.permissions())?;
    temporary.write_all(proposal.content.as_bytes())?;
    temporary.persist(&path)?;
    Ok(
        json!({"path":relative,"before":snapshot::digest(original),"after":snapshot::digest(proposal.content.as_bytes())}),
    )
}
