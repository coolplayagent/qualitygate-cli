//! Confined repository paths and disposable execution directories.

use anyhow::{Context, Result, bail};
use std::path::{Component, Path, PathBuf};

/// Presents an OS path without a Windows verbatim prefix when that is safe.
pub fn display(path: &Path) -> std::path::Display<'_> {
    dunce::simplified(path).display()
}

/// Resolves a user-selected root, preserving native canonical path semantics.
pub fn repository_root(path: &Path) -> Result<PathBuf> {
    path.canonicalize()
        .context("Repository root does not exist")
}

/// Converts a user path into a portable, confined repository-relative name.
pub fn relative(path: &Path) -> Result<String> {
    if path
        .to_str()
        .context("Paths must be valid UTF-8")?
        .contains('\\')
    {
        bail!("Repository-relative paths must use forward slashes");
    }
    from_native(path)
}

/// Normalizes an OS-produced relative path after root confinement. Windows
/// separators are structural here; user policy paths go through relative.
pub fn from_native(path: &Path) -> Result<String> {
    let mut parts = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(value) => {
                let value = value.to_str().context("Paths must be valid UTF-8")?;
                if value.eq_ignore_ascii_case(".git") || value.contains(['\\', '\0', '\n', '\r']) {
                    bail!("Unsafe repository path: {}", path.display());
                }
                parts.push(value);
            }
            Component::CurDir => {}
            _ => bail!("Path must stay inside the repository: {}", path.display()),
        }
    }
    Ok(parts.join("/"))
}

/// Rejects symlink ancestors as well as lexical traversal before reading/writing.
pub fn confined(root: &Path, path: &Path) -> Result<PathBuf> {
    let name = relative(path)?;
    let mut result = root.to_path_buf();
    for part in name.split('/').filter(|part| !part.is_empty()) {
        result.push(part);
        match std::fs::symlink_metadata(&result) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                bail!(
                    "Symlinks are not valid checked inputs: {}",
                    display(&result)
                );
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).with_context(|| display(&result).to_string()),
        }
    }
    Ok(result)
}

/// Check the current directory entries without blocking an async command worker.
pub async fn confined_async(root: &Path, path: &Path) -> Result<PathBuf> {
    let root = root.to_owned();
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || confined(&root, &path)).await?
}

/// A normalized input name. Only the spelling is reusable. Every open must
/// resolve the current directory entries and reject symlinks afresh.
#[derive(Debug)]
pub struct InputPath {
    path: PathBuf,
    depth: usize,
}

impl InputPath {
    pub fn new(root: &Path, name: &str) -> Result<Self> {
        let name = relative(Path::new(name))?;
        if name.is_empty() {
            bail!("An input file needs a repository-relative name");
        }
        Ok(Self {
            path: root.join(&name),
            depth: name.split('/').count(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Probe type and length without opening a device for data or waiting for a FIFO.
    pub fn metadata(&self) -> Result<std::fs::Metadata> {
        #[cfg(target_os = "linux")]
        if let Some(handle) = self.open_linux(rustix::fs::OFlags::PATH)? {
            return Ok(handle.metadata()?);
        }
        self.portable_metadata()
    }

    /// Check the type of the opened handle before reading any data. On Linux
    /// nonblocking opens avoid waiting for a writer if a FIFO is substituted.
    pub fn open(&self) -> Result<(std::fs::File, std::fs::Metadata)> {
        let file = self.open_current()?;
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            bail!("Expected a regular checked input: {}", display(&self.path));
        }
        Ok((file, metadata))
    }

    fn open_current(&self) -> Result<std::fs::File> {
        #[cfg(target_os = "linux")]
        {
            use rustix::fs::OFlags;
            if let Some(file) =
                self.open_linux(OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY)?
            {
                return Ok(file);
            }
        }
        if !self.portable_metadata()?.is_file() {
            bail!("Expected a regular checked input: {}", display(&self.path));
        }
        Ok(std::fs::File::open(&self.path)?)
    }

    #[cfg(target_os = "linux")]
    fn open_linux(&self, flags: rustix::fs::OFlags) -> Result<Option<std::fs::File>> {
        use rustix::fs::{CWD, Mode, OFlags, ResolveFlags, openat2};
        use rustix::io::Errno;
        // Ask the kernel to enforce the constraint throughout the lookup,
        // including intermediate components and procfs magic links.
        match openat2(
            CWD,
            &self.path,
            flags | OFlags::CLOEXEC,
            Mode::empty(),
            ResolveFlags::NO_SYMLINKS,
        ) {
            Ok(fd) => Ok(Some(fd.into())),
            Err(Errno::NOSYS) => Ok(None),
            Err(Errno::LOOP) => bail!(
                "Symlinks are not valid checked inputs: {}",
                display(&self.path)
            ),
            Err(error) => Err(std::io::Error::from(error).into()),
        }
    }

    fn portable_metadata(&self) -> Result<std::fs::Metadata> {
        let entries: Vec<_> = self.path.ancestors().take(self.depth).collect();
        for entry in entries.into_iter().rev() {
            let metadata = std::fs::symlink_metadata(entry)?;
            if metadata.is_symlink() {
                bail!("Symlinks are not valid checked inputs: {}", display(entry));
            }
            if entry == self.path {
                return Ok(metadata);
            }
        }
        bail!("Missing checked input name")
    }
}

/// Read only an explicitly selected, ordinary evidence file. Check the opened
/// handle as well as the path, then apply the limit to the bytes actually read.
pub fn read_evidence(path: &Path, limit: usize) -> Result<Vec<u8>> {
    use std::io::Read;

    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.is_file() {
        bail!(
            "External evidence must be a regular non-symlink file: {}",
            display(path)
        );
    }
    if metadata.len() > limit as u64 {
        bail!("External evidence exceeds its byte budget of {limit} bytes");
    }
    let file = std::fs::File::open(path)?;
    let handle = file.metadata()?;
    if !handle.is_file() || handle.len() != metadata.len() {
        bail!("External evidence changed size or file type while opening");
    }
    let mut bytes = Vec::with_capacity((handle.len() as usize).min(1024 * 1024));
    file.take((limit as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit || bytes.len() as u64 != handle.len() {
        bail!("External evidence exceeds its byte budget or differs from its declared size");
    }
    Ok(bytes)
}

/// Allocates a unique durable evidence directory outside the checked inputs.
pub fn run_directory(base: Option<&Path>) -> Result<PathBuf> {
    let base = base
        .map(Path::to_path_buf)
        .unwrap_or_else(crate::env::artifact_base);
    std::fs::create_dir_all(&base)?;
    Ok(tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(base)?
        .keep())
}

#[cfg(test)]
#[path = "contract_tests/paths.rs"]
mod tests;
