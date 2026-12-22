use super::{parse, repository_with_line_ending_violation};

#[tokio::test]
async fn sarif_output_rejects_incompatible_commands_before_dispatch() {
    for args in [
        vec!["capabilities"],
        vec!["check", "--feedback"],
        vec!["check", "--export-delivery", "out"],
        vec!["check", "--envelope"],
    ] {
        let mut argv = vec!["--format", "sarif"];
        argv.extend(args);
        assert!(parse(&argv).validate_output().is_err());
        assert!(parse(&argv).run().await.is_err());
    }
    assert!(
        parse(&["--format", "sarif", "check"])
            .validate_output()
            .is_ok()
    );
}

#[tokio::test]
async fn sarif_persists_the_same_failed_report_it_renders() {
    let root = repository_with_line_ending_violation().await;
    let sarif_dir = tempfile::tempdir().unwrap();
    let (text, status) = parse(&[
        "--root",
        root.path().to_str().unwrap(),
        "check",
        "--format",
        "sarif",
        "--output-dir",
        sarif_dir.path().to_str().unwrap(),
    ])
    .run()
    .await
    .unwrap();
    assert_eq!(status, 1);
    let sarif: serde_json::Value = serde_json::from_str(&text).unwrap();
    let run = &sarif["runs"][0];
    assert_eq!(run["tool"]["driver"]["rules"][0]["id"], "line-ending");
    assert_eq!(run["invocations"][0]["executionSuccessful"], true);
    assert_eq!(run["results"][0]["ruleId"], "line-ending");
    let saved = std::fs::read_dir(sarif_dir.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
        .join("report.sarif");
    assert_eq!(std::fs::read_to_string(saved).unwrap(), text);
}
