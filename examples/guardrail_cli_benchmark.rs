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

async fn commit_fixture(root: &Path) -> Result<()> {
    for argv in [
        &["git", "init", "--quiet"][..],
        &["git", "add", "--", "."],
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
    Ok(())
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
    commit_fixture(root).await?;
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

async fn capture_report(
    root: &Path,
    cli: &Artifact,
    evidence: &Path,
    failing: bool,
    feedback: bool,
) -> Result<(u128, Value)> {
    let env = BTreeMap::from([
        ("QUALITYGATE_HOME".into(), text(evidence)?.into()),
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
    if feedback {
        argv.extend(["--feedback", "--envelope", "--feedback-max-bytes", "32768"]);
    }
    let (elapsed, stdout) = invoke(root, &argv, &env, i32::from(failing)).await?;
    let wire: Value = serde_json::from_slice(&stdout)?;
    let report = if feedback {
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
        let bytes = retained(evidence, &artifact["path"], 32 * 1024 * 1024).await?;
        ensure!(
            artifact["bytes"] == bytes.len() && artifact["digest"] == sha256(&bytes),
            "Incorrect report digest"
        );
        serde_json::from_slice(&bytes)?
    } else {
        let bytes = retained(evidence, &wire["context"]["report_path"], stdout.len()).await?;
        ensure!(
            stdout.strip_suffix(b"\n") == Some(bytes.as_slice()),
            "Saved and displayed reports differ"
        );
        wire
    };
    Ok((elapsed, report))
}

async fn sample(root: &Path, cli: &Artifact, workload: &Workload) -> Result<(u128, Value)> {
    let evidence = tempfile::tempdir()?;
    let (elapsed, report) = capture_report(
        root,
        cli,
        evidence.path(),
        workload.failing,
        workload.failing,
    )
    .await?;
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

// Use the same, unchanged rule definitions in both binaries. These workloads
// separate repeated parsing from a large diff with very few changed lines.
#[derive(Clone, Copy)]
enum RuleSuite {
    Headers,
    Sparse,
    SparseSyntax,
    Bindings,
}

const FUNCTIONS: usize = 1_400;
const RETAINED_ROWS: usize = 60_000;

impl RuleSuite {
    fn rules(self) -> &'static [&'static str] {
        match self {
            Self::Headers => &[
                "cpp-use-nullptr",
                "c-no-atoi",
                "c-no-goto",
                "c-no-process-launch",
                "cpp-no-const-cast",
                "cpp-no-delete-this",
                "cpp-no-macro-constant",
                "cpp-no-reinterpret-cast",
                "cpp-no-using-namespace-in-header",
                "cpp-prefer-make-smart-pointer",
            ],
            Self::Sparse => &[
                "security-sensitive-api",
                "todo-marker",
                "py-hardcoded-credentials",
                "py-insecure-randomness",
                "py-jsonpickle",
                "py-pickle-load",
                "py-sensitive-info-in-log",
                "py-shell-equals-true",
                "py-tempfile-mktemp",
                "py-tls-verify-disabled",
                "py-yaml-unsafe-load",
            ],
            Self::SparseSyntax => &["py-eval-exec"],
            Self::Bindings => &[
                "no-print",
                "no-os-path",
                "no-test-sleep",
                "py-eval-exec",
                "py-mutable-default-argument",
            ],
        }
    }

    fn files(self) -> usize {
        match self {
            Self::Headers => 8,
            Self::Sparse | Self::SparseSyntax => 6,
            Self::Bindings => 4,
        }
    }

    fn path(self, index: usize) -> String {
        match self {
            Self::Headers => format!("orders_{index}.hpp"),
            Self::Sparse | Self::SparseSyntax => format!("orders_{index}.py"),
            Self::Bindings => format!("orders_{index}_test.py"),
        }
    }

    fn sparse_source(self, index: usize, retained: &str, call: &str) -> String {
        match (self, index % 3) {
            (Self::SparseSyntax, 1) => format!("value = 0\n{retained}value = {call}(raw)\n"),
            (Self::SparseSyntax, 2) => {
                let target = if call == "eval" { "read" } else { call };
                format!(
                    "def check(raw):\n    return {target}(raw)\nvalue = 0\n{retained}from builtins import eval as run\nread = run\n"
                )
            }
            _ => format!("value = {call}(raw)\n{retained}"),
        }
    }

    async fn prepare(self, root: &Path, failing: bool) -> Result<String> {
        let sets = match self {
            Self::Headers => vec!["lang-c", "lang-cpp"],
            Self::Sparse | Self::SparseSyntax | Self::Bindings => vec!["lang-python"],
        };
        let rules: BTreeMap<_, _> = self
            .rules()
            .iter()
            .map(|&id| (id, json!({"severity":"error"})))
            .collect();
        let config =
            serde_json::to_vec(&json!({"schema_version":1,"rulesets":sets,"rules":rules}))?;
        tokio::fs::write(root.join("qualitygate.yaml"), &config).await?;
        let mut sources = Vec::new();
        for index in 0..self.files() {
            let mut source = String::new();
            match self {
                Self::Headers => {
                    for n in 0..480 {
                        writeln!(source, "int f_{index}_{n}(int v) {{ return v + 7; }}")?;
                    }
                    if failing {
                        // One concrete signal per rule, in the order above.
                        source.push_str(concat!(
                            "void *p = NULL;\n",
                            "int convert() { return std::atoi(text); }\n",
                            "void jump() { goto end; end: return; }\n",
                            "void launch() { ::CreateProcessW(args); }\n",
                            "auto x = const_cast<int*>(q);\n",
                            "struct X { void drop() { delete this; } };\n",
                            "#define LIMIT 16\n",
                            "auto y = reinterpret_cast<int*>(p);\n",
                            "using namespace std;\n",
                            "std::unique_ptr<Widget> w{new Widget()};\n",
                        ));
                    } else {
                        writeln!(source, "void *p_{index} = nullptr;")?;
                    }
                }
                Self::Bindings => {
                    // Each function shadows the builtin and has its own scope.
                    for n in 0..FUNCTIONS {
                        writeln!(source, "def f_{index}_{n}(print, arg): return print(arg)")?;
                    }
                    source.push_str(concat!(
                        "from builtins import print as emit, eval as evaluate, list as make\n",
                        "from os import path as fs\nfrom time import sleep as pause\n"
                    ));
                    source.push_str(if failing {
                        "emit(x)\nfs.join(a,b)\npause(1)\nevaluate(raw)\ndef load(value=make()): pass\n"
                    } else {
                        "write(x)\njoin(a,b)\nwait(1)\nparse(raw)\ndef load(value=None): pass\n"
                    });
                }
                Self::Sparse | Self::SparseSyntax => {
                    let tail = "value += 1\n".repeat(RETAINED_ROWS);
                    let initial = if matches!(self, Self::SparseSyntax) {
                        self.sparse_source(index, &tail, "parse")
                    } else {
                        format!("value = 0\n{tail}")
                    };
                    tokio::fs::write(root.join(self.path(index)), initial).await?;
                    let call = if failing { "eval" } else { "compute" };
                    source = self.sparse_source(index, &tail, call);
                }
            }
            sources.push(source);
        }
        commit_fixture(root).await?;
        for (index, source) in sources.iter().enumerate() {
            tokio::fs::write(root.join(self.path(index)), source).await?;
        }
        Ok(sha256(&config))
    }

    fn validate(
        self,
        report: &Value,
        cli: &Artifact,
        config: &str,
        failing: bool,
    ) -> Result<Value> {
        let checks = report["checks"].as_array().context("Missing rule checks")?;
        let snapshot = &report["snapshot"];
        let policy = &report["policy"];
        let gate = &report["gate"];
        ensure!(
            report["evaluator_digest"] == cli.digest
                && report["profile"] == "full"
                && report["scope"] == "delivery"
                && report["plan"]["pending_delivery_checks"] == json!([])
                && policy["config_digest"] == config
                && policy["rules_digest"].is_string()
                && snapshot["mode"] == "worktree"
                && snapshot["content_digest"].is_string()
                && snapshot["verification_digest"].is_string()
                && gate["complete"] == true
                && gate["decision"] == if failing { "fail" } else { "pass" }
                && checks.len() == self.rules().len(),
            "Unexpected policy, inputs, evaluator, plan or gate"
        );
        let mut counts = BTreeMap::new();
        for (position, &id) in self.rules().iter().enumerate() {
            let check = checks
                .iter()
                .find(|check| check["id"] == id)
                .with_context(|| format!("Missing {id}"))?;
            let fails =
                failing && (!matches!(self, Self::Sparse) || id == "security-sensitive-api");
            let issues = if fails { self.files() } else { 0 };
            let matched = match self {
                Self::Sparse => self.files(),
                Self::Bindings if id.starts_with("no-") => self.files(),
                Self::Headers | Self::SparseSyntax | Self::Bindings => issues,
            };
            let diagnostics = check["diagnostics"]
                .as_array()
                .context("Missing diagnostics")?;
            ensure!(
                check["required"] == true
                    && check["severity"] == "error"
                    && check["rule_version"]
                        == if matches!(self, Self::Bindings | Self::SparseSyntax) {
                            2
                        } else {
                            1
                        }
                    && check["applicability"] == "applicable"
                    && check["execution"]["status"] == "completed"
                    && check["verdict"] == if fails { "fail" } else { "pass" }
                    && check["matched_entities"] == matched
                    && diagnostics.len() == issues,
                "Unexpected coverage for {id}: {}",
                check["matched_entities"]
            );
            for index in 0..issues {
                let line = match self {
                    Self::Headers => 481 + position,
                    Self::Sparse => 1,
                    Self::SparseSyntax => [1, RETAINED_ROWS + 2, 2][index % 3],
                    Self::Bindings => FUNCTIONS + 4 + position,
                };
                ensure!(
                    diagnostics.iter().any(|d| d["file"] == self.path(index)
                        && d["range"]["start_line"] == line
                        && d["range"]["end_line"] == line
                        && d["fingerprint"].is_string()),
                    "Missing expected diagnostic for {id} in {}",
                    self.path(index)
                );
            }
            counts.insert(id, json!({"matched":matched,"issues":issues,"diagnostics_digest":sha256(&serde_json::to_vec(diagnostics)?)}));
        }
        Ok(json!({"snapshot":snapshot,"policy":policy,"gate":gate,"checks":counts}))
    }
}

async fn compare_rules(binaries: &[Artifact; 2], mode: &str) -> Result<()> {
    let suites: &[(RuleSuite, &str)] = match mode {
        "--bindings" => &[(RuleSuite::Bindings, "python-bindings")],
        "--sparse-syntax" => &[(RuleSuite::SparseSyntax, "python-sparse-eval")],
        "--rules" => &[
            (RuleSuite::Headers, "headers"),
            (RuleSuite::Sparse, "sparse"),
        ],
        _ => anyhow::bail!("Unknown rule benchmark {mode}"),
    };
    for &(suite, kind) in suites {
        for failing in [false, true] {
            let root = tempfile::tempdir()?;
            let config = suite.prepare(root.path(), failing).await?;
            let name = format!("{kind}-{}", if failing { "fail" } else { "pass" });
            compare(binaries, &name, async |cli| {
                let evidence = tempfile::tempdir()?;
                let (elapsed, report) =
                    capture_report(root.path(), cli, evidence.path(), failing, false).await?;
                Ok((elapsed, suite.validate(&report, cli, &config, failing)?))
            })
            .await?;
        }
    }
    Ok(())
}

fn statistics(samples: &[u128]) -> Value {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    json!({"median_us": sorted[SAMPLES/2],"p95_us": sorted[29],"samples_us":samples})
}

async fn compare(
    binaries: &[Artifact; 2],
    name: &str,
    measure: impl AsyncFn(&Artifact) -> Result<(u128, Value)>,
) -> Result<()> {
    let mut expected = None;
    let mut samples = [Vec::new(), Vec::new()];
    for pair in 0..(WARM_UPS + SAMPLES) {
        // Alternate the first run in each pair to distribute cache and order effects.
        for side in [pair % 2, 1 - pair % 2] {
            let (elapsed, observed) = measure(&binaries[side]).await?;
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
            "workload":name,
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
        [before, after] | [_, before, after]
            if args.len() == 2
                || matches!(
                    args[0].as_str(),
                    "--rules" | "--bindings" | "--sparse-syntax"
                ) =>
        {
            let binaries = [
                runner::identity::selected_evaluator(&dunce::canonicalize(before)?).await?,
                runner::identity::selected_evaluator(&dunce::canonicalize(after)?).await?,
            ];
            if args.len() == 3 {
                compare_rules(&binaries, &args[0]).await?;
            } else {
                for failing in [false, true] {
                    let root = tempfile::tempdir()?;
                    let workload = fixture(root.path(), failing).await?;
                    let name = if failing {
                        "feedback-envelope"
                    } else {
                        "full-json"
                    };
                    compare(&binaries, name, async |cli| {
                        sample(root.path(), cli, &workload).await
                    })
                    .await?;
                }
            }
        }
        _ => anyhow::bail!("Supply paths to the trusted control and candidate CLI binaries"),
    }
    Ok(())
}

#[test]
fn rule_benchmark_rejects_skipped_checks_and_misplaced_findings() {
    let suite = RuleSuite::Sparse;
    let cli = Artifact {
        path: "control".into(),
        bytes: 7,
        digest: sha256(b"control"),
    };
    let config = sha256(b"policy");
    let diagnostics: Vec<_> = (0..suite.files())
        .map(|i| {
            json!({
                "file":suite.path(i), "range":{"start_line":1,"end_line":1},
                "fingerprint":sha256(suite.path(i).as_bytes())
            })
        })
        .collect();
    let checks: Vec<_> = suite
        .rules()
        .iter()
        .map(|&id| {
            let fails = id == "security-sensitive-api";
            json!({"id":id,"required":true,"severity":"error","rule_version":1,
            "applicability":"applicable","execution":{"status":"completed"},
            "verdict":if fails {"fail"} else {"pass"},"matched_entities":suite.files(),
            "diagnostics":if fails {json!(diagnostics)} else {json!([])}})
        })
        .collect();
    let report = json!({
        "profile":"full","scope":"delivery","plan":{"pending_delivery_checks":[]},
        "evaluator_digest":cli.digest,"checks":checks,
        "snapshot":{"mode":"worktree","content_digest":sha256(b"files"),"verification_digest":sha256(b"inputs")},
        "gate":{"complete":true,"decision":"fail"},
        "policy":{"config_digest":config,"rules_digest":sha256(b"rules")}
    });
    let expected = suite.validate(&report, &cli, &config, true).unwrap();
    for pointer in [
        "/checks/1/execution/status",
        "/checks/2/matched_entities",
        "/checks/0/diagnostics/1/range/start_line",
        "/plan/pending_delivery_checks",
        "/gate/complete",
    ] {
        let mut partial = report.clone();
        *partial.pointer_mut(pointer).unwrap() = Value::Null;
        assert!(
            suite.validate(&partial, &cli, &config, true).is_err(),
            "{pointer}"
        );
    }
    let mut syntax = report.clone();
    let mut first = syntax["checks"][0].clone();
    first["id"] = json!("py-eval-exec");
    first["rule_version"] = json!(2);
    syntax["checks"] = json!([first]);
    let validate = |value: &Value| RuleSuite::SparseSyntax.validate(value, &cli, &config, true);
    assert!(
        validate(&syntax).is_err(),
        "late and deferred calls were misplaced"
    );
    for (i, line) in [1, 60_002, 2, 1, 60_002, 2].into_iter().enumerate() {
        syntax["checks"][0]["diagnostics"][i]["range"] = json!({"start_line":line,"end_line":line});
    }
    assert!(validate(&syntax).is_ok());
    syntax["checks"][0]["rule_version"] = json!(1);
    assert!(validate(&syntax).is_err());
    syntax["checks"][0]["rule_version"] = json!(2);
    syntax["checks"][0]["matched_entities"] = json!(0);
    assert!(validate(&syntax).is_err());

    let mut drift = report;
    drift["checks"][0]["diagnostics"][0]["fingerprint"] = json!(sha256(b"other"));
    assert_ne!(
        suite.validate(&drift, &cli, &config, true).unwrap(),
        expected
    );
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
