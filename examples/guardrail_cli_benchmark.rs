//! Compare two trusted CLI builds on the same disposable repository.
//! Time the child and its output capture. Verify the evidence outside the sample.
use anyhow::{Context, Result, ensure};
use qualitygate::{
    domain::{Artifact, digest::sha256},
    runner,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fmt::Write,
    path::Path,
    time::{Duration, Instant},
};
use tokio::io::AsyncReadExt;

const CASES: usize = 5_000;
const FAILURES: usize = 1_000;
const WARM_UPS: usize = 3;
const SAMPLES: usize = 31;

fn suite(failing: bool) -> String {
    let failures = if failing { FAILURES } else { 0 };
    let mut xml = format!("<testsuite tests='{CASES}' failures='{failures}'>");
    for index in 0..CASES {
        write!(xml, "<testcase classname='Orders' name='check_{index}'>").unwrap();
        if index < failures {
            xml.push_str("<failure message='wrong order count'/>");
        }
        xml.push_str("</testcase>");
    }
    xml.push_str("</testsuite>");
    xml
}

async fn invoke(
    root: &Path,
    argv: &[&str],
    env: &BTreeMap<String, String>,
    code: i32,
) -> Result<(u128, Vec<u8>)> {
    let argv: Vec<_> = argv.iter().map(|part| part.to_string()).collect();
    let start = Instant::now();
    let output = runner::capture_with_env(&argv, root, None, Duration::from_secs(60), env).await?;
    let elapsed = start.elapsed().as_micros();
    ensure!(
        output.exit_code == Some(code) && !output.timed_out && output.capture_error.is_none(),
        "Expected exit {code}, received {:?} for {:?}\n{}\n{}",
        output.exit_code,
        argv,
        String::from_utf8_lossy(&output.stderr[..output.stderr.len().min(2048)]),
        String::from_utf8_lossy(&output.stdout[..output.stdout.len().min(2048)]),
    );
    Ok((elapsed, output.stdout))
}

fn text(path: &Path) -> Result<&str> {
    path.to_str().context("The benchmark requires UTF-8 paths")
}

struct Workload {
    failing: bool,
    config_digest: String,
    producer_digest: String,
    xml: String,
}

async fn fixture(root: &Path, failing: bool) -> Result<Workload> {
    let producer = dunce::canonicalize(std::env::current_exe()?)?;
    let policy = json!({"schema_version":1,"checks":[{
        "id":"orders","argv":[text(&producer)?,if failing {"--failing"} else {"--passing"}],
        "tools":[{"id":"fixture","argv":[text(&producer)?,"--version"]}],
        "reports":[{"format":"junit","path":"orders.xml","from_stdout":true,"minimum_tests":CASES}]
    }]});
    let config = serde_json::to_vec(&policy)?;
    tokio::fs::write(root.join("qualitygate.yaml"), &config).await?;
    tokio::fs::write(root.join("orders.rs"), "pub const COUNT: u32 = 0;\n").await?;
    for argv in [
        &["git", "init", "--quiet"][..],
        &["git", "add", "qualitygate.yaml", "orders.rs"],
        &[
            "git",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "baseline",
        ],
    ] {
        invoke(root, argv, &BTreeMap::new(), 0).await?;
    }
    tokio::fs::write(root.join("orders.rs"), "pub const COUNT: u32 = 1;\n").await?;
    Ok(Workload {
        failing,
        config_digest: sha256(&config),
        producer_digest: runner::identity::evaluator().await?.digest,
        xml: suite(failing),
    })
}

// Keep the verifier outside the timed interval. Neither a plausible digest nor
// matching counters justify benchmarking a missing or partial artifact.
async fn retained(root: &Path, path: &Value, max: usize) -> Result<Vec<u8>> {
    let path = tokio::fs::canonicalize(path.as_str().context("Missing evidence path")?).await?;
    ensure!(
        path.starts_with(tokio::fs::canonicalize(root).await?),
        "Evidence outside run directory"
    );
    let metadata = tokio::fs::metadata(&path).await?;
    ensure!(
        metadata.is_file() && metadata.len() <= max as u64,
        "Invalid evidence file"
    );
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    tokio::fs::File::open(&path)
        .await?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .await?;
    ensure!(
        bytes.len() as u64 == metadata.len(),
        "Evidence changed while reading"
    );
    Ok(bytes)
}

async fn sample(root: &Path, cli: &Artifact, workload: &Workload) -> Result<(u128, Value)> {
    let failing = workload.failing;
    let evidence = tempfile::tempdir()?;
    let env = BTreeMap::from([
        ("QUALITYGATE_HOME".into(), text(evidence.path())?.into()),
        (
            "QUALITYGATE_BUILTIN_RULES_DIR".into(),
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/skills/qualitygate-cli/references/rules"
            )
            .into(),
        ),
    ]);
    let mut argv = vec![
        &cli.path,
        "--root",
        text(root)?,
        "check",
        "--worktree",
        "--profile",
        "full",
        "--format",
        "json",
    ];
    if failing {
        argv.extend(["--feedback", "--envelope", "--feedback-max-bytes", "32768"]);
    }
    let (elapsed, stdout) = invoke(root, &argv, &env, i32::from(failing)).await?;
    let wire: Value = serde_json::from_slice(&stdout)?;
    let report = if failing {
        let feedback = &wire["payload"];
        ensure!(
            stdout.len() <= 32768 && wire["gate"]["outcome"] == "fail",
            "Wrong feedback outcome"
        );
        ensure!(
            feedback["findings"]["total"] == FAILURES + 1
                && feedback["findings"]["items"]
                    .as_array()
                    .is_some_and(|v| !v.is_empty()),
            "Findings are missing from the preview"
        );
        let artifact = &feedback["full_report"];
        let bytes = retained(evidence.path(), &artifact["path"], 32 * 1024 * 1024).await?;
        ensure!(
            artifact["bytes"] == bytes.len() && artifact["digest"] == sha256(&bytes),
            "Incorrect report digest"
        );
        serde_json::from_slice(&bytes)?
    } else {
        let bytes = retained(
            evidence.path(),
            &wire["context"]["report_path"],
            stdout.len(),
        )
        .await?;
        ensure!(
            stdout.strip_suffix(b"\n") == Some(bytes.as_slice()),
            "Saved and displayed reports differ"
        );
        wire
    };
    validate(evidence.path(), &report, cli, workload)
        .await
        .map(|observed| (elapsed, observed))
}

async fn validate(
    root: &Path,
    report: &Value,
    cli: &Artifact,
    workload: &Workload,
) -> Result<Value> {
    let check = &report["checks"][0];
    let tests = &check["metadata"]["tests"];
    let failures = if workload.failing { FAILURES } else { 0 };
    let decision = if workload.failing { "fail" } else { "pass" };
    let diagnostics = if workload.failing { FAILURES + 1 } else { 0 };
    ensure!(
        report["gate"]["complete"] == true
            && report["gate"]["decision"] == decision
            && report["profile"] == "full"
            && report["checks"].as_array().is_some_and(|c| c.len() == 1)
            && check["id"] == "orders"
            && check["verdict"] == decision
            && check["execution"]["status"] == "completed"
            && check["execution"]["exit_code"] == 0
            && check["matched_entities"] == CASES
            && check["diagnostics"]
                .as_array()
                .is_some_and(|d| d.len() == diagnostics)
            && tests["executed"] == CASES
            && tests["failures"] == failures
            && tests["skipped"] == 0,
        "The test producer did not complete the requested workload"
    );
    let snapshot = &report["snapshot"];
    let metadata = &check["metadata"];
    let integrity = &metadata["input_integrity"];
    ensure!(
        report["evaluator_digest"] == cli.digest
            && metadata["command_executable"]["digest"] == workload.producer_digest
            && report["policy"]["config_digest"] == workload.config_digest
            && report["policy"]["rules_digest"].is_string()
            && snapshot["mode"] == "worktree"
            && snapshot["content_digest"].is_string()
            && snapshot["verification_digest"].is_string()
            && metadata["execution_snapshot"] == *snapshot
            && integrity["before"] == "verified"
            && integrity["after"] == "verified"
            && integrity["snapshot_digest"] == snapshot["content_digest"],
        "The evaluator, producer, policy or execution inputs differ from the fixture"
    );
    let artifact = check["execution"]["artifacts"]
        .as_array()
        .context("Missing artifacts")?
        .iter()
        .find(|item| {
            item["path"]
                .as_str()
                .is_some_and(|p| p.ends_with("-report-0"))
        })
        .context("Missing JUnit artifact")?;
    let xml = retained(root, &artifact["path"], workload.xml.len()).await?;
    ensure!(
        xml == workload.xml.as_bytes()
            && artifact["digest"] == sha256(&xml)
            && artifact["bytes"] == xml.len(),
        "Unexpected JUnit artifact"
    );
    Ok(json!({
        "snapshot":snapshot, "policy":report["policy"], "gate":report["gate"], "tests":tests,
        "producer_digest":workload.producer_digest, "xml_digest":artifact["digest"],
        "diagnostics":diagnostics,
    }))
}

fn statistics(samples: &[u128]) -> Value {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    json!({"median_us": sorted[SAMPLES/2],"p95_us": sorted[29],"samples_us":samples})
}

async fn compare(binaries: &[Artifact; 2], failing: bool) -> Result<()> {
    let root = tempfile::tempdir()?;
    let workload = fixture(root.path(), failing).await?;
    let mut expected = None;
    let mut samples = [Vec::new(), Vec::new()];
    for pair in 0..(WARM_UPS + SAMPLES) {
        // Alternate the first run in each pair to distribute cache and order effects.
        for side in [pair % 2, 1 - pair % 2] {
            let (elapsed, observed) = sample(root.path(), &binaries[side], &workload).await?;
            ensure!(
                expected.get_or_insert_with(|| observed.clone()) == &observed,
                "Input, policy, gate or counts changed between runs"
            );
            if pair >= WARM_UPS {
                samples[side].push(elapsed);
            }
        }
    }
    println!(
        "{}",
        json!({
            "workload":if failing {"feedback-envelope"} else {"full-json"},
            "inputs_gate_counts":expected,"warm_ups":WARM_UPS,
            "control_digest":binaries[0].digest,"candidate_digest":binaries[1].digest,
            "control":statistics(&samples[0]),"candidate":statistics(&samples[1])
        })
    );
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [flag] if flag == "--version" => println!("JUnit fixture 1"),
        [flag] if flag == "--passing" || flag == "--failing" => {
            print!("{}", suite(flag == "--failing"))
        }
        [before, after] => {
            let binaries = [
                runner::identity::selected_evaluator(&dunce::canonicalize(before)?).await?,
                runner::identity::selected_evaluator(&dunce::canonicalize(after)?).await?,
            ];
            for failing in [false, true] {
                compare(&binaries, failing).await?;
            }
        }
        _ => anyhow::bail!("Supply paths to the trusted control and candidate CLI binaries"),
    }
    Ok(())
}

#[test]
fn benchmark_populations_and_nearest_rank_are_fixed() {
    use qualitygate::{adapters::reports, config::ReportFormat};
    for failing in [true, false] {
        let data = reports::parse(ReportFormat::Junit, suite(failing).as_bytes()).unwrap();
        let tests = data.tests.unwrap();
        assert_eq!(tests.executed, CASES);
        assert_eq!(tests.failures, if failing { FAILURES } else { 0 });
        assert_eq!(tests.failures, data.issues.len());
    }
    let times = statistics(&(1..=SAMPLES as u128).rev().collect::<Vec<_>>());
    assert_eq!(times["median_us"], 16);
    assert_eq!(times["p95_us"], 30);
}

#[tokio::test]
async fn samples_with_different_inputs_or_missing_evidence_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orders-report-0");
    let cli = Artifact {
        path: "control".into(),
        bytes: 7,
        digest: sha256(b"control"),
    };
    let workload = Workload {
        failing: false,
        config_digest: sha256(b"policy"),
        producer_digest: sha256(b"fixture"),
        xml: suite(false),
    };
    let bytes = workload.xml.as_bytes();
    tokio::fs::write(&path, bytes).await.unwrap();
    let snapshot = json!({"mode":"worktree","content_digest":sha256(b"snapshot"),
        "verification_digest":sha256(b"scope")});
    let report = json!({
        "profile":"full","snapshot":snapshot,"evaluator_digest":cli.digest,
        "gate":{"complete":true,"decision":"pass"},
        "policy":{"config_digest":workload.config_digest,"rules_digest":sha256(b"rules")},
        "checks":[{"id":"orders","matched_entities":CASES,"verdict":"pass","diagnostics":[],
            "execution":{"status":"completed","exit_code":0,
                "artifacts":[{"path":path,"digest":sha256(bytes),"bytes":bytes.len()}]},
            "metadata":{"tests":{"executed":CASES,"failures":0,"skipped":0},
                "execution_snapshot":snapshot,
                "command_executable":{"digest":workload.producer_digest},
                "input_integrity":{"before":"verified","after":"verified",
                    "snapshot_digest":snapshot["content_digest"]}}}]
    });
    validate(dir.path(), &report, &cli, &workload)
        .await
        .unwrap();
    for pointer in [
        "/profile",
        "/evaluator_digest",
        "/policy/config_digest",
        "/checks/0/execution/artifacts/0/digest",
        "/checks/0/matched_entities",
        "/checks/0/metadata/input_integrity/after",
        "/checks/0/metadata/execution_snapshot",
        "/checks/0/metadata/command_executable/digest",
        "/checks/0/metadata/tests/executed",
    ] {
        let mut changed = report.clone();
        *changed.pointer_mut(pointer).unwrap() = Value::Null;
        assert!(
            validate(dir.path(), &changed, &cli, &workload)
                .await
                .is_err(),
            "{pointer}"
        );
    }
    let outside = tempfile::tempdir().unwrap();
    assert!(
        validate(outside.path(), &report, &cli, &workload)
            .await
            .is_err()
    );
    tokio::fs::write(&path, workload.xml.replace("check_1'", "other_1'"))
        .await
        .unwrap();
    assert!(
        validate(dir.path(), &report, &cli, &workload)
            .await
            .is_err()
    );
    tokio::fs::remove_file(path).await.unwrap();
    assert!(
        validate(dir.path(), &report, &cli, &workload)
            .await
            .is_err()
    );
}
