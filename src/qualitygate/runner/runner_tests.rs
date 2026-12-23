use super::*;

#[tokio::test]
async fn stdout_reservation_neither_truncates_replies_nor_raises_stream_limits() {
    let root = tempfile::tempdir().unwrap();
    let argv = ["git".to_owned(), "--version".to_owned()];
    let overrides = std::collections::BTreeMap::new();
    let run = |capacity| {
        capture_with_stdout_capacity(
            &argv,
            root.path(),
            None,
            Duration::from_secs(5),
            &overrides,
            capacity,
        )
    };
    let reserved = run(4096).await.unwrap();
    assert!(reserved.stdout.capacity() >= 4096);
    assert!(reserved.stdout.starts_with(b"git version "));
    assert_eq!(run(1).await.unwrap().stdout, reserved.stdout);
    assert!(run(MAX_OUTPUT_BYTES + 1).await.is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn scoped_environment_does_not_modify_subsequent_processes_and_rejects_oversized_inputs() {
    let directory = tempfile::tempdir().unwrap();
    let argv = vec![
        "sh".into(),
        "-c".into(),
        "printf %s \"$QUALITYGATE_RUNNER_SCOPED_EVIDENCE\"".into(),
    ];
    let before = capture(&argv, directory.path(), None, Duration::from_secs(2))
        .await
        .unwrap();
    let overrides = std::collections::BTreeMap::from([(
        "QUALITYGATE_RUNNER_SCOPED_EVIDENCE".into(),
        "isolated-parser".into(),
    )]);
    let output = capture_with_env(
        &argv,
        directory.path(),
        None,
        Duration::from_secs(2),
        &overrides,
    )
    .await
    .unwrap();
    assert_eq!(output.stdout, b"isolated-parser");
    let after = capture(&argv, directory.path(), None, Duration::from_secs(2))
        .await
        .unwrap();
    assert_eq!(before.stdout, after.stdout);
    for (key, value) in [
        ("bad=key".into(), "value".into()),
        ("KEY".into(), "v".repeat(65_537)),
    ] {
        assert!(
            capture_with_env(
                &argv,
                directory.path(),
                None,
                Duration::from_secs(2),
                &std::collections::BTreeMap::from([(key, value)])
            )
            .await
            .is_err()
        );
    }
}

#[tokio::test]
async fn rejects_missing_executable_and_empty_argv() {
    let root = tempfile::tempdir().unwrap();
    assert!(
        capture(&[], root.path(), None, Duration::from_secs(1))
            .await
            .is_err()
    );
    assert!(
        capture(
            &["qualitygate-no-such-executable".into()],
            root.path(),
            None,
            Duration::from_secs(1)
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn output_budget_is_enforced() {
    let mut bytes = Vec::new();
    assert!(
        read_bounded(&vec![b'x'; MAX_OUTPUT_BYTES + 1][..], &mut bytes)
            .await
            .is_err()
    );
    bytes.clear();
    read_bounded(&b"small"[..], &mut bytes).await.unwrap();
    assert_eq!(bytes, b"small");
}

#[cfg(unix)]
#[tokio::test]
async fn captures_both_streams_input_and_exit_status() {
    let root = tempfile::tempdir().unwrap();
    let output = capture(
        &[
            "sh".into(),
            "-c".into(),
            "cat; printf problem >&2; exit 7".into(),
        ],
        root.path(),
        Some(b"input".to_vec()),
        Duration::from_secs(2),
    )
    .await
    .unwrap();
    assert_eq!(output.stdout, b"input");
    assert_eq!(output.stderr, b"problem");
    assert_eq!(output.exit_code, Some(7));
    assert!(!output.timed_out);
}

#[cfg(unix)]
#[tokio::test]
async fn child_group_sigterm_does_not_terminate_the_runner_or_its_next_command() {
    let root = tempfile::tempdir().unwrap();
    let interrupted = capture(
        &[
            "sh".into(),
            "-c".into(),
            "printf started; kill -TERM 0".into(),
        ],
        root.path(),
        None,
        Duration::from_secs(2),
    )
    .await
    .unwrap();
    assert_eq!(interrupted.stdout, b"started");
    assert_eq!(interrupted.exit_code, None);
    assert!(!interrupted.timed_out);
    assert!(interrupted.capture_error.is_none());

    let completed = capture(
        &["sh".into(), "-c".into(), "printf survived".into()],
        root.path(),
        None,
        Duration::from_secs(2),
    )
    .await
    .unwrap();
    assert_eq!(completed.exit_code, Some(0));
    assert_eq!(completed.stdout, b"survived");
}

#[cfg(unix)]
#[tokio::test]
async fn closed_stdin_is_incomplete_even_when_the_child_exits_successfully() {
    let root = tempfile::tempdir().unwrap();
    let output = capture(
        &["sh".into(), "-c".into(), "exec 0<&-; exit 0".into()],
        root.path(),
        Some(vec![b'x'; 2 * 1024 * 1024]),
        Duration::from_secs(5),
    )
    .await
    .unwrap();
    assert!(!output.timed_out);
    assert!(output.capture_error.is_some());
    assert_eq!(output.exit_code, None);
}

#[cfg(unix)]
#[tokio::test]
async fn timeout_kills_descendants_and_does_not_wait_for_inherited_pipes_forever() {
    let root = tempfile::tempdir().unwrap();
    let output = capture(
        &[
            "sh".into(),
            "-c".into(),
            "printf started; (sleep 1; touch escaped) & wait".into(),
        ],
        root.path(),
        None,
        Duration::from_millis(40),
    )
    .await
    .unwrap();
    assert!(output.timed_out);
    assert_eq!(output.stdout, b"started");
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert!(!root.path().join("escaped").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn cancelling_the_future_kills_descendants() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().to_path_buf();
    let task = tokio::spawn(async move {
        capture(
            &[
                "sh".into(),
                "-c".into(),
                "(touch child_ready; while [ ! -f release ]; do sleep 0.1; done; touch escaped) & wait".into(),
            ],
            &path,
            None,
            Duration::from_secs(10),
        )
        .await
    });
    for _ in 0..100 {
        if root.path().join("child_ready").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(root.path().join("child_ready").exists());
    assert!(!root.path().join("escaped").exists());
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    std::fs::write(root.path().join("release"), b"release").unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert!(!root.path().join("escaped").exists());
}
