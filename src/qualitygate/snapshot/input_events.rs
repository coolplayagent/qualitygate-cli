//! Optional Linux observation of a fresh, private execution workspace.
//!
//! Inode marks cover writes, attributes, hard links and moves. Directory
//! watches identify inputs opened by tools, including potential mappings.
//! A mapping can outlive the command and write without a modify event, so
//! every opened file stays on the byte-comparison path. Any uncertainty
//! retires observation and requests a direct check in the same budget.

use nix::sys::fanotify::{EventFFlags, Fanotify, InitFlags, MarkFlags, MaskFlags};
use rustix::{
    fd::OwnedFd,
    fs::{
        self,
        inotify::{self, CreateFlags, ReadFlags, WatchFlags},
    },
    io::Errno,
};
use std::{
    collections::{BTreeMap, HashMap},
    ffi::{OsStr, OsString},
    io::Read,
    mem::MaybeUninit,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    time::Instant,
};

const MIN_FILES: usize = 1024;
const MAX_DIRS: usize = 16_384;
const MAX_EVENTS: usize = 200_000;
const MOUNT_BYTES: usize = 1024 * 1024;
type Names = HashMap<OsString, usize>;

struct Queue {
    fd: OwnedFd,
    // None identifies a watch explicitly retired after its last input opened.
    directories: HashMap<i32, Option<Names>>,
}

pub(super) struct Observation {
    mutations: Fanotify,
    root: PathBuf,
    mounts: Vec<u8>,
    identity: (u64, u64),
    queues: Vec<Queue>,
    pub(super) opened: Vec<bool>,
}

pub(super) struct Setup<'a> {
    events: Observation,
    directories: BTreeMap<&'a Path, Names>,
}

fn mounts() -> Option<Vec<u8>> {
    let file = std::fs::File::open("/proc/self/mountinfo").ok()?;
    if fs::fstatfs(&file).ok()?.f_type != fs::PROC_SUPER_MAGIC {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MOUNT_BYTES as u64).read_to_end(&mut bytes).ok()?;
    (!bytes.is_empty() && bytes.len() < MOUNT_BYTES).then_some(bytes)
}

fn directory(root: &Path) -> Option<std::fs::File> {
    fs::openat2(
        fs::CWD,
        root,
        fs::OFlags::CLOEXEC | fs::OFlags::DIRECTORY | fs::OFlags::PATH,
        fs::Mode::empty(),
        fs::ResolveFlags::NO_SYMLINKS,
    )
    .ok()
    .map(Into::into)
}

fn identity(file: &std::fs::File) -> Option<(u64, u64)> {
    let info = file.metadata().ok()?;
    Some((info.dev(), info.ino()))
}

fn names(
    files: &BTreeMap<String, super::File>,
    deadline: Instant,
) -> Option<BTreeMap<&Path, Names>> {
    let mut dirs = BTreeMap::<&Path, Names>::new();
    for (index, name) in files.keys().enumerate() {
        if Instant::now() >= deadline {
            return None;
        }
        let leaf = Path::new(name);
        let parent = leaf.parent()?;
        if !dirs.contains_key(parent) {
            for ancestor in parent.ancestors() {
                if dirs.contains_key(ancestor) {
                    break;
                }
                if dirs.len() >= MAX_DIRS {
                    return None;
                }
                dirs.insert(ancestor, Names::new());
            }
        }
        if dirs
            .get_mut(parent)?
            .insert(leaf.file_name()?.into(), index)
            .is_some()
        {
            return None;
        }
    }
    Some(dirs)
}

impl<'a> Setup<'a> {
    /// Install inode marks before establishing the first byte/stamp baseline.
    /// The workspace has not been exposed to probes or commands yet.
    pub(super) fn begin(
        root: &Path,
        files: &'a BTreeMap<String, super::File>,
        deadline: Instant,
    ) -> Option<Self> {
        if files.len() < MIN_FILES || Instant::now() >= deadline {
            return None;
        }
        let root_dir = directory(root)?;
        let kind = fs::fstatfs(&root_dir).ok()?.f_type as u64;
        if kind != nix::libc::EXT4_SUPER_MAGIC as u64 && kind != nix::libc::TMPFS_MAGIC as u64 {
            return None;
        }
        let mounts = mounts()?;
        let mutations = Fanotify::init(
            InitFlags::FAN_NONBLOCK
                | InitFlags::FAN_CLOEXEC
                | InitFlags::from_bits_retain(nix::libc::FAN_REPORT_FID),
            EventFFlags::O_RDONLY | EventFFlags::O_CLOEXEC,
        )
        .ok()?;
        let directories = names(files, deadline)?;
        let flags = MarkFlags::FAN_MARK_ADD | MarkFlags::FAN_MARK_DONT_FOLLOW;
        let changes = MaskFlags::FAN_ATTRIB | MaskFlags::FAN_MOVE_SELF | MaskFlags::FAN_DELETE_SELF;
        for dir in directories.keys() {
            if Instant::now() >= deadline {
                return None;
            }
            let dir = if dir.as_os_str().is_empty() {
                Path::new(".")
            } else {
                *dir
            };
            mutations
                .mark(
                    flags | MarkFlags::FAN_MARK_ONLYDIR,
                    changes | MaskFlags::FAN_ONDIR,
                    &root_dir,
                    Some(dir),
                )
                .ok()?;
        }
        for name in files.keys() {
            if Instant::now() >= deadline {
                return None;
            }
            mutations
                .mark(
                    flags,
                    changes | MaskFlags::FAN_MODIFY | MaskFlags::FAN_CLOSE_WRITE,
                    &root_dir,
                    Some(Path::new(name)),
                )
                .ok()?;
        }
        Some(Self {
            directories,
            events: Observation {
                root: root.to_owned(),
                mounts,
                mutations,
                identity: identity(&root_dir)?,
                queues: Vec::new(),
                opened: vec![false; files.len()],
            },
        })
    }

    /// Start tracking opens after our own initial read, still before release
    /// of this private workspace. This avoids treating it as a tool access.
    pub(super) fn finish(mut self, deadline: Instant) -> Option<Observation> {
        self.events.queues = watch(
            &self.events.root,
            self.directories,
            self.events.opened.len(),
            deadline,
        )?;
        self.events.drain(deadline, true).then_some(self.events)
    }
}

fn watch(
    root: &Path,
    directories: BTreeMap<&Path, Names>,
    files: usize,
    deadline: Instant,
) -> Option<Vec<Queue>> {
    let mut queues = Vec::new();
    for _ in 0..files.div_ceil(8192).min(8) {
        queues.push(Queue {
            fd: inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).ok()?,
            directories: HashMap::new(),
        });
    }
    let flags = WatchFlags::DONT_FOLLOW
        | WatchFlags::ONLYDIR
        | WatchFlags::OPEN
        | WatchFlags::ATTRIB
        | WatchFlags::MODIFY
        | WatchFlags::CLOSE_WRITE
        | WatchFlags::DELETE
        | WatchFlags::DELETE_SELF
        | WatchFlags::MOVE_SELF
        | WatchFlags::MOVE
        | WatchFlags::CREATE;
    for (dir, entries) in directories {
        if Instant::now() >= deadline {
            return None;
        }
        let queue = queues.iter_mut().min_by_key(|q| q.directories.len())?;
        let wd = inotify::add_watch(&queue.fd, root.join(dir), flags).ok()?;
        if queue.directories.insert(wd, Some(entries)).is_some() {
            return None;
        }
    }
    Some(queues)
}

impl Observation {
    pub(super) fn drain(&mut self, deadline: Instant, stable: bool) -> bool {
        if Instant::now() >= deadline
            || mounts().as_ref() != Some(&self.mounts)
            || directory(&self.root).and_then(|f| identity(&f)) != Some(self.identity)
        {
            return false;
        }
        let mut budget = MAX_EVENTS;
        for queue in &mut self.queues {
            if !queue.read(&mut self.opened, stable, deadline, &mut budget) {
                return false;
            }
        }
        // Any record, including an overflow, requires direct verification.
        let mut data = [0u8; 4096];
        matches!(
            rustix::io::read(&self.mutations, &mut data),
            Err(Errno::WOULDBLOCK)
        ) && Instant::now() < deadline
    }
}

impl Queue {
    fn read(
        &mut self,
        opened: &mut [bool],
        stable: bool,
        deadline: Instant,
        budget: &mut usize,
    ) -> bool {
        let mut buffer = [MaybeUninit::uninit(); 16 * 1024];
        let mut reader = inotify::Reader::new(&self.fd, &mut buffer);
        loop {
            let event = match reader.next() {
                Ok(event) => event,
                Err(Errno::WOULDBLOCK) => return true,
                Err(_) => return false,
            };
            if *budget == 0 || Instant::now() >= deadline {
                return false;
            }
            *budget -= 1;
            let Some(slot) = self.directories.get_mut(&event.wd()) else {
                return false;
            };
            let name = event.file_name().map(|n| OsStr::from_bytes(n.to_bytes()));
            match process(slot, name, event.events(), opened, stable) {
                Action::Continue => {}
                Action::Direct => return false,
                Action::Retire => {
                    if inotify::remove_watch(&self.fd, event.wd()).is_err() {
                        return false;
                    }
                    *slot = None;
                }
            }
        }
    }
}

#[derive(PartialEq, Eq, Debug)]
enum Action {
    Continue,
    Retire,
    Direct,
}

fn process(
    slot: &mut Option<Names>,
    name: Option<&OsStr>,
    flags: ReadFlags,
    opened: &mut [bool],
    stable: bool,
) -> Action {
    if flags.intersects(
        ReadFlags::QUEUE_OVERFLOW
            | ReadFlags::UNMOUNT
            | ReadFlags::MOVE_SELF
            | ReadFlags::DELETE_SELF,
    ) {
        return Action::Direct;
    }
    let Some(entries) = slot else {
        // Events enqueued before the explicit removal can still precede IGNORED.
        return Action::Continue;
    };
    if flags.contains(ReadFlags::IGNORED) {
        return Action::Direct;
    }
    if flags.contains(ReadFlags::ISDIR) {
        return if flags.intersects(ReadFlags::MOVED_FROM | ReadFlags::MOVED_TO | ReadFlags::DELETE)
        {
            Action::Direct
        } else {
            Action::Continue
        };
    }
    let Some(name) = name else {
        return Action::Direct;
    };
    let Some(index) = entries.remove(name) else {
        return Action::Continue;
    };
    if stable || flags != ReadFlags::OPEN {
        return Action::Direct;
    }
    opened[index] = true;
    if entries.is_empty() {
        Action::Retire
    } else {
        Action::Continue
    }
}

#[cfg(test)]
#[path = "input_events_tests.rs"]
mod tests;
