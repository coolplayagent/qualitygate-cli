//! Compare complete delivery checks on a fixed index and working tree.

use super::{ASSETS, commit_fixture, compare, invoke, retained, text};
use anyhow::{Context, Result, ensure};
use qualitygate::{
    domain::{
        Artifact,
        digest::{is_sha256, sha256},
    },
    runner,
    snapshot::{File, content_digest},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

const EDIT: &str = "module-00/file-00000";
const COMMAND: &[&str] = &["git", "hash-object", "--no-filters", "--", "file-00000"];
const PROBE: &[&str] = &["git", "--version"];

#[derive(Clone, Copy)]
struct Fixture {
    files: usize,
    bytes: usize,
    commands: usize,
    identical: bool,
}

struct Expected {
    config: String,
    content: String,
    commit: String,
    git: Artifact,
    version: Vec<u8>,
    outputs: Vec<Vec<u8>>,
}

impl Fixture {
    fn write(self, root: &Path) -> Result<(String, String)> {
        let mut paths = BTreeMap::new();
        let mut write = |name: String, bytes: Vec<u8>| -> Result<()> {
            std::fs::write(root.join(&name), &bytes)?;
            paths.insert(
                name,
                File {
                    bytes,
                    executable: false,
                },
            );
            Ok(())
        };
        let checks: Vec<_> = (0..self.commands)
            .map(|i| {
                json!({
                    "id": format!("cmd-{i:02}"), "cwd": format!("module-{i:02}"),
                    "argv": COMMAND, "tools": [{"id":"probe","argv":PROBE}]
                })
            })
            .collect();
        let policy = serde_json::to_vec(&json!({
            "schema_version":1,"rules":{"line-ending":{"enabled":true}},"checks":checks
        }))?;
        let config = sha256(&policy);
        write("qualitygate.yaml".into(), policy)?;
        for index in 0..self.files {
            let directory = format!("module-{:02}", index % 16);
            if index < 16 {
                std::fs::create_dir(root.join(&directory))?;
            }
            let id = if self.identical { 0 } else { index };
            let mut bytes = format!("{id:07}").into_bytes();
            bytes.resize(self.bytes - 1, b'z');
            bytes.push(b'\n');
            write(format!("{directory}/file-{:05}", index / 16), bytes)?;
        }
        paths
            .get_mut(EDIT)
            .context("Fixture lacks edited path")?
            .bytes = b"changed!\n".to_vec();
        Ok((config, content_digest(&paths)))
    }

    async fn prepare(self, root: &Path) -> Result<Expected> {
        let path = root.to_owned();
        let (config, content) = tokio::task::spawn_blocking(move || self.write(&path)).await??;
        commit_fixture(root).await?;
        tokio::fs::write(root.join(EDIT), b"changed!\n").await?;
        let env = BTreeMap::new();
        invoke(root, &["git", "add", "--", EDIT], &env, 0).await?;
        let commit = invoke(root, &["git", "rev-parse", "--verify", "HEAD"], &env, 0)
            .await?
            .1;
        let git = runner::identity::executable("git", root).await?;
        let version = invoke(root, PROBE, &env, 0).await?.1;
        let mut outputs = Vec::new();
        for index in 0..self.commands {
            let cwd = root.join(format!("module-{index:02}"));
            outputs.push(invoke(&cwd, COMMAND, &env, 0).await?.1);
        }
        Ok(Expected {
            config,
            content,
            commit: std::str::from_utf8(&commit)?.trim().to_owned(),
            git,
            version,
            outputs,
        })
    }
}

impl Expected {
    async fn verify(
        &self,
        directory: &Path,
        report: &Value,
        cli: &Artifact,
        mode: &str,
    ) -> Result<Value> {
        let snapshot = &report["snapshot"];
        let selection = &report["selection"];
        let checks = report["checks"].as_array().context("No checks")?;
        let mut order = vec!["line-ending".to_owned()];
        order.extend((0..self.outputs.len()).map(|i| format!("cmd-{i:02}")));
        ensure!(
            report["plan"]["execution_order"] == json!(order),
            "Execution order changed"
        );
        order.sort();
        ensure!(
            report["evaluator_digest"] == cli.digest
                && report["profile"] == "full"
                && report["scope"] == "delivery"
                && report["plan"]["required_checks"] == json!(order)
                && report["plan"]["pending_delivery_checks"] == json!([])
                && report["gate"] == json!({"complete":true,"decision":"pass","blockers":[]})
                && report["policy"]["config_digest"] == self.config
                && report["policy"]["rules_digest"]
                    .as_str()
                    .is_some_and(is_sha256)
                && snapshot["mode"] == mode
                && snapshot["base"] == self.commit
                && snapshot["head"] == self.commit
                && snapshot["content_digest"] == self.content
                && snapshot["verification_digest"]
                    .as_str()
                    .is_some_and(is_sha256)
                && selection["mode"] == "delivery"
                && selection["excluded_paths"] == json!([])
                && selection["changed_files"] == json!([EDIT])
                && selection["changed_lines"] == 1
                && selection["execution_context_digest"] == self.content
                && checks.len() == self.outputs.len() + 1,
            "Incomplete delivery, changed inputs or unexpected workload"
        );
        for check in checks {
            ensure!(
                check["required"] == true
                    && check["severity"] == "error"
                    && check["applicability"] == "applicable"
                    && check["execution"]["status"] == "completed"
                    && check["verdict"] == "pass"
                    && check["diagnostics"] == json!([]),
                "Missing or incomplete check"
            );
        }
        ensure!(
            checks[0]["id"] == "line-ending" && checks[0]["matched_entities"] == 1,
            "Missing line-ending evidence"
        );
        let mut logs = BTreeSet::new();
        for (index, (check, output)) in checks[1..].iter().zip(&self.outputs).enumerate() {
            let execution = &check["execution"];
            let metadata = &check["metadata"];
            let inputs = &metadata["input_integrity"];
            let tools = metadata["tools"].as_array().context("Missing probes")?;
            let artifacts = execution["artifacts"]
                .as_array()
                .context("Missing command logs")?;
            ensure!(
                tools.len() == 1 && artifacts.len() == 2,
                "Incomplete evidence"
            );
            let probe = &tools[0];
            ensure!(
                check["id"] == format!("cmd-{index:02}")
                    && execution["cwd"] == format!("module-{index:02}")
                    && execution["argv"] == json!(COMMAND)
                    && execution["exit_code"] == 0
                    && metadata["command_executable"] == json!(self.git)
                    && metadata["execution_snapshot"] == *snapshot
                    && inputs["before"] == "verified"
                    && inputs["after"] == "verified"
                    && inputs["snapshot_digest"] == self.content
                    && probe["id"] == "probe"
                    && probe["argv"] == json!(PROBE)
                    && probe["cwd"] == execution["cwd"]
                    && probe["executable"] == json!(self.git)
                    && probe["snapshot_digest"] == self.content
                    && probe["exit_code"] == 0
                    && probe["timed_out"] == false
                    && probe["version"] == std::str::from_utf8(&self.version)?.trim(),
                "Command or tool identity mismatch at {index}"
            );
            for (artifact, expected) in [
                (&artifacts[0], output.as_slice()),
                (&artifacts[1], &[]),
                (&probe["stdout"], self.version.as_slice()),
                (&probe["stderr"], &[]),
            ] {
                let path = &artifact["path"];
                let bytes = retained(directory, path, expected.len()).await?;
                ensure!(
                    logs.insert(
                        tokio::fs::canonicalize(path.as_str().context("Missing log path")?).await?
                    ) && artifact["bytes"] == expected.len()
                        && artifact["digest"] == sha256(expected)
                        && bytes == expected,
                    "Missing, reused or incorrect log at {index}"
                );
            }
        }
        Ok(json!({
            "snapshot":snapshot, "selection":selection, "policy":report["policy"],
            "plan":report["plan"], "gate":report["gate"], "git":self.git,
            "checks":checks.len(), "logs":logs.len()
        }))
    }
}

pub(super) async fn run(binaries: &[Artifact; 2]) -> Result<()> {
    let small = Fixture {
        files: 1,
        bytes: 64,
        commands: 0,
        identical: false,
    };
    let many = Fixture {
        files: 18_000,
        bytes: 2048,
        ..small
    };
    let bulk = Fixture {
        files: 96,
        bytes: 1_966_080,
        ..small
    };
    for (name, fixture) in [
        ("startup", small),
        ("large-blobs", bulk),
        (
            "repeated-blobs",
            Fixture {
                identical: true,
                ..many
            },
        ),
        (
            "eight-commands",
            Fixture {
                commands: 8,
                ..many
            },
        ),
    ] {
        let repository = tempfile::tempdir()?;
        let root = repository.path();
        let expected = fixture.prepare(root).await?;
        for mode in ["staged", "worktree"] {
            compare(binaries, &format!("full-{name}-{mode}"), async |cli| {
                let evidence = tempfile::tempdir()?;
                let dir = evidence.path();
                let env = BTreeMap::from([
                    ("QUALITYGATE_HOME".into(), text(dir)?.into()),
                    ("QUALITYGATE_BUILTIN_RULES_DIR".into(), ASSETS.into()),
                ]);
                let argv = [
                    &cli.path,
                    "--root",
                    text(root)?,
                    "check",
                    &format!("--{mode}"),
                    "--profile",
                    "full",
                    "--snapshot-jobs",
                    "4",
                    "--format",
                    "json",
                ];
                let (elapsed, stdout) = invoke(root, &argv, &env, 0).await?;
                let report: Value = serde_json::from_slice(&stdout)?;
                let saved = retained(dir, &report["context"]["report_path"], stdout.len()).await?;
                ensure!(
                    stdout.strip_suffix(b"\n") == Some(saved.as_slice()),
                    "Report mismatch"
                );
                Ok((elapsed, expected.verify(dir, &report, cli, mode).await?))
            })
            .await?;
        }
    }
    Ok(())
}

#[tokio::test]
async fn snapshot_samples_reject_changed_inputs_skipped_probes_and_shared_logs() {
    let root = tempfile::tempdir().unwrap();
    let expected = Fixture {
        files: 2,
        bytes: 64,
        commands: 1,
        identical: false,
    }
    .prepare(root.path())
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let log = |name: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        json!({"path":path,"bytes":bytes.len(),"digest":sha256(bytes)})
    };
    let snapshot = json!({
        "mode":"staged","base":expected.commit,"head":expected.commit,
        "content_digest":expected.content,"verification_digest":sha256(b"scope")
    });
    let cli = Artifact {
        path: "cli".into(),
        bytes: 3,
        digest: sha256(b"cli"),
    };
    let report = json!({
        "evaluator_digest":cli.digest,"profile":"full","scope":"delivery","snapshot":snapshot,
        "selection":{"mode":"delivery","changed_files":[EDIT],"changed_lines":1,
            "excluded_paths":[],"execution_context_digest":expected.content},
        "policy":{"config_digest":expected.config,"rules_digest":sha256(b"rules")},
        "plan":{"execution_order":["line-ending","cmd-00"],"required_checks":["cmd-00","line-ending"],
            "pending_delivery_checks":[]},
        "gate":{"decision":"pass","complete":true,"blockers":[]},
        "checks":[
            {"id":"line-ending","matched_entities":1,"severity":"error","required":true,
                "applicability":"applicable","verdict":"pass","diagnostics":[],"execution":{"status":"completed"}},
            {"id":"cmd-00","severity":"error","required":true,"applicability":"applicable",
                "verdict":"pass","diagnostics":[],
                "execution":{"status":"completed","exit_code":0,"cwd":"module-00","argv":COMMAND,
                    "artifacts":[log("out",&expected.outputs[0]),log("err",b"")]},
                "metadata":{"execution_snapshot":snapshot,"command_executable":expected.git,
                    "input_integrity":{"before":"verified","after":"verified","snapshot_digest":expected.content},
                    "tools":[{"id":"probe","cwd":"module-00","argv":PROBE,"executable":expected.git,
                        "exit_code":0,"timed_out":false,"snapshot_digest":expected.content,
                        "version":std::str::from_utf8(&expected.version).unwrap().trim(),
                        "stdout":log("probe-out",&expected.version),"stderr":log("probe-err",b"")}]}}
        ]
    });
    let verify = async |sample: &Value| expected.verify(dir.path(), sample, &cli, "staged").await;
    assert_eq!(verify(&report).await.unwrap()["logs"], 4);
    for pointer in [
        "/snapshot/verification_digest",
        "/selection/changed_files",
        "/plan/required_checks",
        "/checks/0/execution/status",
        "/checks/1/metadata/input_integrity/after",
        "/checks/1/metadata/tools/0/executable",
        "/checks/1/metadata/tools/0/stdout/digest",
        "/checks/1/execution/artifacts",
    ] {
        let mut changed = report.clone();
        *changed.pointer_mut(pointer).unwrap() = Value::Null;
        assert!(verify(&changed).await.is_err(), "{pointer}");
    }
    let mut reused = report.clone();
    reused["checks"][1]["metadata"]["tools"][0]["stderr"] =
        report["checks"][1]["execution"]["artifacts"][1].clone();
    assert!(verify(&reused).await.is_err());
    std::fs::write(dir.path().join("out"), b"incorrect").unwrap();
    assert!(verify(&report).await.is_err());
}
