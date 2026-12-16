use super::*;

fn discovered(path: &str, source: &str) -> Vec<String> {
    parse(path, source.as_bytes())
        .unwrap()
        .unwrap()
        .tests
        .into_iter()
        .map(|test| test.name)
        .collect()
}

#[test]
fn changed_tokens_match_physical_rows_across_multiline_leaves_and_comments() {
    let bytes = b"first = 1 + 2\n# ignored\n\ns = '''start\ninside\nend'''\nother = 3\n";
    let deadline = Instant::now() + Duration::from_secs(2);
    let tree = review::parse(bytes, "python", "a.py", deadline).unwrap();
    for mask in 0..128 {
        let lines = (1..=7)
            .filter(|line| mask & (1 << (line - 1)) != 0)
            .collect();
        let view = review::View::new(&tree, bytes, &lines, deadline).unwrap();
        assert!(!view.changed(14..23));
        for token in view
            .nodes
            .iter()
            .filter(|n| n.child_count() == 0 && n.start_byte() < n.end_byte())
        {
            let start = token.start_position().row + 1;
            let end = token.end_position().row + usize::from(token.end_position().column != 0);
            let selected = (start..=end).any(|row| lines.contains(&row));
            assert_eq!(
                view.changed(token.byte_range()),
                selected,
                "{lines:?} {token:?}"
            );
        }
    }
}

#[test]
fn java_discovery_resolves_local_composition_and_shadowing_in_declaration_scope() {
    let source = r#"
import org.junit.jupiter.api.Test;
@Fast @interface Composed {}
class Example {
    @Composed void composed() {}
    @other.Test void unrelated() {}
    @org.junit.Test void legacy() {}
    @Test void direct() {}
    @Cycle void ignored() {}
    class Inner {
        @interface Test {}
        @Test void local() {}
        @Fast void nested() {}
    }
}
@Test @interface Fast {}
@Other @interface Cycle {}
@Cycle @interface Other {}
"#;
    let view = parse("Example.java", source.as_bytes()).unwrap().unwrap();
    assert_eq!(
        view.tests
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["composed", "legacy", "direct", "nested"]
    );
    assert_eq!(
        view.tests[0].annotations,
        BTreeMap::from([("Composed".into(), "@Composed".into())])
    );
    assert_eq!(view.tests[0].range.start_line, 5);
    for source in [
        "@interface Test {} class T { @Test void unrelated() {} }",
        "import other.Test; class T { @Test void unrelated() {} }",
        "class T { @Fast void unrelated() {} } class U { @Test @interface Fast {} }",
    ] {
        assert!(discovered("T.java", source).is_empty(), "{source}");
    }
}

#[test]
fn go_discovery_requires_a_test_file_and_one_testing_pointer() {
    let source = r#"package order
import check "testing"
import other "example.com/other"
func TestGood(t *check.T) {}
func TestUnnamed(*check.T) {}
func TestWrongType(t *check.Timer) {}
func TestWrongPackage(t *other.T) {}
func TestValue(t check.T) {}
func TestMany(a, b *check.T) {}
func TestMore(a *check.T, x int) {}
func TestResult(t *check.T) int { return 0 }
func TestGeneric[A any](t *check.T) {}
func TestLowercase(t *testing.T) {}
func TestMain(m *check.M) {}
"#;
    assert_eq!(
        discovered("order_test.go", source),
        ["TestGood", "TestUnnamed"]
    );
    assert!(discovered("order.go", source).is_empty());
    assert_eq!(
        discovered(
            "order_test.go",
            "package order\nimport . \"testing\"\nfunc TestDot(t *T) {}"
        ),
        ["TestDot"]
    );
}

#[test]
fn rust_discovery_preserves_attribute_extent_across_comments() {
    let source = r#"#[tokio::test(flavor = "current_thread")]
// Keep this attribute with the test.
#[ignore]
async fn first() {}
#[ test ]
/* reason */ fn second() {}
// #[test]
fn ordinary() {}
"#;
    let view = parse("order.rs", source.as_bytes()).unwrap().unwrap();
    assert_eq!(view.tests.len(), 2);
    assert_eq!(view.tests[0].name, "first");
    assert_eq!(view.tests[0].range.start_line, 1);
    assert_eq!(view.tests[0].byte_range.start, 0);
    assert_eq!(
        view.tests[0].annotations["test"],
        "tokio::test(flavor = \"current_thread\")"
    );
    assert_eq!(view.tests[1].name, "second");
    assert_eq!(view.tests[1].range.start_line, 5);
}

#[test]
fn typescript_discovery_uses_import_bindings_and_registration_shapes() {
    let source = r#"import {test as scenario, it, expect} from 'vitest';
import * as jest from '@jest/globals';
scenario.only('alias', () => {});
it.each([[1], [2]])('table', n => expect(n));
jest.test.skip('namespaced', () => {});
test('not imported', () => {});
it.configure('helper', () => {});
it.each('unbound table');
"#;
    let view = parse("order.ts", source.as_bytes()).unwrap().unwrap();
    assert_eq!(
        view.tests
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["alias", "table", "namespaced"]
    );
    assert!(view.tests[1].annotations.contains_key("parameterized"));
    assert_eq!(view.tests[1].range.start_line, 4);
    for (path, source) in [
        ("ordinary.ts", "// vitest\ntest('helper', fn);"),
        (
            "ordinary.ts",
            "const s = '@jest/globals'; it('helper', fn);",
        ),
        (
            "ordinary.ts",
            "import {expect} from 'vitest'; test('helper', fn);",
        ),
        (
            "ordinary.ts",
            "import type {test} from 'vitest'; test('helper', fn);",
        ),
        (
            "ordinary.test.ts",
            "import {test} from './helper'; test('helper', fn);",
        ),
        ("old__tests__dir/code.js", "test('helper', fn);"),
        ("ordinary.test.ts", "test.helper('helper', fn);"),
    ] {
        assert!(discovered(path, source).is_empty(), "{path}: {source}");
    }
    assert_eq!(
        discovered(
            "__tests__/a.ts",
            "test(/* case */ 'works', fn); it.todo('pending');"
        ),
        ["works", "pending"]
    );
}

#[test]
fn composed_annotations_terminate_cycles_and_keep_parameterized_precedence() {
    let source = r#"
@Test @B @interface A {}
@A @interface B {}
@Unrelated @A @org.junit.jupiter.params.ParameterizedTest @interface Data {}
class Suite {
    @B void ordinary() {}
    @Data void parameterized(int n) {}
    @Test @custom.ParameterizedTest void notParameterized() {}
}
"#;
    let view = parse("Suite.java", source.as_bytes()).unwrap().unwrap();
    assert_eq!(view.tests.len(), 3);
    assert!(!view.is_parameterized(&view.tests[0]));
    assert!(view.is_parameterized(&view.tests[1]));
    assert!(!view.is_parameterized(&view.tests[2]));
}

#[test]
fn typescript_commonjs_and_lexical_bindings_do_not_promote_shadowed_helpers() {
    let source = r#"const {test: scenario, it} = require("vitest");
const suite = require("@jest/globals");
const check = require("node:test");
scenario("uses alias", fn);
suite.it.only("uses namespace", fn);
check("uses default", fn);
it("outer", fn);
function helper(it, {test: scenario}) {
    it("parameter", fn);
    scenario("destructured", fn);
}
{
    const suite = helpers;
    suite.test("shadowed", fn);
}
it("after block", fn);
"#;
    assert_eq!(
        discovered("cases.ts", source),
        [
            "uses alias",
            "uses namespace",
            "uses default",
            "outer",
            "after block"
        ]
    );
    for source in [
        "function test(name, fn) {} test('local', fn);",
        "const {it} = require('helpers'); it('unrelated', fn);",
        "const x = test => test('param', fn);",
        "import {test as check} from 'vitest'; { let check; check('hidden', fn); }",
        "try {} catch (test) { test('catch', fn); }",
        "const test = helpers.test; test('local', fn);",
        "const test = require('./mocks').test; test('mock', fn);",
    ] {
        assert!(discovered("cases.spec.ts", source).is_empty(), "{source}");
    }
}

#[test]
fn typescript_registration_uses_static_import_and_property_names() {
    let esm = r#"import * /* runner */ as suite from "node:test";
import { "test" as quoted, /* specifier */ it as example } from "node:test";
var it = () => {};
it('ordinary_helper', fn);
quoted('quoted_named', fn);
example('plain_named', fn);
suite['test']('quoted_member', fn);
suite.test('submit', fn);
suite.it('isolate', fn);
suite["test"].skip('skipped', fn);
"#;
    assert_eq!(
        discovered("checkout.test.mjs", esm),
        [
            "quoted_named",
            "plain_named",
            "quoted_member",
            "submit",
            "isolate",
            "skipped"
        ]
    );
    let cjs = r#"var {test: runExample} = require('node:test');
const c = require('node:test')['test'];
const { 'it': viaQuote } = require('node:test');
const { [/* key */ 'test']: viaComputed } = require('node:test');
const { test: viaDefault = fallback, it = fallback } = require('node:test');
const api = require('node:test');
runExample('require_alias', fn);
c('required_subscript', fn);
viaQuote('quoted_key', fn);
viaComputed('computed_literal_key', fn);
viaDefault('with_default', fn);
it('shorthand_default', fn);
api['it']('namespace_key', fn);
"#;
    assert_eq!(
        discovered("dependency.test.cjs", cjs),
        [
            "require_alias",
            "required_subscript",
            "quoted_key",
            "computed_literal_key",
            "with_default",
            "shorthand_default",
            "namespace_key"
        ]
    );
    let alias = r#"import runner = require('node:test');
import suite = require('vitest');
type Callback = (runner: string) => void;
runner('direct', fn);
suite.test('member', fn);
"#;
    assert_eq!(discovered("orders.ts", alias), ["direct", "member"]);
}

#[test]
fn typescript_registration_rejects_dynamic_and_shadowed_property_keys() {
    for source in [
        r#"import * /* reason */ as test from "./helper"; test('local', fn);"#,
        r#"import type check = require("node:test"); check("type only", fn);"#,
        r#"import * as suite from "node:test"; suite[test]('variable', fn);"#,
        r#"import * as suite from "node:test"; suite['"test"']('quoted text', fn);"#,
        r#"const { [test]: it } = require("node:test"); it('dynamic', fn);"#,
        r#"const { ['"test"']: it } = require("node:test"); it('not test', fn);"#,
        r#"const test = require("node:test")[it]; test('indirect', fn);"#,
        r#"const { test } = require("node:test").it; test('nested', fn);"#,
        r#"class test { static only(name: string) {} } test.only("class method");"#,
        r#"var it = fn; it("hoisted", fn);"#,
    ] {
        assert!(discovered("cases.spec.ts", source).is_empty(), "{source}");
    }
    let body = "total += 1;\n".repeat(120);
    let source = format!(
        "import {{ test as run }} from 'node:test';\nrun('large', () => {{let total = 0;\n{body}}});"
    );
    assert_eq!(discovered("order.mjs", &source), ["large"]);
}

#[test]
fn typescript_registration_requires_the_framework_value_in_the_visible_scope() {
    let source = r#"import 'side-effects';
import t from 'node:test';
import {type Context, it as example} from 'bun:test';
const check = require('vitest').test;
function fake(require) { const it = require('vitest').it; it('shadowed loader', fn); }
const {describe: test, nested: {it}} = require('vitest');
const mock = require(pkg);
const invalid = require('node:test', options);
const helper = require('vitest').expect;
test("not test", fn); it("nested shadow", fn); helper("not a test", fn);
mock.test("dynamic", fn); invalid("bad require", fn);
t("default", fn); t.it("member", fn); check("commonjs", fn);
example.runIf(ready)("conditional", fn);
example.each("a", "b")("one registration", fn);
example("first", fn)("not a test", fn);
"#;
    assert_eq!(
        discovered("cases.test.ts", source),
        [
            "default",
            "member",
            "commonjs",
            "conditional",
            "one registration",
            "first"
        ]
    );
    for source in [
        "import test from 'helpers'; test('default', fn);",
        "import * as helpers from './helpers'; helpers.it('unrelated', fn);",
        "import {test} from 'vitest'; function f(){ test('early', fn); var test = helper; }",
        "function fake(require){ const {test} = require('vitest'); test('shadowed loader', fn); }",
        "for (let test of helpers) { test('loop', fn); }",
        "const f = function test() { test('recursion', fn); };",
    ] {
        assert!(discovered("cases.spec.ts", source).is_empty(), "{source}");
    }
}

#[test]
fn python_discovery_omits_local_helpers_and_preserves_decorated_methods() {
    let source = "def test_outer():\n    def test_local(): pass\nclass TestOrders:\n    @pytest.mark.parametrize ('n', [1])\n    async def test_create(self, n): pass\n";
    let view = parse("test_orders.py", source.as_bytes()).unwrap().unwrap();
    assert_eq!(
        view.tests
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["test_outer", "test_create"]
    );
    assert!(view.tests[1].annotations.contains_key("parametrize"));
    assert_eq!(view.tests[1].range.start_line, 4);
}

#[test]
fn go_imports_have_one_fact_per_spec_and_preserve_grouped_locations() {
    let source = b"package sample\nimport \"example/one\"\nimport (\n alias \"example/two\"\n _ \"example/three\"\n)\n";
    let structure = parse("sample.go", source).unwrap().unwrap();
    assert_eq!(structure.imports.len(), 3);
    assert_eq!(
        structure
            .imports
            .iter()
            .map(|import| import.range.start_line)
            .collect::<Vec<_>>(),
        [2, 4, 5]
    );
    assert_eq!(structure.imports[0].text, "import \"example/one\"");
    assert_eq!(structure.imports[1].text, "import alias \"example/two\"");
    assert_eq!(
        structure.declared_import_text(1).unwrap(),
        structure.imports[1].text
    );
}

#[test]
fn rust_allowlist_subject_uses_the_ast_argument_without_replacing_import_text() {
    let view = parse(
        "lib.rs",
        "pub use /* 文 */ crate::allowed::a;\nuse\n    crate::allowed::{b, c};\nuse crate::other;\n"
            .as_bytes(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(view.imports[0].text, "pub use /* 文 */ crate::allowed::a;");
    assert_eq!(view.imports[1].text, "use\n    crate::allowed::{b, c};");
    assert_eq!(
        (0..view.imports.len())
            .map(|index| view.declared_import_text(index).unwrap())
            .collect::<Vec<_>>(),
        [
            "crate::allowed::a",
            "crate::allowed::{b, c}",
            "crate::other"
        ]
    );
    assert!(view.declared_import_text(3).is_err());
    let encoded = serde_json::to_value(&view).unwrap();
    assert!(encoded.get("rust_use_arguments").is_none());
    let decoded: Structure = serde_json::from_value(encoded).unwrap();
    assert!(decoded.declared_import_text(0).is_err());
}

#[test]
fn parses_framework_tests_and_annotations_in_java_python_rust_go_and_typescript() {
    let cases = [
        (
            "OrderTest.java",
            "class OrderTest { @Test @AIGenerated(author=\"me\") void should_work_when_valid() { assertTrue(true); } }",
            "should_work_when_valid",
        ),
        (
            "test_order.py",
            "@pytest.mark.ai_generated(author='me')\ndef test_order():\n    assert True\n",
            "test_order",
        ),
        (
            "order.rs",
            "#[test]\nfn order_is_valid() { assert!(true); }",
            "order_is_valid",
        ),
        (
            "order_test.go",
            "package orders\nimport \"testing\"\nfunc TestOrder(t *testing.T) {}",
            "TestOrder",
        ),
        (
            "order.test.ts",
            "test('creates an order', () => { expect(1).toBe(1); });",
            "creates an order",
        ),
    ];
    for (path, source, expected) in cases {
        let view = parse(path, source.as_bytes()).unwrap().unwrap();
        assert_eq!(view.tests.len(), 1, "{path}: {view:?}");
        assert_eq!(view.tests[0].name, expected);
    }
}

#[test]
fn extracts_comments_imports_and_rejects_broken_syntax() {
    let view = parse(
        "a.py",
        b"import requests\n# explanation\ndef helper():\n    pass\n",
    )
    .unwrap()
    .unwrap();
    assert_eq!(view.comments[0].range.start_line, 2);
    assert_eq!(view.imports[0].text, "import requests");
    assert!(view.tests.is_empty());
    assert!(parse("bad.java", b"class Broken { void x( }").is_err());
    assert!(parse("unknown.txt", b"plain text").unwrap().is_none());
    assert!(parse("invalid.py", &[255]).is_err());
    assert!(
        parse("run.sh", b"#!/bin/sh\n# note\necho ok\n")
            .unwrap()
            .unwrap()
            .comments
            .len()
            >= 2
    );
}

#[test]
fn body_identity_survives_method_rename_but_shape_detects_similar_test_scenarios() {
    let before = parse("test_a.py", b"def test_old():\n    assert add(1, 2) == 3\n")
        .unwrap()
        .unwrap();
    let renamed = parse("test_a.py", b"def test_new():\n    assert add(1, 2) == 3\n")
        .unwrap()
        .unwrap();
    let similar = parse(
        "test_a.py",
        b"def test_other():\n    assert add(3, 4) == 7\n",
    )
    .unwrap()
    .unwrap();
    assert_eq!(before.tests[0].body_digest, renamed.tests[0].body_digest);
    assert_ne!(before.tests[0].body_digest, similar.tests[0].body_digest);
    assert_eq!(before.tests[0].shape_digest, similar.tests[0].shape_digest);
}

fn java_files(files: &[(&str, &str)]) -> BTreeMap<String, crate::snapshot::File> {
    files
        .iter()
        .map(|&(path, text)| {
            (
                path.into(),
                crate::snapshot::File {
                    bytes: text.as_bytes().to_vec(),
                    executable: false,
                },
            )
        })
        .collect()
}

#[test]
fn java_cross_file_chains_use_the_effective_index_even_for_cached_identical_sources() {
    let cache = Cache::default();
    let path = "suite/Orders.java";
    let source = r#"package suite;
import support.A;
import static a.Checks.assertTrue;
import static b.Checks.assertTrue;
@A @interface Here {}
class Orders {
    @Here void detected(int x) {}
    @support.B void qualified(int x) {}
    @Unrelated void ignored() {}
}"#;
    let mut files = java_files(&[
        (path, source),
        (
            "support/A.java",
            "package support; @B public @interface A {}",
        ),
        (
            "support/B.java",
            "package support; @A @org.junit.jupiter.params.ParameterizedTest public @ /* split */ interface B {}",
        ),
        (
            "Other.java",
            "package wrong; @org.junit.Test @interface Unrelated {}",
        ),
        (
            "Noise.java",
            "package wrong; class Noise {String doc=\"@Test @interface Unrelated {}\";}",
        ),
    ]);
    let deadline = Instant::now() + Duration::from_secs(4);
    let parse = |files: &BTreeMap<String, crate::snapshot::File>| {
        TestSources::new(files, Some(&cache))
            .parse(path, source.as_bytes(), deadline)
            .unwrap()
            .unwrap()
    };
    let first = parse(&files);
    assert_eq!(first.tests.len(), 2);
    assert!(first.tests.iter().all(|t| first.is_parameterized(t)));
    assert_eq!(
        first.tests[0].annotations,
        BTreeMap::from([("Here".into(), "@Here".into())])
    );
    assert!(std::sync::Arc::ptr_eq(&first, &parse(&files)));
    files.get_mut("support/B.java").unwrap().bytes =
        b"package support; @A @org.junit.jupiter.api.Test public @interface B {}".to_vec();
    let changed = parse(&files);
    assert!(!std::sync::Arc::ptr_eq(&first, &changed));
    assert_eq!(changed.tests.len(), 2);
    assert!(changed.tests.iter().all(|t| !changed.is_parameterized(t)));
    files.get_mut("support/B.java").unwrap().bytes =
        b"package support; @A public @interface B {}".to_vec();
    assert!(parse(&files).tests.is_empty());
    assert!(
        cache
            .parse_before(path, source.as_bytes(), deadline)
            .unwrap()
            .unwrap()
            .tests
            .is_empty()
    );
}

#[test]
fn java_snapshot_lookup_refuses_ambiguous_or_incomplete_definitions() {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut files = java_files(&[
        (
            "first/Meta.java",
            "package meta; @org.junit.Test @interface Active {}",
        ),
        ("second/Meta.java", "package meta; @interface Active {}"),
        (
            "tags/A.java",
            "package tags; import meta.*; @Active public @interface A {}",
        ),
    ]);
    let parse = |files: &BTreeMap<String, crate::snapshot::File>, source: &str| {
        TestSources::new(files, None).parse("Test.java", source.as_bytes(), deadline)
    };
    let target = "package example; import tags.*; class Test { @A void bad(){} }";
    assert!(
        parse(&files, target)
            .unwrap_err()
            .to_string()
            .contains("Ambiguous")
    );
    assert!(parse(&files, "class Other { @org.junit.Test void unrelated(){} }").is_ok());
    files.remove("second/Meta.java");
    assert_eq!(parse(&files, target).unwrap().unwrap().tests.len(), 1);
    files.get_mut("first/Meta.java").unwrap().bytes = b"package meta; @interface Active {".to_vec();
    assert!(parse(&files, target).is_err());
    let sources = TestSources::new(&files, None);
    assert!(
        sources
            .parse("Case.java", target.as_bytes(), Instant::now())
            .is_err()
    );
    assert!(
        sources
            .parse("Case.java", b"class Case {}", deadline)
            .is_ok()
    );
    assert!(
        sources
            .parse("test_ok.py", b"def test_ok(): pass\n", deadline)
            .is_ok()
    );
}

#[test]
fn java_keyword_retry_preserves_comments_and_rejects_additional_errors() {
    let source =
        "@Test public @ /* annotation */ interface Meta {}\nclass T { @Meta void run() {} }";
    let result = parse("T.java", source.as_bytes()).unwrap().unwrap();
    assert_eq!(result.comments[0].text, "/* annotation */");
    assert_eq!(result.tests[0].name, "run");
    assert_eq!(
        &source[result.tests[0].byte_range.clone()],
        "@Meta void run() {}"
    );
    for suffix in [
        "class Incomplete {",
        "class Q { @ interface void broken(); }",
    ] {
        assert!(parse("T.java", format!("{source}\n{suffix}").as_bytes()).is_err());
    }
}

#[test]
fn jupiter_api_and_params_wildcards_resolve_the_real_parameterized_test() {
    let view=parse("Fixture.java",b"import org.junit.jupiter.api.*; import org.junit.jupiter.params.*;
        class Orders { @ParameterizedTest void amount(int amount) {} @RepeatedTest(2) void price() {} }").unwrap().unwrap();
    assert_eq!(view.tests.len(), 2);
    assert!(view.is_parameterized(&view.tests[0]));
    assert!(!view.is_parameterized(&view.tests[1]));
}
