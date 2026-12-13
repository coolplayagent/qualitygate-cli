use super::{BTreeSet, Event, Parser, Path, read};

#[test]
fn skill_operations_match_the_executable_and_policy_requirements() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let guide = read(
        root,
        "skills/qualitygate-cli/references/runtime-compatibility.md",
    );
    let table = guide
        .split_once("| Operation | Required capability |")
        .unwrap()
        .1
        .split_once("### Published milestones")
        .unwrap()
        .0;
    let mut operations = BTreeSet::new();
    for row in table
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('|'))
        .skip(1)
    {
        let mut ids = 0;
        let cell = row.split('|').nth(2).unwrap();
        for event in Parser::new(cell) {
            if let Event::Code(id) = event {
                assert!(
                    operations.insert(id.to_string()),
                    "duplicate capability {id}"
                );
                ids += 1;
            }
        }
        assert!(ids > 0, "missing operation capability in {row}");
    }
    let temp = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_qualitygate"))
        .current_dir(temp.path())
        .args(["capabilities", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let runtime: qualitygate::domain::runtime::Capabilities =
        serde_json::from_slice(&output.stdout).unwrap();
    let advertised = runtime
        .capabilities
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    assert_eq!(advertised, operations);
    assert_eq!(advertised.len(), runtime.capabilities.len());
    let references = root.join("skills/qualitygate-cli/references");
    for path in std::fs::read_dir(references)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .chain([root.join("skills/qualitygate-cli/SKILL.md")])
    {
        if !path.extension().is_some_and(|ext| ext == "md") {
            continue;
        }
        for event in Parser::new(&std::fs::read_to_string(&path).unwrap()) {
            if let Event::Code(id) = event
                && id
                    .rsplit_once(".v")
                    .is_some_and(|(_, v)| v.parse::<u32>().is_ok())
            {
                assert!(
                    advertised.contains(id.as_ref()),
                    "unknown capability {id} in {path:?}"
                );
            }
        }
    }
    let requirements = |ids: &BTreeSet<String>| {
        let config = serde_json::json!({"schema_version":1,"requires":{"capabilities":ids}});
        qualitygate::config::parse(&serde_json::to_vec(&config).unwrap())
    };
    requirements(&operations).unwrap();
    operations.insert("reports.junit.misspelled.v1".into());
    let error = requirements(&operations).unwrap_err();
    assert!(error.to_string().contains("reports.junit.misspelled.v1"));
}
