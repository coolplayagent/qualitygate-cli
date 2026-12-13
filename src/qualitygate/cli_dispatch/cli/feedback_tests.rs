use super::{dispatch, parse, repository_with_line_ending_violation};

#[test]
fn offline_receipt_gate_schema_is_order_independent_and_closed() {
    use serde_json::json;

    let schema = crate::config::decision_schema::feedback_verification_document().unwrap();
    let validator = jsonschema::draft202012::new(&schema["properties"]["gate"]).unwrap();
    for (decision, complete) in [("pass", true), ("fail", true), ("incomplete", false)] {
        for gate in [
            json!({"decision":decision,"complete":complete}),
            json!({"complete":complete,"decision":decision}),
        ] {
            validator.validate(&gate).unwrap();
        }
        for invalid in [
            json!({"decision":decision,"complete":!complete}),
            json!({"decision":decision,"complete":complete,"extra":false}),
            json!({"decision":decision}),
            json!({"complete":complete}),
        ] {
            assert!(!validator.is_valid(&invalid), "{invalid}");
        }
    }
    assert!(!validator.is_valid(&json!({"decision":"unknown","complete":true})));
}

#[tokio::test]
async fn offline_receipt_reproduces_raw_and_enveloped_feedback_without_a_repository() {
    let root = repository_with_line_ending_violation().await;
    let archive = tempfile::tempdir().unwrap();
    let saved = archive.path().join("feedback.json");
    let original = archive.path().join("saved.json");
    let offline = archive.path().join("absent");
    let (schema, code) = dispatch(&offline, &["schema", "feedback-verification"])
        .await
        .unwrap();
    assert_eq!(code, 0);
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    let args = [
        "verify-feedback",
        "--feedback",
        saved.to_str().unwrap(),
        "--report",
        original.to_str().unwrap(),
        "--severity",
        "warning",
    ];
    assert!(
        dispatch(&offline, &args)
            .await
            .unwrap_err()
            .to_string()
            .contains("saved feedback")
    );
    for (flags, version) in [
        (vec![], None),
        (vec!["--envelope"], Some("1.1.0")),
        (vec!["--envelope", "--delivery-eligibility"], Some("1.2.0")),
    ] {
        let mut command = vec![
            "--root",
            root.path().to_str().unwrap(),
            "--format",
            "json",
            "check",
            "--feedback",
            "--severity",
            "warning",
            "--output-dir",
            archive.path().to_str().unwrap(),
        ];
        command.extend(flags);
        let (out, code) = parse(&command).run().await.unwrap();
        assert_eq!(code, 1);
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();
        let payload = value.get("payload").unwrap_or(&value);
        assert_eq!(payload["findings"]["filtered"], 1);
        let artifact = &payload["full_report"];
        std::fs::write(&saved, out.as_bytes()).unwrap();
        if !original.exists() {
            assert!(
                dispatch(&offline, &args)
                    .await
                    .unwrap_err()
                    .to_string()
                    .contains("full report")
            );
        }
        std::fs::copy(artifact["path"].as_str().unwrap(), &original).unwrap();
        let mut pinned = args.to_vec();
        pinned.extend([
            "--expect-report-digest",
            artifact["digest"].as_str().unwrap(),
        ]);
        let (receipt, replay_code) = dispatch(&offline, &pinned).await.unwrap();
        assert_eq!(replay_code, code);
        assert_eq!(receipt["gate"], payload["gate"]);
        assert_eq!(receipt["report_digest_pinned"], true);
        validator
            .validate(&receipt)
            .unwrap_or_else(|error| panic!("Invalid verification receipt: {error} in {receipt}"));
        assert_eq!(receipt["decision_protocol"].as_str(), version);
        assert_eq!(
            receipt["feedback_digest"],
            crate::snapshot::digest(out.as_bytes())
        );
        assert!(dispatch(&offline, &args[..5]).await.is_err());
        *pinned.last_mut().unwrap() = "sha256:bad";
        assert!(dispatch(&offline, &pinned).await.is_err());
    }
    let mut conflict = args.to_vec();
    conflict.push("--envelope");
    assert!(
        dispatch(&offline, &conflict)
            .await
            .unwrap_err()
            .to_string()
            .contains("receipt")
    );
    assert!(!offline.exists());
}
