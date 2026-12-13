use super::*;
use crate::snapshot::{Change, File, Identity};
use std::collections::BTreeMap;

fn snapshot(current: &[&str], baseline: &[&str]) -> Snapshot {
    let files = |names: &[&str]| {
        names
            .iter()
            .map(|name| {
                (
                    (*name).into(),
                    File {
                        bytes: b"source\n".to_vec(),
                        executable: false,
                    },
                )
            })
            .collect()
    };
    Snapshot {
        scope_evidence: Default::default(),
        root: "/repo".into(),
        identity: Identity {
            verification_digest: None,
            merge_request: None,
            mode: "worktree".into(),
            base: "base".into(),
            head: "head".into(),
            content_digest: "digest".into(),
        },
        files: files(current),
        base_files: files(baseline),
        changes: BTreeMap::new(),
        path_filter: None,
        commits: vec![],
    }
}

#[test]
fn exact_paths_precede_suffixes_and_suffixes_require_unique_components() {
    let snapshot = snapshot(
        &[
            "a.rs",
            "src/a.rs",
            "src/duplicate.rs",
            "tests/duplicate.rs",
            "lib/子/β.rs",
            "lib/tail.rs",
        ],
        &[],
    );
    let mut sources = Sources::new(&snapshot, Path::new("/checked"));
    for (query, expected) in [
        ("a.rs", "a.rs"),
        ("./src/a.rs", "src/a.rs"),
        ("tail.rs", "lib/tail.rs"),
        ("子/β.rs", "lib/子/β.rs"),
        ("β.rs", "lib/子/β.rs"),
        ("src/duplicate.rs", "src/duplicate.rs"),
    ] {
        assert_eq!(sources.map(query, false).unwrap(), expected);
    }
    for query in [
        "duplicate.rs",
        "ail.rs",
        "A.rs",
        "missing.rs",
        "../a.rs",
        ".git/config",
        "/outside/a.rs",
    ] {
        assert!(sources.map(query, false).is_err(), "{query}");
    }
    assert_eq!(sources.map("a.rs", false).unwrap(), "a.rs");
}

#[test]
fn current_and_baseline_indexes_preserve_independent_roots_and_inventories() {
    let snapshot = snapshot(
        &["current/only.rs", "current/new.rs"],
        &["base/only.rs", "base/old.rs"],
    );
    let mut sources = Sources::new(&snapshot, Path::new("/checked"));
    for _ in 0..2 {
        assert_eq!(sources.map("only.rs", false).unwrap(), "current/only.rs");
        assert_eq!(sources.map("only.rs", true).unwrap(), "base/only.rs");
        assert_eq!(
            sources.map("file:///checked/base/old.rs", true).unwrap(),
            "base/old.rs"
        );
        assert_eq!(
            sources.map("/repo/current/new.rs", false).unwrap(),
            "current/new.rs"
        );
        assert!(sources.map("old.rs", false).is_err());
        assert!(sources.map("new.rs", true).is_err());
    }
}

#[test]
fn java_paths_resolve_exactly_from_the_command_directory() {
    let snapshot = snapshot(
        &[
            "Consumer.java",
            "java/Consumer.java",
            "java/nested/Other.java",
        ],
        &["java/Consumer.java"],
    );
    let mut sources = Sources::new(&snapshot, Path::new("/checked")).with_exact_cwd("java");
    for baseline in [false, true] {
        assert_eq!(
            sources.map("Consumer.java", baseline).unwrap(),
            "java/Consumer.java"
        );
    }
    assert_eq!(
        sources.map("nested/Other.java", false).unwrap(),
        "java/nested/Other.java"
    );
    assert!(sources.map("Other.java", false).is_err());
    assert!(sources.map("../Consumer.java", false).is_err());
}

#[test]
fn repeated_locations_validate_each_range_against_its_original_snapshot() {
    let mut snapshot = snapshot(&["src/model.rs", "now.rs"], &["src/model.rs", "old.rs"]);
    snapshot.base_files.get_mut("src/model.rs").unwrap().bytes = b"a\nb\n".to_vec();
    snapshot.base_files.get_mut("old.rs").unwrap().bytes = b"old\nsecond\n".to_vec();
    snapshot
        .changes
        .insert("now.rs".into(), change("renamed", Some("old.rs")));
    let mut sources = Sources::new(&snapshot, Path::new("/checked"));
    let mut check = |name: &str, start, end, base| {
        let mut file = Some(name.to_owned());
        sources.normalize_location(&mut file, Some(start), end, base)?;
        Ok::<_, anyhow::Error>(file.unwrap())
    };
    assert_eq!(check("model.rs", 1, None, false).unwrap(), "src/model.rs");
    for name in [
        "src/model.rs",
        "/checked/src/model.rs",
        "file:///repo/src/model.rs",
    ] {
        assert_eq!(check(name, 1, Some(1), false).unwrap(), "src/model.rs");
        assert!(check(name, 1, Some(2), false).is_err());
        assert_eq!(check(name, 2, None, true).unwrap(), "src/model.rs");
        assert!(check(name, 2, Some(1), true).is_err());
        assert!(check(name, 2, None, false).is_err());
    }
    assert_eq!(check("old.rs", 2, None, true).unwrap(), "now.rs");
    assert!(check("old.rs", 1, None, false).is_err());
    assert!(check("now.rs", 1, None, true).is_err());
    assert!(check("now.rs", 2, None, false).is_err());
    assert!(check("../now.rs", 1, None, false).is_err());
    assert!(check("src/../now.rs", 1, None, false).is_err());
}

#[test]
fn indexed_suffix_results_match_exhaustive_resolution_across_path_shapes() {
    let mut names: Vec<_> = (0..200)
        .map(|i| format!("module/{i}/item-{}.rs", i % 19))
        .collect();
    names.extend(["子/α.rs", "別/β.rs", "outer/子/α.rs", "item-0.rs"].map(str::to_owned));
    let snapshot = snapshot(&names.iter().map(String::as_str).collect::<Vec<_>>(), &[]);
    let mut sources = Sources::new(&snapshot, Path::new("/checked"));
    for name in &names {
        for offset in std::iter::once(0).chain(name.match_indices('/').map(|(i, _)| i + 1)) {
            let query = &name[offset..];
            let candidates: Vec<_> = if snapshot.files.contains_key(query) {
                vec![query]
            } else {
                let suffix = format!("/{query}");
                names
                    .iter()
                    .filter(|name| name.ends_with(&suffix))
                    .map(String::as_str)
                    .collect()
            };
            let actual = sources.map(query, false);
            match candidates.as_slice() {
                [expected] => assert_eq!(actual.unwrap(), *expected, "{query}"),
                _ => assert!(actual.is_err(), "{query}"),
            }
        }
    }
}

fn change(kind: &str, old: Option<&str>) -> Change {
    Change {
        kind: kind.into(),
        old_path: old.map(str::to_owned),
        removed_lines: Default::default(),
        added_lines: Default::default(),
    }
}

#[test]
fn baseline_rename_mapping_preserves_nonrename_sources_and_unicode_paths() {
    let empty = snapshot(&[], &[]);
    assert_eq!(
        Sources::new(&empty, Path::new("/checked")).remap_baseline("stable.rs"),
        "stable.rs"
    );
    let mut snapshot = snapshot(&["new/子.rs", "copy.rs"], &["old/子.rs", "stable.rs"]);
    snapshot.changes = (0..200)
        .map(|i| {
            (
                format!("modified/{i}.rs"),
                change("modified", Some("stable.rs")),
            )
        })
        .collect();
    snapshot.changes.extend([
        ("new/子.rs".into(), change("renamed", Some("old/子.rs"))),
        ("copy.rs".into(), change("copied", Some("stable.rs"))),
        ("missing-old.rs".into(), change("renamed", None)),
    ]);
    let mut sources = Sources::new(&snapshot, Path::new("/checked"));
    for _ in 0..2 {
        let original = sources.map("子.rs", true).unwrap();
        assert_eq!(original, "old/子.rs");
        assert_eq!(sources.remap_baseline(original), "new/子.rs");
        for name in ["stable.rs", "OLD/子.rs", "missing.rs"] {
            assert_eq!(sources.remap_baseline(name), name);
        }
    }
}

#[test]
fn baseline_rename_index_keeps_first_target_without_following_chains() {
    let mut snapshot = snapshot(&["a.rs", "b.rs", "c.rs"], &["old.rs", "a.rs"]);
    snapshot.changes = [
        ("0-copy.rs".into(), change("copied", Some("old.rs"))),
        ("a.rs".into(), change("renamed", Some("old.rs"))),
        ("b.rs".into(), change("renamed", Some("a.rs"))),
        ("c.rs".into(), change("renamed", Some("old.rs"))),
    ]
    .into();
    let mut sources = Sources::new(&snapshot, Path::new("/checked"));
    for _ in 0..2 {
        assert_eq!(sources.remap_baseline("old.rs"), "a.rs");
        assert_eq!(sources.remap_baseline("a.rs"), "b.rs");
        assert_eq!(sources.remap_baseline("b.rs"), "b.rs");
    }
}
