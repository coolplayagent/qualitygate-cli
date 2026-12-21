//! Compare the same selected rule across releases with distinct asset inventories.
//! Recompute each policy from its CLI's resolved config before timing any checks.
use super::{capture_report, commit_fixture, compare, invoke, text};
use anyhow::{Context, Result, ensure};
use qualitygate::{
    config::{Config, catalog::Catalog, policy_promotion::bound_rules_digest},
    domain::{Artifact, digest::sha256},
    runner::identity::selected_evaluator,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

#[path = "../benchmark_support/shell_fixture.rs"]
mod fixture;

const RULE: &str = "shell-eval";
const CONFIG: &[u8] =
    br#"{"schema_version":1,"rulesets":["lang-shell"],"rules":{"shell-eval":{"severity":"error"}}}"#;

fn file(index: usize) -> String {
    format!("src/fixture{index:03}.sh")
}

async fn inspect(root: &Path, cli: &Artifact, assets: &str) -> Result<Value> {
    let evidence = tempfile::tempdir()?;
    let env = BTreeMap::from([
        ("QUALITYGATE_HOME".into(), text(evidence.path())?.into()),
        ("QUALITYGATE_BUILTIN_RULES_DIR".into(), assets.into()),
    ]);
    let args = [
        &cli.path,
        "--root",
        text(root)?,
        "config",
        "--show",
        "--format",
        "json",
    ];
    let (_, bytes) = invoke(root, &args, &env, 0).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

struct Policies {
    expected: [Value; 2],
    definition_digest: String,
}

impl Policies {
    fn resolve(views: &[Value; 2]) -> Result<Self> {
        let definition = &views[0]["catalog"]["entries"][RULE];
        ensure!(
            views[0]["config"] == views[1]["config"]
                && definition == &views[1]["catalog"]["entries"][RULE]
                && definition["package"] == "lang-shell"
                && definition["builtin"]["id"] == RULE
                && definition["builtin"]["version"] == 1
                && definition["builtin"]["implementation"] == "language-syntax",
            "Selected configuration or Shell definition changed"
        );
        let config: Config = serde_json::from_value(views[0]["config"].clone())?;
        ensure!(
            config.rules.len() == 1 && config.rules.contains_key(RULE) && config.checks.is_empty(),
            "Expected only shell-eval"
        );
        let policy = |view: &Value| -> Result<Value> {
            let catalog: Catalog = serde_json::from_value(view["catalog"].clone())?;
            let rules = bound_rules_digest(&config, &catalog, None)?;
            Ok(json!({
                "source":"qualitygate.yaml", "config_digest":sha256(CONFIG), "rules_digest":rules,
                "task_contract_digest":null, "trust":"local_candidate", "changes":[]
            }))
        };
        Ok(Self {
            expected: [policy(&views[0])?, policy(&views[1])?],
            definition_digest: sha256(&serde_json::to_vec(definition)?),
        })
    }

    fn validate(
        &self,
        report: &Value,
        cli: &Artifact,
        side: usize,
        failing: bool,
    ) -> Result<Value> {
        let gate = &report["gate"];
        let snapshot = &report["snapshot"];
        let check = &report["checks"][0];
        let rows = check["diagnostics"]
            .as_array()
            .context("Missing diagnostics")?;
        let count = if failing { fixture::COUNT } else { 0 };
        let verdict = if failing { "fail" } else { "pass" };
        ensure!(
            report["policy"] == self.expected[side]
                && report["evaluator_digest"] == cli.digest
                && report["profile"] == "full"
                && report["scope"] == "delivery"
                && report["plan"]["pending_delivery_checks"] == json!([])
                && snapshot["mode"] == "worktree"
                && snapshot["content_digest"].is_string()
                && snapshot["verification_digest"].is_string()
                && gate["complete"] == true
                && gate["decision"] == verdict,
            "Unexpected policy, evaluator, inputs or gate"
        );
        ensure!(
            report["checks"]
                .as_array()
                .is_some_and(|checks| checks.len() == 1)
                && check["id"] == RULE
                && check["rule_version"] == 1
                && check["required"] == true
                && check["severity"] == "error"
                && check["applicability"] == "applicable"
                && check["execution"]["status"] == "completed"
                && check["verdict"] == verdict
                && check["matched_entities"] == count
                && rows.len() == count,
            "Incorrect Shell coverage"
        );
        for (index, row) in rows.iter().enumerate() {
            ensure!(
                row["file"] == file(index)
                    && row["range"]["start_line"] == fixture::LINE
                    && row["range"]["end_line"] == fixture::LINE
                    && row["fingerprint"].is_string(),
                "Missing or misordered Shell finding in {}",
                file(index)
            );
        }
        let fingerprints = rows
            .iter()
            .filter_map(|d| d["fingerprint"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        Ok(json!({
            "snapshot":snapshot,"policies":self.expected,"gate":gate,
            "definition_digest":self.definition_digest, "matched":count,
            "fingerprints_digest":sha256(fingerprints.as_bytes()),
            "diagnostics_digest":sha256(&serde_json::to_vec(rows)?)
        }))
    }
}

pub(super) async fn run(paths: [&str; 2], dirs: [&str; 2]) -> Result<()> {
    let binaries = [
        selected_evaluator(&dunce::canonicalize(paths[0])?).await?,
        selected_evaluator(&dunce::canonicalize(paths[1])?).await?,
    ];
    ensure!(
        binaries[0].path != binaries[1].path,
        "Supply two distinct CLI paths"
    );
    let [old, new] = [dunce::canonicalize(dirs[0])?, dunce::canonicalize(dirs[1])?];
    let assets = [text(&old)?, text(&new)?];
    for failing in [false, true] {
        let repo = tempfile::tempdir()?;
        let root = repo.path();
        tokio::fs::write(root.join("qualitygate.yaml"), CONFIG).await?;
        commit_fixture(root).await?;
        tokio::fs::create_dir(root.join("src")).await?;
        let source = fixture::source(failing);
        for index in 0..fixture::COUNT {
            tokio::fs::write(root.join(file(index)), &source).await?;
        }
        let policies = Policies::resolve(&[
            inspect(root, &binaries[0], assets[0]).await?,
            inspect(root, &binaries[1], assets[1]).await?,
        ])?;
        let name = if failing {
            "shell-eval-fail"
        } else {
            "shell-eval-pass"
        };
        // Recheck commands include the absolute root. Repeat on this same
        // disposable repository so even the full diagnostic bytes must agree.
        let reference = std::cell::OnceCell::new();
        for round in 1..=3 {
            compare(&binaries, &format!("{name}-{round}"), async |cli| {
                let side = usize::from(cli.path == binaries[1].path);
                let evidence = tempfile::tempdir()?;
                let (elapsed, report) =
                    capture_report(root, cli, evidence.path(), assets[side], failing, false)
                        .await?;
                let observed = policies.validate(&report, cli, side, failing)?;
                ensure!(
                    reference.get_or_init(|| observed.clone()) == &observed,
                    "Shell evidence changed between rounds"
                );
                Ok((elapsed, observed))
            })
            .await?;
        }
    }
    Ok(())
}

#[test]
fn shell_measurements_pin_both_catalogs_and_the_selected_rule() {
    let config = qualitygate::config::parse(CONFIG).unwrap();
    let mut catalog = Catalog::load(&config, []).unwrap();
    let config = catalog.resolve(&config).unwrap();
    let new = json!({"config":config,"catalog":catalog});
    assert!(
        catalog
            .entries
            .remove("shell-single-quoted-variable")
            .is_some()
    );
    let old = json!({"config":config,"catalog":catalog});
    let views = [old, new];
    let policies = Policies::resolve(&views).unwrap();
    assert_ne!(policies.expected[0], policies.expected[1]);
    for key in [
        "/catalog/entries/shell-eval/builtin/spec",
        "/config/rules/shell-eval/severity",
    ] {
        let mut mismatch = views.clone();
        *mismatch[1].pointer_mut(key).unwrap() = json!("changed");
        assert!(Policies::resolve(&mismatch).is_err());
    }
    let cli = Artifact {
        path: "cli".into(),
        bytes: 3,
        digest: sha256(b"cli"),
    };
    let diagnostics: Vec<_> = (0..fixture::COUNT)
        .map(|index| {
            json!({
                "file":file(index),"range":{"start_line":81,"end_line":81},
                "fingerprint":sha256(file(index).as_bytes())
            })
        })
        .collect();
    let mut report = json!({
        "profile":"full","scope":"delivery","plan":{"pending_delivery_checks":[]},
        "evaluator_digest":cli.digest, "policy":policies.expected[0],
        "snapshot":{"mode":"worktree","verification_digest":sha256(b"scope"),"content_digest":sha256(b"input")},
        "gate":{"complete":true,"decision":"fail"},
        "checks":[{"id":RULE,"rule_version":1,"severity":"error","required":true,
            "applicability":"applicable","execution":{"status":"completed"},"verdict":"fail",
            "matched_entities":fixture::COUNT,"diagnostics":diagnostics}]
    });
    let expected = policies.validate(&report, &cli, 0, true).unwrap();
    assert!(policies.validate(&report, &cli, 1, true).is_err());
    report["policy"] = policies.expected[1].clone();
    assert_eq!(policies.validate(&report, &cli, 1, true).unwrap(), expected);
    for key in [
        "/checks/0/execution/status",
        "/checks/0/diagnostics/1/range/start_line",
        "/gate/complete",
    ] {
        let mut incomplete = report.clone();
        *incomplete.pointer_mut(key).unwrap() = Value::Null;
        assert!(policies.validate(&incomplete, &cli, 1, true).is_err());
    }
    report["checks"][0]["diagnostics"][0]["fingerprint"] = json!(sha256(b"changed"));
    assert_ne!(policies.validate(&report, &cli, 1, true).unwrap(), expected);
    assert_eq!(fixture::source(true).lines().count(), 81);
    assert_eq!(fixture::COUNT, 64);
}
