//! Run with cargo run --release --example syntax_benchmark.
//! Use --common-only when compiling this driver against the pre-121 library.
use qualitygate::{
    adapters::{facts::RuleFacts, rules, syntax},
    config::{Config, RULESETS, catalog::Catalog},
    domain::Verdict,
    snapshot::{File, Identity, Snapshot, compare_files, digest},
};
use std::{collections::BTreeMap, fmt::Write, hint::black_box, time::Instant};

#[path = "benchmark_support/shell_fixture.rs"]
mod shell_fixture;

const NATIVE: &[&str] = &[
    "c-buffer-missing-terminator",
    "c-format-type-mismatch",
    "c-format-argument-count",
    "c-unchecked-allocation",
    "c-atomic-read-then-write",
    "c-partial-initialization",
    "c-protocol-case-sensitive",
    "c-unsigned-subtraction",
    "c-tristate-negative-only",
    "c-inconsistent-byte-order",
    "c-timer-missing-data",
];

const GO_RULES: &[&str] = &[
    "go-dot-import",
    "go-import-alias",
    "go-relative-import-path",
    "go-unchecked-type-assertion",
    "go-switch-missing-default",
];

fn measure<T: Eq>(name: &str, reference: &T, mut work: impl FnMut() -> T) {
    for _ in 0..3 {
        assert!(work() == *reference, "warmup changed {name}");
    }
    let mut samples = [0; 31];
    for duration in &mut samples {
        let started = Instant::now();
        let result = black_box(work());
        *duration = started.elapsed().as_micros();
        assert!(result == *reference, "sample changed {name}");
    }
    samples.sort_unstable();
    println!("{name} median={}us p95={}us", samples[15], samples[29]);
}

fn snapshot(count: usize, extension: &str, source: &str) -> Snapshot {
    let files = (0..count)
        .map(|i| {
            (
                format!("src/fixture{i:03}.{extension}"),
                File {
                    bytes: source.as_bytes().to_vec(),
                    executable: false,
                },
            )
        })
        .collect();
    let base_files = BTreeMap::new();
    Snapshot {
        root: ".".into(),
        scope_evidence: Default::default(),
        identity: Identity {
            verification_digest: None,
            merge_request: None,
            mode: "fixture".into(),
            base: "base".into(),
            head: "head".into(),
            content_digest: "fixture".into(),
        },
        changes: compare_files(&base_files, &files),
        files,
        base_files,
        path_filter: None,
        commits: Vec::new(),
    }
}

/// Existing dense workloads require one hit per rule in every file.
fn review(catalog: &Catalog, input: &Snapshot, ids: &[&str], share: bool) -> Vec<String> {
    review_every(catalog, input, ids, share, 1)
}

/// Require exactly one finding per rule in every Nth file, starting with
/// the first. Check the exact path order as well as the number of findings.
fn review_every(
    catalog: &Catalog,
    input: &Snapshot,
    ids: &[&str],
    share: bool,
    stride: usize,
) -> Vec<String> {
    let cache = syntax::Cache::default();
    let facts = RuleFacts {
        syntax: share.then_some(&cache),
        ..Default::default()
    };
    let mut rows = Vec::with_capacity(ids.len() * input.files.len());
    for &id in ids {
        let rule = catalog.entries[id].builtin.as_ref().unwrap();
        let result = rules::evaluate_with_guidance(
            id,
            &rule.implementation,
            &rule.defaults,
            input,
            &facts,
            rule.diagnostic.as_ref(),
        );
        assert_eq!(
            result.verdict,
            Some(Verdict::Fail),
            "{id} {:?}",
            result.execution
        );
        let expected = input.files.keys().step_by(stride);
        assert_eq!(result.diagnostics.len(), expected.len(), "{id}");
        for (row, file) in result.diagnostics.into_iter().zip(expected) {
            assert_eq!(row.file.as_ref(), Some(file));
            rows.push(row.fingerprint);
        }
    }
    rows
}

fn sparse_go() -> Snapshot {
    let mut functions = String::new();
    for n in 0..48 {
        writeln!(functions, "func f{n}(n int) int {{ return n + {n} }}").unwrap();
    }
    let mut files = snapshot(64, "go", &format!("package sample\n{functions}"));
    let sites = r#"package sample
import . "fmt"
import alias "strings"
import "../other"
func review(v any) {
    s := v.(string)
    switch s { case "": Println(alias.TrimSpace(other.Value)) }
}
"#;
    for file in files.files.values_mut().step_by(8) {
        file.bytes = format!("{sites}{functions}").into_bytes();
    }
    files.changes = compare_files(&files.base_files, &files.files);
    files
}

#[test]
fn sparse_go_reuse_preserves_every_finding_and_its_order() {
    let config = Config {
        rulesets: vec!["lang-go".into()],
        ..Default::default()
    };
    let catalog = Catalog::load(&config, []).unwrap();
    let files = sparse_go();
    let expected = review_every(&catalog, &files, GO_RULES, false, 8);
    assert_eq!(expected.len(), 40);
    assert_eq!(review_every(&catalog, &files, GO_RULES, true, 8), expected);
}

fn main() {
    let config = Config {
        rulesets: RULESETS.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    let catalog = Catalog::load(&config, []).unwrap();
    println!("rules={}", catalog.entries.len());
    measure("load-all", &catalog.entries.len(), || {
        black_box(Catalog::load(&config, []).unwrap()).entries.len()
    });
    let scripts = snapshot(shell_fixture::COUNT, "sh", &shell_fixture::source(true));
    let run = || review(&catalog, &scripts, &["shell-eval"], true);
    let expected = run();
    println!(
        "shell findings={} digest={}",
        expected.len(),
        digest(expected.join("\n").as_bytes())
    );
    measure("shell-eval/64", &expected, run);
    if std::env::args().nth(1).as_deref() == Some("--common-only") {
        return;
    }

    let mut native = String::new();
    for n in 0..20 {
        writeln!(
            native,
            r#"void clean{n}(unsigned len) {{
  if (len > 0) use(len - 1);
  printf("%u", len);
}}"#
        )
        .unwrap();
    }
    native.push_str(
        r#"void inspect(void) {
  memcpy(buf, src, n); puts(buf);
  printf("%d", (unsigned long long)n); log("a:%V b:%V");
  p = array_push(a); p->id = 1;
  old = atomic_read(v); if (ok) atomic_add(v, n);
  if (!strcmp(hdr->value, "Upgrade")) work();
  search(p, raw->len - pre->len);
  if (regex_exec(re,s) < 0) fail();
  ctx->len = FROM_BE(h->len); use(h->len);
  ev.handler=h; add_timer(ev);
}
"#,
    );
    let files = snapshot(24, "c", &native);
    let independent = || review(&catalog, &files, NATIVE, false);
    let shared = || review(&catalog, &files, NATIVE, true);
    let expected = independent();
    println!(
        "native findings={} digest={}",
        expected.len(),
        digest(expected.join("\n").as_bytes())
    );
    measure("native-independent/24x11", &expected, independent);
    measure("native-shared/24x11", &expected, shared);

    let go = sparse_go();
    let independent = || review_every(&catalog, &go, GO_RULES, false, 8);
    let shared = || review_every(&catalog, &go, GO_RULES, true, 8);
    let expected = independent();
    println!(
        "go findings={} digest={}",
        expected.len(),
        digest(expected.join("\n").as_bytes())
    );
    measure("go-independent/64x5", &expected, independent);
    measure("go-shared/64x5", &expected, shared);
}
