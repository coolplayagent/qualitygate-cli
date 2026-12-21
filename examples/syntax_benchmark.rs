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

/// Each file has one expected hit per selected rule. Time the complete
/// diagnostic path and compare ordered fingerprints outside the timed region.
fn review(catalog: &Catalog, input: &Snapshot, ids: &[&str], share: bool) -> Vec<String> {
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
        assert_eq!(result.diagnostics.len(), input.files.len(), "{id}");
        for (row, file) in result.diagnostics.into_iter().zip(input.files.keys()) {
            assert_eq!(row.file.as_ref(), Some(file));
            rows.push(row.fingerprint);
        }
    }
    rows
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
}
