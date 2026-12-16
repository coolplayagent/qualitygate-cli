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

pub(super) const FROZEN_V1: [FrozenReview; 7] = [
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
";
    for order in [
        [
            "no-print",
            "no-test-sleep",
            "no-os-path",
            "py-eval-exec",
            "py-mutable-default-argument",
        ],
        [
            "py-eval-exec",
            "py-mutable-default-argument",
            "no-os-path",
            "no-print",
            "no-test-sleep",
        ],
    ] {
        let cache = crate::adapters::syntax::Cache::default();
        let evaluate =
            |id: &str, lines: &[usize], cache: Option<&crate::adapters::syntax::Cache>| {
                let mut input = snapshot(path, source, lines);
                input.changes.get_mut(path).unwrap().kind = "added".into();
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
            for row in 1..=16 {
                let lines = &[row];
                let cold = evaluate(id, lines, None);
                let warm = evaluate(id, lines, Some(&cache));
                assert!(warm.verdict.is_some(), "{id}: {:?}", warm.execution);
                assert_eq!(
                    warm.diagnostics.len(),
                    usize::from(match id {
                        "py-eval-exec" => matches!(row, 2 | 7 | 9 | 10),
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
            let view =
                View::for_kinds(&tree, bytes, &Default::default(), deadline, 0, kinds).unwrap();
            let names = TypeScript::browser(&view).unwrap();
            view.nodes
                .iter()
                .filter_map(|&node| {
                    names
                        .global_call(node, &view, &["alert", "prompt", "eval"])
                        .unwrap()
                })
                .collect::<Vec<_>>()
        };
        let full = positions(&[]);
        assert_eq!(full.len(), 1, "{source}");
        assert_eq!(positions(TypeScript::CALL_KINDS), full, "{source}");
    }
}
