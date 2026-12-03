use std::path::{Path, PathBuf};

#[path = "quality/architecture.rs"]
mod architecture;
#[path = "quality/documentation.rs"]
mod documentation;
#[path = "quality/gates.rs"]
mod gates;
#[path = "quality/rust_references.rs"]
mod rust_references;
#[path = "quality/site.rs"]
mod site;
#[path = "quality/skill_package.rs"]
mod skill_package;
#[path = "quality/skill_startup.rs"]
mod skill_startup;

// Local runs can contain binaries, fixture repositories and long logs. Tracked
// files under the reserved directory still belong to the authored inventory.
fn tracked_workspace_files(root: &Path) -> Vec<PathBuf> {
    let listed = std::process::Command::new("git")
        .current_dir(root)
        .args(["ls-files", "--cached", "-z", "--", ".ai/qualitygate/"])
        .output()
        .unwrap();
    assert!(listed.status.success(), "{listed:?}");
    let mut files = Vec::new();
    for name in listed
        .stdout
        .split(|&byte| byte == 0)
        .filter(|name| !name.is_empty())
    {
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
    let skill_workspace = root.join(".ai/qualitygate");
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
                    let tracked = tracked_workspace_files(root);
                    visited += tracked.len();
                    assert!(visited <= 20_000, "Authored file inventory exceeds budget");
                    entries.extend(tracked);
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
