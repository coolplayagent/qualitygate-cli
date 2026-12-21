use super::*;

#[test]
fn input_names_are_confined_and_the_portable_probe_checks_the_current_target() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    for name in [
        "",
        ".",
        "../file",
        "/tmp/file",
        ".Git/file",
        "a\\file",
        "nested/../file",
    ] {
        assert!(InputPath::new(dir, name).is_err(), "{name}");
    }
    let path = InputPath::new(dir, "./nested/input").unwrap();
    assert_eq!(path.path(), dir.join("nested/input"));
    assert!(path.portable_metadata().is_err());
    assert!(path.metadata().is_err());
    assert!(path.open().is_err());
    std::fs::create_dir_all(path.path()).unwrap();
    assert!(path.portable_metadata().unwrap().is_dir());
    assert!(path.open().is_err());
    std::fs::remove_dir(path.path()).unwrap();
    std::fs::write(path.path(), b"seen").unwrap();
    assert_eq!(path.portable_metadata().unwrap().len(), 4);
    assert_eq!(path.open().unwrap().1.len(), 4);
    assert_eq!(path.metadata().unwrap().len(), 4);
}

#[cfg(unix)]
#[test]
fn repeated_opens_reject_replaced_ancestors_even_when_the_leaf_inode_is_unchanged() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    std::fs::create_dir_all(dir.join("a/b")).unwrap();
    let input = InputPath::new(dir, "a/b/input").unwrap();
    std::fs::write(input.path(), b"data").unwrap();
    assert!(input.open().is_ok());
    std::fs::rename(dir.join("a"), dir.join("saved")).unwrap();
    symlink("saved", dir.join("a")).unwrap();
    assert_eq!(std::fs::read(input.path()).unwrap(), b"data");
    assert!(input.metadata().is_err());
    assert!(input.open().is_err());
    assert!(input.portable_metadata().is_err());
    std::fs::remove_file(dir.join("a")).unwrap();
    symlink("missing", dir.join("a")).unwrap();
    assert!(input.open().unwrap_err().to_string().contains("Symlinks"));
    assert!(
        input
            .portable_metadata()
            .unwrap_err()
            .to_string()
            .contains("Symlinks")
    );
}

#[cfg(target_os = "linux")]
#[test]
fn fifo_substitution_cannot_wait_for_a_writer() {
    use rustix::fs::{CWD, Mode, mkfifoat};
    let root = tempfile::tempdir().unwrap();
    let input = InputPath::new(root.path(), "source").unwrap();
    mkfifoat(CWD, input.path(), Mode::RUSR | Mode::WUSR).unwrap();
    assert!(!input.metadata().unwrap().is_file());
    assert!(!input.portable_metadata().unwrap().is_file());
    assert!(input.open().unwrap_err().to_string().contains("regular"));
}

#[test]
fn evidence_reads_bound_the_opened_file_and_reject_special_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("report");
    std::fs::write(&path, b"abcd").unwrap();
    assert_eq!(read_evidence(&path, 4).unwrap(), b"abcd");
    assert!(
        read_evidence(&path, 3)
            .unwrap_err()
            .to_string()
            .contains("byte budget")
    );
    assert!(read_evidence(dir.path(), 4).is_err());
    #[cfg(unix)]
    {
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        assert!(read_evidence(&alias, 4).is_err());
    }
    #[cfg(target_os = "linux")]
    if Path::new("/proc/self/cmdline").is_file() {
        assert!(read_evidence(Path::new("/proc/self/cmdline"), 1024).is_err());
    }
}

#[test]
fn repository_roots_keep_native_resolution_and_errors() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    assert_eq!(
        repository_root(&root.join(".")).unwrap(),
        root.canonicalize().unwrap()
    );
    let error = repository_root(&root.join("missing")).unwrap_err();
    assert_eq!(error.to_string(), "Repository root does not exist");
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::NotFound
    );
}

#[cfg(unix)]
#[test]
fn repository_roots_resolve_symlinks_before_input_confinement() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir(root.join("repository")).unwrap();
    std::os::unix::fs::symlink("repository", root.join("alias")).unwrap();
    assert_eq!(
        repository_root(&root.join("alias")).unwrap(),
        root.join("repository").canonicalize().unwrap()
    );
}

#[test]
fn paths_are_normalized_without_traversal_or_git_metadata() {
    assert_eq!(relative(Path::new("./src/lib.rs")).unwrap(), "src/lib.rs");
    for name in [
        "../outside",
        "/tmp/absolute",
        ".git/config",
        ".GIT/config",
        "src/../../x",
        "x\\y",
    ] {
        assert!(relative(Path::new(name)).is_err(), "{name}");
    }
    let root = tempfile::tempdir().unwrap();
    assert_eq!(
        confined(root.path(), Path::new("new/file")).unwrap(),
        root.path().join("new/file")
    );
}

#[test]
fn native_filesystem_paths_are_normalized_before_policy_comparison() {
    assert_eq!(
        from_native(&Path::new("src").join("lib.rs")).unwrap(),
        "src/lib.rs"
    );
    assert!(from_native(&Path::new("src").join("..").join("escape")).is_err());
}

#[cfg(windows)]
#[test]
fn displays_ordinary_windows_paths_without_verbatim_prefix() {
    assert_eq!(
        display(Path::new(r"\\?\C:\workspace\project\qualitygate.yaml")).to_string(),
        r"C:\workspace\project\qualitygate.yaml"
    );
    let reserved = Path::new(r"\\?\C:\CON\qualitygate.yaml");
    assert_eq!(
        display(reserved).to_string(),
        reserved.display().to_string()
    );
    let network = Path::new(r"\\?\UNC\server\share\qualitygate.yaml");
    assert_eq!(display(network).to_string(), network.display().to_string());
}

#[cfg(unix)]
#[test]
fn rejects_symlink_ancestors_even_when_leaf_does_not_exist() {
    let root = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink("/tmp", root.path().join("link")).unwrap();
    assert!(confined(root.path(), Path::new("link/missing")).is_err());
}
