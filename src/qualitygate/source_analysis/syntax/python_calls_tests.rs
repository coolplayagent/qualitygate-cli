use super::*;
use crate::source_analysis::syntax::review;
use std::time::Duration;

fn hits(source: &str, target: Target) -> Vec<usize> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let bytes = source.as_bytes();
    let tree = review::parse(bytes, "python", "calls.py", deadline).unwrap();
    let view = View::for_kinds(&tree, bytes, &BTreeSet::new(), deadline, 0, KINDS).unwrap();
    let index = Python::new(&view).unwrap();
    view.nodes
        .iter()
        .filter(|n| index.call(&view, **n).unwrap() == target)
        .map(|n| n.start_position().row + 1)
        .collect()
}

#[test]
fn sparse_tempfile_calls_skip_substrings_and_unrelated_assignments() {
    let retained = "value += 1\n".repeat(21_000);
    for (edit, count) in [("a()", 1), ("result = value", 0), ("a = other\na()", 0)] {
        let source = format!("from tempfile import mktemp as a\n{retained}{edit}\n");
        let bytes = source.as_bytes();
        let deadline = Instant::now() + Duration::from_secs(10);
        let tree = review::parse(bytes, "python", "names.py", deadline).unwrap();
        let lines = (21_002..=source.lines().count()).collect();
        let view = edited_view(&tree, bytes, &lines, deadline).unwrap();
        assert!(view.nodes.len() < 20);
        assert_eq!(
            resolve(&view)
                .unwrap()
                .iter()
                .filter(|c| c.target == Target::Mktemp)
                .count(),
            count,
            "{edit}"
        );
    }
}

#[test]
fn module_edits_agree_with_full_binding_resolution_for_each_pair_of_lines() {
    let source = r#"from builtins import eval as run
value = run(first); eval(other)
if enabled:
    value = (
        run
        # A changed comment between the callee and its arguments is inert.
    )(second)
    exec(record)
def invoke():
    return run(later)
deferred = lambda: future(raw)
items = (future(v) for v in values)
run = parse
from builtins import exec as future
value = f"{future(last)}"
import builtins as module
read = module.eval
first = second = read
first(message); second(text)
if (检查 := second):
    检查(name)
# Referencing a name in a comment cannot bind it.
class Reader:
    callback = first
    def run(self, value=callback(raw)):
        return reader(value)
reader = 检查
def hidden():
    read(text)
    read = custom
left = right
right = left
left = eval
left((left := parse))
left(text)
first, second = eval, parse
first, second = second, first
first(text); second(text)
"#;
    let deadline = Instant::now() + Duration::from_secs(10);
    let bytes = source.as_bytes();
    let tree = review::parse(bytes, "python", "orders.py", deadline).unwrap();
    let selected = |view: &View<'_>| {
        resolve(view)
            .unwrap()
            .into_iter()
            .filter_map(|call| {
                let focus =
                    call.bytes.start..call.multiline_focus_end.unwrap_or(call.bytes.start + 1);
                (call.target == Target::Evaluate && view.changed(focus))
                    .then_some(call.lines.start_line)
            })
            .collect::<Vec<_>>()
    };
    let n = source.lines().count();
    for first in 1..=n {
        for last in first..=n {
            let lines = BTreeSet::from([first, last]);
            let full = View::for_kinds(&tree, bytes, &lines, deadline, 0, KINDS).unwrap();
            let edited = edited_view(&tree, bytes, &lines, deadline).unwrap();
            let linked = linked_statements(&tree, bytes, &lines, deadline).unwrap();
            assert_eq!(selected(&linked), selected(&full), "linked {lines:?}");
            assert_eq!(selected(&edited), selected(&full), "{lines:?}");
            if last == 2 {
                assert!(edited.nodes.len() < full.nodes.len());
                assert_eq!(selected(&edited), [2, 2]);
            }
            if first == last && (9..=12).contains(&first) {
                assert_eq!(edited.nodes, full.nodes);
            }
        }
    }
    assert!(edited_view(&tree, bytes, &BTreeSet::new(), deadline).is_err());
    assert!(linked_statements(&tree, bytes, &BTreeSet::from([0]), deadline).is_err());
    assert!(linked_statements(&tree, bytes, &BTreeSet::from([1]), Instant::now()).is_err());
}

#[test]
fn fixed_unpacking_reads_the_pre_assignment_values_and_reserves_uncertain_targets() {
    let source = r#"import tempfile as tmp
run, create = eval, tmp.mktemp
run(source); create()
(run, create) = (create, run)
run(); create(source)
[read, build] = [create, run]
read(text); build()
read, build = callbacks
read(text); build()
[read] = [exec]
read(text)
read, = (parse,)
read(text)
read, *tail = eval, custom
read(text)
read, callback = *functions, eval
callback(text)
def local(eval, tmp):
    read, build = eval, tmp.mktemp
    read(text); build()
run, create = (parse, tmp.mkstemp)
run(); create(text)
"#;
    assert_eq!(hits(source, Target::Evaluate), [3, 5, 7, 11]);
    assert_eq!(hits(source, Target::Mktemp), [3, 5, 7]);
    for (assignment, expected) in [
        ("run, write = eval, print", vec![2]),
        ("(run,) = (eval,)", vec![2]),
        ("(run) = eval", vec![2]),
        ("(run) = (eval,)", vec![]),
        ("run, write = (eval,)", vec![]),
        ("run, write = tuple(values)", vec![]),
        ("[run, write] = (*values, print)", vec![]),
        ("run, run = eval, parse", vec![]),
        ("run, run = parse, eval", vec![2]),
        (
            "run, write = (eval,  # comment\n              print)",
            vec![3],
        ),
    ] {
        let code = format!("{assignment}\nrun(text)\n");
        assert_eq!(hits(&code, Target::Evaluate), expected, "{assignment}");
    }
}

#[test]
fn aliases_observe_complete_outer_scopes_and_local_binding_order() {
    let source = r#"def via_late_import():
    delegate = emit
    delegate("seen")
    later = wait
    later(1)
    join = paths.join
    join("a", "b")
    run = evaluate
    run("1")
    factory = make
    def child(items=factory()): pass
def via_late_shadow():
    writer = print
    writer("safe")
    parser = eval
    parser("1")
def via_later_local():
    writer = emit
    writer("unbound")
    emit = custom
def outer():
    def inner():
        alias = action
        alias("seen")
    action = emit
    return inner
from builtins import print as emit, eval as evaluate, list as make
from time import sleep as wait
from os import path as paths
print = log
eval = parse
"#;
    assert_eq!(hits(source, Target::Print), [3, 24]);
    assert_eq!(hits(source, Target::Sleep), [5]);
    assert_eq!(hits(source, Target::PathOperation), [7]);
    assert_eq!(hits(source, Target::Evaluate), [9]);
    assert_eq!(hits(source, Target::Mutable), [11]);

    let order = r#"first = print
class print:
    writer = print
    writer("class")
after = print
first("before")
after("after")
def nested():
    class C:
        alias = later
        alias("class")
    local = later
    local("seen")
    local = custom
    local("other")
later = first
"#;
    assert_eq!(hits(order, Target::Print), [4, 6, 11, 13]);
    let gen_expr = "values = (emit(i) for i in items)\nfrom builtins import print as emit";
    assert_eq!(hits(gen_expr, Target::Print), [1]);
    let chain = "a = b = print\na(1)\nb(2)\nif (c := a): c(3)\n(d := c)(4)\n";
    assert_eq!(hits(chain, Target::Print), [2, 3, 4, 5]);
}

#[test]
fn aliases_use_the_correct_module_and_rebinding_point() {
    let src = r#"import os, builtins as b
import os.path as path
from os.path import (exists as exists_here, join)
emit = b.print
emit(path.join("x", "y"))
emit = log
emit(exists_here("here"))
f = join
f("a","b")
from .os import path
path.join("x","y")
from user import print, os
print(os.path.abspath('x'))
b.print((b.eval)(x))
from builtins import exec as run
run(x)
import os.path
os.path.relpath("foo")
import os as disk
(disk.path).getmtime("x")
disk.path.custom()
other.print("docs")
disk.path = fake
"#;
    assert_eq!(hits(src, Target::PathOperation), [5, 7, 9, 18, 20]);
    assert_eq!(hits(src, Target::Print), [5, 14]);
    assert_eq!(hits(src, Target::Evaluate), [14, 16]);
}

#[test]
fn defaults_run_before_parameters_bind_and_class_methods_skip_class_locals() {
    let src = r#"from builtins import set as make
def f(list=list(), *, x=dict(), y=make()):
    list()
    def inner(x=list(), y=dict()): return x
class C:
    dict = custom
    def method(self, x=dict()):
        return dict()
def other():
    def set(): return 1
    def g(x=set()): return x
def list_factory(list: Fn, **dict):
    return (list(), dict())
func = lambda set=set(): set()
def wrapped():
    def inner():
        return list()
    list = factory
    return inner()
dict()
dict = factory
dict()
"#;
    // The nested function sees the final global binding, not the class member.
    // Calling f with a custom list after the final 'dict = factory'
    // uses both replacements when inner is defined. The outer defaults
    // have already been evaluated. Compare the unshadowed version too.
    assert_eq!(hits(src, Target::Mutable), [2, 2, 2, 14, 20]);
    let with_builtin = src.replace("dict = factory\ndict()", "dict()");
    assert_eq!(
        hits(&with_builtin, Target::Mutable),
        [2, 2, 2, 4, 8, 14, 20, 21]
    );
    assert_eq!(
        hits(
            "class C:\n    list = other\n    def f(self,x=list()):return list()\n",
            Target::Mutable
        ),
        [3]
    );
}

#[test]
fn annotation_only_statements_reserve_locals_but_do_not_assign_module_or_class_values() {
    let source = r#"print: Callable
list: type
print("module")
def collect(items=list()): pass
class Results:
    print: Callable
    print("class")
    def run(self, items=list()): pass
def helper():
    print: Callable
    print("unbound local")
print: Callable=log
print("other")
"#;
    assert_eq!(hits(source, Target::Print), [3, 7]);
    assert_eq!(hits(source, Target::Mutable), [4, 8]);
}

#[test]
fn a_grouped_annotation_alone_does_not_declare_a_local_binding() {
    let source = "def use_global():\n    (eval): Callable\n    eval(text)\ndef local():\n    eval: Callable\n    eval(text)\n";
    assert_eq!(hits(source, Target::Evaluate), [3]);
    let bytes = source.as_bytes();
    let deadline = Instant::now() + Duration::from_secs(5);
    let tree = review::parse(bytes, "python", "annotations.py", deadline).unwrap();
    let linked = linked_statements(&tree, bytes, &[3, 6].into(), deadline).unwrap();
    let rows = resolve(&linked)
        .unwrap()
        .into_iter()
        .filter_map(|c| (c.target == Target::Evaluate).then_some(c.lines.start_line))
        .collect::<Vec<_>>();
    assert_eq!(rows, [3]);
}

#[test]
fn comprehension_and_control_bindings_shadow_names_in_their_scopes() {
    let src = r#"from time import sleep as pause
import asyncio as loop
pause(1)
async def test():
    await loop.sleep(1)
def fake(pause):
    pause(1)
def skip():
    pause(1)
    pause = custom
[pause(1) for pause in pause(2)]
(pause(1) for x,pause in pairs)
pause(1)
def nested():
    with lock() as pause: pause(1)
def trap():
    try: work()
    except Exception as pause: pause(1)
for x, pause in callbacks:
    pause(1)
"#;
    assert_eq!(hits(src, Target::Sleep), [3, 5, 11, 13]);
}

#[test]
fn binding_forms_do_not_turn_arbitrary_receivers_into_builtins() {
    for statement in [
        "print, other = callbacks",
        "(print, *rest) = callbacks",
        "[print] = callbacks",
        "def print(value): pass",
        "if (print := custom): pass",
        "match pair:\n        case (print, x): pass",
        "match obj:\n        case value as print: pass",
        "from utils import print",
        "import logger as print",
        "class print: pass",
        "print += more",
    ] {
        let src = format!("def skip():\n    {statement}\n    print(value)\nprint(value)\n");
        assert_eq!(hits(&src, Target::Print), [src.lines().count()], "{src}");
    }
    let src = "def f(print):\n    def g():\n        global print\n        print(x)\n    def h():\n        nonlocal print\n        print(x)\n";
    assert_eq!(hits(src, Target::Print), [4]);
    let src = "def f(*print: Args): print(x)\nobj().print(x)\n(lambda print: print(x))(log)\nf'{print(value)}'\n";
    assert_eq!(hits(src, Target::Print), [4]);
}

#[test]
fn unbound_names_avoid_scope_walks_without_losing_late_aliases_or_budget_checks() {
    let deadline = Instant::now() + Duration::from_secs(10);
    for rows in [12_000, 13_000] {
        let source = format!(
            "from builtins import eval as read\n{}read(raw)\n",
            "consume(value)\n".repeat(rows),
        );
        let bytes = source.as_bytes();
        let tree = review::parse(bytes, "python", "batch.py", deadline).unwrap();
        let lines = (1..=rows + 2).collect();
        let selection = View::for_kinds(&tree, bytes, &lines, deadline, 0, KINDS)
            .and_then(|view| resolve(&view));
        if rows == 12_000 {
            let calls = selection.unwrap();
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].target, Target::Evaluate);
            assert_eq!(calls[0].lines.start_line, rows + 2);
        } else {
            assert!(
                selection
                    .unwrap_err()
                    .to_string()
                    .contains("node/work steps")
            );
        }
    }
}

#[test]
fn unbound_fallback_respects_redirects_and_annotation_only_locals() {
    let source = "def direct():\n    global eval\n    eval(data)\ndef local():\n    eval(data)\n    eval: Callback\ndef enclosing(eval):\n    def capture():\n        nonlocal eval\n        eval(data)\n    def skip():\n        global eval\n        eval(data)\n";
    assert_eq!(hits(source, Target::Evaluate), [3, 13]);
    assert_eq!(
        hits("def f():\n    global eval\n    eval(x)\n", Target::Evaluate),
        [3]
    );
    assert_eq!(
        hits("def f():\n    global sleep\n    sleep(1)\n", Target::Sleep),
        [3]
    );
}
