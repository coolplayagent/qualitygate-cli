use super::{
    test_inventory::{self, Report},
    *,
};
use crate::{
    config::{InventoryRunner, InventorySpec},
    snapshot::{File, Identity, Snapshot},
};
use serde_json::{Value, json};
use std::path::Path;

fn source(path: &str, text: &str) -> Snapshot {
    Snapshot {
        scope_evidence: Default::default(),
        root: "/fixture".into(),
        identity: Identity {
            verification_digest: None,
            merge_request: None,
            mode: "worktree".into(),
            base: "base".into(),
            head: "head".into(),
            content_digest: "test-digest".into(),
        },
        files: [(
            path.into(),
            File {
                bytes: text.as_bytes().into(),
                executable: false,
            },
        )]
        .into(),
        base_files: Default::default(),
        changes: Default::default(),
        path_filter: None,
        commits: vec![],
    }
}

fn spec(runner: InventoryRunner, path: &str) -> InventorySpec {
    InventorySpec {
        runner,
        tool_id: "runner".into(),
        tool_version: "1".into(),
        paths: vec![path.into()],
        required_instances: vec![],
        minimum_instances: None,
        name_pattern: None,
    }
}

fn collect(spec: &InventorySpec, snapshot: &Snapshot, body: &str) -> Result<Report> {
    test_inventory::collect(
        body.as_bytes(),
        spec,
        snapshot,
        Path::new("workspace"),
        ".",
        "test",
    )
}

#[test]
fn inventory_uses_checked_paths_and_fails_closed_without_supported_declarations() {
    let input = r#"{"tests":0,"name":"AllTests","testsuites":[]}"#;
    assert!(parse(ReportFormat::TestInventory, input.as_bytes()).is_err());
    for (runner, path, code) in [
        (
            InventoryRunner::GoogleTest,
            "orders.cc",
            "// TEST(Orders, Submit) {}\nconst auto t = \"TEST(Orders, Submit) {}\";",
        ),
        (
            InventoryRunner::GoogleTest,
            "orders.cc",
            "void TEST(int a, int b) {}",
        ),
        (
            InventoryRunner::GoogleTest,
            "orders.cc",
            "TEST(Orders, Submit) {",
        ),
        (
            InventoryRunner::GoogleTest,
            "orders.cc",
            "TEST(Orders, Submit, Other) {}",
        ),
        (
            InventoryRunner::GoogleTest,
            "orders.py",
            "TEST(Orders, Submit) {}",
        ),
        (
            InventoryRunner::NodeTest,
            "orders.test.cjs",
            "test('local',()=>{});",
        ),
        (
            InventoryRunner::NodeTest,
            "orders.js",
            "import { test } from 'vitest'; test('foreign',()=>{});",
        ),
        (
            InventoryRunner::NodeTest,
            "orders.js",
            "const {test} = require('bun:test'); test('bun',()=>{});",
        ),
        (
            InventoryRunner::NodeTest,
            "orders.js",
            "const {test}=require('node:test'); function local(test) {test('shadow');}",
        ),
        (
            InventoryRunner::JunitJupiter,
            "Orders.java",
            "class Orders { @Test void hit(a.T t){} @Test void hit(b.T t){} }",
        ),
        (
            InventoryRunner::JunitJupiter,
            "Orders.java",
            "class Orders { @Test void hit(List<T> elements){} }",
        ),
    ] {
        let err = collect(&spec(runner, path), &source(path, code), input)
            .err()
            .unwrap();
        assert!(!err.to_string().contains("expected value"), "{path}: {err}");
    }
    let source = source("orders.cc", "TEST(Orders,Submit) {}");
    let mut policy = spec(InventoryRunner::GoogleTest, "orders.cc");
    let observed = collect(&policy, &source, input).unwrap();
    assert!(observed.gap.is_some());
    assert_eq!(observed.metadata["missing_registrations"], 1);
    policy.paths.push("missing/*.cc".into());
    assert!(collect(&policy, &source, input).is_err());
    policy.paths.pop();
    assert!(
        test_inventory::collect(
            &vec![b' '; crate::snapshot::MAX_FILE_BYTES + 1],
            &policy,
            &source,
            Path::new("workspace"),
            ".",
            "test"
        )
        .is_err()
    );
}

#[test]
fn google_list_reconciles_all_identities_before_bounding_samples() {
    let snapshot = source(
        "src/orders.cc",
        "// TEST(Orders, Docs) {}\nTEST_P(Orders, Multiple) {}",
    );
    let mut policy = spec(InventoryRunner::GoogleTest, "src/*.cc");
    policy.required_instances = vec![
        "Channel/Orders.Multiple/17".into(),
        "Channel/Orders.Multiple/20".into(),
    ];
    policy.minimum_instances = Some(25);
    policy.name_pattern = Some("^Channel/Orders[.]Multiple/[0-9]+$".into());
    let root = tempfile::tempdir().unwrap();
    let records: Vec<_> = (0..20)
        .map(|n| {
            json!({"name":format!("Multiple/{n}"),
        "file":if n==0{root.path().join("src/orders.cc")}else{"orders.cc".into()},
        "line":2,"value_param":n.to_string()})
        })
        .collect();
    let list=json!({"tests":20,"name":"AllTests","testsuites":[{"name":"Channel/Orders","tests":20,"testsuite":records}]}).to_string();
    let parse = |text: &str| {
        test_inventory::collect(
            text.as_bytes(),
            &policy,
            &snapshot,
            root.path(),
            "src",
            "test",
        )
    };
    let report = parse(&list).unwrap();
    assert_eq!(
        report.metadata["missing_instance_sample"],
        json!(["Channel/Orders.Multiple/20"])
    );
    assert_eq!(report.metadata["omitted"], 4);
    assert_eq!(report.metadata["sample"].as_array().unwrap().len(), 16);
    assert_eq!(report.metadata["snapshot_digest"], "test-digest");
    let all: Value = serde_json::from_slice(&report.artifact).unwrap();
    assert_eq!(all["instances"].as_array().unwrap().len(), 20);
    assert_eq!(report.data.issues.len(), 1);
    assert_eq!(report.data.issues[0].rule, "minimum-instances");
    assert!(report.data.tests.is_none());
    assert!(report.gap.is_some());
    for wrong in [
        list.replace(r#""line":2"#, r#""line":2,"status":"RUN""#),
        list.replace("Channel/Orders", "Channel//Orders"),
        list.replace("Channel/Orders", "Channel/Other"),
        list.replace("Multiple/1", "Multiple/"),
        list.replace("Multiple/5", "Multiple/0"),
        list.replace("Multiple/3", "Multiple/99/3"),
        list.replace("value_param", "type_param"),
        list.replace(r#""value_param":"0""#, r#""value_param":null"#),
        list.replace("AllTests", "filtered"),
        list.replace(r#""tests":20"#, r#""tests":21"#),
        list.replace("orders.cc", "../orders.cc"),
    ] {
        assert!(parse(&wrong).is_err(), "{wrong}");
    }
}

fn jupiter_case(kind: &str, suffix: &str, name: &str, body: &str, failures: usize) -> String {
    format!(
        r#"<testsuite name="JUnit Jupiter" tests="1" skipped="0" errors="0" failures="{failures}">
    <testcase name="{name}" classname="example.Orders">{body}<system-out><![CDATA[
unique-id: [engine:junit-jupiter]/[class:example.Orders]/[{kind}:hit(java.lang.String)]{suffix}
display-name: order
]]></system-out></testcase></testsuite>"#
    )
}

#[test]
fn jupiter_validates_attempts_class_qualified_method_and_invocation_shape() {
    let policy = spec(InventoryRunner::JunitJupiter, "Orders.java");
    let snapshot = source(
        "Orders.java",
        "package example; class Orders { @RepeatedTest(1) void hit(java.lang.String name) {} }",
    );
    let parse = |text: &str| collect(&policy, &snapshot, text);
    let repeat = jupiter_case(
        "test-template",
        "/[test-template-invocation:#1]",
        "hit(String)[1]",
        "<failure/>",
        1,
    );
    let report = parse(&repeat).unwrap();
    assert_eq!(report.metadata["sample"][0]["outcome"], "failed");
    assert_eq!(report.data.tests.unwrap().failures, 1);
    for bad in [
        repeat.replace("java.lang.String", "other.String"),
        repeat.replace("Order", "Charge"),
        repeat.replace("test-template:", "method:"),
        repeat.replace("test-template:", "unknown:"),
        repeat.replace("test-template-invocation:#1", "test-template-invocation:#0"),
        repeat.replace(
            "test-template-invocation:#1",
            "test-template-invocation:#01",
        ),
        repeat.replace("/[test-template-invocation:#1]", ""),
        repeat.replace("display-name: order", "extra"),
        repeat.replace("failures=\"1\"", ""),
        repeat.replace("<failure/>", "<failure/><rerunFailure/>"),
        repeat.replace(
            "test-template-invocation:#1]",
            "test-template-invocation:#1]/[dynamic-test:#1]",
        ),
        repeat.replace("junit-jupiter", "junit-vintage"),
        jupiter_case("method", "", "hit(String)", "", 0),
        jupiter_case(
            "test-template",
            "/[test-template-invocation:#1]",
            "hit(String)[1]",
            "<flakyFailure/>",
            0,
        ),
    ] {
        assert!(parse(&bad).is_err(), "{bad}");
    }
    let snapshot = source(
        "Orders.java",
        "package example; class Orders { @Test void hit(String name) {} }",
    );
    let case = jupiter_case("method", "", "hit(String)", "", 0);
    let report = collect(&policy, &snapshot, &case).unwrap();
    assert_eq!(report.metadata["complete"], true);
    assert_eq!(
        report.metadata["sample"][0]["symbol"],
        "example.Orders#hit(String)"
    );
}

fn stream(events: &[Value]) -> String {
    events
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

fn event(
    kind: &str,
    nesting: usize,
    name: &str,
    line: usize,
    column: usize,
    number: usize,
    suite: bool,
) -> Value {
    let mut data =
        json!({"name":name,"file":"orders.test.js","line":line,"column":column,"nesting":nesting});
    if kind != "start" {
        data["testNumber"] = json!(number);
        data["details"] = json!({"type":if suite{"suite"}else{"test"}});
    }
    json!({"type":format!("test:{kind}"),"data":data})
}

#[test]
fn node_nested_events_bind_context_and_reconcile_skips_failures_and_file_summaries() {
    let policy = spec(InventoryRunner::NodeTest, "orders.test.js");
    let snapshot = source(
        "orders.test.js",
        concat!(
            "import node, {describe as suite} from 'node:test';\n",
            "suite('group',()=>{\n",
            "node('outer', async t=>{\n",
            "await t.test('child',()=>{});\n",
            "});\n",
            "});\n",
            "node.skip('skip',()=>{});\n",
            "node['test']('todo',()=>{});\n",
            "node.it('fail',()=>{});\n",
        ),
    );
    let parse = |events: &[Value]| collect(&policy, &snapshot, &stream(events));
    let counts = json!({"passed":2,"failed":1,"tests":5,"skipped":1,"todo":1,"suites":1,"cancelled":0,"topLevel":4});
    let mut events = vec![
        json!({"type":"test:enqueue","data":{}}),
        event("start", 0, "group", 2, 1, 0, true),
        event("start", 1, "outer", 3, 1, 0, false),
        event("start", 2, "child", 4, 9, 0, false),
        event("pass", 2, "child", 4, 9, 1, false),
        json!({"type":"test:plan","data":{"nesting":2,"count":1,"file":"orders.test.js","line":3,"column":1}}),
        event("pass", 1, "outer", 3, 1, 1, false),
        json!({"type":"test:plan","data":{"nesting":1,"count":1,"file":"orders.test.js","line":2,"column":1}}),
        event("pass", 0, "group", 2, 1, 1, true),
        event("start", 0, "skip", 7, 6, 0, false),
        event("pass", 0, "skip", 7, 6, 2, false),
        event("start", 0, "todo", 8, 13, 0, false),
        event("fail", 0, "todo", 8, 13, 3, false),
        event("start", 0, "fail", 9, 6, 0, false),
        event("fail", 0, "fail", 9, 6, 4, false),
        json!({"type":"test:summary","data":{"file":"orders.test.js","counts":counts,"success":false}}),
        json!({"type":"test:plan","data":{"nesting":0,"count":4}}),
        json!({"type":"test:summary","data":{"counts":counts,"success":false}}),
    ];
    events[10]["data"]["skip"] = json!("unsupported platform");
    events[12]["data"]["todo"] = json!(true);
    let report = parse(&events).unwrap();
    let counts = report.data.tests.unwrap();
    assert_eq!(
        (counts.executed, counts.failures, counts.skipped),
        (3, 1, 2)
    );
    assert_eq!(report.metadata["declarations"], 5);
    assert_eq!(
        report.metadata["sample"][1]["id"],
        "orders.test.js:4:9#1.1.1 child"
    );
    assert!(report.gap.is_none());
    for index in 1..events.len() {
        let mut altered = events.clone();
        altered.remove(index);
        assert!(parse(&altered).is_err(), "dropped event {index}");
    }
    for (index, field, value) in [
        (10, "skip", json!(null)),
        (10, "skip", json!("")),
        (12, "todo", json!(false)),
        (8, "details", json!({"type":"test"})),
        (4, "details", json!({"type":"unknown"})),
        (4, "name", json!("other")),
        (5, "count", json!(2)),
        (16, "count", json!(2)),
        (17, "success", json!(true)),
    ] {
        let mut altered = events.clone();
        altered[index]["data"][field] = value;
        assert!(parse(&altered).is_err(), "{index} {field}");
    }
    events.push(events.last().unwrap().clone());
    assert!(parse(&events).is_err());
}

#[test]
fn node_outcomes_belong_to_their_own_suite_and_literal_titles() {
    let policy = spec(InventoryRunner::NodeTest, "orders.test.js");
    let snapshot = source(
        "orders.test.js",
        concat!(
            "import {describe, test} from 'node:test';\n",
            "test('first',()=>{});\n",
            "describe(`suite`,()=>{\n",
            "test(/* label */ 'child',()=>{});\n",
            "});\n"
        ),
    );
    let parse = |events: &[Value]| collect(&policy, &snapshot, &stream(events));
    let counts = json!({"passed":1,"failed":1,"tests":2,"skipped":0,"todo":0,"suites":1,"cancelled":0,"topLevel":2});
    let events = vec![
        event("start", 0, "first", 2, 1, 0, false),
        event("fail", 0, "first", 2, 1, 1, false),
        event("start", 0, "suite", 3, 1, 0, true),
        event("start", 1, "child", 4, 1, 0, false),
        event("pass", 1, "child", 4, 1, 1, false),
        json!({"type":"test:plan","data":{"nesting":1,"count":1,"file":"orders.test.js","line":3,"column":1}}),
        event("pass", 0, "suite", 3, 1, 2, true),
        json!({"type":"test:summary","data":{"file":"orders.test.js","counts":counts,"success":false}}),
        json!({"type":"test:plan","data":{"nesting":0,"count":2}}),
        json!({"type":"test:summary","data":{"counts":counts,"success":false}}),
    ];
    assert!(parse(&events).unwrap().gap.is_none());
    let mut altered = events.clone();
    altered[6]["type"] = json!("test:fail");
    assert!(parse(&altered).is_err(), "failure in a different suite");
    altered[1]["type"] = json!("test:pass");
    altered[4]["type"] = json!("test:fail");
    assert!(parse(&altered).unwrap().gap.is_none());
    altered[6]["type"] = json!("test:pass");
    assert!(
        parse(&altered).is_err(),
        "suite should reflect failing child"
    );
    for pair in [[0, 1], [2, 6], [3, 4]] {
        let mut altered = events.clone();
        for i in pair {
            altered[i]["data"]["name"] = json!("mismatched");
        }
        assert!(parse(&altered).is_err(), "title changed at {pair:?}");
    }
}

#[test]
fn google_typed_suites_keep_one_type_and_an_exact_declaration_per_id() {
    let source = source(
        "orders.cc",
        concat!(
            "int helper(){ return 1; }\n",
            "int TEST(int a, int b) { return a+b; }\n",
            "TYPED_TEST(Orders, First) {}\n",
            "TYPED_TEST(Orders, Second) {}\n",
            "TYPED_TEST_P(Store, Pays) {}\n",
        ),
    );
    let mut policy = spec(InventoryRunner::GoogleTest, "orders.cc");
    policy.name_pattern = Some("Pays$".into());
    let report = json!({"name":"AllTests","tests":3,"testsuites":[
        {"name":"Orders/0","tests":2,"testsuite":[
            {"file":"orders.cc","line":3,"name":"First","type_param":"int"},
            {"file":"orders.cc","line":4,"name":"Second","type_param":"int"}
        ]},
        {"name":"Card/Store/0","tests":1,"testsuite":[
            {"file":"orders.cc","line":5,"name":"Pays","type_param":"bool"}
        ]}
    ]});
    let check = |report: &Value| collect(&policy, &source, &report.to_string());
    let data = check(&report).unwrap();
    assert_eq!(data.metadata["declarations"], 3);
    assert_eq!(data.data.issues.len(), 2);
    assert!(data.gap.is_none());
    for kind in [json!("double"), json!(""), json!(null)] {
        let mut bad = report.clone();
        bad["testsuites"][0]["testsuite"][1]["type_param"] = kind;
        assert!(check(&bad).is_err());
    }
    for name in ["Orders", "Other/0", "Card/Orders/0"] {
        let mut bad = report.clone();
        bad["testsuites"][0]["name"] = json!(name);
        assert!(check(&bad).is_err());
    }
}
