use super::*;
use crate::snapshot::MAX_FILE_BYTES;

fn entry(size: usize) -> Object {
    Object {
        locations: vec![Location {
            side: Side::Base,
            path: "source.txt".into(),
            executable: false,
        }],
        oid: "a".repeat(40),
        size,
    }
}

fn size_line(size: usize) -> String {
    format!("{} blob {size}\n", "a".repeat(40))
}

// Exercise size framing and physical batch limits independently of interning.
fn planned_batches(
    objects: Vec<Object>,
    wire: &[u8],
    budget: usize,
    file_budget: usize,
    deadline: Option<Instant>,
) -> Result<Vec<Vec<Object>>> {
    let paths = (0..objects.len())
        .map(|object| Position {
            object,
            location: 0,
        })
        .collect();
    batches(
        sizes(objects, wire, deadline)?,
        &[paths, Vec::new()],
        budget,
        file_budget,
        deadline,
    )
}

#[test]
fn shared_objects_keep_paths_modes_and_independent_tree_budgets() {
    fn input<'a>(path: &str, executable: bool, oid: &'a str) -> Entry<'a> {
        Entry {
            path: path.into(),
            executable,
            oid,
        }
    }
    let (a, b) = ("a".repeat(40), "b".repeat(40));
    let inventory = Inventory::new(
        [
            vec![input("before", false, &a), input("same", true, &b)],
            vec![
                input("after", true, &a),
                input("same", false, &b),
                input("copy", false, &a),
            ],
        ],
        None,
    )
    .unwrap();
    let Inventory { objects, trees } = inventory;
    assert_eq!(objects.len(), 2);
    assert_eq!(requests(&objects), format!("{a}\n{b}\n").as_bytes());
    let headers = format!("{a} blob 3\n{b} blob 2\n");
    let wire = format!("{a} blob 3\na\0b\n{b} blob 2\nzz\n");
    let objects = sizes(objects, headers.as_bytes(), None).unwrap();
    let too_small = batches(objects.clone(), &trees, 7, 3, None).unwrap_err();
    assert!(
        too_small.to_string().contains("7 bytes at copy"),
        "{too_small:#}"
    );
    let mut planned = batches(objects, &trees, 8, 3, None).unwrap();
    assert_eq!(planned.len(), 1);
    let contents = blobs(planned.pop().unwrap(), wire.as_bytes(), None, &Capture).unwrap();
    let [base, target] = assemble(contents, None).unwrap();
    assert_eq!((base.len(), target.len()), (2, 3));
    assert_eq!(base["before"].bytes, b"a\0b");
    assert_eq!(base["same"].bytes, b"zz");
    assert_eq!(target["same"].bytes, b"zz");
    assert_eq!(target["after"].bytes, target["copy"].bytes);
    assert_eq!(target["after"].bytes, base["before"].bytes);
    assert!(target["after"].executable && !target["copy"].executable);
    assert!(!base["before"].executable && base["same"].executable && !target["same"].executable);
}

#[test]
fn sha256_listings_share_bytes_and_duplicate_paths_are_rejected_per_side() {
    let acquisition = Acquisition::new(&Default::default()).unwrap();
    let selected = acquisition.selector().unwrap();
    let oid = "a".repeat(64);
    let tree = format!("100644 blob {oid}\tfile\0");
    let index = format!("100755 {oid} 0\tfile\0");
    let inventory = Inventory::new(
        [
            entries(tree.as_bytes(), false, &acquisition, &selected).unwrap(),
            entries(index.as_bytes(), true, &acquisition, &selected).unwrap(),
        ],
        None,
    )
    .unwrap();
    assert_eq!(requests(&inventory.objects), format!("{oid}\n").as_bytes());
    let contents = blobs(
        inventory.objects,
        format!("{oid} blob 0\n\n").as_bytes(),
        None,
        &Capture,
    )
    .unwrap();
    let [base, head] = assemble(contents, None).unwrap();
    assert!(!base["file"].executable && head["file"].executable);
    let same_path = (Side::Target, String::from("file"), true);
    let error = assemble([same_path.clone(), same_path], None).unwrap_err();
    assert!(error.to_string().contains("Duplicate Git input path"));
}

#[test]
fn only_literal_bootstrap_names_narrow_the_git_inventory() {
    let args = vec!["ls-files", "-z"];
    let mut options = crate::snapshot::CaptureOptions::default();
    assert_eq!(inventory_args(args.clone(), &options), args);
    for names in [
        vec![],
        vec!["a", "b", "c"],
        vec!["**/*.toml"],
        vec!["a", "b?"],
        vec![""],
        vec!["./a"],
        vec!["a//b"],
        vec!["../file"],
        vec![".git/config"],
        vec![":(exclude)x"],
        vec!["/etc/passwd"],
        vec!["d/策略"],
    ] {
        options.include = Some(names.into_iter().map(String::from).collect());
        assert_eq!(inventory_args(args.clone(), &options), args);
    }
    options.include = Some(vec!["a".repeat(1025)]);
    assert_eq!(inventory_args(args.clone(), &options), args);
    options.include = Some(vec!["qualitygate.yaml".into(), "-tasks/path_2.yaml".into()]);
    assert_eq!(
        inventory_args(args, &options),
        [
            "ls-files",
            "-z",
            "--",
            "qualitygate.yaml",
            "-tasks/path_2.yaml"
        ]
    );
}

#[test]
fn preflight_bounds_bytes_and_file_counts_before_acquiring_content() {
    let planned = planned_batches(
        (0..5).map(|_| entry(0)).collect(),
        size_line(MAX_FILE_BYTES).repeat(5).as_bytes(),
        12 * 1024 * 1024,
        MAX_FILE_BYTES,
        None,
    )
    .unwrap();
    assert_eq!(planned.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2, 1]);
    for batch in &planned {
        let wire_bytes: usize = batch
            .iter()
            .map(|entry| entry.size + entry.oid.len() + 32)
            .sum();
        assert!(wire_bytes < crate::runner::MAX_OUTPUT_BYTES);
    }
    let empty = planned_batches(
        (0..1025).map(|_| entry(0)).collect(),
        size_line(0).repeat(1025).as_bytes(),
        1,
        MAX_FILE_BYTES,
        None,
    )
    .unwrap();
    assert_eq!(empty.iter().map(Vec::len).collect::<Vec<_>>(), [1024, 1]);
    for (size, budget, reason) in [
        (MAX_FILE_BYTES + 1, usize::MAX, "File exceeds"),
        (2, 1, "Snapshot exceeds"),
    ] {
        assert!(
            planned_batches(
                vec![entry(0)],
                size_line(size).as_bytes(),
                budget,
                MAX_FILE_BYTES,
                None,
            )
            .unwrap_err()
            .to_string()
            .contains(reason)
        );
    }
}

#[test]
fn malformed_missing_and_mismatched_objects_never_produce_partial_snapshots() {
    let acquisition = Acquisition::new(&Default::default()).unwrap();
    let selected = acquisition.selector().unwrap();
    for bytes in [
        "",
        "missing\n",
        "a tree 0\n",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa blob nope\n",
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb blob 1\n",
    ] {
        assert!(
            planned_batches(vec![entry(0)], bytes.as_bytes(), 100, MAX_FILE_BYTES, None).is_err(),
            "{bytes}"
        );
    }
    assert!(
        planned_batches(
            vec![entry(0)],
            format!("{}trailing", size_line(0)).as_bytes(),
            1,
            MAX_FILE_BYTES,
            None,
        )
        .is_err()
    );
    for tail in ["", "x", "x!", "x\ntrailing"] {
        assert!(
            blobs(
                vec![entry(1)],
                format!("{}{tail}", size_line(1)).as_bytes(),
                None,
                &Capture
            )
            .is_err()
        );
    }
    assert!(
        blobs(
            vec![entry(1)],
            format!("{}\n", size_line(0)).as_bytes(),
            None,
            &Capture
        )
        .is_err()
    );
    let valid = blobs(
        vec![entry(3)],
        format!("{}a\0b\n", size_line(3)).as_bytes(),
        None,
        &Capture,
    )
    .unwrap();
    assert_eq!(
        assemble(valid, None).unwrap()[0]["source.txt"].bytes,
        b"a\0b"
    );
    for listing in [
        "malformed",
        "100644\tfile\0",
        "120000 blob aaa\tfile\0",
        "100644 blob nope\tfile\0",
    ] {
        assert!(entries(listing.as_bytes(), false, &acquisition, &selected).is_err());
    }
    let conflict = format!("100644 {} 1\tfile\0", "a".repeat(40));
    assert!(
        entries(conflict.as_bytes(), true, &acquisition, &selected)
            .unwrap_err()
            .to_string()
            .contains("conflict")
    );
    let too_many = format!("100644 blob {}\tfile\0", "a".repeat(40)).repeat(MAX_FILES + 1);
    assert!(
        entries(too_many.as_bytes(), false, &acquisition, &selected)
            .unwrap_err()
            .to_string()
            .contains("files")
    );
}

#[test]
fn explicitly_permitted_large_blobs_use_nonempty_bounded_batches() {
    let limit = crate::domain::snapshot_budget::MAX_FILE_BYTES;
    let sizes = [limit, 1, limit, 1];
    let headers: String = sizes.iter().map(|size| size_line(*size)).collect();
    let batches = planned_batches(
        (0..4).map(|_| entry(0)).collect(),
        headers.as_bytes(),
        limit * 3,
        limit,
        None,
    )
    .unwrap();
    assert_eq!(
        batches.iter().map(Vec::len).collect::<Vec<_>>(),
        [1, 1, 1, 1]
    );
    for batch in batches {
        let wire_bytes: usize = batch
            .iter()
            .map(|entry| entry.size + entry.oid.len() + 32)
            .sum();
        assert!(wire_bytes < crate::runner::MAX_OUTPUT_BYTES);
    }
}

#[test]
fn expired_git_parsing_stops_before_returning_partial_inputs() {
    let mut acquisition = Acquisition::new(&Default::default()).unwrap();
    acquisition.deadline = Instant::now();
    let selected = acquisition.selector().unwrap();
    let expired = Some(acquisition.deadline);
    assert!(Inventory::new([vec![], vec![]], expired).is_err());
    assert!(assemble([(Side::Base, "file".into(), true)], expired).is_err());
    assert!(batches(vec![], &[vec![], vec![]], 1, MAX_FILE_BYTES, expired).is_err());
    let listing = format!("100644 blob {}\tfile\0", "a".repeat(40));
    assert!(
        entries(listing.as_bytes(), false, &acquisition, &selected)
            .unwrap_err()
            .to_string()
            .contains("timed out")
    );
    assert!(
        planned_batches(
            vec![entry(0)],
            size_line(0).as_bytes(),
            1,
            MAX_FILE_BYTES,
            Some(Instant::now())
        )
        .is_err()
    );
    assert!(
        blobs(
            vec![entry(1)],
            format!("{}x\n", size_line(1)).as_bytes(),
            Some(Instant::now()),
            &Capture
        )
        .is_err()
    );
}
