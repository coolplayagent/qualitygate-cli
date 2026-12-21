//! Issues 121 and 122 exercise the shipped YAML, public CLI and Git snapshots.
mod common;

use common::{cli, fixture, git, report};
use serde_json::{Value, json};
use std::{fs, path::Path};

const LAYOUT: &str = "c-shared-struct-layout";
const PROTOCOL: &str = "c-protocol-case-sensitive";

fn run(root: &Path, args: &[&str], code: i32) -> Value {
    let mut argv = args.to_vec();
    argv.extend(["--format", "json"]);
    report(&cli(root, &argv), code)
}

fn check<'a>(result: &'a Value, id: &str) -> &'a Value {
    result["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap()
}

#[test]
fn schema_accepts_shipped_syntax_yaml_and_rejects_unrelated_fields() {
    let root = tempfile::tempdir().unwrap();
    let schema = run(
        &root.path().join("missing"),
        &["rules", "schema", "--builtin", "language-syntax"],
        0,
    );
    let references =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("skills/qualitygate-cli/references");
    let shipped: Value = serde_json::from_slice(
        &fs::read(references.join("schemas/language-syntax.schema.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(schema, shipped);
    let validator = jsonschema::draft202012::options().build(&schema).unwrap();
    let mut count = 0;
    let mut layout = None;
    for package in fs::read_dir(references.join("rules")).unwrap() {
        let package = package.unwrap().path();
        if !package.is_dir() {
            continue;
        }
        for file in fs::read_dir(package).unwrap() {
            let file = file.unwrap().path();
            if !file.extension().is_some_and(|ext| ext == "yaml") {
                continue;
            }
            let yaml: Value = serde_norway::from_slice(&fs::read(&file).unwrap()).unwrap();
            if yaml["implementation"] != "language-syntax" {
                continue;
            }
            validator
                .validate(&yaml)
                .unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            count += 1;
            if yaml["id"] == LAYOUT {
                layout = Some(yaml);
            }
        }
    }
    assert_eq!(count, 58);
    let mut valid = layout.unwrap();
    valid["defaults"]["enabled"] = json!(true);
    assert!(!validator.is_valid(&valid));
    valid["defaults"]["parameters"]["shared_structs"] = json!(["Message"]);
    assert!(validator.is_valid(&valid));
    for (path, invalid) in [
        ("/implementation", json!("source-pattern")),
        ("/id", json!("c-buffer-missing-terminator")),
        ("/language", json!(["go"])),
        ("/defaults/parameters/languages", json!(["c"])),
        ("/diagnostic/message", json!(" ")),
        ("/defaults/parameters/shared_structs", json!([])),
        (
            "/defaults/parameters/shared_structs",
            json!(["Message", "Message"]),
        ),
        ("/defaults/parameters/shared_structs", json!(["123"])),
        ("/defaults/parameters/shared_structs", json!([2])),
        (
            "/defaults/parameters/shared_structs",
            json!(["A".repeat(129)]),
        ),
        (
            "/defaults/parameters/shared_structs",
            json!((0..129).map(|n| format!("X{n}")).collect::<Vec<_>>()),
        ),
    ] {
        let mut candidate = valid.clone();
        *candidate.pointer_mut(path).unwrap() = invalid;
        assert!(!validator.is_valid(&candidate), "{path}");
    }
    valid["defaults"]["parameters"]["pattern"] = json!(".*");
    assert!(!validator.is_valid(&valid));
}

#[test]
fn identifiers_are_discoverable_and_require_a_valid_rule_specific_configuration() {
    let directory = fixture();
    let root = directory.path();
    let policy = root.join("qualitygate.yaml");
    fs::write(&policy, "schema_version: 1\nrulesets: [core]\n").unwrap();
    for (rule, key, default) in [
        (LAYOUT, "shared_structs", Value::Null),
        (PROTOCOL, "protocol_fields", json!(["value"])),
    ] {
        let description = run(root, &["rules", "describe", rule], 0);
        assert_eq!(description["enabled"], false);
        let item = description["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == key)
            .unwrap();
        assert_eq!(item["required"], true);
        assert_eq!(item["default"], default);
        let validator = jsonschema::draft202012::options()
            .build(&item["schema"])
            .unwrap();
        assert!(validator.is_valid(&json!(["Packet", "_response2"])));
        assert!(!validator.is_valid(&json!(["x->name"])));
    }
    let unchanged = fs::read(&policy).unwrap();
    for args in [
        vec!["rules", "enable", LAYOUT],
        vec!["rules", "configure", LAYOUT, "--param", "shared_structs=[]"],
        vec![
            "rules",
            "configure",
            LAYOUT,
            "--param",
            r#"shared_structs=["X","X"]"#,
        ],
        vec![
            "rules",
            "configure",
            LAYOUT,
            "--param",
            r#"shared_structs=["not a name"]"#,
        ],
        vec![
            "rules",
            "configure",
            PROTOCOL,
            "--param",
            r#"protocol_fields=["hdr->value"]"#,
        ],
        vec![
            "rules",
            "configure",
            PROTOCOL,
            "--param",
            r#"shared_structs=["X"]"#,
        ],
        vec![
            "rules",
            "configure",
            "c-unsigned-subtraction",
            "--param",
            r#"protocol_fields=["len"]"#,
        ],
        vec![
            "rules",
            "configure",
            "go-unchecked-type-assertion",
            "--param",
            r#"pattern="." "#,
        ],
    ] {
        assert_eq!(run(root, &args, 2)["gate"]["decision"], "incomplete");
        assert_eq!(fs::read(&policy).unwrap(), unchanged, "{args:?}");
        assert!(!root.join("qualitygate.yaml.lock").exists());
    }
    run(
        root,
        &[
            "rules",
            "configure",
            LAYOUT,
            "--param",
            r#"shared_structs=["Packet"]"#,
        ],
        0,
    );
    let config = run(root, &["config", "--show"], 0);
    assert_eq!(config["config"]["rules"][LAYOUT]["enabled"], false);
    run(root, &["rules", "enable", LAYOUT], 0);
    let config = run(root, &["config", "--show"], 0);
    assert_eq!(config["config"]["rules"][LAYOUT]["enabled"], true);
    assert_eq!(config["config"]["rulesets"], json!(["core", "lang-c"]));
}

#[test]
fn staged_layout_and_worktree_edits_remain_bound_to_selected_bytes_and_fields() {
    let directory = fixture();
    let root = directory.path();
    let policy = root.join("qualitygate.yaml");
    fs::write(
        &policy,
        r#"schema_version: 1
rulesets: [lang-c]
rules:
  c-shared-struct-layout:
    parameters: {shared_structs: [Packet]}
  c-protocol-case-sensitive:
    parameters: {protocol_fields: [header], paths: ["src/**"]}
"#,
    )
    .unwrap();
    let header = root.join("record.h");
    fs::write(&header, "struct Packet { int a; int b; };\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "shared ABI"]);
    fs::create_dir(root.join("src")).unwrap();
    let code = "void f(){ if(strcmp(req->header,\"Upgrade\")==0) use(); }\n";
    fs::write(root.join("src/resolve.c"), code).unwrap();
    fs::write(root.join("skipped.c"), code).unwrap();
    fs::write(&header, "struct Packet { int a; int middle; int b; };\n").unwrap();
    git(root, &["add", "."]);
    fs::write(&header, "struct Packet { int a; int b; int tail; };\n").unwrap();
    let result = run(root, &["check", "--staged"], 0);
    let layout = check(&result, LAYOUT);
    assert_eq!(result["gate"]["decision"], "pass");
    assert_eq!(layout["verdict"], "fail");
    assert_eq!(layout["diagnostics"][0]["evidence"]["symbol"], "Packet");
    assert_eq!(
        layout["diagnostics"][0]["evidence"]["baseline_path"],
        "record.h"
    );
    let findings = check(&result, PROTOCOL)["diagnostics"].as_array().unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["file"], "src/resolve.c");
    assert_eq!(findings[0]["evidence"]["symbol"], "header");
    let current = run(root, &["check", "--worktree"], 0);
    assert_eq!(check(&current, LAYOUT)["verdict"], "pass");
    run(
        root,
        &[
            "rules",
            "configure",
            PROTOCOL,
            "--param",
            r#"protocol_fields=["value"]"#,
        ],
        0,
    );
    let updated = run(root, &["check", "--worktree"], 0);
    assert_eq!(check(&updated, PROTOCOL)["verdict"], "pass");
    assert_ne!(
        result["snapshot"]["content_digest"],
        current["snapshot"]["content_digest"]
    );
}

#[test]
fn yaml_is_an_independent_opt_in_pack_and_incomplete_parses_remain_visible() {
    let directory = fixture();
    let root = directory.path();
    let id = "yaml-numeric-semicolon";
    fs::write(
        root.join("qualitygate.yaml"),
        "schema_version: 1\nrulesets: [core]\n",
    )
    .unwrap();
    run(root, &["rules", "enable", id], 0);
    let config = run(root, &["config", "--show"], 0);
    assert_eq!(config["config"]["rulesets"], json!(["core", "lang-yaml"]));
    fs::write(root.join("service.yml"), "threshold: 2097152;\n").unwrap();
    let result = run(root, &["check", "--worktree"], 0);
    assert_eq!(result["gate"]["decision"], "pass");
    let warning = check(&result, id);
    assert_eq!(warning["verdict"], "fail");
    assert_eq!(warning["required"], false);
    assert_eq!(warning["severity"], "warning");
    assert_eq!(
        warning["diagnostics"][0]["evidence"]["node_kind"],
        "plain_scalar"
    );
    fs::write(root.join("service.yml"), "threshold: '2097152;'\n").unwrap();
    let clean = run(root, &["check", "--worktree"], 0);
    assert_eq!(check(&clean, id)["verdict"], "pass");
    fs::write(root.join("service.yml"), "threshold: [\n").unwrap();
    let blocked = run(root, &["check", "--worktree"], 2);
    assert_eq!(blocked["gate"]["decision"], "incomplete");
    let result = check(&blocked, id);
    assert!(result["verdict"].is_null());
    assert_eq!(result["execution"]["status"], "blocked");
}

#[test]
fn trial_policy_distinguishes_all_22_warnings_and_their_repairs_in_one_snapshot() {
    let repo = fixture();
    let root = repo.path();
    fs::write(
        root.join("qualitygate.yaml"),
        include_bytes!("../skills/qualitygate-cli/references/examples/syntax-reviews.yaml"),
    )
    .unwrap();
    fs::write(
        root.join("queue.h"),
        "struct QueueHeader { int count; int offset; };\n",
    )
    .unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "shared header and trial policy"]);
    let sources = [
        (
            "api.go",
            "package api\nfunc f(x any) { v:=x.(string); switch v { case \"\": return } }\n",
            "package api\nfunc f(x any) { v, ok:=x.(string); if !ok {return}; switch v {default: return} }\n",
        ),
        (
            "api.tsx",
            "export function f(x: number) { return x; }\n",
            "export function f(x: number): number { return x; }\n",
        ),
        (
            "load.py",
            "import tarfile\ntarfile.open(name).extractall(dest)\n",
            "import tarfile\ntarfile.open(name).extractall(dest, filter='data')\n",
        ),
        (
            "run.sh",
            "f() { local d=tmp; trap 'echo \"$d\"' EXIT; echo $d 'pattern=${d}'; }\n",
            "f() { local d=tmp; trap \"echo $d\" EXIT; echo \"$d\" \"pattern=${d}\"; }\n",
        ),
        (
            "queue.h",
            "struct QueueHeader {int count; int id; int offset;};\n",
            "struct QueueHeader {int count; int offset; int id;};\n",
        ),
        (
            "packet.c",
            r#"#define EACH(n) for(i=0;i<(n);i++) visit(i)
void inspect(void) {
    memcpy(buf,src,n); puts(buf);
    printf("%d", (unsigned long long)n);
    log("%V %V");
    p=array_push(a); p->id=1;
    old=atomic_read(v); if(ok) atomic_add(v,n);
    if (strcmp(hdr->expect, "100-continue") == 0) send();
    use(raw->len - pre->len);
    if (regex_exec(re, text) < 0) return;
    ctx->len=FROM_BE(h->len); use(h->len);
    ev.handler=cb; add_timer(ev);
}
"#,
            r#"#define EACH(n) for(int i=0;i<(n);i++) visit(i)
void inspect(void) {
    memcpy(buf,src,n); buf[n]='\0'; puts(buf);
    printf("%llu", (unsigned long long)n);
    log("%V %V",a,b);
    p=array_push(a); if(!p) return; p->id=1; p->next=NULL;
    old=atomic_fetch_add(v,n);
    if (strcasecmp(hdr->expect, "100-continue") == 0) send();
    if (raw->len >= pre->len) use(raw->len - pre->len);
    if (regex_exec(re, text) <= 0) return;
    ctx->len=FROM_BE(h->len); use(ctx->len);
    ev.handler=cb; ev.data=ctx; add_timer(ev);
}
"#,
        ),
        (
            "state.cc",
            "int calls=0;\nTEST(S,A){++calls;}\nTEST(S,B){EXPECT_EQ(calls,0);}\n",
            "int calls=0;\nTEST(S,A){++calls;}\nTEST(S,B){calls=0; EXPECT_EQ(calls,0);}\n",
        ),
        (
            "limits.yml",
            "threshold: 2097152;\n",
            "threshold: 2097152\n",
        ),
    ];
    let mut policy = None;
    for edited in [true, false] {
        for (path, bad, clean) in sources {
            fs::write(root.join(path), if edited { bad } else { clean }).unwrap();
        }
        let result = run(root, &["check", "--worktree", "--profile", "full"], 0);
        assert_eq!(result["gate"]["decision"], "pass");
        assert_eq!(result["gate"]["complete"], true);
        assert_eq!(result["plan"]["pending_delivery_checks"], json!([]));
        assert_eq!(
            policy.get_or_insert_with(|| result["policy"].clone()),
            &result["policy"]
        );
        let checks = result["checks"].as_array().unwrap();
        assert_eq!(checks.len(), 22);
        for entry in checks {
            let id = entry["id"].as_str().unwrap();
            let required = matches!(
                id,
                "go-unchecked-type-assertion"
                    | "go-switch-missing-default"
                    | "ts-exported-function-return-type"
                    | "py-unsafe-tar-extractall"
            );
            assert_eq!(entry["severity"], "warning", "{id}");
            assert_eq!(entry["required"], required, "{id}");
            assert_eq!(entry["execution"]["status"], "completed", "{id}");
            assert_eq!(
                entry["verdict"],
                if edited { "fail" } else { "pass" },
                "{id}"
            );
            let found = entry["diagnostics"].as_array().unwrap();
            assert_eq!(found.len(), usize::from(edited), "{id} {found:?}");
            if edited {
                assert!(
                    found[0]["message"].as_str().unwrap().contains("需确认"),
                    "{id}"
                );
            }
        }
    }
}
