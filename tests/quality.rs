use std::path::{Path, PathBuf};

#[path = "quality/architecture.rs"]
mod architecture;
#[path = "quality/documentation.rs"]
mod documentation;
#[path = "quality/gates.rs"]
mod gates;
#[path = "quality/miri_inventory.rs"]
mod miri_inventory;
#[path = "quality/rust_references.rs"]
mod rust_references;
#[path = "quality/site.rs"]
mod site;
#[path = "quality/skill_package.rs"]
mod skill_package;
#[path = "quality/skill_startup.rs"]
mod skill_startup;

// Skill runs hold generated logs and binaries. Ask Git for both indexed
// files and visible new files, respecting per-run ignore rules.
fn authored_workspace_files(root: &Path) -> Vec<PathBuf> {
    let listed = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(qualitygate::snapshot::run_git(
            root,
            &[
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                "--deduplicate",
                "-z",
                "--",
                ".ai/",
            ],
            None,
        ))
        .unwrap();
    let mut files = Vec::new();
    for name in listed
        .split(|&byte| byte == 0)
        .filter(|name| !name.is_empty())
    {
        assert!(
            files.len() < 20_000,
            "Authored file inventory exceeds budget"
        );
        let relative = Path::new(std::str::from_utf8(name).unwrap());
        let path = qualitygate::paths::confined(root, relative).unwrap();
        if path.try_exists().unwrap() {
            assert!(path.is_file(), "{}", path.display());
            files.push(path);
        }
    }
    files
}

fn files(root: &Path) -> Vec<PathBuf> {
    let mut entries = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    let skill_workspace = root.join(".ai");
    let mut visited = 0;
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if ["target", ".git", ".qualitygate", ".coverage"].contains(&name.as_ref())
                || name.starts_with("bazel-")
            {
                continue;
            }
            visited += 1;
            assert!(visited <= 20_000, "Authored file inventory exceeds budget");
            assert!(
                !entry.file_type().unwrap().is_symlink(),
                "Symlink in authored files: {}",
                entry.path().display()
            );
            if entry.file_type().unwrap().is_dir() {
                if entry.path() == skill_workspace && root.join(".git").exists() {
                    let authored = authored_workspace_files(root);
                    visited += authored.len();
                    assert!(visited <= 20_000, "Authored file inventory exceeds budget");
                    entries.extend(authored);
                } else {
                    pending.push(entry.path());
                }
            } else {
                entries.push(entry.path());
            }
        }
    }
    entries
}

#[test]
fn authored_inventory_keeps_new_and_indexed_files_but_excludes_ignored_receipts() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let run = root.join(".ai/qualityprobe/run");
    std::fs::create_dir_all(&run).unwrap();
    let tracked = run.join("accepted.md");
    let generated = run.join("raw.log");
    let new_doc = root.join(".ai/notes.md");
    std::fs::write(run.join(".gitignore"), "*\n").unwrap();
    std::fs::write(&tracked, "reviewed").unwrap();
    std::fs::write(&generated, "receipt\n".repeat(1001)).unwrap();
    std::fs::write(&new_doc, "draft\n".repeat(1001)).unwrap();

    // A materialized snapshot without Git metadata checks its supplied files.
    assert!(files(root).contains(&generated));

    let git = |args: &[&str]| {
        assert!(
            std::process::Command::new("git")
                .current_dir(root)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init", "-q"]);
    git(&["add", "-f", "--", ".ai/qualityprobe/run/accepted.md"]);
    let inventory = files(root);
    assert!(inventory.contains(&tracked));
    assert!(inventory.contains(&new_doc));
    assert!(!inventory.contains(&generated));
}

#[test]
fn documentation_authored_file_lengths_are_valid() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for file in files(root) {
        if ["Cargo.lock", "MODULE.bazel.lock"]
            .contains(&file.file_name().unwrap().to_string_lossy().as_ref())
        {
            continue;
        }
        assert!(
            std::fs::metadata(&file).unwrap().len() <= 2 * 1024 * 1024,
            "Authored file exceeds 2 MiB: {}",
            file.display()
        );
        let bytes = std::fs::read(&file).unwrap();
        let Ok(text) = std::str::from_utf8(&bytes) else {
            continue;
        };
        assert!(
            text.lines().count() <= 1000,
            "File exceeds 1000 lines: {}",
            file.display()
        );
    }
}

#[test]
fn architecture_authored_sources_are_rust_or_bazel_metadata_and_parseable() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for file in files(&root.join("src")) {
        if file.file_name().is_some_and(|name| name == "BUILD.bazel") {
            continue;
        }
        assert_eq!(
            file.extension().unwrap(),
            "rs",
            "Non-Rust implementation: {}",
            file.display()
        );
        let text = std::fs::read_to_string(&file).unwrap();
        syn::parse_file(&text).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        assert!(!text.contains("#[allow(dead_code)]"));
    }
}

#[test]
fn documentation_yaml_contracts_are_parseable() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for file in files(root).into_iter().filter(|file| {
        file.extension()
            .is_some_and(|extension| extension == "yaml" || extension == "yml")
    }) {
        let text = std::fs::read_to_string(&file).unwrap();
        let value: serde_norway::Value = serde_norway::from_str(&text)
            .unwrap_or_else(|error| panic!("Invalid YAML {}: {error}", file.display()));
        assert!(
            value.is_mapping(),
            "Expected YAML configuration map: {}",
            file.display()
        );
    }
}
