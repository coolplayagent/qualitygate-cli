use super::*;
use std::{fs, process::Command};

const PRODUCER: &str = r#"
fn main() {
    if std::env::args().any(|arg| arg == "--version") {
        println!("fixture 1");
        return;
    }
    let input = std::fs::read_to_string("runner.input").unwrap();
    if std::env::args().any(|arg| arg == "--stdout") {
        print!("{input}");
    } else {
        std::fs::write("runner.out", input).unwrap();
    }
}
"#;

fn producer(dir: &Path, runner: &str, pattern: &str) -> Value {
    let src = dir.join("fixture.rs");
    let bin = dir.join(format!("fixture{}", std::env::consts::EXE_SUFFIX));
    fs::write(&src, PRODUCER).unwrap();
    let output = Command::new("rustc")
        .arg(src)
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    json!({"id":"inventory","argv":[bin],"tools":[{"id":"fixture","argv":[bin,"--version"]}],
    "reports":[{"path":"runner.out","format":"test_inventory","inventory":{
        "runner":runner,"tool_id":"fixture","tool_version":"fixture 1","paths":[pattern]
    }}]})
}

fn run(root: &Path, check: &Value, input: &str, code: i32) -> Value {
    fs::write(root.join("runner.input"), input).unwrap();
    policy(root, json!([check]));
    report(
        &cli(root, &["check", "--worktree", "--format", "json"]),
        code,
    )
}

#[test]
fn google_test_list_links_instances_to_macros_without_claiming_execution() {
    let temp = tempfile::tempdir().unwrap();
    let fixture = fixture();
    let root = fixture.path();
    fs::write(
        root.join("orders_test.cc"),
        concat!(
            "// TEST(Old, Ignore) {}\n",
            "TEST_P(Orders, Submit) {}\n",
            "TYPED_TEST(Sorts, Works) {}\n",
            "TYPED_TEST_P(Payer, Buys) {}\n",
            "TEST_F(Store, Refund) {}\n"
        ),
    )
    .unwrap();
    let mut check = producer(temp.path(), "google_test", "*_test.cc");
    let input = json!({"name":"AllTests","tests":5,"testsuites":[
      {"name":"Size/Orders","tests":2,"testsuite":[
        {"name":"Submit/0","file":"orders_test.cc","line":2,"value_param":"3"},
        {"name":"Submit/1","file":"orders_test.cc","line":2,"value_param":"4"}]},
      {"name":"Sorts/0","tests":1,"testsuite":[
        {"name":"Works","file":"orders_test.cc","line":3,"type_param":"int"}]},
      {"name":"Store/Payer/0","tests":1,"testsuite":[
        {"name":"Buys","file":"orders_test.cc","line":4,"type_param":"long"}]},
      {"name":"Store","tests":1,"testsuite":[
        {"name":"Refund","file":"orders_test.cc","line":5}]}]})
    .to_string();
    check["reports"][0]["inventory"]["required_instances"] = json!(["Size/Orders.Submit/1"]);
    let value = run(root, &check, &input, 0);
    let result = &value["checks"][0];
    let evidence = &result["metadata"]["runner.out:inventory"];
    assert_eq!(
        evidence["snapshot_digest"],
        value["snapshot"]["content_digest"]
    );
    assert_eq!(
        evidence["report_digest"],
        qualitygate::snapshot::digest(input.as_bytes())
    );
    assert_eq!(evidence["runner"], "google_test");
    assert_eq!(evidence["declarations"], 4);
    assert_eq!(evidence["instances"], 5);
    assert_eq!(evidence["complete"], true);
    assert!(result["metadata"]["tests"].is_null());
    assert_artifact_contains(
        &result["execution"],
        "report-0-inventory.json",
        "Size/Orders.Submit/1",
    );
    assert_artifact_contains(&result["execution"], "report-0-inventory.json", "listed");
    for bad in [
        input.replace("Submit/1", "Submit/0"),
        input.replace("Submit/1", "Submit/other"),
        input.replace("orders_test.cc", "../orders_test.cc"),
        input.replace("\"line\":3", "\"line\":4"),
        input.replace("\"tests\":5", "\"tests\":4"),
        input.replace("\"type_param\"", "\"value_param\""),
    ] {
        let value = run(root, &check, &bad, 2);
        assert_eq!(value["gate"]["complete"], false);
        assert_artifact_contains(&value["checks"][0]["execution"], "report-0", "AllTests");
    }
    check["reports"][0]["inventory"]["minimum_instances"] = json!(6);
    let value = run(root, &check, &input, 1);
    assert_eq!(value["gate"]["complete"], true);
    check["reports"][0]["inventory"]["tool_version"] = json!("fixture 2");
    let value = run(root, &check, &input, 2);
    assert!(
        value["checks"][0]
            .to_string()
            .contains("pinned test inventory")
    );
}

#[test]
fn jupiter_identifies_composed_templates_and_dynamic_children_by_unique_id() {
    let temp = tempfile::tempdir().unwrap();
    let fixture = fixture();
    let root = fixture.path();
    fs::write(
        root.join("Matrix.java"),
        "package meta; @org.junit.jupiter.params.ParameterizedTest public @interface Matrix {}",
    )
    .unwrap();
    fs::write(
        root.join("OrdersTest.java"),
        concat!(
            "package shop; import meta.Matrix; import org.junit.jupiter.api.*;\n",
            "class OrdersTest {\n",
            "  @Matrix void hit(String name) {}\n",
            "  @TestFactory Object hit() { return null; }\n",
            "  @Nested class Other { @Test void hit() {} }\n",
            "}\n"
        ),
    )
    .unwrap();
    let mut check = producer(temp.path(), "junit_jupiter", "*Test.java");
    check["reports"][0]["minimum_tests"] = json!(3);
    let mut xml = String::from(
        r#"<testsuite name="JUnit Jupiter" tests="4" failures="0" errors="0" skipped="1">"#,
    );
    for (class, name, suffix, display, content) in [
        (
            "",
            "hit(String)[1]",
            "test-template:hit(java.lang.String)]/[test-template-invocation:#1",
            "first",
            "",
        ),
        (
            "",
            "hit(String)[2]",
            "test-template:hit(java.lang.String)]/[test-template-invocation:#2",
            "second",
            "",
        ),
        (
            "",
            "hit()[2][1]",
            "test-factory:hit()]/[dynamic-container:#2]/[dynamic-test:#1",
            "child",
            "",
        ),
        (
            "$Other",
            "hit()",
            "nested-class:Other]/[method:hit()",
            "other",
            "<skipped/>",
        ),
    ] {
        xml.push_str(&format!("<testcase classname=\"shop.OrdersTest{class}\" name=\"{name}\">{content}<system-out><![CDATA[\nunique-id: [engine:junit-jupiter]/[class:shop.OrdersTest]/[{suffix}]\ndisplay-name: {display}\n]]></system-out></testcase>"));
    }
    xml.push_str("</testsuite>");
    let value = run(root, &check, &xml, 0);
    let result = &value["checks"][0];
    assert_eq!(result["metadata"]["tests"]["executed"], 3);
    assert_eq!(result["metadata"]["tests"]["skipped"], 1);
    assert_eq!(
        result["metadata"]["runner.out:inventory"]["declarations"],
        3
    );
    assert_artifact_contains(
        &result["execution"],
        "report-0-inventory.json",
        "shop.OrdersTest$Other#hit()",
    );
    for bad in [
        xml.replace("dynamic-test:#1", "dynamic-test:#2"),
        xml.replace("hit(java.lang.String)", "hit(int)"),
        xml.replace("unique-id: ", "note: "),
        xml.replace("nested-class:Other", "nested-class:Wrong"),
        xml.replace("tests=\"4\"", "tests=\"3\""),
        xml.replace("test-template-invocation:#2", "dynamic-test:#2"),
        xml.replace("junit-jupiter", "junit-vintage"),
    ] {
        assert_eq!(run(root, &check, &bad, 2)["gate"]["complete"], false);
    }
    fs::write(
        root.join("MissingTest.java"),
        "package shop; class MissingTest { @Test void unreported(){} }",
    )
    .unwrap();
    let value = run(root, &check, &xml, 2);
    let evidence = &value["checks"][0]["metadata"]["runner.out:inventory"];
    assert_eq!(evidence["complete"], false);
    assert_eq!(
        evidence["missing_registration_sample"][0]["symbol"],
        "shop.MissingTest#unreported()"
    );
}

#[test]
fn node_dynamic_titles_require_complete_execution_and_exact_utf16_registration_columns() {
    let temp = tempfile::tempdir().unwrap();
    let fixture = fixture();
    let root = fixture.path();
    let file = "orders.test.cjs";
    fs::write(
        root.join(file),
        concat!(
            "const {test: example} = require('node:test');\n",
            "for (const name of ['🙂','x']) example(name, () => {});\n",
            "function local(example){ example('shadow',()=>{}); }\n"
        ),
    )
    .unwrap();
    let mut check = producer(temp.path(), "node_test", "*.test.cjs");
    check["argv"]
        .as_array_mut()
        .unwrap()
        .push(json!("--stdout"));
    check["reports"][0]["from_stdout"] = json!(true);
    let column = "for (const name of ['🙂','x']) ".encode_utf16().count() + 1;
    let mut events = Vec::new();
    for number in 1..=2 {
        let mut data = json!({"name":"same","file":file,"line":2,"column":column,"nesting":0});
        events.push(json!({"type":"test:start","data":data}));
        data["testNumber"] = json!(number);
        data["details"] = json!({"type":"test"});
        events.push(json!({"type":"test:pass","data":data}));
    }
    let counts = json!({"tests":2,"passed":2,"failed":0,"todo":0,"skipped":0,"cancelled":0,"suites":0,"topLevel":2});
    events.push(json!({"type":"test:summary","data":{"file":file,"success":true,"counts":counts}}));
    events.push(json!({"type":"test:plan","data":{"nesting":0,"count":2}}));
    events.push(json!({"type":"test:summary","data":{"success":true,"counts":counts}}));
    let input = events
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let value = run(root, &check, &input, 0);
    let result = &value["checks"][0];
    let evidence = &result["metadata"]["runner.out:inventory"];
    assert_eq!(evidence["declarations"], 1);
    assert_eq!(evidence["instances"], 2);
    assert_ne!(evidence["sample"][0]["id"], evidence["sample"][1]["id"]);
    assert_eq!(result["metadata"]["tests"]["executed"], 2);
    for bad in [
        input.rsplit_once('\n').unwrap().0.into(),
        input.replace("\"line\":2", "\"line\":3"),
        input.replace(&format!("\"column\":{column}"), "\"column\":1"),
        input.replace("\"passed\":2", "\"passed\":1"),
        input.replace("\"testNumber\":2", "\"testNumber\":1"),
        input.replace("test:pass", "test:fail"),
        input.replace("test:start", "test:complete"),
    ] {
        assert_eq!(run(root, &check, &bad, 2)["gate"]["complete"], false);
    }
    check["reports"][0]["inventory"]["name_pattern"] = json!("^order");
    let value = run(root, &check, &input, 1);
    assert_eq!(value["gate"]["complete"], true);
    assert_eq!(
        value["checks"][0]["diagnostics"].as_array().unwrap().len(),
        2
    );
}
