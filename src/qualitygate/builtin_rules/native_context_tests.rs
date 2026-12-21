use super::*;
use crate::{
    builtin_rules::dispatch,
    domain::{CheckResult, Severity, Verdict},
    rule_engine::evaluation_facts::RuleFacts,
    snapshot::{File, Identity, compare_files},
};
use serde_json::json;
use std::collections::BTreeMap;

const BUFFER: &str = "c-buffer-missing-terminator";
const TYPE: &str = "c-format-type-mismatch";
const COUNT: &str = "c-format-argument-count";
const ALLOC: &str = "c-unchecked-allocation";
const LAYOUT: &str = "c-shared-struct-layout";
const ATOMIC: &str = "c-atomic-read-then-write";
const PARTIAL: &str = "c-partial-initialization";
const PROTOCOL: &str = "c-protocol-case-sensitive";
const LENGTH: &str = "c-unsigned-subtraction";
const TESTS: &str = "cpp-shared-test-state";
const NEGATIVE: &str = "c-tristate-negative-only";
const MACRO: &str = "c-macro-loop-variable";
const ORDER: &str = "c-inconsistent-byte-order";
const TIMER: &str = "c-timer-missing-data";

fn snapshot(path: &str, base: Option<&str>, current: &str) -> Snapshot {
    let file = |source: &str| {
        (
            path.to_owned(),
            File {
                bytes: source.as_bytes().to_vec(),
                executable: false,
            },
        )
    };
    let files = BTreeMap::from([file(current)]);
    let base_files = base.into_iter().map(file).collect();
    Snapshot {
        root: ".".into(),
        scope_evidence: Default::default(),
        identity: Identity {
            verification_digest: None,
            merge_request: None,
            mode: "worktree".into(),
            base: "base".into(),
            head: "head".into(),
            content_digest: "digest".into(),
        },
        changes: compare_files(&base_files, &files),
        files,
        base_files,
        path_filter: None,
        commits: vec![],
    }
}

fn setting(id: &str) -> RuleSetting {
    let mut s = RuleSetting {
        severity: Severity::Warning,
        required: false,
        ..Default::default()
    };
    let languages = if id == TESTS {
        json!(["cpp"])
    } else {
        json!(["c", "cpp"])
    };
    s.parameters.insert("languages".into(), languages);
    if id == LAYOUT {
        s.parameters
            .insert("shared_structs".into(), json!(["Shared"]));
    }
    if id == PROTOCOL {
        s.parameters
            .insert("protocol_fields".into(), json!(["value"]));
    }
    s
}

fn run(id: &str, s: &RuleSetting, input: &Snapshot, cache: Option<&syntax::Cache>) -> CheckResult {
    dispatch::evaluate_with_context(
        id,
        "language-syntax",
        s,
        input,
        &RuleFacts {
            syntax: cache,
            ..Default::default()
        },
    )
}

#[track_caller]
fn check(id: &str, path: &str, old: Option<&str>, source: &str, count: usize) -> CheckResult {
    let input = snapshot(path, old, source);
    let result = run(id, &setting(id), &input, None);
    let verdict = if count > 0 {
        Verdict::Fail
    } else {
        Verdict::Pass
    };
    assert_eq!(
        result.verdict,
        Some(verdict),
        "{id}, {path}: {source}\n{:?}",
        result.execution
    );
    assert_eq!(result.diagnostics.len(), count, "{id}, {path}: {source}");
    assert_eq!(result.matched_entities, count);
    for diagnostic in &result.diagnostics {
        assert_eq!(diagnostic.file.as_deref(), Some(path));
        assert_eq!(diagnostic.evidence["analysis"], "syntax");
        assert!(diagnostic.range.is_some());
    }
    result
}

#[track_caller]
fn statements(id: &str, cases: &[(&str, usize)]) {
    for (code, n) in cases {
        let src = format!("void f() {{\n{code}\n}}\n");
        for path in ["f.c", "f.cpp"] {
            check(id, path, None, &src, *n);
        }
    }
}

#[test]
fn string_consumers_need_a_terminator_unless_precision_bounds_the_read() {
    statements(
        BUFFER,
        &[
            ("memcpy(buf, src, len); use_as_str(buf);", 1),
            (r#"memmove(buf, src, len); puts(buf);"#, 1),
            ("strncpy(buf, src, cap); if(n) use(strlen(buf));", 1),
            ("recv(s, p, n, 0); fputs(p, out);", 1),
            ("fread(p, 1, n, file); strcpy(copy, p);", 1),
            ("read(fd, buf, n); if(!strcmp(buf, other)) work();", 1),
            (r#"char key[3]="req"; printf("%s", key);"#, 1),
            (r#"char b[]={'a','b'}; fprintf(out, "%s", b);"#, 1),
            (r#"char b[4]="abc"; printf("%s", b);"#, 0),
            (r#"char b[3]={'a','b','\0'}; printf("%s", b);"#, 0),
            (r#"memcpy(b, src, n); b[n]='\0'; puts(b);"#, 0),
            (r#"memcpy(b, src, n); b[n]=0; printf("%s", b);"#, 0),
            ("memcpy(b,s,n); memset(b,0,n); strlen(b);", 0),
            (r#"memcpy(b,s,n); *(b+n)='\0'; puts(b);"#, 0),
            (r#"memcpy(b,s,n); *(c+n)='\0'; puts(b);"#, 1),
            (r#"memcpy(b,s,n); memset(&b[n],'\0',1); puts(b);"#, 0),
            ("memcpy(b,s,n); memset(b+n,0,1); puts(b);", 0),
            ("memcpy(b,s,n); memset(b,0,0); puts(b);", 1),
            (r#"char b[]={'a','\000'}; printf("%s", b);"#, 0),
            ("memcpy(b,s,n); bzero(b,n); strlen(b);", 0),
            ("memcpy(b,s,n); strcpy(b,s); puts(b);", 0),
            (r#"memcpy(b,s,n); printf("%.*s", n, b);"#, 0),
            (r#"read(fd,b,n); printf("%3$*1$.*2$s", w, n, b);"#, 0),
            (r#"memcpy(b,s,n); printf("%.3s", b);"#, 0),
            (r#"memcpy(b,s,n); memcmp(b, s, n);"#, 0),
            ("read(fd,b,n); b=other; puts(b);", 0),
            ("memcpy(buf,src,n); use_as_str(other);", 0),
        ],
    );
    check(
        BUFFER,
        "a.cc",
        None,
        "void f(){std::memcpy(b,s,n); std::printf(\"%s\",b);}",
        1,
    );
}

#[test]
fn format_arity_includes_width_precision_positions_and_project_log_directives() {
    statements(
        COUNT,
        &[
            (r#"log("a:%V b:%V");"#, 1),
            (r#"log("a:%V b:%V", &first, &second);"#, 0),
            (r#"ngx_log_error(level,log,err,"msg %V %V",a);"#, 1),
            (r#"printf("%%:%d", n);"#, 0),
            (r#"printf("%%", n);"#, 1),
            (r#"printf("%*.*s",width,buf);"#, 1),
            (r#"printf("%*.*s",width,prec,buf);"#, 0),
            (r#"fprintf(f,"%2$s %1$d %2$s",n,txt);"#, 0),
            (r#"fprintf(f,"%2$s",txt);"#, 1),
            (r#"snprintf(dst,n,"%s " "%d",txt);"#, 1),
            (r#"dprintf(fd,"msg: %m");"#, 0),
            (r#"printf("%0$d",1);"#, 0),
            (r#"printf("%s %1$d",1);"#, 0),
            (r#"printf("%unknown %Q");"#, 0),
            (r#"printf("a\0%s");"#, 0),
            (r#"printf("\x25d");"#, 0),
            (r#"printf(fmt,1,2); fprintf(f);"#, 0),
            (r#"other("a:%V b:%V");"#, 0),
        ],
    );
    check(
        COUNT,
        "a.cc",
        None,
        r#"template <class... T> void f(T... args){ printf("%d %d",args...); }"#,
        0,
    );
}

#[test]
fn format_checks_only_types_supported_by_local_evidence() {
    statements(
        TYPE,
        &[
            (r#"printf("%d", (unsigned long long)n);"#, 1),
            (r#"printf("%llu", (unsigned long long)n);"#, 0),
            (r#"printf("%llu %u %lld %ld", 2ULL, 1U, 5LL, 10L);"#, 0),
            (r#"printf("%ld", 1);"#, 1),
            (r#"printf("%s",42);"#, 1),
            (r#"printf("%d","text");"#, 1),
            (r#"char *str; printf("%s",str);"#, 0),
            (r#"int *p; printf("%d", p);"#, 1),
            (r#"unsigned long long n = 2; printf("%d",n);"#, 1),
            (r#"unsigned int n=1; printf("%u",n);"#, 0),
            (r#"int data; printf("%p",&data);"#, 0),
            (r#"printf("%zu",sizeof(char));"#, 0),
            (r#"printf("%.2f %Le %Lf %c", 0.6, 1e2L, 0.1L, 'a');"#, 0),
            (r#"printf("%f", 42);"#, 1),
            (r#"printf("%.*s",1.0,"ok");"#, 1),
            (r#"printf("%#08x %hhu %hd", 0xffU, 1, 3);"#, 0),
            (r#"long double n; printf("%f",n);"#, 1),
            (r#"printf("%s%d", 42, "wrong");"#, 1),
            (r#"printf("%u",unknown());"#, 0),
            (
                r#"int n; { unsigned long long n; printf("%llu",n); } printf("%d",n);"#,
                0,
            ),
        ],
    );
    check(
        TYPE,
        "a.cc",
        None,
        r#"void f(double n) { std::printf("%d", n); std::printf("%f", n); }"#,
        1,
    );
    check(
        TYPE,
        "a.cc",
        None,
        r#"void f(){printf("%s",static_cast<long>(x));}"#,
        1,
    );
    check(
        TYPE,
        "a.cc",
        None,
        r#"void f(){custom::printf("%s",2);}"#,
        0,
    );
}

#[test]
fn non_null_guards_expire_at_control_and_assignment_boundaries() {
    statements(
        ALLOC,
        &[
            ("p = alloc(n); p->field = 1; use(p->field);", 1),
            ("int *p = (int*)malloc(n); *p = 1;", 1),
            ("p=calloc(n,size); p[0]=1;", 1),
            ("p=alloc(n); if (p) p->a=1; p->b=1;", 1),
            ("p=alloc(n); if (other) return; use(*p);", 1),
            ("p=alloc(n); if(!p) log(); p->field=1;", 1),
            ("if(p) { p=realloc(p,n); *p=1; }", 1),
            ("p=alloc(n); if (p==NULL) return; p=malloc(n); p->x=1;", 1),
            ("p=malloc(n); if(p!=NULL){p->x=1;}", 0),
            ("p=malloc(n); if(NULL==p) { log(); return; } p->x=1;", 0),
            ("p=alloc(n); if(!p) exit(1); else use(*p);", 0),
            ("p=alloc(n); if (p && p->valid) use(*p);", 0),
            ("p=alloc(n); if (!p || !p->valid) return; use(p->key);", 0),
            ("p=alloc(n); use(p ? p->x : 0);", 0),
            ("p=alloc(n); p=other; p->x=1;", 0),
            ("p=alloc(n); { struct Item *p; p->x=1; }", 0),
            ("p=other(n); *p=42;", 0),
        ],
    );
    check(
        ALLOC,
        "a.cc",
        None,
        "void f(){p=alloc(n); if (p == nullptr) throw Error(); p->x=1;}",
        0,
    );
    check(
        ALLOC,
        "a.c",
        None,
        "void f(){p=alloc(n);}\nvoid g(){p->x=1;}",
        0,
    );
}

#[test]
fn shared_record_tokens_preserve_prefixes_and_bit_fields() {
    let base = "struct Shared { int a; unsigned bits:4; };";
    for (src, count) in [
        ("struct Shared { int a; long b; unsigned bits:4; };", 1),
        (
            "struct Shared { int a; unsigned flags:2; unsigned bits:2; };",
            1,
        ),
        ("struct Shared { long a; unsigned bits:4; };", 1),
        ("struct Shared { unsigned bits:4; };", 1),
        ("struct Shared { int a; };", 1),
        ("struct Shared { int a; unsigned bits:4; int b; };", 0),
        (
            "struct Shared { int a; /* padding */ unsigned bits : 4; };",
            0,
        ),
        (
            "struct Shared { int a; unsigned bits:4; }; struct Other { int x; };",
            0,
        ),
        ("struct Private { int a; unsigned bits:4; };", 1),
    ] {
        for path in ["types.c", "types.h"] {
            let r = check(LAYOUT, path, Some(base), src, count);
            if let Some(d) = r.diagnostics.first() {
                assert_eq!(d.evidence["baseline_path"], path);
                assert_eq!(d.evidence["related_line"], 1);
            }
        }
    }
    check(LAYOUT, "a.h", None, base, 0);
    check(
        LAYOUT,
        "a.h",
        Some("struct Private { int a; };"),
        "struct Private { float a; };",
        0,
    );
    check(
        LAYOUT,
        "a.c",
        Some("typedef struct {int a; int b;} Shared;"),
        "typedef struct {int a; int c; int b;} Shared;",
        1,
    );
    check(
        LAYOUT,
        "a.c",
        Some("struct Shared {int a,b;};"),
        "struct Shared {int a,b,c;};",
        0,
    );
    check(
        LAYOUT,
        "a.hpp",
        Some("class Shared {public: int x;};"),
        "class Shared {public: int y;};",
        1,
    );
    let r = check(
        LAYOUT,
        "a.h",
        Some("struct Shared {\n int a;\n int b;\n};\n"),
        "struct Shared {\n int b;\n};\n",
        1,
    );
    assert_eq!(r.diagnostics[0].evidence["symbol"], "Shared");
    assert_eq!(r.diagnostics[0].evidence["related_line"], 2);
}

#[test]
fn separate_atomic_operations_match_by_object_and_reset_on_cas() {
    statements(
        ATOMIC,
        &[
            ("old=atomic_read(v); if(ok) atomic_add(v,n);", 1),
            ("atomic_read(&v); atomic_add(n,&v);", 1),
            (
                "a=atomic_load_explicit(&v,mo); atomic_store_explicit(&v,a+1,mo);",
                1,
            ),
            (
                "old=atomic_read(v); while(!atomic_cmpxchg(v,old,n)) retry(); atomic_set(v,n);",
                0,
            ),
            (
                "atomic_load(&v); atomic_compare_exchange_strong(&v,&old,n); atomic_store(&v,k);",
                0,
            ),
            (
                "atomic_read(v); ngx_atomic_cmp_set(v,old,n); atomic_inc(v);",
                0,
            ),
            ("atomic_read(v); atomic_add(other,n);", 0),
            ("atomic_fetch_add(&v,n);", 0),
        ],
    );
    check(
        ATOMIC,
        "a.cc",
        None,
        "void f(){ auto old = v.load(); v.fetch_add(n); }",
        1,
    );
    check(
        ATOMIC,
        "a.cc",
        None,
        "void f(){ auto old=v.load(); while(!v.compare_exchange_weak(old,n)){} v.store(n); }",
        0,
    );
}

#[test]
fn partial_writes_use_declared_fields_or_the_single_slot_heuristic() {
    statements(
        PARTIAL,
        &[
            ("p=array_push(a); p->id=1;", 1),
            ("p=ngx_array_push(a); p->id=1; p->id=2; p=next;", 1),
            ("p=array_push(a); p->id=1; p->other=1;", 0),
            ("p=array_push(a); *p=initial; p->id=1;", 0),
            ("p=calloc(1,n); p->id=1;", 0),
            ("p=pcalloc(1,n); p->id=1;", 0),
            ("p=malloc(n); p->id=1;", 0),
            ("struct A{int id;}; struct A *p=array_push(a); p->id=1;", 0),
            ("struct A{int id, x;}; struct A *p=malloc(n); p->id=1;", 1),
            (
                "struct A{int id,x,y;}; struct A *p=array_push(a); p->x=0; p->y=1;",
                1,
            ),
            (
                "struct A{int id,x;}; struct A *p=array_push(a); p->x=0; p->id=1;",
                0,
            ),
            (
                "typedef struct {int id; int x;} A; A *p=alloc(n); p->id=1;",
                1,
            ),
            ("struct A{int id,x;}; struct A *p=calloc(1,n); p->id=1;", 0),
            (
                "struct A{int id,x;}; struct A *p=alloc(n); memset(p,0,n); p->x=1;",
                0,
            ),
        ],
    );
}

#[test]
fn protocol_fields_are_reselected_when_reusing_the_same_context() {
    statements(
        PROTOCOL,
        &[
            (r#"if(strcmp(hdr->value,"100-continue")==0) send();"#, 1),
            (r#"strncmp("Transfer-Encoding", hdr.value, n);"#, 1),
            (r#"strcmp("X","Y");"#, 0),
            (r#"strcasecmp(h->value,"GET");"#, 0),
            (r#"strcmp(h->value,other->value);"#, 0),
            (r#"strcmp(h->name,"POST");"#, 0),
        ],
    );
    let cache = syntax::Cache::default();
    let mut s = setting(PROTOCOL);
    let mut input = snapshot(
        "proto.cc",
        None,
        "void f(){\n strcmp(h->value,\"x\");\n std::strcmp(h->name,\"y\");\n}\n",
    );
    for name in ["value", "name", "extra", "value"] {
        s.parameters.insert("protocol_fields".into(), json!([name]));
        let r = run(PROTOCOL, &s, &input, Some(&cache));
        assert_eq!(r.diagnostics.len(), usize::from(name != "extra"));
        if let Some(d) = r.diagnostics.first() {
            assert_eq!(d.evidence["symbol"], name);
        }
    }
    input.changes.get_mut("proto.cc").unwrap().added_lines = [3].into();
    assert_eq!(
        run(PROTOCOL, &s, &input, Some(&cache)).verdict,
        Some(Verdict::Pass)
    );
    input.files.get_mut("proto.cc").unwrap().bytes =
        b"void f(){\n\nstrcmp(h->value,\"x\");\n}".to_vec();
    assert_eq!(
        run(PROTOCOL, &s, &input, Some(&cache)).verdict,
        Some(Verdict::Fail)
    );
    s.parameters.insert("paths".into(), json!(["other/**"]));
    assert_eq!(
        run(PROTOCOL, &s, &input, Some(&cache)).verdict,
        Some(Verdict::Pass)
    );
}

#[test]
fn length_guards_apply_only_in_reachable_branches() {
    statements(
        LENGTH,
        &[
            ("search(p + pre->len, raw->len - pre->len);", 1),
            ("size_t n=read_size(); use(n - offset);", 1),
            ("unsigned count = n; use(count-1);", 1),
            ("int len=read_size(); use(len-1);", 0),
            ("int *p; use(p-1);", 0),
            ("size_t n=read_size(); use(n-0); use(n-n);", 0),
            ("if (raw->len>=pre->len) use(raw->len-pre->len);", 0),
            ("if (pre->len>raw->len) return; use(raw->len-pre->len);", 0),
            ("if (len>=pre->len && ok) use(len-pre->len);", 0),
            ("if (len>=pre->len || ok) use(len-pre->len);", 1),
            ("if (len<pre->len) log(); use(len-pre->len);", 1),
            (
                "if (len>=pre->len) { use(len-pre->len); } use(len-pre->len);",
                1,
            ),
            ("if (len) use(len-1);", 0),
            ("for (unsigned i=count; i>0; --i) use(i-1);", 0),
            ("use((int)stack.size - 2);", 0),
            ("while(1U<=len) use(len - 1U);", 0),
        ],
    );
    for (body, n) in [
        ("use(v.size()-1);", 1),
        ("if (!v.empty()) use(v.size()-1);", 0),
        ("if(v.empty()) return; use(v.size()-1);", 0),
        ("if(v.size()>=1) use(v.size()-1);", 0),
        ("if(v.length()) use(v.length()-1);", 0),
        ("if(!w.empty()) use(v.size()-1);", 1),
        ("use(v.empty()?0:v.size()-1);", 0),
        ("if(v.size()!=0 && v[v.size()-1]) run();", 0),
    ] {
        check(LENGTH, "a.cc", None, &format!("void f(){{ {body} }}"), n);
    }
}

#[path = "native_state_tests.rs"]
mod state;

#[test]
fn negative_only_checks_follow_the_same_result_until_reassignment() {
    statements(
        NEGATIVE,
        &[
            ("if (regex_exec(a,b)<0) return;", 1),
            ("if (0>ngx_regex_exec(a,b)) return;", 1),
            (
                "rc=regex_exec(a,b); if(rc<0) return; rc=other(); if(rc==0) return;",
                1,
            ),
            (
                "rc=regex_exec(a,b); if(rc<0) return; if(rc==0) skip(); else work();",
                0,
            ),
            (
                "rc=regex_exec(a,b); if(rc>0) work(); else if(rc<0) fail(); else skip();",
                0,
            ),
            ("if(regex_exec(a,b)<=0) return;", 0),
            ("if(custom(a,b)<0) return;", 0),
        ],
    );
}

#[test]
fn macro_replacement_counters_respect_parameter_and_declaration_scope() {
    for path in ["m.c", "m.hpp"] {
        for (code, n) in [
            ("#define RUN(n) for(i=0;i<(n);++i) load(i)\n", 1),
            ("#define RUN(n) for(int i=0;i<(n);++i) load(i)\n", 0),
            ("#define RUN(i,n) for(i=0;i<(n);++i) load(i)\n", 0),
            (
                "#define INC() i+=1\nvoid f(){for(int i=0;i<n;++i) INC();}\n",
                1,
            ),
            (
                "#define INC() i++\nvoid f(){for(int j=0;j<n;++j) INC();}\n",
                0,
            ),
            (
                "#define INC() i++\n#define INC() use(i)\nvoid f(){for(int i=0;i<n;++i) INC();}\n",
                0,
            ),
            (
                "#define APPLY(i) ((i)++)\nvoid f(){for(int i=0;i<n;++i) APPLY(i);}\n",
                0,
            ),
            (
                "#define INC() do { int i=1; i++; } while(0)\nvoid f(){for(int i=0;i<n;++i) INC();}\n",
                0,
            ),
            (
                "#define LOG() puts(\"i++\")\nvoid f(){for(int i=0;i<n;++i) LOG();}\n",
                0,
            ),
            ("#define ENABLED\n#define PART i +=\n#define FLAG 1\n", 0),
        ] {
            check(MACRO, path, None, code, n);
        }
    }
}

#[test]
fn byte_order_groups_receivers_but_excludes_assignments_and_sizeof() {
    statements(
        ORDER,
        &[
            ("ctx->len=FROM_BE(h->len); use(h->len);", 1),
            ("use(h->len); ctx->len=ntohl((h->len));", 1),
            ("n=be16toh(h->len); use(be16toh(h->len));", 0),
            ("use(h->len); copy(h->len);", 0),
            ("use(h->len); copy(ntohl(other->len));", 0),
            ("use(h->len); h->len=1; copy(ntohl(h->len));", 0),
            ("use(sizeof(h->len)); copy(ntohs(h->len));", 0),
            ("ctx->len=ntohl(h->len); use(ctx->len);", 0),
        ],
    );
}

#[test]
fn timer_contract_is_per_event_and_ends_at_reassignment() {
    statements(
        TIMER,
        &[
            ("ev.handler=h; add_timer(ev);", 1),
            ("ev->handler=h; ngx_add_timer(ev,timeout);", 1),
            ("ev.handler=h; other.data=x; register_timer(&ev);", 1),
            ("ev.handler=h; add_timer(ev); ev.data=x;", 1),
            ("ev.handler=h; ev.data=x; add_timer(ev);", 0),
            ("ev.data=x; ev.handler=h; add_timer(&ev);", 0),
            ("ev.handler=h; ev=other; add_timer(ev);", 0),
            ("ev.handler=h; add_timer(other);", 0),
            ("add_timer(ev);", 0),
        ],
    );
}

#[test]
fn nonreturning_calls_discarded_objects_and_unevaluated_code_preserve_guard_evidence() {
    statements(
        ALLOC,
        &[
            ("p = malloc(n); if(!p) { log(); exit(1); } p->x=1;", 0),
            ("p = malloc(n); if(unlikely(!p)) abort(); p->x=1;", 0),
            ("p = malloc(n); if(p) work(); else return; p->x=1;", 0),
            ("p = malloc(n); if(!p) return; else work(); p->x=1;", 0),
            ("if (!(p=malloc(n))) return; p->x=1;", 0),
            ("if ((p=malloc(n))==NULL) return; p->x=1;", 0),
            ("p = malloc(n); use(sizeof(*p)); if(p) work(*p);", 0),
            ("p = malloc(n); use(sizeof(*p)); work(*p);", 1),
            ("p = malloc(n); if(!p) error(1); p->x=1;", 1),
        ],
    );
    statements(
        PARTIAL,
        &[
            (
                "struct Action {int x; int y;}; struct Action *p=malloc(n); p->x=1; free(p); p=other;",
                0,
            ),
            ("p=array_push(a); p->x=1; publish(p); free(p);", 1),
        ],
    );
    statements(
        BUFFER,
        &[
            ("memcpy(b,s,n); strcat(b,tail);", 1),
            ("strncpy_s(b,size,s,n); puts(b);", 0),
        ],
    );
}

#[test]
fn distinguish_option_values_header_arrays_and_literal_test_resets() {
    statements(
        PROTOCOL,
        &[
            (r#"if(!strcmp(argv[i].value, "x86")) enable();"#, 0),
            (
                r#"if(!strcmp(headers[i].value, "100-continue")) send();"#,
                1,
            ),
        ],
    );
    check(
        PROTOCOL,
        "a.cpp",
        None,
        r#"void f(){ std::strcmp(request.value.c_str(),"close"); }"#,
        1,
    );
    for source in [
        r#"int g; TEST(A,X){g=1;} TEST(A,Y){g=0 /* g */; check(g);}"#,
        r#"int g; TEST(A,X){g=1;} TEST(A,Y){g=initial_g; check(g);}"#,
        r#"string name; TEST(A,X){name="before";} TEST(A,Y){name="name";use(name);}"#,
    ] {
        check(TESTS, "cases.cc", None, source, 0);
    }
}

#[test]
fn signed_conversions_and_size_suffixes_respect_visible_types() {
    for ty in [
        "long",
        "long long",
        "signed",
        "ssize_t",
        "ptrdiff_t",
        "int32_t",
        "int64_t",
    ] {
        statements(LENGTH, &[(&format!("use(({ty})len - 1);"), 0)]);
    }
    statements(
        LENGTH,
        &[
            (
                "use(raw_len - off); use(body_size - 1); use(a_length - n);",
                3,
            ),
            ("use(total - 1); use(offset()-1);", 0),
            ("int raw_len; use(raw_len - off);", 0),
            ("if (len) {} use(len - 1);", 1),
            ("if (!(ok && len)) return; use(len - 1);", 0),
            ("for (;;) { if (len) use(len-1); }", 0),
            ("if (likely(len)) use(len-1);", 0),
            ("if (__builtin_expect(len, 1)) use(len-1);", 0),
        ],
    );
}

#[test]
fn bounds_expire_after_writes_and_only_recover_with_a_new_guard() {
    statements(
        LENGTH,
        &[
            ("if (len >= off) {len = 0; use(len - off);}", 1),
            ("if (len >= off) {++off; use(len - off);}", 1),
            ("if (len >= off) {other = 0; use(len - off);}", 0),
            ("if (len >= off) {len = len - off; use(len - off);}", 1),
            ("if (len) {len = 0; len = len - 1;}", 1),
            ("if (len) {--len; use(len - 1);}", 1),
            ("if (len) {len -= n; if (len) use(len - 1);}", 0),
            ("if (len) {unsigned len = 0; use(len - 1);} ", 1),
            ("if (h->len) {h->len = 0; use(h->len - 1);}", 1),
            ("if (len) {len = ((len = 0),len - 1);}", 1),
            ("for (unsigned i=count;i>0;i-=1) use(i-1);", 0),
        ],
    );
    for (action, n) in [
        ("v.clear();", 1),
        ("v.pop_back();", 1),
        ("v = other;", 1),
        ("other.clear();", 0),
        ("v.clear(); if (v.empty()) return;", 0),
    ] {
        let src = format!("void f() {{ if(v.empty()) return; {action} use(v.size() - 1); }}");
        check(LENGTH, "a.cc", None, &src, n);
    }
    let repeated = "if (len) use(len-1); use(len-1);\n".repeat(480);
    check(
        LENGTH,
        "guards.c",
        None,
        &format!("void f() {{\n{repeated}}}\n"),
        480,
    );
}

#[path = "native_evidence_tests.rs"]
mod evidence;
