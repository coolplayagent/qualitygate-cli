use super::*;
use std::time::{Duration, Instant};

#[test]
fn sparse_calls_agree_with_full_resolution_for_each_pair_of_changed_rows() {
    let source = r#"function deferred(){ return new Build(raw); }
const host = (globalThis as Window);
const {Function: Build, setTimeout: wait} = host;
const {eval: read, alert: ask} = globalThis;
read(input); ask(input);
function run(prompt: Fn){ prompt(input); read(source); }
let dynamic = read;
dynamic(raw);
dynamic = wait;
dynamic(callback);
const callback = 'run';
dynamic(callback);
const alias = wait;
alias(
  /* ignored */
  callback + suffix,
  5
);
const run = host['setInterval'];
let delay = other;
delay = run;
delay(`tick(${n})`);
delay = other;
delay("other");
const create = new
  // keep the keyword with its operand
  Build(raw);
const bound = new
  Build(raw).bind(null);
new
  host.Function;
setInterval('local');
const setInterval = local;
{ const Build = local; new Build(); }
const {Function: 构建} = globalThis;
构建(code); new Function(s);
const x = `value ${Function("nested")}`;
const fake = "wait('doc')";
try { Function(raw); } catch (Function) { Function(raw); }
let a = b; let b = a;
a(raw);
a = read;
a(a = local);
a(text);
const noop = () => 42;
"#;
    let deadline = Instant::now() + Duration::from_secs(15);
    let bytes = source.as_bytes();
    let tree = review::parse(bytes, "typescript", "orders.ts", deadline).unwrap();
    let selected = |view: &View<'_>| {
        resolve(view)
            .unwrap()
            .into_iter()
            .map(|site| {
                (
                    site.target,
                    site.kind,
                    site.lines.start_line,
                    site.lines.end_line,
                    site.bytes,
                )
            })
            .collect::<Vec<_>>()
    };
    for first in 1..=source.lines().count() {
        for last in first..=source.lines().count() {
            let lines = [first, last].into();
            let full = View::for_kinds(&tree, bytes, &lines, deadline, 0, &KINDS).unwrap();
            let sparse = linked_statements(&tree, bytes, &lines, deadline).unwrap();
            assert_eq!(selected(&full), selected(&sparse), "{lines:?}");
            if first == 1 && last == 1 {
                assert_eq!(selected(&sparse).len(), 1);
                assert!(sparse.nodes.len() < full.nodes.len());
            }
        }
    }
    assert!(linked_statements(&tree, bytes, &[0].into(), deadline).is_err());
}

#[test]
fn sparse_constructor_aliases_skip_longer_identifiers_and_inert_edits() {
    let retained = "value += 1;\n".repeat(21_000);
    for (edit, count) in [
        ("new a();", 1),
        ("x = value;", 0),
        ("{new a(); const a = local;}", 0),
        ("new\na(value);", 1),
        ("new\nsetTimeout(value);", 0),
        ("a(value);", 1),
        ("eval(value);", 1),
        ("prompt(value);", 1),
    ] {
        let source = format!("const a = globalThis.Function;\n{retained}{edit}\n");
        let bytes = source.as_bytes();
        let deadline = Instant::now() + Duration::from_secs(10);
        let tree = review::parse(bytes, "typescript", "input.ts", deadline).unwrap();
        let view = edited_view(&tree, bytes, &[21_002].into(), deadline).unwrap();
        assert!(view.nodes.len() < 40);
        assert_eq!(resolve(&view).unwrap().len(), count, "{edit}");
    }
}

#[test]
fn conditional_assignments_do_not_affect_an_exclusive_else_branch() {
    let source = "let f = Function; if (option) { f = local; f(); } else { f(); } f();";
    let bytes = source.as_bytes();
    let deadline = Instant::now() + Duration::from_secs(2);
    let tree = review::parse(bytes, "typescript", "input.ts", deadline).unwrap();
    let view = edited_view(&tree, bytes, &[1].into(), deadline).unwrap();
    let calls = resolve(&view).unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].bytes.start, source.find("else { f").unwrap() + 7);
}

#[test]
fn large_module_selection_is_bounded_even_for_short_names_and_dense_edits() {
    let deadline = Instant::now() + Duration::from_secs(15);
    let source = format!(
        "function make(){{return new Build(s);}}\n{}const Build = Function;\n",
        "id += 1;\n".repeat(21_000)
    );
    let bytes = source.as_bytes();
    let tree = review::parse(bytes, "typescript", "orders.ts", deadline).unwrap();
    let view = edited_view(&tree, bytes, &[1].into(), deadline).unwrap();
    assert!(view.nodes.len() < 40);
    assert_eq!(resolve(&view).unwrap().len(), 1);
    let dense = (1..=65).collect();
    let result = edited_view(&tree, bytes, &dense, deadline).and_then(|view| resolve(&view));
    assert!(result.unwrap_err().to_string().contains("node/work"));
    let source = format!("new id();\n{}", "id += 1;\n".repeat(21_000));
    let bytes = source.as_bytes();
    let tree = review::parse(bytes, "typescript", "orders.ts", deadline).unwrap();
    let result = edited_view(&tree, bytes, &[1].into(), deadline).and_then(|view| resolve(&view));
    assert!(result.unwrap_err().to_string().contains("node/work"));
}

#[test]
fn repeated_matches_inside_a_retained_literal_still_charge_the_name_search() {
    let source = format!(
        "const x = eval;\nconst fixture = '{}';\nx(input);",
        "x".repeat(200_001)
    );
    let bytes = source.as_bytes();
    let deadline = Instant::now() + Duration::from_secs(5);
    let tree = review::parse(bytes, "typescript", "fixture.ts", deadline).unwrap();
    match linked_statements(&tree, bytes, &[3].into(), deadline) {
        Err(error) => assert!(error.to_string().contains("node/work"), "{error:#}"),
        Ok(_) => panic!("a name search over the work limit cannot yield evidence"),
    }
}

#[test]
fn split_new_requires_adjacent_tokens_and_keeps_original_locations() {
    for (source, expected) in [
        ("new\n Function(s);", vec![("new_expression", 1, 2)]),
        (
            "new /* note */\n globalThis.Function;",
            vec![("new_expression", 1, 2)],
        ),
        (
            "const f = new // doc\n /* more */\n Function();",
            vec![("new_expression", 1, 3)],
        ),
        (
            "function f(){return new\n Function(s);}",
            vec![("new_expression", 1, 2)],
        ),
        ("obj.new;\nFunction();", vec![("call_expression", 2, 2)]),
        ("new;\n Function();", vec![("call_expression", 2, 2)]),
        ("new\n setTimeout('x');", vec![]),
        ("new\n setTimeout('x').value;", vec![]),
        ("new\n other().Function(s);", vec![]),
        (
            "new\n Factory(Function(s)).bind(null);",
            vec![("call_expression", 2, 2)],
        ),
        ("new\n Function(s)();", vec![("new_expression", 1, 2)]),
        (
            "new\n globalThis.Function(s) as Callback;",
            vec![("new_expression", 1, 2)],
        ),
        ("new\n Function + value;", vec![("new_expression", 1, 2)]),
        (
            "new\n Function(s)\n .bind(null);",
            vec![("new_expression", 1, 2)],
        ),
        (
            "new\n Function(Function(s));",
            vec![("new_expression", 1, 2), ("call_expression", 2, 2)],
        ),
        (
            "new\n other();\n Function(s);",
            vec![("call_expression", 3, 3)],
        ),
    ] {
        let deadline = Instant::now() + Duration::from_secs(2);
        let bytes = source.as_bytes();
        let tree = review::parse(bytes, "typescript", "input.ts", deadline).unwrap();
        let lines = (1..=source.lines().count()).collect();
        let view = View::for_kinds(&tree, bytes, &lines, deadline, 0, &KINDS).unwrap();
        let observed = resolve(&view)
            .unwrap()
            .into_iter()
            .map(|call| (call.kind, call.lines.start_line, call.lines.end_line))
            .collect::<Vec<_>>();
        assert_eq!(observed, expected, "{source}");
    }
}

#[test]
fn global_replacements_preserve_captured_aliases_and_local_bindings() {
    use CallTarget::{Dialog, Evaluate, Function, StringTimer};
    for (source, expected) in [
        (
            "window.eval = parse;\nwindow.eval(data); eval(data);",
            vec![],
        ),
        (
            "const h = globalThis;\nh['confirm'] = local;\nwindow.confirm(q);",
            vec![],
        ),
        (
            "const real = window.alert;\nwindow.alert = display;\nalert(q);\nreal(q);",
            vec![(Dialog, 4)],
        ),
        (
            "const saved = eval;\neval = parse;\nwindow.eval(x);\nwindow.eval = saved;\neval(x);",
            vec![(Evaluate, 5)],
        ),
        (
            "const h = window;\nh.eval = parse;\nconst {eval: run} = globalThis;\nrun(s);",
            vec![],
        ),
        (
            "globalThis.alert = eval;\nwindow.alert(data);",
            vec![(Evaluate, 2)],
        ),
        (
            "window.eval = setTimeout;\nconst job = 'work';\neval(job);",
            vec![(StringTimer, 3)],
        ),
        (
            "globalThis.setTimeout = handler;\nwindow.setTimeout('task');",
            vec![],
        ),
        (
            "globalThis.Function = safe;\nnew window.Function(code);",
            vec![],
        ),
        (
            "window.prompt = Function;\nnew prompt(code);",
            vec![(Function, 2)],
        ),
        (
            "let eval = parse;\neval = local;\nwindow.eval(x);",
            vec![(Evaluate, 3)],
        ),
        (
            "const alert = eval;\nwindow.alert = local;\nalert(code);",
            vec![(Evaluate, 3)],
        ),
        (
            "function f(window: Env){ window.alert = local; alert(q); }\nalert(q);",
            vec![(Dialog, 1), (Dialog, 2)],
        ),
        (
            "function f(){ window.alert = local; alert(q); }\nalert(q);",
            vec![(Dialog, 2)],
        ),
        (
            "if (opt) { window.prompt = read; prompt(q); }\nelse { prompt(q); }\nprompt(q);",
            vec![(Dialog, 2)],
        ),
        (
            "const api = custom;\napi.alert = local;\nwindow.alert(q);",
            vec![(Dialog, 3)],
        ),
        (
            "const h = window;\nh.Function ||= other;\nnew Function(code);",
            vec![],
        ),
        ("globalThis.alert++;\nalert(q);", vec![]),
        ("(window.eval) = parse;\neval(text);", vec![]),
        ("let run = eval;\n(run) = parse;\nrun(text);", vec![]),
        (
            "let run = other;\n(run) = eval;\nrun(text);",
            vec![(Evaluate, 3)],
        ),
        (
            "const api = globalThis;\nconst real = api.prompt;\ndelete api['prompt'];\nprompt(q);\nreal(q);",
            vec![(Dialog, 5)],
        ),
        (
            "window.theme = parse;\nconst [read] = hooks;\nread(); eval(text);",
            vec![(Evaluate, 3)],
        ),
        (
            "const invoke = setTimeout;\ninvoke(/* no handler */);\ninvoke('work');",
            vec![(StringTimer, 3)],
        ),
        ("delete (window.eval);\neval(text);", vec![]),
        ("delete (0, window.eval);\neval(text);", vec![(Evaluate, 2)]),
        (
            "function drop(window: Env){ delete window.eval; eval(text); }",
            vec![(Evaluate, 1)],
        ),
        (
            "const fn = eval;\nvoid window.eval;\ntypeof fn;\nfn(code); eval(code);",
            vec![(Evaluate, 4), (Evaluate, 4)],
        ),
    ] {
        let deadline = Instant::now() + Duration::from_secs(10);
        let bytes = source.as_bytes();
        let tree = review::parse(bytes, "typescript", "ui.ts", deadline).unwrap();
        let check = |view: &View<'_>| {
            resolve(view)
                .unwrap()
                .into_iter()
                .map(|c| (c.target, c.lines.start_line))
                .collect::<Vec<_>>()
        };
        let lines = (1..=source.lines().count()).collect();
        let full = View::for_kinds(&tree, bytes, &lines, deadline, 0, &KINDS).unwrap();
        assert_eq!(check(&full), expected, "{source}");
        for line in lines {
            let sparse = linked_statements(&tree, bytes, &[line].into(), deadline).unwrap();
            let selected = expected
                .iter()
                .copied()
                .filter(|(_, l)| *l == line)
                .collect::<Vec<_>>();
            assert_eq!(check(&sparse), selected, "{line}: {source}");
        }
    }
}
