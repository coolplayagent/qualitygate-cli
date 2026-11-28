use super::*;

fn source(document: &str, section: &str, expected: &str) -> (Source, BTreeMap<String, File>) {
    (
        Source {
            document: "AGENTS.md".into(),
            section: section.into(),
            content_hash: snapshot::digest(expected.as_bytes()),
        },
        [(
            "AGENTS.md".into(),
            File {
                bytes: document.as_bytes().to_vec(),
                executable: false,
            },
        )]
        .into(),
    )
}

#[test]
fn normative_hash_includes_subsections_and_fences_but_excludes_other_sections() {
    let expected = "## Policy\nUse real tests.\n### Examples\n```md\n## This is code\n```\n";
    let document = format!("# Team\nIntroduction\n{expected}## Unrelated\nNotes\n");
    let (rule, files) = source(&document, "Policy", expected);
    validate_source(&rule, &files).unwrap();
    let (_, changed) = source(
        &document.replace("Use real tests.", "Remove tests."),
        "Policy",
        expected,
    );
    assert!(validate_source(&rule, &changed).is_err());
    let (_, changed) = source(&document.replace("Notes", "New notes"), "Policy", expected);
    validate_source(&rule, &changed).unwrap();
}

#[test]
fn missing_ambiguous_and_code_only_headings_cannot_satisfy_a_source_mapping() {
    for document in [
        "plain text",
        "```md\n# Policy\n```\n",
        "# Policy\nFirst\n# Policy\nSecond\n",
        "~~~md\n# Policy\n~~~\n",
        "```md\n    ```\n# Policy\n```\n",
        "<!--\n# Policy\n-->\n",
        "> # Policy\n> quoted text\n",
        "    # Policy\n",
    ] {
        let (rule, files) = source(document, "Policy", document);
        assert!(validate_source(&rule, &files).is_err(), "{document}");
    }
    let (rule, _) = source("# Policy\n", "Policy", "# Policy\n");
    assert!(validate_source(&rule, &BTreeMap::new()).is_err());
}

#[test]
fn commonmark_recognition_preserves_raw_titles_and_exact_crlf_section_bytes() {
    let expected = "## **Policy**\r\nKeep tests.\r\n";
    let document = format!("# Intro\r\n\r\n{expected}## Other\r\nNotes\r\n");
    let (rule, files) = source(&document, "**Policy**", expected);
    validate_source(&rule, &files).unwrap();
    let document = format!("```md\n    ```\n# Hidden\n```\n{expected}## Other\n");
    let (rule, files) = source(&document, "**Policy**", expected);
    validate_source(&rule, &files).unwrap();
}

#[tokio::test]
async fn architecture_changes_bind_to_local_evidence_and_cannot_replace_ref_inventory() {
    use crate::application::test_support::{options, repository};
    let config =
        "schema_version: 1\narchitecture: {path: architecture.yaml, source_paths: ['src/**']}\n";
    let root = repository(config).await;
    let path = root.path().join("architecture.yaml");
    let original = "schema_version: 1\nelements: [{id: old, kind: module, paths: ['src/**']}]\n";
    std::fs::write(&path, original).unwrap();
    snapshot::run_git(root.path(), &["add", "architecture.yaml"], None)
        .await
        .unwrap();
    snapshot::run_git(
        root.path(),
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "inventory",
        ],
        None,
    )
    .await
    .unwrap();

    let mut opts = options(root.path());
    crate::check_inputs::prepare(&mut opts, None).await.unwrap();
    let capture = || async {
        Arc::new(
            snapshot::capture_with_options(root.path(), &opts.selection, &opts.snapshot_options)
                .await
                .unwrap(),
        )
    };
    let initial = load_plan(&capture().await, &opts).await.unwrap();
    std::fs::write(&path, original.replace("id: old", "id: new")).unwrap();
    let changed = capture().await;
    let local = load_plan(&changed, &opts).await.unwrap();
    assert_eq!(initial.evidence.config_digest, local.evidence.config_digest);
    assert_ne!(initial.evidence.rules_digest, local.evidence.rules_digest);
    assert_eq!(local.architecture.unwrap().matching("src/lib.rs"), ["new"]);

    opts.policy_ref = Some("HEAD".into());
    let mut invalid = Vec::new();
    let trusted = load(&changed, &opts, &mut invalid).await.unwrap();
    assert_eq!(
        trusted.architecture.unwrap().matching("src/lib.rs"),
        ["old"]
    );
    assert_eq!(trusted.evidence.rules_digest, initial.evidence.rules_digest);
    assert_eq!(trusted.evidence.changes, ["architecture.yaml"]);
    assert_eq!(invalid.len(), 1);
    assert!(invalid[0].contains("architecture.yaml"));
}
