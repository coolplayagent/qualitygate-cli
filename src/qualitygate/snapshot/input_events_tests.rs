use super::*;
use std::{fs as disk, time::Duration};

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(10)
}

fn inputs(names: &[&str]) -> BTreeMap<String, crate::snapshot::File> {
    names
        .iter()
        .map(|name| {
            (
                name.to_string(),
                crate::snapshot::File {
                    bytes: b"snap\n".to_vec(),
                    executable: false,
                },
            )
        })
        .collect()
}

#[test]
fn uncertain_notifications_force_direct_verification() {
    let mut opened = [false; 2];
    let names = || Some(Names::from([("a".into(), 0), ("b".into(), 1)]));
    let input = Some(OsStr::new("a"));
    for flag in [
        ReadFlags::QUEUE_OVERFLOW,
        ReadFlags::UNMOUNT,
        ReadFlags::MOVE_SELF,
        ReadFlags::DELETE_SELF,
        ReadFlags::IGNORED,
        ReadFlags::MOVED_FROM | ReadFlags::ISDIR,
        ReadFlags::MOVED_TO | ReadFlags::ISDIR,
        ReadFlags::MODIFY,
        ReadFlags::CLOSE_WRITE,
        ReadFlags::ATTRIB,
        ReadFlags::CREATE,
        ReadFlags::DELETE,
    ] {
        assert_eq!(
            process(&mut names(), input, flag, &mut opened, false),
            Action::Direct
        );
    }
    assert_eq!(
        process(&mut names(), None, ReadFlags::OPEN, &mut opened, false),
        Action::Direct
    );
    assert_eq!(
        process(&mut names(), input, ReadFlags::OPEN, &mut opened, true),
        Action::Direct
    );
    assert_eq!(
        process(&mut None, None, ReadFlags::IGNORED, &mut opened, true),
        Action::Continue
    );
    assert_eq!(
        process(
            &mut Some(Names::new()),
            None,
            ReadFlags::IGNORED,
            &mut opened,
            true
        ),
        Action::Direct
    );
    assert_eq!(
        process(
            &mut names(),
            None,
            ReadFlags::OPEN | ReadFlags::ISDIR,
            &mut opened,
            false
        ),
        Action::Continue
    );
    assert_eq!(
        process(
            &mut names(),
            Some(OsStr::new("report")),
            ReadFlags::CREATE,
            &mut opened,
            false
        ),
        Action::Continue
    );
    assert_eq!(opened, [false; 2]);
    let mut slot = names();
    for expected in [[true, false], [true, false]] {
        assert_eq!(
            process(&mut slot, input, ReadFlags::OPEN, &mut opened, false),
            Action::Continue
        );
        assert_eq!(opened, expected);
    }
    assert_eq!(
        process(
            &mut slot,
            Some(OsStr::new("b")),
            ReadFlags::OPEN,
            &mut opened,
            false
        ),
        Action::Retire
    );
    assert_eq!(opened, [true, true]);
}

#[test]
fn opened_inputs_stay_selected_across_checks_and_lost_watches_stop_reuse() {
    let files = inputs(&["a/b/one", "a/b/two", "z"]);
    let root = super::super::materialize_files(&files).unwrap();
    let root = root.path();
    let dirs = names(&files, deadline()).unwrap();
    assert_eq!(dirs.len(), 3);
    assert!(dirs[Path::new("a")].is_empty());
    assert!(Setup::begin(root, &files, deadline()).is_none());
    assert!(names(&files, Instant::now()).is_none());
    assert!(names(&inputs(&["a/b", "a//b"]), deadline()).is_none());
    assert!(watch(root, dirs.clone(), files.len(), Instant::now()).is_none());
    let queues = || {
        watch(root, dirs.clone(), files.len(), deadline())
            .unwrap()
            .remove(0)
    };
    let mut queue = queues();
    let mut seen = vec![false; files.len()];
    let mut left = 200;
    disk::write(root.join("report"), b"extra").unwrap();
    let handle = disk::File::open(root.join("a/b/two")).unwrap();
    assert!(queue.read(&mut seen, false, deadline(), &mut left));
    assert_eq!(seen, [false, true, false]);
    assert!(queue.read(&mut seen, true, deadline(), &mut left));
    drop(handle);
    disk::read(root.join("a/b/one")).unwrap();
    assert!(queue.read(&mut seen, false, deadline(), &mut left));
    assert_eq!(seen, [true, true, false]);
    assert!(queue.read(&mut seen, true, deadline(), &mut left));
    disk::read(root.join("z")).unwrap();
    assert!(!queue.read(&mut seen, true, deadline(), &mut left));
    let mut queue = queues();
    disk::read(root.join("z")).unwrap();
    assert!(!queue.read(&mut seen, false, deadline(), &mut 0));
    let mut queue = queues();
    disk::read(root.join("z")).unwrap();
    queue.directories.clear();
    assert!(!queue.read(&mut seen, false, deadline(), &mut left));
}

#[test]
fn watch_limits_and_namespace_checks_fail_closed() {
    let files = (0..MAX_DIRS)
        .map(|index| {
            (
                format!("d{index}/code"),
                crate::snapshot::File {
                    bytes: vec![],
                    executable: false,
                },
            )
        })
        .collect();
    assert!(names(&files, deadline()).is_none());
    let tmp = tempfile::tempdir().unwrap();
    assert!(Setup::begin(tmp.path(), &files, Instant::now()).is_none());
    let link = tmp.path().join("link");
    std::os::unix::fs::symlink(tmp.path(), &link).unwrap();
    assert!(directory(&link).is_none());
    assert!(Setup::begin(&link, &files, deadline()).is_none());
    assert!(directory(tmp.path()).and_then(|d| identity(&d)).is_some());
}

#[test]
fn kernel_marks_cover_hard_links_and_stale_workspace_identity_when_supported() {
    let files: BTreeMap<_, _> = (0..MIN_FILES)
        .map(|i| {
            (
                format!("dir/n{i}"),
                crate::snapshot::File {
                    bytes: b"abc".to_vec(),
                    executable: false,
                },
            )
        })
        .collect();
    let workspace = super::super::materialize_files(&files).unwrap();
    let root = workspace.path();
    let Some(setup) = Setup::begin(root, &files, deadline()) else {
        // The guard integration test below also exercises the direct path
        // on hosts without inode notifications or an eligible filesystem.
        return;
    };
    let Some(mut events) = setup.finish(deadline()) else {
        return;
    };
    assert!(!events.drain(Instant::now(), false));
    assert!(events.drain(deadline(), true));
    disk::read(root.join("dir/n0")).unwrap();
    assert!(events.drain(deadline(), false));
    assert!(events.opened[0]);
    assert!(events.drain(deadline(), true));
    events.identity.1 = events.identity.1.wrapping_add(1);
    assert!(!events.drain(deadline(), false));
    events.identity.1 = events.identity.1.wrapping_sub(1);
    let mut original = std::mem::take(&mut events.mounts);
    assert!(!events.drain(deadline(), false));
    std::mem::swap(&mut original, &mut events.mounts);
    let outside = tempfile::tempdir_in(root.parent().unwrap()).unwrap();
    let link = outside.path().join("alias");
    disk::hard_link(root.join("dir/n0"), &link).unwrap();
    assert!(!events.drain(deadline(), false));
    disk::write(link, b"xyz").unwrap();
    assert!(!events.drain(deadline(), false));
}
