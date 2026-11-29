use super::*;
use tempfile::tempdir;

const PASS: &[u8] = include_bytes!("../../../tests/fixtures/rule_health/three_runs/run-1.json");
const FAIL: &[u8] = include_bytes!("../../../tests/fixtures/rule_health/three_runs/run-3.json");

#[test]
fn aggregates_file_and_run_directory_observations_and_deduplicates_bytes() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join("a.json"), PASS).unwrap();
    fs::write(root.join("copy.json"), PASS).unwrap();
    fs::create_dir(root.join("run-3")).unwrap();
    fs::write(root.join("run-3/report.json"), FAIL).unwrap();
    fs::write(root.join("run-3/auxiliary.json"), "unrelated").unwrap();
    let report = collect(root, Path::new(".")).unwrap();
    assert_eq!(
        report["rules"],
        json!([{
            "rule":"X", "runs":2,"pass":1,"fail":1,"incomplete":0,"diagnostics":1,
            "matched_entities":4,"suppressed":1,"first_seen":1000,"last_seen":3001,"unmatched_suppressions":0
        }])
    );
    let mut old = serde_json::from_slice::<Value>(PASS).unwrap();
    old["run_id"] = json!("old");
    old["summary"]["pass"] = json!(0);
    old["summary"]["incomplete"] = json!(1);
    let check = &mut old["checks"][0];
    check
        .as_object_mut()
        .unwrap()
        .remove("suppressed_diagnostics");
    check["verdict"] = Value::Null;
    check["execution"]["status"] = json!("blocked");
    check["execution"]["started_at_ms"] = Value::Null;
    check["execution"]["ended_at_ms"] = Value::Null;
    fs::write(root.join("old.json"), old.to_string()).unwrap();
    let report = collect(root, Path::new(".")).unwrap();
    assert_eq!(report["rules"][0]["incomplete"], 1);
    assert_eq!(report["rules"][0]["suppressed"], Value::Null);
}

#[test]
fn malformed_conflicting_or_filtered_reports_reject_the_collection() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join("a.json"), PASS).unwrap();
    let invalid = root.join("broken.json");
    for (bytes, expected) in [
        (b"{".to_vec(), "EOF"),
        ([PASS, b" "].concat(), "Conflicting reports for run_id"),
    ] {
        fs::write(&invalid, bytes).unwrap();
        let error = format!("{:#}", collect(root, Path::new(".")).unwrap_err());
        assert!(
            error.contains("broken.json") && error.contains(expected),
            "{error}"
        );
    }
    let mut filtered: Value = serde_json::from_slice(FAIL).unwrap();
    filtered["summary"]["diagnostics_filtered"] = json!(1);
    fs::write(&invalid, filtered.to_string()).unwrap();
    assert!(format!("{:#}", collect(root, Path::new(".")).unwrap_err()).contains("unfiltered"));
    filtered["summary"]["diagnostics_filtered"] = json!(0);
    filtered["summary"]["diagnostics_total"] = json!(17);
    fs::write(&invalid, filtered.to_string()).unwrap();
    assert!(
        format!("{:#}", collect(root, Path::new(".")).unwrap_err()).contains("summary disagrees")
    );
    filtered["summary"]["diagnostics_total"] = json!(1);
    filtered["checks"][0]["metadata"]["unmatched_suppressions"] = json!(-1);
    fs::write(invalid, filtered.to_string()).unwrap();
    assert!(
        format!("{:#}", collect(root, Path::new(".")).unwrap_err())
            .contains("Invalid unmatched_suppressions")
    );
}

#[test]
fn rejects_empty_missing_traversal_and_exhausted_budgets() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    for dir in [".", "../", "missing"] {
        assert!(collect(root, Path::new(dir)).is_err());
    }
    fs::File::create(root.join("too-big.json"))
        .unwrap()
        .set_len(MAX_BYTES + 1)
        .unwrap();
    assert!(format!("{:#}", collect(root, Path::new(".")).unwrap_err()).contains("16 MiB"));
    assert!(
        collect_before(root, Path::new("."), Instant::now())
            .unwrap_err()
            .to_string()
            .contains("deadline")
    );
    for index in 0..MAX_REPORTS {
        fs::File::create(root.join(format!("{index}.json"))).unwrap();
    }
    assert!(
        collect(root, Path::new("."))
            .unwrap_err()
            .to_string()
            .contains("256")
    );
}

#[cfg(unix)]
#[test]
fn refuses_symlinked_report_or_directory() {
    use std::os::unix::fs::symlink;
    let repo = tempdir().unwrap();
    let external = tempdir().unwrap();
    fs::write(external.path().join("a.json"), PASS).unwrap();
    symlink(external.path(), repo.path().join("reports")).unwrap();
    assert!(collect(repo.path(), Path::new("reports")).is_err());
    symlink(external.path().join("a.json"), repo.path().join("a.json")).unwrap();
    assert!(collect(repo.path(), Path::new(".")).is_err());
}

#[test]
fn accepts_exact_count_and_byte_limits_before_deduplication() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    for index in 1..MAX_REPORTS {
        fs::write(root.join(format!("{index}.json")), PASS).unwrap();
    }
    let mut maximum = FAIL.to_vec();
    maximum.resize(MAX_BYTES as usize, b' ');
    fs::write(root.join("full.json"), maximum).unwrap();
    let report = collect(root, Path::new(".")).unwrap();
    assert_eq!(report["rules"][0]["runs"], 2);
}
