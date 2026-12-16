use super::*;

pub(super) const FROZEN_V1: [FrozenReview; 3] = [
    (
        "java-empty-catch",
        "java",
        "Main.java",
        r"\bcatch\s*\([^)]*\)\s*\{\s*\}",
        "catch (Exception e) {}",
    ),
    (
        "java-finally-exit",
        "java",
        "Main.java",
        r"\bfinally\s*\{[^}]*(?:return|break|continue|throw)\b",
        "finally { return result; }",
    ),
    (
        "py-bare-except",
        "python",
        "main.py",
        r"^\s*except\s*:",
        "except:",
    ),
];

#[test]
fn bare_except_needs_an_untyped_changed_header() {
    for (source, count) in [
        ("try: work()\nexcept: pass\n", 1),
        ("try: work()\nexcept Exception: pass\n", 0),
        (
            "try: work()\nexcept (TypeError, ValueError) as e: print(e)\n",
            0,
        ),
        ("try: work()\nexcept* ValueError: pass\n", 0),
        ("try: work()\nexcept ValueError: pass\nexcept: raise\n", 1),
        ("sample = '''\nexcept:\n    pass\n'''\n", 0),
    ] {
        check("py-bare-except", "service.py", source, count);
    }
    let source = b"try:\n    work()\nexcept \\\n:\n    # detail\n    recover()\n";
    for row in 1..=6 {
        let result = evaluate("py-bare-except", &snapshot("x.py", source, &[row]));
        assert_eq!(
            result.matched_entities,
            usize::from(matches!(row, 3 | 4)),
            "{row}"
        );
        assert!(result.verdict.is_some());
    }
}

#[test]
fn empty_catches_ignore_comments_and_require_a_changed_code_token() {
    let source = b"class Main {\n void f() { try {}\n catch (RuntimeException | Error e) {\n  // explanation\n  /* explanation */\n }\n }\n}\n";
    for row in 1..=8 {
        let result = evaluate("java-empty-catch", &snapshot("Main.java", source, &[row]));
        assert_eq!(
            result.matched_entities,
            usize::from(matches!(row, 3 | 6)),
            "{row}"
        );
        assert!(result.verdict.is_some());
    }
    for (body, count) in [
        ("", 1),
        ("/* ignored */", 1),
        (";", 1),
        ("return;", 0),
        ("throw e;", 0),
        ("log(e);", 0),
    ] {
        let source = format!(
            "class Main {{ void f() {{ try {{}} catch (RuntimeException e) {{ {body} }} }} }}"
        );
        check("java-empty-catch", "Main.java", &source, count);
    }
}

#[test]
fn finally_uses_the_nearest_transfer_target_and_executable_scope() {
    for (body, count) in [
        ("return;", 1),
        ("if (n == 1) return; else throw new RuntimeException();", 2),
        ("try {} finally { return; }", 1),
        ("break;", 1),
        ("continue;", 1),
        ("while (n-- > 0) { break; }", 0),
        ("for (int i = 0; i < n; i++) continue;", 0),
        ("for (int item : values) { if (item == n) break; }", 0),
        ("do { continue; } while (false);", 0),
        ("switch (n) { case 1: break; default: break; }", 0),
        ("switch (n) { case 1: continue; }", 1),
        ("inner: while (n-- > 0) { break /* local */ inner; }", 0),
        ("inner: while (n-- > 0) { continue inner; }", 0),
        ("inner: while (n-- > 0) { break outer; }", 1),
        ("while (n-- > 0) { continue outer; }", 1),
        ("Runnable r = () -> { return; };", 0),
        ("Object o = new Object(){ int f() { return 1; } };", 0),
        ("class Local { Local() { return; } }", 0),
        (
            "class Local { static { if (n > 0) throw new Error(); } }",
            0,
        ),
        (
            "String doc = \"finally { return; }\"; /* throw exception; */",
            0,
        ),
    ] {
        let source = format!(
            "class Main {{ void f(int n, int[] values) {{ outer: while (n-- > 0) {{ try {{}} finally {{ {body} }} }} }} }}"
        );
        check("java-finally-exit", "Main.java", &source, count);
    }
}

#[test]
fn changed_finally_keyword_rechecks_the_exit_but_other_edits_do_not() {
    let source = b"class Main {\n void f() {\n  try { return; }\n  finally {\n   // detail\n   cleanup();\n   return;\n  }\n }\n}\n";
    for row in 1..=10 {
        let result = evaluate("java-finally-exit", &snapshot("Main.java", source, &[row]));
        assert_eq!(
            result.matched_entities,
            usize::from(matches!(row, 4 | 7)),
            "{row}"
        );
        if let Some(finding) = result.diagnostics.first() {
            assert_eq!(finding.range.as_ref().unwrap().start_line, 7);
        }
        assert!(result.verdict.is_some());
    }
}

#[test]
fn finally_catches_require_a_protected_throw_and_a_covering_type() {
    for (body, count) in [
        ("try {throw new Bad();} catch (IOException problem) {}", 0),
        (
            "try {throw new Bad();} catch (java.lang.Exception problem) {}",
            0,
        ),
        (
            "try {throw new Bad();} catch (Bad problem) {throw problem;}",
            1,
        ),
        ("try {throw new Bad();} catch (Other problem) {}", 1),
        (
            "try {throw new java.io.EOFException();} catch (RuntimeException|IOException problem) {}",
            0,
        ),
        (
            "try {throw new NumberFormatException();} catch (IllegalArgumentException problem) {}",
            0,
        ),
        ("try {throw new Error();} catch (Exception problem) {}", 1),
        (
            "try {throw new AssertionError();} catch (Error problem) {}",
            0,
        ),
        (
            "try {throw new Exception();} catch (RuntimeException problem) {}",
            1,
        ),
        (
            "try {throw null;} catch (NullPointerException problem) {}",
            0,
        ),
        (
            "try {throw (Exception) problem;} catch (Throwable ok) {}",
            0,
        ),
        (
            "try {throw (IOException) problem;} catch (Exception ok) {}",
            0,
        ),
        ("try {throw problem;} catch (Exception e) {}", 1),
        ("try {throw this.io;} catch (IOException e) {}", 0),
        ("try {throw io;} catch (IOException e) {}", 1),
        (
            "try {var issue=new Bad(); throw issue;} catch (IOException e) {}",
            0,
        ),
        ("try {throw lookup();} catch (Exception e) {}", 1),
        ("try {throw lookup();} catch (java.lang.Throwable e) {}", 0),
        ("try {throw new Custom();} catch (Exception e) {}", 1),
        ("try {throw new lib.Custom();} catch (other.Custom e) {}", 1),
        ("try {throw new lib.Custom();} catch (lib.Custom e) {}", 0),
        (
            "try (InputStream stream=open()) {throw new Bad();} catch (IOException e) {}",
            0,
        ),
        (
            "try {try {throw new Bad();} catch (Other e) {}} catch (IOException e) {}",
            0,
        ),
        (
            "try {try {} catch (RuntimeException | IOException e) {throw e;}} catch (IOException e) {}",
            1,
        ),
        (
            "try {try {} catch (RuntimeException | IOException e) {throw e;}} catch (IOException e) {} catch (RuntimeException e) {}",
            0,
        ),
        (
            "try {try {} catch (RuntimeException | IOException e) {throw e;}} catch (Exception e) {}",
            0,
        ),
        (
            "try {throw new Bad();} catch (Bad e) {throw e;} catch (Exception e) {}",
            1,
        ),
        (
            "try {} catch (Throwable e) {} finally {throw new Error();}",
            1,
        ),
        (
            "try {try {} finally {throw new Error();}} catch (Throwable e) {}",
            1,
        ),
        ("try {throw new Cycle();} catch (Exception e) {}", 1),
        (
            "try {throw flag ? new IllegalArgumentException() : new IllegalStateException();} catch (RuntimeException e) {}",
            0,
        ),
        (
            "try {throw (flag ? new Bad() : x ? new RuntimeException() : new Exception());} catch (Exception e) {}",
            0,
        ),
        (
            "try {throw flag ? new Bad() : new Error();} catch (Exception e) {}",
            1,
        ),
        (
            "try {throw flag ? new Bad() : lookup();} catch (Exception e) {}",
            1,
        ),
        (
            "try {throw flag ? new Bad() : new Error();} catch (IOException | Error e) {}",
            0,
        ),
        (
            "try {throw new java.net.SocketTimeoutException();} catch (IOException e) {}",
            0,
        ),
    ] {
        let source = format!(
            "import java.io.*; class Bad extends IOException {{}} class Cycle extends Cycle {{}} class Main {{ Bad io; void run(Throwable problem, Exception io) {{try {{try {{}} finally {{{body}}}}} catch (Throwable outside) {{}}}}}}"
        );
        check("java-finally-exit", "Main.java", &source, count);
    }
}

#[test]
fn local_factory_throws_require_a_unique_non_virtual_constructor_body() {
    for (definition, call, handler, count) in [
        (
            "static IOException issue() { return new Child(); }",
            "issue()",
            "IOException",
            0,
        ),
        (
            "private Exception issue() { return (new Child()); }",
            "this.issue()",
            "Bad",
            0,
        ),
        (
            "final Exception issue() { /* reason */ return new Child(); }",
            "issue()",
            "Other",
            1,
        ),
        (
            "final Exception issue() { return new Child(); }",
            "issue()",
            "Bad",
            0,
        ),
        (
            "static IOException issue() { return new Child(); }",
            "flag ? issue() : new Other()",
            "Bad",
            1,
        ),
        (
            "static IOException issue() { return new Child(); }",
            "flag ? issue() : new Other()",
            "IOException",
            0,
        ),
        (
            "Exception issue() { return new Child(); }",
            "issue()",
            "Exception",
            1,
        ),
        ("static Bad issue() { return null; }", "issue()", "Bad", 1),
        (
            "static Bad issue() { return issue(); }",
            "issue()",
            "Bad",
            1,
        ),
        (
            "static Bad issue() { log(); return new Child(); }",
            "issue()",
            "Bad",
            1,
        ),
        (
            "static Bad issue() { return new Child(); } static Bad issue(int x){return new Bad();}",
            "issue()",
            "Bad",
            1,
        ),
        (
            "static Bad issue() { return new Child(); }",
            "other.issue()",
            "Bad",
            1,
        ),
        (
            "static Bad issue(int value) { return new Child(); }",
            "issue(1)",
            "Bad",
            1,
        ),
        (
            "static Bad issue() { return new Child(); }",
            "issue(1)",
            "Bad",
            1,
        ),
        (
            "static Bad issue() { return new Child() {}; }",
            "issue()",
            "Bad",
            1,
        ),
        (
            "static Bad issue() { return new Child(); }",
            "issue()",
            "java.lang.Error",
            1,
        ),
    ] {
        let source=format!("import java.io.IOException;
            class Bad extends IOException {{}} class Child extends Bad {{}} class Other extends IOException {{}}
            class Main {{
                void load(boolean flag) throws Throwable {{
                    try {{ work(); }} finally {{ try {{ throw {call}; }} catch ({handler} e) {{ log(); }} }}
                }}
                {definition}
            }}");
        check("java-finally-exit", "Orders.java", &source, count);
        for row in [3, 4, 6, 7] {
            let result = evaluate(
                "java-finally-exit",
                &snapshot("Orders.java", source.as_bytes(), &[row]),
            );
            assert!(result.verdict.is_some() && result.diagnostics.is_empty());
        }
    }
    check("java-finally-exit","Orders.java",
        "class Outer { static Exception issue(){return new Exception();}
        class Inner {void f() {try {} finally { try {throw issue();} catch (Exception e) { log(); } } }} }",1);
}

#[test]
fn finally_respects_local_and_imported_catch_types() {
    for (declarations, body, count) in [
        (
            "class Exception extends Throwable {}",
            "try {throw new java.lang.RuntimeException();} catch (Exception e) {}",
            1,
        ),
        (
            "import example.Throwable;",
            "try {throw unknown();} catch (Throwable e) {}",
            1,
        ),
        (
            "import example.Problem;",
            "try {throw new Problem();} catch (example.Problem e) {}",
            0,
        ),
        (
            "class Something extends Error {}",
            "try {throw new Something();} catch (Exception e) {}",
            1,
        ),
        (
            "import java.io.IOException; class A extends IOException {} class B extends A {}",
            "try {throw new B();} catch (java.io.IOException e) {}",
            0,
        ),
        (
            "class Inner extends java.lang.RuntimeException {}",
            "try {throw new Inner();} catch (RuntimeException e) {}",
            0,
        ),
    ] {
        let source =
            format!("{declarations} class Main {{void run() {{try {{}} finally {{{body}}}}}}}");
        check("java-finally-exit", "Main.java", &source, count);
    }
}

#[test]
fn explicit_generic_bounds_follow_the_local_java_type_hierarchy() {
    for (parameters, ty, hits) in [
        ("E extends java.io.IOException", "E", 0),
        ("E extends LocalError", "E", 0),
        ("T extends java.io.IOException, E extends T", "E", 0),
        ("E extends Throwable", "E", 1),
        ("E extends Error", "E", 1),
        ("E extends E", "E", 1),
    ] {
        let source = format!(
            "class LocalError extends java.io.IOException {{}} class Main<{parameters}> {{void run({ty} error) throws Throwable {{try {{}} finally {{try {{throw error;}} catch (Exception caught) {{log(caught);}}}}}}}}"
        );
        check("java-finally-exit", "Main.java", &source, hits);
    }
    for (source, hits) in [
        (
            "class Main { <T extends Thread> void stop(T target){target.stop();} }",
            1,
        ),
        (
            "class Main<T extends Thread & Runnable> {T worker; void f(){worker.stop();}}",
            1,
        ),
        (
            "class Main<T extends Thread> { <T> void f(T worker){worker.stop();} }",
            0,
        ),
        (
            "class Main<T> { <T extends Thread> void f(T worker){worker.stop();} }",
            1,
        ),
        (
            "class Main<Thread extends Worker> {void f(Thread local){local.stop();}}",
            0,
        ),
        (
            "class Main { void f(){ new Thread(){void quit(){this.stop();}}; } }",
            1,
        ),
    ] {
        check("java-thread-stop", "Main.java", source, hits);
    }
}
