use super::*;
use std::collections::BTreeSet;

#[test]
fn tree_digests_match_serial_framing_for_empty_and_mode_only_changes() {
    let file = File {
        bytes: vec![7; MAX_FILE_BYTES],
        executable: false,
    };
    let base = BTreeMap::from([("a".into(), file.clone()), ("b".into(), file)]);
    let mut target = base.clone();
    let before = content_digest(&base);
    let mut acquisition = limits::Acquisition::new(&Default::default()).unwrap();
    for executable in [false, true] {
        target.get_mut("b").unwrap().executable = executable;
        let changes = compare_files(&base, &target);
        assert_eq!(changes.is_empty(), !executable);
        let after = content_digest(&target);
        assert_eq!(before != after, executable);
        for jobs in [1, 2, 4] {
            acquisition.options.jobs = jobs;
            let digests = tree_digests(&base, &target, &changes, &acquisition).unwrap();
            assert_eq!(digests, (before.clone(), after.clone()));
        }
    }
    acquisition.deadline = std::time::Instant::now();
    assert!(tree_digests(&base, &target, &compare_files(&base, &target), &acquisition).is_err());
}

#[test]
fn streamed_verification_matches_the_original_wire_identity() {
    let changes = BTreeMap::from([
        (
            "src/引号\".go".to_owned(),
            Change {
                kind: "renamed".into(),
                old_path: Some("source/old.go".into()),
                added_lines: (1..=32_768).collect(),
                removed_lines: BTreeSet::from([1, 9, 324]),
            },
        ),
        (
            "a.rs".to_owned(),
            Change {
                kind: "added".into(),
                old_path: None,
                added_lines: BTreeSet::from([2]),
                removed_lines: BTreeSet::new(),
            },
        ),
    ]);
    let mut scope = crate::domain::check_scope::ScopeEvidence {
        changed_lines: 32_769,
        changed_files: changes.keys().cloned().collect(),
        exclude: vec!["out/**".to_owned()],
        excluded_paths: vec!["out/image.jpg".to_owned()],
        execution_context_digest: digest(b"current"),
        ..Default::default()
    };
    scope.resource_exclusions.record(
        "out/image.jpg",
        crate::domain::resource_exclusions::Reason::Explicit,
        MAX_FILES,
    );
    let base_context = digest(b"base");
    for mode in [
        crate::domain::check_scope::CheckScope::Delivery,
        crate::domain::check_scope::CheckScope::Repository,
    ] {
        scope.mode = mode;
        for path_filter in [None, Some("src")] {
            let context = &scope.execution_context_digest;
            let original = serde_json::json!({
                "context": context, "base_context": base_context,
                "scope": scope, "path_filter": path_filter, "changes": changes,
            });
            let verification = Verification {
                context,
                base_context: &base_context,
                scope: &scope,
                path_filter,
                changes: &changes,
            };
            assert_eq!(
                verification.digest(None).unwrap(),
                digest(&serde_json::to_vec(&original).unwrap())
            );
            assert!(
                verification
                    .digest(Some(std::time::Instant::now()))
                    .is_err()
            );
        }
    }
}

#[cfg(windows)]
#[test]
fn materialization_rejects_native_case_aliases_before_execution() {
    let files = ["source.txt", "SOURCE.txt"]
        .map(|name| {
            (
                name.into(),
                File {
                    bytes: vec![],
                    executable: false,
                },
            )
        })
        .into();
    assert!(materialize_files(&files).is_err());
}

#[test]
fn materialization_rejects_file_directory_collisions() {
    let files = ["parent", "parent/source.txt"]
        .map(|name| {
            (
                name.into(),
                File {
                    bytes: vec![],
                    executable: false,
                },
            )
        })
        .into();
    assert!(materialize_files(&files).is_err());
}

#[tokio::test]
async fn parallel_materialization_and_input_guards_cover_every_file() {
    let files: BTreeMap<_, _> = (0..128)
        .map(|index| {
            (
                format!("group-{}/file-{index:03}", index % 2),
                File {
                    bytes: format!("frozen input {index}\n").into_bytes(),
                    executable: index % 7 == 0,
                },
            )
        })
        .collect();
    let workspace = materialize_files(&files).unwrap();
    for (name, file) in &files {
        let path = workspace.path().join(name);
        assert_eq!(std::fs::read(&path).unwrap(), file.bytes);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o111 != 0,
                file.executable
            );
        }
    }
    let guard = InputGuard::new(workspace.path(), files.clone())
        .await
        .unwrap();
    guard.verify().await.unwrap();
    let (name, original) = files.last_key_value().unwrap();
    let path = workspace.path().join(name);
    assert_attributes_remain_invalid_after_restoration(&guard, &path).await;
    assert_eq!(std::fs::read(&path).unwrap(), original.bytes);
    let mut unsafe_files = files;
    unsafe_files.insert(
        "../escape".into(),
        File {
            bytes: vec![],
            executable: false,
        },
    );
    assert!(materialize_files(&unsafe_files).is_err());
}

async fn assert_attributes_remain_invalid_after_restoration(guard: &InputGuard, path: &Path) {
    let permissions = std::fs::metadata(path).unwrap().permissions();
    let mut changed = permissions.clone();
    changed.set_readonly(true);
    std::fs::set_permissions(path, changed).unwrap();
    let invalid = guard.verify().await;
    std::fs::set_permissions(path, permissions).unwrap();
    assert!(invalid.is_err());
    assert!(guard.verify().await.is_err());
}

#[cfg(unix)]
#[test]
fn materialized_workspaces_expose_physical_paths_and_keep_cleanup_ownership() {
    let root = tempfile::tempdir().unwrap();
    let physical = root.path().join("physical");
    std::fs::create_dir(&physical).unwrap();
    let alias = root.path().join("alias");
    std::os::unix::fs::symlink(&physical, &alias).unwrap();
    let temporary = tempfile::Builder::new()
        .prefix("workspace-")
        .tempdir_in(&alias)
        .unwrap();
    let logical = temporary.path().to_owned();
    let workspace = Materialized::new(temporary).unwrap();
    let path = workspace.path().to_owned();
    assert!(path.starts_with(dunce::canonicalize(&physical).unwrap()));
    assert_eq!(path, dunce::canonicalize(&logical).unwrap());
    std::fs::write(workspace.path().join("source"), "checked bytes").unwrap();
    assert_eq!(
        std::fs::read_to_string(logical.join("source")).unwrap(),
        "checked bytes"
    );
    drop(workspace);
    assert!(!path.exists());
    assert!(!logical.exists());
}

async fn repository() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    run_git(root.path(), &["init", "-q"], None).await.unwrap();
    run_git(root.path(), &["config", "user.name", "Fixture"], None)
        .await
        .unwrap();
    run_git(
        root.path(),
        &["config", "user.email", "fixture@example.invalid"],
        None,
    )
    .await
    .unwrap();
    std::fs::write(root.path().join("file.txt"), "old\n").unwrap();
    run_git(root.path(), &["add", "."], None).await.unwrap();
    run_git(root.path(), &["commit", "-qm", "initial"], None)
        .await
        .unwrap();
    root
}

#[tokio::test]
async fn final_comparison_rereads_all_paths_and_preserves_scope_and_failures() {
    let repo = repository().await;
    let root = repo.path();
    let selection = Selection::Worktree {
        base: "HEAD".into(),
    };
    let options = CaptureOptions {
        scope: crate::domain::check_scope::CheckScope::Delivery,
        path_filter: Some("file.txt".into()),
        exclude: vec!["output/**".into()],
        protected_paths: vec!["file.txt".into()],
        ..Default::default()
    };
    let other = root.join("other.bin");
    std::fs::write(&other, b"a\0b").unwrap();
    std::fs::write(root.join("notes.pdf"), "excluded").unwrap();
    let original = Arc::new(
        capture_with_options(root, &selection, &options)
            .await
            .unwrap(),
    );
    let verify = |options: &CaptureOptions| {
        let options = options.clone();
        let original = Arc::clone(&original);
        let selection = &selection;
        async move { source_unchanged(root, selection, &options, original).await }
    };
    assert!(verify(&options).await.unwrap());
    std::fs::write(root.join("notes.pdf"), "still excluded").unwrap();
    assert!(verify(&options).await.unwrap());
    std::fs::write(root.join("another.pdf"), "new excluded path").unwrap();
    assert!(!verify(&options).await.unwrap());
    std::fs::remove_file(root.join("another.pdf")).unwrap();
    for changed in [
        CaptureOptions {
            path_filter: None,
            ..options.clone()
        },
        CaptureOptions {
            protected_paths: vec![],
            ..options.clone()
        },
        CaptureOptions {
            exclude: vec![],
            ..options.clone()
        },
        CaptureOptions {
            scope: crate::domain::check_scope::CheckScope::Repository,
            ..options.clone()
        },
        CaptureOptions {
            unstructured_documents: crate::domain::resource_exclusions::Policy {
                retain: vec!["unused.pdf".into()],
                ..Default::default()
            },
            ..options.clone()
        },
    ] {
        assert!(!verify(&changed).await.unwrap());
    }
    // An unchanged count and length, or a path outside feedback selection,
    // cannot hide a new input or a byte change.
    let renamed = root.join("moved.bin");
    std::fs::rename(&other, &renamed).unwrap();
    assert!(!verify(&options).await.unwrap());
    std::fs::remove_file(&renamed).unwrap();
    assert!(!verify(&options).await.unwrap());
    std::fs::write(&other, b"b\0a").unwrap();
    assert!(!verify(&options).await.unwrap());
    std::fs::write(&other, b"a\0b").unwrap();
    assert!(verify(&options).await.unwrap());
    let insufficient = CaptureOptions {
        max_bytes: 2,
        ..options.clone()
    };
    assert!(
        verify(&insufficient)
            .await
            .unwrap_err()
            .to_string()
            .contains("Snapshot exceeds")
    );
    let expired = CaptureOptions {
        timeout: std::time::Duration::from_nanos(1),
        ..options
    };
    assert!(
        verify(&expired)
            .await
            .unwrap_err()
            .to_string()
            .contains("timed out")
    );
}

#[tokio::test]
async fn final_comparison_checks_index_modes_and_reresolves_commits_with_identical_files() {
    let repo = repository().await;
    let root = repo.path();
    let original = resolve_commit(root, "HEAD").await.unwrap();
    std::fs::copy(root.join("file.txt"), root.join("alias.txt")).unwrap();
    run_git(root, &["add", "."], None).await.unwrap();
    let options = CaptureOptions::default();
    let index = Arc::new(capture(root, &Selection::Staged).await.unwrap());
    let same_index = || source_unchanged(root, &Selection::Staged, &options, Arc::clone(&index));
    std::fs::write(root.join("alias.txt"), "dirty\n").unwrap();
    assert!(same_index().await.unwrap());
    let chmod = if index.files["alias.txt"].executable {
        "--chmod=-x"
    } else {
        "--chmod=+x"
    };
    run_git(root, &["update-index", chmod, "alias.txt"], None)
        .await
        .unwrap();
    assert!(!same_index().await.unwrap());
    run_git(root, &["commit", "-qm", "two paths"], None)
        .await
        .unwrap();
    let diff = Selection::Diff {
        base: original,
        head: "HEAD".into(),
    };
    let committed = Arc::new(capture(root, &diff).await.unwrap());
    let same_diff = || source_unchanged(root, &diff, &options, Arc::clone(&committed));
    assert!(same_diff().await.unwrap());
    run_git(
        root,
        &["commit", "--allow-empty", "-qm", "same files"],
        None,
    )
    .await
    .unwrap();
    let moved = capture(root, &diff).await.unwrap();
    assert_eq!(
        committed.identity.content_digest,
        moved.identity.content_digest
    );
    assert_eq!(
        committed.identity.verification_digest,
        moved.identity.verification_digest
    );
    assert!(!same_diff().await.unwrap());
}

#[tokio::test]
async fn derived_baseline_preserves_binding_and_isolates_shared_execution_inputs() {
    use std::sync::Arc;
    let root = repository().await;
    std::fs::write(root.path().join("retired.txt"), "base only\n").unwrap();
    run_git(root.path(), &["add", "."], None).await.unwrap();
    run_git(root.path(), &["commit", "-qm", "base inventory"], None)
        .await
        .unwrap();
    let base_commit = resolve_commit(root.path(), "HEAD").await.unwrap();
    std::fs::remove_file(root.path().join("retired.txt")).unwrap();
    std::fs::write(root.path().join("current.txt"), "current only\n").unwrap();
    std::fs::write(root.path().join("file.txt"), "current\n").unwrap();
    run_git(root.path(), &["add", "."], None).await.unwrap();
    run_git(root.path(), &["commit", "-qm", "current inventory"], None)
        .await
        .unwrap();
    let mut captured = capture(
        root.path(),
        &Selection::Diff {
            base: base_commit.clone(),
            head: "HEAD".into(),
        },
    )
    .await
    .unwrap();
    captured.path_filter = Some("file.txt".into());
    captured.identity.merge_request = Some(crate::domain::MergeRequest {
        provider: "github".into(),
        url: "https://example.invalid/repo/pull/1".into(),
        repository: "fixture/repo".into(),
        number: 1,
        source_branch: "topic".into(),
        target_branch: "main".into(),
        source_head: captured.identity.head.clone(),
        target_head: base_commit.clone(),
        merge_base: base_commit.clone(),
        api_response_digests: vec![digest(b"fixture metadata")],
    });
    let source = Arc::new(captured);
    let original = serde_json::to_value(&source.identity).unwrap();
    assert!(!source.changes.is_empty() && !source.commits.is_empty());
    let base = Arc::new(baseline(Arc::clone(&source)).await.unwrap());
    assert_eq!(base.identity.mode, "baseline");
    assert_eq!(base.identity.head, base_commit);
    assert_eq!(base.identity.base, base_commit);
    assert!(base.identity.merge_request.is_none());
    assert_ne!(
        base.identity.verification_digest,
        source.identity.verification_digest
    );
    assert_eq!(
        base.identity.content_digest,
        content_digest(&source.base_files)
    );
    assert!(base.changes.is_empty() && base.commits.is_empty());
    assert_eq!(base.root, source.root);
    assert_eq!(base.path_filter, source.path_filter);
    assert_eq!(
        serde_json::to_value(&base.scope_evidence).unwrap(),
        serde_json::to_value(&source.scope_evidence).unwrap()
    );
    assert_eq!(
        content_digest(&base.base_files),
        base.identity.content_digest
    );
    assert_eq!(base.files["file.txt"].bytes, b"old\n");
    assert!(base.files.contains_key("retired.txt"));
    assert!(!base.files.contains_key("current.txt"));
    let old_workspace = materialize_shared(Arc::clone(&base)).await.unwrap();
    let old_guard = InputGuard::for_snapshot(old_workspace.path(), Arc::clone(&base))
        .await
        .unwrap();
    let new_workspace = materialize_shared(Arc::clone(&source)).await.unwrap();
    let current_file = new_workspace.path().join("file.txt");
    std::fs::write(&current_file, "altered\n").unwrap();
    assert!(
        InputGuard::for_snapshot(new_workspace.path(), Arc::clone(&source))
            .await
            .is_err()
    );
    std::fs::write(&current_file, "current\n").unwrap();
    let new_guard = InputGuard::for_snapshot(new_workspace.path(), Arc::clone(&source))
        .await
        .unwrap();
    assert_eq!(old_guard.digest, base.identity.content_digest);
    assert_eq!(new_guard.digest, source.identity.content_digest);
    let old_file = old_workspace.path().join("file.txt");
    assert_eq!(std::fs::read(&old_file).unwrap(), b"old\n");
    assert_attributes_remain_invalid_after_restoration(&old_guard, &old_file).await;
    new_guard.verify().await.unwrap();
    assert_eq!(
        std::fs::read(new_workspace.path().join("file.txt")).unwrap(),
        b"current\n"
    );
    assert_eq!(serde_json::to_value(&source.identity).unwrap(), original);
    assert_eq!(source.base_files["file.txt"].bytes, b"old\n");
}

#[tokio::test]
async fn revision_pins_expire_between_acquisitions_and_cannot_be_raw_tree_arguments() {
    let root = repository().await;
    let root = root.path();
    let mut original = git::Revisions::new(root);
    let head = original.resolve("HEAD").await.unwrap();
    let acquisition = limits::Acquisition::new(&CaptureOptions::default()).unwrap();
    for invalid in ["HEAD", "--help", "abcd", &"g".repeat(40)] {
        assert!(
            git::read_tree(root, invalid, &acquisition, Capture)
                .await
                .is_err()
        );
    }
    assert!(original.resolve("missing").await.is_err());
    run_git(root, &["commit", "--allow-empty", "-qm", "new head"], None)
        .await
        .unwrap();
    assert_eq!(original.resolve("HEAD").await.unwrap(), head);
    let current = capture(
        root,
        &Selection::Worktree {
            base: "HEAD".into(),
        },
    )
    .await
    .unwrap();
    assert_ne!(current.identity.head, head);
    assert_eq!(current.identity.base, current.identity.head);
    assert!(current.commits.is_empty());
    let changed = capture(
        root,
        &Selection::Diff {
            base: head,
            head: "HEAD".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(changed.commits.len(), 1);
    assert!(changed.commits[0].1.contains("new head"));
}

#[cfg(unix)]
#[tokio::test]
async fn capture_and_preflights_preserve_whitespace_at_the_repository_boundary() {
    let parent = tempfile::tempdir().unwrap();
    let mut directory = parent.path().join("project");
    std::fs::rename(repository().await.path(), &directory).unwrap();
    let expected = resolve_commit(&directory, "HEAD").await.unwrap();
    let selection = Selection::Worktree {
        base: "HEAD".into(),
    };
    for suffix in [" ", "\t", "\r", "\n", "\u{2002}"] {
        let selected = parent.path().join(format!("project{suffix}"));
        std::fs::rename(&directory, &selected).unwrap();
        directory = selected;
        let snapshot = capture(&directory, &selection).await.unwrap();
        assert_eq!(snapshot.root, directory.canonicalize().unwrap());
        assert_eq!(snapshot.identity.head, expected);
        assert_eq!(snapshot.files["file.txt"].bytes, b"old\n");
        assert_eq!(preflight::inspect(&directory).await.unwrap().head, expected);
        let reads = selected_preflight::inspect(
            &directory,
            &selection,
            &CaptureOptions::default(),
            &[],
            Some("HEAD"),
        )
        .await
        .unwrap();
        assert_eq!(reads.len(), 3);
        assert!(
            reads
                .iter()
                .all(|row| row.reference == expected && row.total_bytes == 4)
        );
    }
}

#[tokio::test]
async fn literal_bootstrap_preserves_untracked_and_deleted_inputs_and_full_inventory() {
    let root = repository().await;
    let root = root.path();
    std::fs::create_dir(root.join("meta")).unwrap();
    std::fs::write(root.join("meta/task.yaml"), "local\n").unwrap();
    std::fs::write(root.join("file.txt.other"), "other\n").unwrap();
    std::fs::remove_file(root.join("file.txt")).unwrap();
    let options = CaptureOptions {
        include: Some(vec!["file.txt".into(), "meta/task.yaml".into()]),
        ..Default::default()
    };
    let worktree = Selection::Worktree {
        base: "HEAD".into(),
    };
    let boot = capture_with_options(root, &worktree, &options)
        .await
        .unwrap();
    assert_eq!(boot.base_files["file.txt"].bytes, b"old\n");
    assert_eq!(boot.changes["file.txt"].kind, "deleted");
    assert_eq!(boot.files["meta/task.yaml"].bytes, b"local\n");
    assert_eq!(boot.files.len(), 1);
    assert!(boot.scope_evidence.excluded_paths.is_empty());
    let staged = capture_with_options(root, &Selection::Staged, &options)
        .await
        .unwrap();
    assert_eq!(staged.files.len(), 1);
    assert_eq!(staged.files["file.txt"].bytes, b"old\n");
    let full = capture(root, &worktree).await.unwrap();
    assert_eq!(full.files["file.txt.other"].bytes, b"other\n");
    let glob = capture_with_options(
        root,
        &worktree,
        &CaptureOptions {
            include: Some(vec!["**/*.yaml".into()]),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(glob.base_files.is_empty());
    assert_eq!(glob.identity.content_digest, boot.identity.content_digest);
}

#[tokio::test]
async fn staged_snapshot_uses_index_bytes_and_worktree_includes_untracked_files() {
    let root = repository().await;
    std::fs::write(root.path().join("file.txt"), "staged\n").unwrap();
    run_git(root.path(), &["add", "."], None).await.unwrap();
    std::fs::write(root.path().join("file.txt"), "working\n").unwrap();
    std::fs::write(root.path().join("new file.txt"), "untracked\n").unwrap();
    let staged = capture(root.path(), &Selection::Staged).await.unwrap();
    assert_eq!(staged.files["file.txt"].bytes, b"staged\n");
    assert!(!staged.files.contains_key("new file.txt"));
    let working = capture(
        root.path(),
        &Selection::Worktree {
            base: "HEAD".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(working.files["file.txt"].bytes, b"working\n");
    assert!(working.files.contains_key("new file.txt"));
    assert_ne!(
        staged.identity.content_digest,
        working.identity.content_digest
    );
    let isolated = materialize(&staged).await.unwrap();
    assert_eq!(
        std::fs::read(isolated.path().join("file.txt")).unwrap(),
        b"staged\n"
    );
}

#[tokio::test]
async fn commit_snapshots_ignore_dirty_files_and_collect_messages() {
    let root = repository().await;
    let base = resolve_commit(root.path(), "HEAD").await.unwrap();
    std::fs::write(root.path().join("file.txt"), "committed\n").unwrap();
    run_git(root.path(), &["commit", "-qam", "[ID]fix: change"], None)
        .await
        .unwrap();
    std::fs::write(root.path().join("file.txt"), "dirty\n").unwrap();
    let snapshot = capture(
        root.path(),
        &Selection::Diff {
            base,
            head: "HEAD".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(snapshot.files["file.txt"].bytes, b"committed\n");
    assert!(snapshot.commits[0].1.contains("[ID]fix: change"));
    assert_eq!(snapshot.changes["file.txt"].added_lines, [1].into());
    assert!(resolve_commit(root.path(), "--help").await.is_err());
    assert!(resolve_commit(root.path(), "missing-ref").await.is_err());
}

#[test]
fn changed_rows_keep_physical_lf_coordinates_and_exact_bytes() {
    let files = |bytes: &[u8]| {
        BTreeMap::from([(
            "src/lib.rs".into(),
            File {
                bytes: bytes.to_vec(),
                executable: false,
            },
        )])
    };
    for (before, after, lines) in [
        (&b"a\rb\r\nold\n"[..], &b"a\rb\r\nnew\n"[..], vec![2]),
        (b"a\nb", b"a\nb\n", vec![2]),
        (b"a\r\nb", b"a\nb", vec![1]),
        (b"\xff\nok", b"\xfe\nok", vec![1]),
        (b"\xff\nok", "\u{fffd}\nok".as_bytes(), vec![1]),
        (b"a\r\nb\n", b"a\r\nb\n\n", vec![3]),
    ] {
        let changes = compare_files(&files(before), &files(after));
        assert_eq!(
            changes["src/lib.rs"].added_lines,
            lines.iter().copied().collect()
        );
        let reverse = compare_files(&files(after), &files(before));
        assert_eq!(
            reverse["src/lib.rs"].removed_lines,
            lines.into_iter().collect()
        );
    }
    let new = files(b"a\rb\r\nb\n\nend");
    assert_eq!(
        compare_files(&BTreeMap::new(), &new)["src/lib.rs"].added_lines,
        (1..=4).collect()
    );
    assert_eq!(
        compare_files(&new, &files(b""))["src/lib.rs"].removed_lines,
        (1..=4).collect()
    );
}

#[test]
fn changed_rows_match_text_diff_for_repeated_lines_and_sparse_edits() {
    use similar::{ChangeTag, TextDiff};
    let files = |text: &str| {
        BTreeMap::from([(
            "a.txt".into(),
            File {
                bytes: text.as_bytes().to_vec(),
                executable: false,
            },
        )])
    };
    let old = "a\nb\r\nc\nd\na\n".repeat(61);
    for position in [0, 5, 90, 163, 298, 305] {
        for replacement in ["", "a\n", "b\r\nc\n", "new line\nsecond\n"] {
            let new = old
                .split_inclusive('\n')
                .take(position)
                .chain([replacement])
                .chain(old.split_inclusive('\n').skip(position + 3))
                .collect::<String>();
            if old == new {
                continue;
            }
            let diff = TextDiff::from_lines(&old, &new);
            let expected = |tag| {
                diff.iter_all_changes()
                    .filter(|change| change.tag() == tag)
                    .map(|change| change.old_index().or(change.new_index()).unwrap() + 1)
                    .collect::<BTreeSet<_>>()
            };
            let changes = compare_files(&files(&old), &files(&new));
            assert_eq!(changes["a.txt"].added_lines, expected(ChangeTag::Insert));
            assert_eq!(changes["a.txt"].removed_lines, expected(ChangeTag::Delete));
        }
    }
}

#[test]
fn rename_is_not_new_content_and_digest_includes_path_and_mode() {
    let file = File {
        bytes: b"same\n".to_vec(),
        executable: false,
    };
    let base: BTreeMap<_, _> = [("old".into(), file.clone())].into();
    let mut head: BTreeMap<_, _> = [("new".into(), file)].into();
    let changed = changes::compare(&base, &head);
    assert_eq!(changed["new"].kind, "renamed");
    assert!(changed["new"].added_lines.is_empty());
    assert_eq!(changed.len(), 1);
    assert_ne!(content_digest(&base), content_digest(&head));
    let before = content_digest(&head);
    head.get_mut("new").unwrap().executable = true;
    assert_ne!(before, content_digest(&head));
}

#[test]
fn rename_sources_are_consumed_once_in_path_order() {
    for bytes in [b"same\nagain\n".as_slice(), b"", b"binary\0content"] {
        let file = File {
            bytes: bytes.to_vec(),
            executable: false,
        };
        let mut base: BTreeMap<_, _> = (0..3)
            .map(|index| (format!("old/{index}"), file.clone()))
            .collect();
        base.insert("unchanged".into(), file.clone());
        for count in 0..=5 {
            let mut head: BTreeMap<_, _> = (0..count)
                .rev()
                .map(|index| (format!("new/{index}"), file.clone()))
                .collect();
            head.insert("unchanged".into(), file.clone());
            if let Some(first) = head.get_mut("new/0") {
                first.executable = true;
            }
            let changes = changes::compare(&base, &head);
            assert_eq!(changes.len(), count.max(3));
            assert!(!changes.contains_key("unchanged"));
            for index in 0..count {
                let change = &changes[&format!("new/{index}")];
                assert!(change.removed_lines.is_empty());
                if index < 3 {
                    assert_eq!(change.kind, "renamed");
                    assert_eq!(change.old_path, Some(format!("old/{index}")));
                    assert!(change.added_lines.is_empty());
                } else {
                    assert_eq!(change.kind, "added");
                    assert_eq!(change.old_path, None);
                    let lines = if bytes.contains(&0) || bytes.is_empty() {
                        BTreeSet::new()
                    } else {
                        [1, 2].into()
                    };
                    assert_eq!(change.added_lines, lines);
                }
            }
            for index in count..3 {
                let change = &changes[&format!("old/{index}")];
                assert_eq!(change.kind, "deleted");
                assert_eq!(change.old_path, Some(format!("old/{index}")));
                assert!(change.added_lines.is_empty());
            }
        }
    }
}

#[tokio::test]
async fn deleted_files_and_path_boundaries_are_explicit() {
    let root = repository().await;
    std::fs::remove_file(root.path().join("file.txt")).unwrap();
    let snapshot = capture(
        root.path(),
        &Selection::Path {
            path: "src".into(),
            base: "HEAD".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(snapshot.changes["file.txt"].kind, "deleted");
    assert!(snapshot.includes("src/lib.rs"));
    assert!(!snapshot.includes("src-other/lib.rs"));
}

#[tokio::test]
async fn acquisition_budgets_timeout_and_filtered_scope_remain_explicit() {
    let root = repository().await;
    let mut options = CaptureOptions {
        max_bytes: 3,
        jobs: 1,
        ..CaptureOptions::default()
    };
    for selection in [
        Selection::Staged,
        Selection::Worktree {
            base: "HEAD".into(),
        },
    ] {
        let error = capture_with_options(root.path(), &selection, &options)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("Snapshot exceeds"), "{error:#}");
    }
    options.max_bytes = 100;
    options.jobs = 0;
    assert!(
        capture_with_options(root.path(), &Selection::Staged, &options)
            .await
            .is_err()
    );
    options.jobs = 17;
    assert!(options.validate().is_err());
    options.jobs = 4;
    options.timeout = std::time::Duration::ZERO;
    assert!(options.validate().is_err());
    options.timeout = std::time::Duration::from_secs(3601);
    assert!(options.validate().is_err());
    options.timeout = std::time::Duration::from_nanos(1);
    let error = capture_with_options(root.path(), &Selection::Staged, &options)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("timed out"), "{error:#}");
    options = CaptureOptions {
        path_filter: Some("src".into()),
        ..CaptureOptions::default()
    };
    let captured = capture_with_options(root.path(), &Selection::Staged, &options)
        .await
        .unwrap();
    assert_eq!(captured.identity.mode, "staged");
    assert!(!captured.includes("file.txt"));
    assert!(captured.files.contains_key("file.txt"));
    options.path_filter = Some("../escape".into());
    assert!(
        capture_with_options(root.path(), &Selection::Staged, &options)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn oversized_committed_objects_fail_preflight_and_worktree_limits_are_bounded() {
    let root = repository().await;
    std::fs::write(root.path().join("large"), vec![0; MAX_FILE_BYTES + 1]).unwrap();
    run_git(root.path(), &["add", "."], None).await.unwrap();
    for selection in [
        Selection::Staged,
        Selection::Worktree {
            base: "HEAD".into(),
        },
    ] {
        let error = capture(root.path(), &selection).await.unwrap_err();
        assert!(error.to_string().contains("File exceeds"), "{error:#}");
        assert!(!error.to_string().contains("output capture"));
    }
}

#[tokio::test]
async fn git_and_worktree_readers_share_the_acquisition_limit_and_release_on_cancellation() {
    let root = repository().await;
    let base = git::resolve_commit(root.path(), "HEAD").await.unwrap();
    let acquisition = limits::Acquisition::new(&CaptureOptions {
        jobs: 1,
        ..CaptureOptions::default()
    })
    .unwrap();
    let held = acquisition.permits.acquire().await.unwrap();
    for index in [true, false] {
        let read = async {
            if index {
                let [_, target] =
                    git::read_pair(root.path(), &base, None, &acquisition, Capture).await?;
                Ok(target)
            } else {
                worktree::read(root.path(), &acquisition, Capture).await
            }
        };
        // Occupying the same semaphore must block both readers even though
        // listing commands are free to complete. Dropping each timeout cancels it.
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(50), read)
                .await
                .is_err()
        );
    }
    drop(held);
    let ([_, index], worktree) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::try_join!(
            git::read_pair(root.path(), &base, None, &acquisition, Capture),
            worktree::read(root.path(), &acquisition, Capture)
        )
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(content_digest(&index), content_digest(&worktree));
    assert_eq!(acquisition.permits.available_permits(), 1);
}

#[test]
fn expired_mapping_and_hashing_deadlines_never_return_partial_evidence() {
    let files = [(
        "file".into(),
        File {
            bytes: b"hello\n".to_vec(),
            executable: false,
        },
    )]
    .into();
    let deadline = Some(std::time::Instant::now());
    assert!(
        changes::compare_until(&BTreeMap::new(), &files, deadline)
            .unwrap_err()
            .to_string()
            .contains("timed out")
    );
    assert!(
        content_digest_until(&files, deadline)
            .unwrap_err()
            .to_string()
            .contains("timed out")
    );
    let deadline = Some(std::time::Instant::now() + std::time::Duration::from_secs(10));
    assert_eq!(
        content_digest_until(&files, deadline).unwrap(),
        content_digest(&files)
    );
    assert_eq!(
        changes::compare_until(&BTreeMap::new(), &files, deadline).unwrap()["file"].added_lines,
        [1].into()
    );
}
