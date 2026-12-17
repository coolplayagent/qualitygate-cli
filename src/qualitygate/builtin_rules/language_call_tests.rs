use super::*;

#[test]
fn local_factory_defaults_require_a_direct_mutable_result_and_matching_binding() {
    let rule = "py-mutable-default-argument";
    for (definition, default, count) in [
        ("def allocate(): return []", "allocate()", 1),
        ("def allocate(): return ({})\ncopy = allocate", "copy()", 1),
        (
            "def allocate():\n    # helper\n    return {1}",
            "(allocate)()",
            1,
        ),
        (
            "def allocate(): return [item for item in data]",
            "allocate()",
            1,
        ),
        ("def allocate(): return ['yield']", "allocate()", 1),
        ("def allocate(): return [(yield item)]", "allocate()", 0),
        ("def allocate(): return ()", "allocate()", 0),
        ("def allocate(): return [],", "allocate()", 0),
        ("def allocate(): return", "allocate()", 0),
        ("def allocate(): return []; log()", "allocate()", 0),
        ("def allocate(): return [], {}", "allocate()", 0),
        ("def allocate(): return library.make()", "allocate()", 0),
        ("def allocate(): return allocate()", "allocate()", 0),
        (
            "def allocate(): return []\nallocate = other",
            "allocate()",
            0,
        ),
        ("def allocate(): return []", "external.allocate()", 0),
        ("def allocate(): return []", "allocate(value)", 0),
        ("def allocate(x): return []", "allocate(1)", 0),
        ("def allocate(): log(); return []", "allocate()", 0),
        ("def allocate():\n    if flag: return []", "allocate()", 0),
        ("@opaque\ndef allocate(): return []", "allocate()", 0),
        ("async def allocate(): return []", "allocate()", 0),
        ("def list(): return ()", "list()", 0),
    ] {
        let source = format!("{definition}\ndef consume(arg={default}): return arg\n");
        check(rule, "items.py", &source, count);
        let last = source.lines().count();
        for (row, expected) in [(1, 0), (last, count)] {
            let result = evaluate(rule, &snapshot("items.py", source.as_bytes(), &[row]));
            assert!(result.verdict.is_some());
            assert_eq!(result.diagnostics.len(), expected, "{source}");
        }
    }
    check(
        rule,
        "items.py",
        "def allocate(): return []\ndef outer(allocate):\n    def inner(x=allocate()): pass\n",
        0,
    );
    check(
        rule,
        "items.py",
        "def init():\n    def invoke(x=allocate()): pass\ndef allocate(): return {}\n",
        1,
    );
    check(
        "py-eval-exec",
        "items.py",
        "def eval(): return []\ndef consume(arg=eval()): pass\n",
        0,
    );
}

pub(super) const FROZEN_V1: [FrozenReview; 10] = [
    (
        "ts-no-new-function",
        "typescript",
        "x.ts",
        r"\bnew\s+Function\s*\(",
        "// new Function(body);",
    ),
    (
        "ts-no-implied-eval",
        "typescript",
        "x.ts",
        r#"\b(?:setTimeout|setInterval)\s*\(\s*["\x27]"#,
        "// setTimeout('1');",
    ),
    (
        "py-tempfile-mktemp",
        "python",
        "x.py",
        r"\btempfile\.mktemp\s*\(",
        "# tempfile.mktemp()",
    ),
    (
        "java-thread-stop",
        "java",
        "Main.java",
        r"\b[Tt]hread[A-Za-z0-9_]*\.stop\s*\(",
        "// thread.stop();",
    ),
    (
        "ts-no-eval",
        "typescript",
        "x.ts",
        r"\beval\s*\(",
        "// eval(text);",
    ),
    (
        "py-eval-exec",
        "python",
        "x.py",
        r"\b(?:eval|exec)\s*\(",
        "# exec(code)",
    ),
    (
        "java-manual-gc",
        "java",
        "Main.java",
        r"\b(?:System\.gc|Runtime\.getRuntime\(\)\.gc)\s*\(",
        "// System.gc();",
    ),
    (
        "java-thread-yield",
        "java",
        "Main.java",
        r"\bThread\.yield\s*\(",
        "// Thread.yield();",
    ),
    (
        "java-implicit-locale",
        "java",
        "Main.java",
        r"\b(?:toLowerCase|toUpperCase)\s*\(\s*\)",
        "// s.toLowerCase();",
    ),
    (
        "ts-no-alert",
        "typescript",
        "x.ts",
        r"\b(?:alert|confirm|prompt)\s*\(",
        "// prompt('name');",
    ),
];

#[test]
fn java_review_matches_explicit_receivers_and_empty_argument_lists() {
    for (id, expression, count) in [
        ("java-manual-gc", "System /* split */ .gc();", 1),
        ("java-manual-gc", "java.lang.System.gc(/* hint */);", 1),
        ("java-manual-gc", "Runtime.getRuntime().gc();", 1),
        (
            "java-manual-gc",
            "(java.lang.Runtime .getRuntime( )).gc();",
            1,
        ),
        ("java-manual-gc", "other.System.gc();", 0),
        ("java-manual-gc", "other.Runtime.getRuntime().gc();", 0),
        ("java-manual-gc", "getRuntime().gc();", 0),
        ("java-manual-gc", "Runtime.getRuntime(state).gc();", 0),
        ("java-manual-gc", "System.gc(reason);", 0),
        (
            "java-manual-gc",
            r#"log("System.gc()"); // Runtime.getRuntime().gc()"#,
            0,
        ),
        ("java-thread-yield", "java.lang.Thread .yield();", 1),
        ("java-thread-yield", "Thread /* cold */ .yield();", 1),
        ("java-thread-yield", "executor.Thread.yield();", 0),
        ("java-thread-yield", "Thread.yield(value);", 0),
        ("java-thread-yield", r#"log("Thread.yield()");"#, 0),
        (
            "java-implicit-locale",
            "text.toUpperCase(/* no locale */);",
            1,
        ),
        ("java-implicit-locale", "key.trim().toLowerCase();", 1),
        ("java-implicit-locale", "key.toLowerCase(Locale.ROOT);", 0),
        ("java-implicit-locale", r#"log("entry.toLowerCase()");"#, 0),
        ("java-implicit-locale", "toUpperCase();", 0),
    ] {
        let source = format!("class A {{ void run() {{ {expression}\n}} }}");
        check(id, "A.java", &source, count);
    }
}

#[test]
fn java_gc_and_yield_ignore_file_local_owner_collisions() {
    for (source, count) in [
        (
            "import org.example.System; class A { void f(){ System.gc(); java.lang.System.gc(); } }",
            1,
        ),
        (
            "import java.lang.System; import java.util.*; class A { void f(){ System.gc(); } }",
            1,
        ),
        (
            "class System { static void gc(){} } class A { void f(){ System.gc(); } }",
            0,
        ),
        (
            "class A { void f(){ System.gc(); } private Client System; }",
            0,
        ),
        (
            "class A { void f(Client Runtime){ Runtime.getRuntime().gc(); } }",
            0,
        ),
        (
            "class A { void f(Client java){ java.lang.System.gc(); } }",
            0,
        ),
        (
            "class A { void f(){ System.gc(); { Client System=client(); System.gc(); } System.gc(); } }",
            2,
        ),
        (
            "class A { void f(){ for(Client System: clients){ System.gc(); } System.gc(); } }",
            1,
        ),
        (
            "class A { void f(){ try(Client System=open()){System.gc();} finally {System.gc();} } }",
            1,
        ),
        (
            "class A { void f(){ try{ work(); } catch(Problem System){System.gc();} System.gc(); } }",
            1,
        ),
        (
            "class A { void f(){ items.forEach(System -> System.gc()); System.gc(); } }",
            1,
        ),
        (
            "class A { void f(){ map.forEach((System,v) -> System.gc()); } }",
            0,
        ),
        (
            "class A { void f(){ items.forEach((Client System) -> System.gc()); } }",
            0,
        ),
        ("class A { void f(Client ... System){ System.gc(); } }", 0),
    ] {
        check("java-manual-gc", "A.java", source, count);
    }
    check(
        "java-thread-yield",
        "A.java",
        "class A { void f(Client Thread){ Thread.yield(); } void g(){ Thread.yield(); } }",
        1,
    );
}

#[test]
fn browser_dialogs_require_global_values_and_static_names() {
    for (source, count) in [
        (
            r#"alert /* prompt */ ("message"); confirm("continue?"); prompt("value");"#,
            3,
        ),
        (
            r#"window?.alert?.("a"); globalThis['confirm']("b"); (window).prompt("c");"#,
            3,
        ),
        (r#"const docs="alert()"; // prompt()"#, 0),
        (
            r#"log.alert("a"); window[key]("b"); local.window.prompt("c");"#,
            0,
        ),
        (
            r#"window.alert.call(null, "a"); window['alerting']("b");"#,
            0,
        ),
        (
            r#"import alert, * as window from "local"; alert(); window.confirm();"#,
            0,
        ),
        (
            r#"import {send as alert, prompt} from "local"; alert(); prompt(); confirm();"#,
            1,
        ),
        (
            r#"import type {alert} from "local"; import {type prompt} from "other"; alert(); prompt();"#,
            2,
        ),
        (r#"import window = require("ui"); window.alert("a");"#, 0),
        (
            r#"function f(confirm: Fn){confirm();window.confirm();} confirm();"#,
            2,
        ),
        (r#"function alert() {} alert(); window.alert("a");"#, 1),
        (r#"const f = function alert() {alert();}; alert();"#, 1),
        (r#"{ const {prompt} = ui; prompt(); } prompt();"#, 1),
        (
            r#"const f = window => window.alert("a"); window.alert("b");"#,
            1,
        ),
        (
            r#"function f(){confirm();{var confirm=ui();}} confirm();"#,
            1,
        ),
        (
            r#"class globalThis {static prompt(){}} globalThis.prompt();"#,
            0,
        ),
        (r#"try {work();} catch(alert) { alert(); } alert();"#, 1),
    ] {
        check("ts-no-alert", "dialogs.ts", source, count);
    }
    check(
        "ts-no-alert",
        "Panel.jsx",
        r#"const button=<button onClick={()=>alert("a")}>prompt()</button>;"#,
        1,
    );
    check("ts-no-alert", "app.js", r#"window.alert("a");"#, 1);
}

#[test]
fn changed_tokens_select_calls_and_ignore_unrelated_edits() {
    for (id, path, source, lines) in [
        (
            "ts-no-eval",
            "x.js",
            "globalThis\n ['eval'](\n  command\n );\n",
            vec![1, 2],
        ),
        (
            "py-eval-exec",
            "x.py",
            "(builtins\n .exec)(\n  command\n )\n",
            vec![1, 2],
        ),
        (
            "java-thread-stop",
            "A.java",
            "class A { void run(Thread t){\n t\n // note\n .stop(\n );\n }}\n",
            vec![2, 4, 5],
        ),
        (
            "ts-no-alert",
            "a.ts",
            "window\n .alert(\n  'changed message'\n );\n",
            vec![1, 2],
        ),
        (
            "java-implicit-locale",
            "A.java",
            "class A { void f(){\n read(value)\n .toLowerCase(\n /* hint */\n );\n}}",
            vec![3, 5],
        ),
        (
            "java-manual-gc",
            "A.java",
            "class A { void f(){\n Runtime\n .getRuntime()\n // hint\n .gc();\n}}",
            vec![2, 3, 5],
        ),
    ] {
        for line in 1..=source.lines().count() {
            let result = evaluate(id, &snapshot(path, source.as_bytes(), &[line]));
            assert!(result.verdict.is_some(), "{id}");
            assert_eq!(
                result.matched_entities,
                usize::from(lines.contains(&line)),
                "{id} line {line}"
            );
        }
    }
}

#[test]
fn stop_requires_a_thread_receiver_or_the_standalone_thread_fragment() {
    for (source, count) in [
        ("thread.stop();", 1),
        ("threadPool.stop();", 0),
        ("Thread.stop();", 0),
        ("thread.stop(reason);", 0),
        ("class Main { void run(Thread worker) {worker.stop();} }", 1),
        (
            "class Main {void run() {this.worker.stop();} java.lang.Thread worker;}",
            1,
        ),
        (
            "class Main {Thread thread; void run(Media thread) {thread.stop();this.thread.stop();} }",
            1,
        ),
        (
            "class Main {void run(){java.lang.Thread.currentThread().stop();}}",
            1,
        ),
        (
            "class Main { void run(){(new Thread()).stop(); ((Thread)worker).stop();}}",
            2,
        ),
        (
            "class Main {void run(){var w = new Thread();var alias = w;alias.stop();}}",
            1,
        ),
        (
            "class Main {void run(){var w=Thread.currentThread();w.stop();}}",
            1,
        ),
        (
            "class Main {void run(){Thread a,b; a.stop(); b.stop();}}",
            2,
        ),
        (
            "class Main {void run(){for(Thread w:group){w.stop();} w.stop();}}",
            1,
        ),
        (
            "class Main {void run(){Object x=worker; if(x instanceof Thread t) t.stop();}}",
            1,
        ),
        (
            "class Main extends Thread {void run(){stop(); this.stop();super.stop();}}",
            3,
        ),
        (
            "class Worker extends java.lang.Thread {} class Main {void f(Worker w){w.stop();}}",
            1,
        ),
        (
            "class Main {Thread thread;void f(){Action f=thread->thread.stop();thread.stop();}}",
            1,
        ),
        (
            "class Main {Thread thread;void f(){Action f=(thread,o)->thread.stop();}}",
            0,
        ),
        (
            "class Main {Thread thread;void f(){Runnable f=()->thread.stop();}}",
            1,
        ),
        ("class Main {void f(Thread[] thread){thread.stop();}}", 0),
        ("class Main {void f(Thread... thread){thread.stop();}}", 0),
        ("class Main {void f(){Thread thread[];thread.stop();}}", 0),
        (
            "class Main<Thread> {void f(Thread thread){thread.stop();}}",
            0,
        ),
        ("class Main {void f(){Thread.currentThread(1).stop();}}", 0),
        (
            "class Main {void f(){var thread=pool.get();thread.stop();}}",
            0,
        ),
        ("class Main {void f(){var a=b;var b=a;a.stop();}}", 0),
        (
            "class Main {void f(Object Thread){Thread.currentThread().stop();}}",
            0,
        ),
        (
            "class Main {void f(Object java){java.lang.Thread.currentThread().stop();}}",
            0,
        ),
        (
            "import example.Thread; class Main {void f(Thread thread){thread.stop();new java.lang.Thread().stop();}}",
            1,
        ),
        (
            "class Thread {} class Main {void f(){new Thread().stop();Thread.currentThread().stop();}}",
            0,
        ),
        (
            "class Main {void f(){/* thread.stop() */ log(\"thread.stop()\");}}",
            0,
        ),
    ] {
        check("java-thread-stop", "Main.java", source, count);
    }
}

#[test]
fn browser_owners_distinguish_named_class_expressions_from_declarations() {
    for (source, count) in [
        (
            "const Host=class window { run(){window.eval(code)} }; window.eval(code);",
            1,
        ),
        (
            "abstract class window { static eval(){} } window.eval(code);",
            0,
        ),
        ("interface window { eval: Fn } window.eval(code);", 1),
        ("type globalThis = Window; globalThis.eval(code);", 1),
    ] {
        check("ts-no-eval", "main.ts", source, count);
    }
}

#[test]
fn eval_and_exec_require_lexical_targets() {
    for (source, count) in [
        ("from builtins import eval as run\nrun(text)\n", 1),
        (
            "import builtins as b\nrun = b.exec\nrun(code)\nrun = other\nrun(code)\n",
            1,
        ),
        ("from library import eval,exec\neval(code)\nexec(code)\n", 0),
        ("def x(exec):\n    exec(code)\nexec(code)\n", 1),
        ("results = [eval(x) for eval in fs]\n", 0),
        ("def eval(text): return text\neval('ok')\n", 0),
        ("thing.exec(data)\n# eval('data')\n", 0),
        ("f'{eval(code)}'\n", 1),
        ("eval = lambda x:x\nbuiltins.eval(code)\n", 1),
        ("eval((arg for arg in args))\nexec(code, ctx)\n", 2),
    ] {
        check("py-eval-exec", "main.py", source, count);
    }
    for (source, count) in [
        ("(eval)('a'); eval?.('b');", 2),
        ("(globalThis['eval'])('a'); window.eval('b');", 2),
        ("receiver.eval('a'); other['eval']('b');", 0),
        ("window[key](text); eval.call(null,text);", 0),
        ("const {eval} = local; eval(text);", 0),
        ("import type {eval} from './lib'; eval(text);", 1),
        (
            "function work(globalThis:F) {globalThis.eval(text)} eval(text);",
            1,
        ),
        ("const s = 'eval()'; /* eval(code) */", 0),
        ("const s = `${eval(text)}`;", 1),
    ] {
        check("ts-no-eval", "main.ts", source, count);
    }
}

#[test]
fn tempfile_resolution_requires_the_module_member_or_an_imported_callable() {
    let rule = "py-tempfile-mktemp";
    for (source, count) in [
        ("tempfile.mktemp(); mktemp()", 1),
        ("from tempfile import mktemp as name\nname()", 1),
        (
            "import tempfile as fs\nmodule = fs\nmake = module.mktemp\nmake()",
            1,
        ),
        ("from local import tempfile\ntempfile.mktemp()", 0),
        ("from local.tempfile import mktemp\nmktemp()", 0),
        ("from .tempfile import mktemp as name\nname()", 0),
        ("from tempfile import mkstemp as mktemp\nmktemp()", 0),
        ("import tempfile\ntempfile = local\ntempfile.mktemp()", 0),
        (
            "import tempfile\ntempfile.NamedTemporaryFile(); tempfile.mkstemp()",
            0,
        ),
        ("name = tempfile.mktemp\nother.tempfile.mktemp()", 0),
        (
            "def local():\n    tempfile.mktemp()\n    tempfile = Fake()",
            0,
        ),
        (
            "def name():\n    return create()\nfrom tempfile import mktemp as create",
            1,
        ),
        ("[tempfile.mktemp() for tempfile in providers]", 0),
        ("f'name: {tempfile.mktemp()}'", 1),
        (
            "def local(tempfile=tempfile.mktemp()):\n    return tempfile.mktemp()",
            1,
        ),
    ] {
        check(rule, "names.py", source, count);
    }
    let source = b"import tempfile as tmp\n(tmp\n # note\n .mktemp) (\n suffix='tmp'\n)\n";
    for line in 1..=6 {
        let result = evaluate(rule, &snapshot("names.py", source, &[line]));
        assert!(result.verdict.is_some(), "{:?}", result.execution);
        assert_eq!(result.diagnostics.len(), usize::from(matches!(line, 2 | 4)));
    }
}

#[test]
fn cached_python_calls_never_reuse_changed_rows_or_a_filtered_target_set() {
    let path = "orders_test.py";
    let source = b"from builtins import exec as run
print(run(
    data
))
os.path.join('a','b')
time.sleep(1)
(
    # explain the call
    run
)(
    more
)
def run_default(x=(
    # mutable default
    list()
)): pass
tempfile.mktemp(
    suffix='.xml'
)
";
    for order in [
        [
            "no-print",
            "no-test-sleep",
            "no-os-path",
            "py-eval-exec",
            "py-tempfile-mktemp",
            "py-mutable-default-argument",
        ],
        [
            "py-tempfile-mktemp",
            "py-eval-exec",
            "py-mutable-default-argument",
            "no-os-path",
            "no-print",
            "no-test-sleep",
        ],
    ] {
        let cache = crate::adapters::syntax::Cache::default();
        let evaluate = |id: &str,
                        lines: &[usize],
                        cache: Option<&crate::adapters::syntax::Cache>,
                        kind: &str| {
            let mut input = snapshot(path, source, lines);
            input.changes.get_mut(path).unwrap().kind = kind.into();
            crate::builtin_rules::dispatch::evaluate_borrowed(
                id,
                if id.starts_with("no-") {
                    "file-syntax"
                } else {
                    "language-syntax"
                },
                &RuleSetting {
                    parameters: [("languages".into(), serde_json::json!(["python"]))].into(),
                    ..Default::default()
                },
                &input,
                &crate::rule_engine::evaluation_facts::RuleFacts {
                    syntax: cache,
                    ..Default::default()
                },
                None,
            )
        };
        for id in order {
            for row in 1..=19 {
                let lines = &[row];
                let cold = evaluate(id, lines, None, "added");
                if matches!(id, "py-eval-exec" | "py-tempfile-mktemp") {
                    let modified = evaluate(id, lines, Some(&cache), "modified");
                    assert_eq!(
                        serde_json::to_value(&cold).unwrap(),
                        serde_json::to_value(modified).unwrap(),
                        "{id}, row {row}",
                    );
                }
                let warm = evaluate(id, lines, Some(&cache), "added");
                assert!(warm.verdict.is_some(), "{id}: {:?}", warm.execution);
                assert_eq!(
                    warm.diagnostics.len(),
                    usize::from(match id {
                        "py-eval-exec" => matches!(row, 2 | 7 | 9 | 10),
                        "py-tempfile-mktemp" => row == 17,
                        "py-mutable-default-argument" => matches!(row, 13 | 15 | 16),
                        _ => true,
                    }),
                    "{id}, row {row}"
                );
                assert_eq!(
                    serde_json::to_value(cold).unwrap(),
                    serde_json::to_value(warm).unwrap()
                );
            }
        }
    }
}

#[test]
fn dynamic_call_cache_keeps_both_operations_and_the_exact_changed_tokens() {
    let cache = syntax::Cache::default();
    let source =
        b"new\n /* doc */\n Function(\n body\n );\nsetInterval(\n /* job */\n 'run',\n 10\n);";
    for row in 1..=10 {
        let input = snapshot("code.js", source, &[row]);
        for id in [
            "ts-no-implied-eval",
            "ts-no-new-function",
            "ts-no-implied-eval",
        ] {
            let warm = crate::builtin_rules::dispatch::evaluate_borrowed(
                id,
                "language-syntax",
                &RuleSetting {
                    parameters: [("languages".into(), serde_json::json!(["typescript"]))].into(),
                    ..Default::default()
                },
                &input,
                &crate::rule_engine::evaluation_facts::RuleFacts {
                    syntax: Some(&cache),
                    ..Default::default()
                },
                None,
            );
            let hit = if id == "ts-no-new-function" {
                matches!(row, 1 | 3)
            } else {
                matches!(row, 6 | 8)
            };
            assert!(warm.verdict.is_some());
            assert_eq!(warm.diagnostics.len(), usize::from(hit), "{id}, row {row}");
            assert_eq!(
                serde_json::to_value(warm).unwrap(),
                serde_json::to_value(evaluate(id, &input)).unwrap()
            );
        }
    }
}

#[test]
fn dynamic_browser_calls_resolve_value_bindings_and_static_members() {
    for (source, constructors, timers) in [
        (
            "new Function; Function(s); new (globalThis['Function'])();",
            3,
            0,
        ),
        (
            "const host = window; const make = host.Function; make(s);",
            1,
            0,
        ),
        ("const B = (0, globalThis.Function); new B();", 1, 0),
        ("new (Function as Ctor)(s); (<Ctor>Function)(x);", 2, 0),
        (
            "(setTimeout!)?.('run' as string, 1); (setInterval satisfies F)('a');",
            0,
            2,
        ),
        (
            "const {Function: F, ['setInterval']: t} = globalThis; F(); t('a');",
            1,
            1,
        ),
        (
            "const {setTimeout: wait = other} = window; wait('a');",
            0,
            1,
        ),
        (
            "const root = globalThis.window; root['setInterval']('a');",
            0,
            1,
        ),
        ("globalThis?.setInterval?.(`tick(${n})`, 1);", 0, 1),
        (
            "const t = window['setTimeout'], s = 'a'; t(/* arg */ s, 1);",
            0,
            1,
        ),
        (
            "function run(){ Build(x); wait('a'); } const Build=Function, wait=setTimeout;",
            1,
            1,
        ),
        (
            "import type {Function} from 'a'; import {type setTimeout} from 'b'; Function(x); setTimeout('s');",
            1,
            1,
        ),
        ("type T = (setTimeout: F) => void; setTimeout('go');", 0, 1),
        (
            "import /* doc */ type {Function} from 'a'; Function();",
            1,
            0,
        ),
        (
            "function f(x=Function()){var Function = local; Function();}",
            1,
            0,
        ),
        (
            "import Function, * as window from 'a'; Function(); window.setTimeout('a');",
            0,
            0,
        ),
        (
            "import {fn as Function, setInterval} from 'x'; Function(x); setInterval('s');",
            0,
            0,
        ),
        (
            "import Function = M.C; import window = require('m'); new Function(); window.setTimeout('s');",
            0,
            0,
        ),
        (
            "declare function setTimeout(s: string): void; setTimeout('s');",
            0,
            0,
        ),
        (
            "namespace window { export function setTimeout(){} } window.setTimeout('x');",
            0,
            0,
        ),
        (
            "function f(Function: C){ new Function(); } Function('x');",
            1,
            0,
        ),
        (
            "function f(){ new Function(); if(flag){var Function = other;} } new Function();",
            1,
            0,
        ),
        (
            "{ setTimeout('x'); const setTimeout = delay; } setTimeout('y');",
            0,
            1,
        ),
        ("class Function {} new Function('x');", 0, 0),
        (
            "const C = class Function { f(){ new Function(); } }; Function();",
            1,
            0,
        ),
        (
            "const f = window => window.setTimeout('x'); window.setTimeout('y');",
            0,
            1,
        ),
        (
            "try{work()}catch(Function){new Function()} new Function();",
            1,
            0,
        ),
        (
            "for (const setTimeout of timers) setTimeout('s'); setTimeout('s');",
            0,
            1,
        ),
        (
            "const {nested:{Function}, ...window} = obj; Function(); window.setTimeout('x');",
            0,
            0,
        ),
        (
            "window[key]('a'); api.window.setTimeout('x'); obj['Function']();",
            0,
            0,
        ),
        (
            "new setTimeout('x'); setTimeout(); setTimeout(fn, 's'); setInterval(()=> 'x');",
            0,
            0,
        ),
        (
            "setTimeout`x`; Function`y`; const f = Function; new obj.Function();",
            0,
            0,
        ),
        (
            "setTimeout(code as string); setInterval(String(code)); setTimeout(...args);",
            0,
            0,
        ),
        (
            "const s = `new Function() ${Function(code)}`; /* setTimeout('s') */",
            1,
            0,
        ),
    ] {
        check("ts-no-new-function", "main.ts", source, constructors);
        check("ts-no-implied-eval", "main.ts", source, timers);
    }
    for id in ["ts-no-new-function", "ts-no-implied-eval"] {
        check(
            id,
            "panel.jsx",
            "const x = <div>Function(); setInterval('a');</div>;",
            0,
        );
        check(
            id,
            "panel.tsx",
            "const x = <div>{Function(s)}{setTimeout('s')}</div>;",
            1,
        );
    }
}

#[test]
fn dynamic_call_writes_respect_execution_order_and_unknown_assignments() {
    for (source, constructors, timers) in [
        (
            "let f = Function; f(); f = other; f(); f = window.Function; new f();",
            2,
            0,
        ),
        ("let t = setInterval; t('x'); t = other; t('y');", 0, 1),
        ("let s = 'x'; setInterval(s); s = fn; setInterval(s);", 0, 1),
        (
            "let t = setTimeout; t ||= other; t('x'); let f = Function; f++; f();",
            0,
            0,
        ),
        (
            "let f = Function; function work(){ f = other; f(); } f();",
            1,
            0,
        ),
        (
            "let f = other; function work(){ f = Function; f(); } f();",
            1,
            0,
        ),
        ("let t = setInterval; const x = (t = noop); t('a');", 0, 0),
        ("let f; ({Function: f} = window); f();", 1, 0),
        (
            "class Box {static {var Function=local;new Function();}} new Function();",
            1,
            0,
        ),
        ("let f = other; if(flag) f = Function; new f();", 0, 0),
        ("let f = Function; if(flag) f = other; new f();", 0, 0),
        ("let f = other; if(flag) {f = Function; f();} f();", 1, 0),
        (
            "let t = setTimeout; for (t of timers) t('x'); t('x');",
            0,
            0,
        ),
        (
            "let t = setTimeout; t('x'); {const t = other; t('x');} t('y');",
            0,
            2,
        ),
    ] {
        check("ts-no-new-function", "source.js", source, constructors);
        check("ts-no-implied-eval", "source.js", source, timers);
    }
}

#[test]
fn timer_callbacks_require_a_known_string_value() {
    for (callback, expected) in [
        ("'tick' + suffix", 1),
        ("prefix + (n + '()')", 1),
        ("tag + n + suffix", 0),
        ("1 + 2", 0),
        ("'run' === comparison", 0),
        ("() => 'tick' + x", 0),
        ("tag`text`", 0),
        ("text + n", 1),
        ("text", 1),
        ("(key, text)", 1),
        ("(text, fn)", 0),
    ] {
        check(
            "ts-no-implied-eval",
            "timer.ts",
            &format!("const text = 'a'; const task = {callback}; setTimeout(task);"),
            expected,
        );
    }
}

#[test]
fn filtered_browser_calls_keep_every_visible_binding_from_the_full_tree() {
    let sources = [
        "import alert, * as window from 'one'; alert(); window.eval(code); eval(code)",
        "import {read as eval, type prompt} from 'two'; eval(code); prompt();",
        "import window = require('three'); window.eval(code); alert('ok');",
        "for(const eval of callbacks) eval(code); eval(code);",
        "function call(alert: F, prompt?: F){ alert(); prompt(); } alert();",
        "const run=eval=>eval(code); try{}catch(alert){alert()} eval(code);",
        "const {window, other:{prompt}}=local; window.eval(code); prompt(); alert();",
        "function* alert(){} function eval(){} alert(); eval(code); prompt();",
        "class window{} abstract class globalThis{} window.eval(code); globalThis.eval(code); prompt();",
        "const host=class window{ run(){window.eval(code)} }; window.eval(code);",
        "enum window{ Item } window.alert(); eval(code);",
        "const a=function alert(){alert()}; const p=function* prompt(){prompt()}; prompt();",
    ];
    for source in sources {
        let deadline = Instant::now() + Duration::from_secs(2);
        let bytes = source.as_bytes();
        let tree = review::parse(bytes, "typescript", "main.ts", deadline).unwrap();
        let positions = |kinds: &[&str]| {
            let view = View::for_kinds(&tree, bytes, &[1].into(), deadline, 0, kinds).unwrap();
            typescript_calls::resolve(&view)
                .unwrap()
                .into_iter()
                .map(|site| (site.target, site.bytes))
                .collect::<Vec<_>>()
        };
        let full = positions(&[]);
        assert_eq!(full.len(), 1, "{source}");
        assert_eq!(positions(&typescript_calls::KINDS), full, "{source}");
    }
}
