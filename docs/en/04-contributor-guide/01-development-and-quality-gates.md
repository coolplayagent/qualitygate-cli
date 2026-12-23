# Development and quality gates

[简体中文](../../zh/04-contributor-guide/01-development-and-quality-gates.md) · [Volume index](README.md)

Repository-owned implementation is Rust. Tests may invoke Git and a configured
fixture project's own tools at the documented CLI boundary. Use isolated
temporary Git repositories; never change the reference repository, user Git
configuration, or unrelated runtime state.

## Build from source

The checked-in `rust-toolchain.toml` selects the contributor toolchain. Install
its declared components, then build and inspect the local executable:

```bash
cargo build --locked
cargo run -- --version
```

This is a development build, distinct from the installed release/Skill runtime.

## Required checks

Run the stable local contract:

```bash
cargo fmt --all -- --check
cargo check --all-targets --all-features
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
cargo llvm-cov --lib --bins --all-features --fail-under-lines 97.01
cargo llvm-cov --all-targets --all-features --fail-under-lines 90
```

Unit and integration gates remain distinct. Pure domain logic is additionally
eligible for Miri; native unit tests are exercised separately under ASan. Live
producer tests that need external toolchains or networks never count as though
they ran in the stable local suite.

The repository's `integration` command check and CI's `rust-integration` job
select `cargo test --locked --test '*' --all-features`; CI also retains
`--no-fail-fast`. Cargo expands the quoted target glob, so newly added integration
targets enter the gate automatically. The unit gate keeps `--lib --bins`, and
benchmark, documentation and architecture gates continue reporting separately.
The repository quality test compares the policy's selectors with bounded, offline
`cargo metadata` output and rejects missing targets, unit selectors or test-name
filters. Ignored tests remain excluded from the default run and require separate
execution in their documented environments. Existing live producer CI jobs
continue to provide their tool-specific evidence.

PR checks queue the native suites, Linux integration, Miri, ASan and coverage
immediately. Shorter checks can wait for formatting to finish. Their
[`!cancelled()` condition](https://docs.github.com/en/actions/reference/workflows-and-actions/expressions#status-check-functions)
keeps them runnable after a formatting failure. Formatting still has to pass.

Windows and macOS run the same three groups in four parallel jobs per platform.
The largest group, integration targets starting with a through m, uses two
jobs. Cargo expands the quoted globs, including newly added targets.

| Group | Cargo selectors |
| --- | --- |
| Core | `--lib --bins --examples --benches` |
| Integration a–m | `--test '[a-d]*'`, `--test '[e-m]*'` |
| Other integration | `--test '[!a-m]*'` |

Each job runs `cargo test --locked --all-features` with its selectors and a
30-minute budget. The Windows a–d job also runs both native shell preflights.
All jobs must pass. When changing the split, compare each target's `-- --list`
and `-- --ignored --list` output with the local `--all-targets` run. Include empty
targets and check that every target occurs exactly once.
See [Cargo target selection](https://doc.rust-lang.org/cargo/commands/cargo-test.html#target-selection).

The [test profile](https://doc.rust-lang.org/cargo/reference/profiles.html)
omits debug information to reduce linking and repeated executable hashing.
Debug assertions and overflow checks stay enabled. Test builds optimize the
three YAML dependencies used for repeated rule validation (`saphyr-parser`,
`serde_norway` and `unsafe-libyaml-norway`) at level 2. The Tree-sitter runtime
also uses level 2 so instrumented tests exercise large syntax trees under the
same per-file deadline and visit limit as the CLI. The repository selfcheck
uses `--profile=test` as one argument so older CLIs can distinguish the
selfcheck from a Cargo test run. For full debugger information set
`CARGO_PROFILE_TEST_DEBUG=2`, as Miri and ASan do in CI. Local dev and release
profiles keep their existing settings.

For a release, version and formatting checks run first. Compilation, linting
and packaging share one job while all-target tests and coverage run on separate
runners. Each job checks for changes to tracked inputs. All must pass before
platform builds start. When adding a built-in rule, include its package and ID
in `required_rules` in the [release workflow](../../../.github/workflows/release.yml).
The Rust quality test checks this list against the catalog. Packaging uses the
same list to validate the YAML files, the CLI's discovered IDs and origins,
and the paths in a single listing of the compressed archive.
Use `workflow_dispatch` with a
`dry_run_tag` matching the manifest version to exercise the entire build and
archive validation without publishing.

The ESLint acceptance and ClawHub release steps use `actions/setup-node@v7`,
whose action runtime is Node 24, and select Node 24 for their tools. Both set
`package-manager-cache: false` to preserve v4's disabled workflow cache;
dependencies are installed by the temporary fixture or global CLI step.
See the [upstream migration notes](https://github.com/actions/setup-node/blob/v7/README.md).

Architecture, coverage and full-selfcheck evidence use `actions/upload-artifact@v6`,
matching the release workflow's Node 24 runtime. Missing evidence still fails
uploads, including uploads after a failed check. The static Pages workflow uses
`configure-pages@v6`, `upload-pages-artifact@v5` and `deploy-pages@v5`;
its upload keeps `path: site` and explicitly excludes hidden files. Validate
the site/package contracts locally and inspect the actual artifact and Pages
workflow results separately; local tests do not prove remote upload or deployment.

Every behavior change updates its relevant documentation and requirement-to-test
evidence. Cover pass, violation, incomplete execution, timeout, policy change,
and snapshot mismatch where applicable. Never weaken a failing check or its test
to claim completion.

Fixtures must establish their own platform preconditions. Create protected
external evidence under a canonical temporary root, and configure newline
conversion only in the isolated Git repository when testing exact committed
bytes. Never relax production symlink rejection to accommodate a temporary-path
alias. A denied Windows write is protection evidence; Unix content changes and
Windows attribute changes each need an independent invalidation assertion.
Exercise environment count/byte limits through the shared digest function when
the operating system rejects the oversized environment before a child can run;
retain a bounded real child test for inheritance and credential non-disclosure.

All authored source, tests, documentation, and workflow files must be at most
1,000 lines and 2 MiB; generated lockfiles are exempt where documented.
In a Git checkout, the `.ai/` inventory includes tracked files and visible new
files. A run's ignore rules can exclude untracked generated receipts. A
materialized source tree without Git metadata checks all files in that directory.
Markdown links, anchors, references, HTML links, and fenced blocks are parsed by
the Rust documentation gate. The bilingual book also enforces path parity,
language switches, complete indexes, and a clean `docs/` root.

Run the architecture test after owner or import changes. Run package and site
tests after Skill, release, version, or documentation-entry changes. Bazel is a
separate supported build surface; it does not replace the Cargo commands above.

The Bazel `adapters_unit_tests` target runs the large native and sparse-call
fixtures under the production two-second per-file deadline. Multiple Rust test
processes can each start a full set of workers on the same host. The
`exclusive-if-local` tag lets the adapter target run after other local targets.
Tests inside the binary still run in parallel. To check scheduling without
reusing test results, run `bazel test --lockfile_mode=error --nocache_test_results //...`.
Check that Bazel ran every test target and reported both syntax cases as passed
in the adapter test log.

## Reproduce guardrail measurements

Run `cargo run --locked --release --example guardrail_benchmark` in each
comparison tree using the same source for the example, pinned Rust toolchain,
CPU affinity and build flags. Build separately and alternate execution order.
Each workload warms up three times and reports the median and nearest-rank
p95 of 31 samples in microseconds. The assertions check counts, decisions,
nonempty repair previews and artifact sizes. Compare equivalent successful
work before interpreting latency changes.

- Two JUnit inputs contain 30,000 successful cases in one or 30,000 suites.
- `paired-20k` compares two inventories of 20,000 cases in opposite orders.
  Each of the 200 changed files has 100 cases, ten exposing a failure of
  the last permitted assertion type out of 256. This measures the pure
  file-level comparison, excluding XML decoding and the two executions.
- Two inventories contain 10,000 completed checks, with and without a separate
  required plan. The plan supplies requiredness independently of the results.
- For 2,000 diagnostics, measure the 32 KiB feedback projection separately
  from constructing the check and feedback envelopes. The feedback envelope
  timing includes cloning the already projected payload. These CPU measurements
  exclude persistence, final envelope rendering, Git, startup and tools.

For a complete CLI comparison, build the two trusted binaries separately
with `cargo build --release --locked --bin qualitygate`. Record the build
inputs, executable digests and host load. Run the same harness against both.
Use builds with the same package version for this comparison. The policy
rules digest includes the engine version, so a version bump alone changes
the evidence and causes the harness to reject the pair.

```bash
cargo run --release --locked --example guardrail_cli_benchmark -- \
  "$CONTROL_CLI" "$CANDIDATE_CLI"
```

The harness alternates the first binary in each pair, verifies the same Git
snapshot, policy, gate and test counts, and emits each sample in
microseconds as JSON Lines. Compare each workload separately. The first checks
5,000 passes in full JSON. The second includes 1,000 failures among 5,000 cases
and a 32 KiB feedback envelope. Timing covers process launch through bounded
output capture, including Git, the fixture producer and report writes. After
timing, each sample must match the CLI and producer digests, pre- and post-run
inputs, exact raw XML and diagnostic count. Compare full JSON to the saved bytes
and verify the report size and digest referenced by feedback. A mismatch
invalidates the measurement. The CLI has
a 60-second deadline per sample. Three warm-up pairs precede 31 measured pairs.
Report the median and nearest-rank p95 with host conditions. These synthetic
checks do not establish performance on the user's projects. Keep
`cargo test --locked --test benchmarks` and the full correctness gates.

To measure the overhead of a full delivery check, use the same protocol on
four disposable repositories. Each has one staged edit and a matching
working tree. The harness runs both selectors with four snapshot readers.

```bash
cargo run --release --locked --example guardrail_cli_benchmark -- \
  --snapshots "$CONTROL_CLI" "$CANDIDATE_CLI"
```

| Workload | Files before the edit, plus policy | Commands |
| --- | --- | --- |
| `startup` | One 64-byte file | None |
| `large-blobs` | 96 distinct files totaling 180 MiB | None |
| `repeated-blobs` | 18,000 identical 2 KiB files | None |
| `eight-commands` | 18,000 distinct 2 KiB files | Eight `git hash-object` commands, each with its own `git --version` probe |

Every sample must pass the required line-ending check on the edited path.
The harness verifies the expected content digest, saved report, complete
plan, scope, policy and both snapshot digests. For the commands it also
checks the executable identity, input checks and all 32 independent logs
against Git output collected outside the timed interval. Record the
temporary filesystem, available CPUs and Git version with the raw samples.
Projects running builds and tests should also review their own command
durations in the full report.

Use the same pairing and timing protocol to measure rule checks.

```bash
cargo run --release --locked --example guardrail_cli_benchmark -- \
  --rules "$CONTROL_CLI" "$CANDIDATE_CLI"
```

Both CLIs use the same bundled assets from the harness checkout. Select only
definitions understood by both binaries. All measured rules run as required
errors in the isolated benchmark policy. The header fixture adds eight C++
headers with 480 functions each. Each of ten native rules must report one
finding per file in the failing run. The sparse fixture changes just the first
line in six Python files with 60,000 retained lines each. Eight Python text rules, `security-sensitive-api`
and `todo-marker` must each visit six lines. The remaining rule, `py-tempfile-mktemp` v2,
must complete with zero matched calls. Only `security-sensitive-api` fires
on the changed `eval` call. Use the matching v1.10.0 harness and definitions to reproduce
the earlier all-text sparse comparison.
Both passing runs require zero diagnostics. The harness verifies the saved
full report, exact locations, match counts, diagnostic digests, snapshot,
policy, delivery scope and completion for every pair. A skipped or incomplete
check invalidates the comparison. Keep the raw JSON Lines for review.

When the catalog changes within the same engine version, supply each binary
with its own `references/rules` directory for the Shell workload. Use distinct
binary paths and a harness built at that version.

```bash
cargo run --release --locked --example guardrail_cli_benchmark -- \
  --shell-assets "$CONTROL_CLI" "$CONTROL_RULES" "$CANDIDATE_CLI" "$CANDIDATE_RULES"
cargo run --release --locked --example syntax_benchmark
```

The Shell comparison resolves each catalog through `config --show` and recomputes
both policy digests before timing. It requires the same configuration and complete
`shell-eval` definition. Each sample must match its own policy, including any
unselected entries in the resolved catalog. Run three rounds per workload in
the same disposable repository with a fixed Git commit time. This keeps the
absolute path in the recheck command stable across all three rounds. Compare
the full diagnostics within that repository and ordered fingerprints across
repositories. A passing run has zero diagnostics. A failing run must report
line 81 of each of 64 scripts in order.
The second command measures catalog loading and rule evaluation in memory.
It compares the same 264 C findings with and without shared observations and
creates a fresh cache per sample. Keep these timings separate from CLI latency.

Use `--headers` to run only the C++ fixture, including when the two builds
support different Python rule versions. Use `--large-headers` to put pressure
on tree retention. Each of eight C++ headers defines 2,000 functions that
call an unrelated function. In the failing case the ten rules must each
find exactly one occurrence per header on their respective lines 2,001–2,010.

Use `--browser` for `ts-no-eval`
and `ts-no-alert` v2. Sixteen JavaScript files each contain 400 functions
with shadowing parameters. The passing run must find no calls. The failing
run must find the global calls on lines 401 and 402 of every file.

Use `--edits` to measure late edits in six Python and six TypeScript files.
Each file retains 6,000 assignments. Check `py-eval-exec` on line 6,001 or
`ts-no-eval` and `ts-no-alert` on lines 6,001 and 6,002 respectively.
The passing fixtures replace each target with an unrelated call.

Use `--mixed` to measure uneven file sizes under the same TypeScript checks.
The first four files in path order retain 6,000 assignments each. The next
twelve retain ten each. The failing run must find both calls in each file
at lines 6,001 and 6,002 or 11 and 12, according to file size.

For two builds supporting the same v2 definitions, use `--bindings` in place
of `--rules`. The four added Python test files each contain 1,400 functions
with a parameter that shadows `print`. The failing case adds one call per file
to each of five aliases for printing, path joining, sleeping, evaluation and
a mutable default constructor. The control changes those calls to unrelated
targets. Verify zero or twenty findings and the distinct matched-file and
matched-entity counts before comparing time.

Use `--sparse-syntax` for `py-eval-exec` v2. Each of six files retains 60,000
lines. Edit one line at the beginning, at the end or in a function referring
to a later import, with two files per case. The passing case requires zero
matched calls. The failing case requires one diagnostic per file on the
expected line (1, 60,002 or 2). Exceeding the work budget invalidates the
measurement.

Use `--calls` when both builds support the three v2 call definitions.
Six Python files retain 25,000 update statements before the edited calls.
The failing run needs a `py-tempfile-mktemp` finding on line 25,004 and a
`py-eval-exec` finding on line 25,005 in every file. Six added Python files
each contain 6,000 unrelated calls. Their trees exceed the combined retention
budget. The two checks must find the same targets at lines 6,004 and 6,005
in the failing run, even after tree eviction. Each of four added
TypeScript files contains 800 functions whose parameters shadow both globals.
Only the global aliases at lines 802 and 803 may trigger the constructor and
timer checks. The controls require zero matched calls. Compare 31 alternating
pairs after three warm-ups, keeping pass and fail results separate. Measure
any move from text to syntax separately because the matching units differ.

Measure typed evaluation separately from file selection and CLI startup.
Build the same [operator harness](../../../examples/operator_benchmark.rs)
against both libraries in separate target directories.

```bash
cargo run --release --locked --example operator_benchmark
```

For each of V2, V3 and V4, evaluate two comparisons over 7,000 entities.
One run passes and the other changes every seventh name. Three warm-ups
precede 31 samples per case. JSON Lines include individual nanosecond
timings, median, nearest-rank p95 and a digest of the entire outcome.
Serialization and hashing happen outside the timed evaluation. Check the
digests across builds before comparing speed. A failure must retain 64
observations and count 1,937 omitted observations in source order.

For a real execution of the Skill task, put pytest 8.4.2 on PATH and run
`cargo test --locked --test junit_live -- --ignored`. The CI producer job
checks the same task against a SQLite-backed duplicate-order fixture.

## Independent tool bridge

The same Cargo package declares `qualitygate` and `qualitygate-tool-bridge`.
`default-run = "qualitygate"` preserves `cargo run -- ...`; select the converter
with `cargo run --bin qualitygate-tool-bridge -- --help`. It only normalizes
captured regular files and never invokes or installs upstream tools. Its unbound
output is not evidence of execution against an accepted snapshot.

Build both with `cargo build --bins` or `bazel build //:production_binaries`.
`//:qualitygate-tool-bridge` selects the bridge alone; `//:qualitygate` retains its
existing meaning. `bazel test //...` includes the independent bridge integration
target as well as the existing capability unit tests. Cargo's existing `--bins`
and `--all-targets` gates cover both entry points.

`cargo package` includes both declared binary targets. `cargo install --path .
--locked --bins --root <isolated-directory>` installs both; `--bin qualitygate`
selects only the primary CLI. The CI package job verifies both installed versions
under temporary storage. GitHub release and Skill archives currently contain the
primary CLI only; the bridge is built for release targets and can be installed
from this source checkout with Cargo. Upstream tools are separate runtime prerequisites.

The architecture gate compares Cargo's actual production-target inventory with
reviewed roots, follows every binary and the library, and rejects undeclared
entry points and source files outside declared production/test module trees.

## Maintain the documentation

The book is ordinary Markdown; no generator is required. Keep English and Chinese
paths, meanings, language switches and chapter navigation aligned. Tutorials own
the task sequence, references own exact contracts, and architecture owns rationale.
Link to the primary explanation instead of copying it. Remove completed roadmap
language, but retain supported compatibility and evidence boundaries.

```bash
cargo test --test quality --all-features
```

This checks documentation, architecture, site entries and packaged Skill contracts.
It complements the stable checks above. For command examples, use isolated Git
repositories and verify the selected runtime; never change user Git configuration.

## Requirements and repository navigation

[CodeSpec requirements](../../../codespec/requirements/qualitygate-cli.md) are the
normative product contract; the [evidence index](03-requirements-to-test-evidence.md)
maps it to tests. Historical implementation records stay in
[CodeSpec design](../../../codespec/design/README.md).
[CodeSpec Map](../../../codespec/codespec-map.yaml) and
[Knowledge Map](../../../knowledge/knowledge-map.yaml) govern repository navigation.
The project is distributed under the MIT license.

---

[Previous: Rule capabilities and Agent behavior contracts](../03-architecture/07-rule-capabilities-and-agent-contracts.md) · [Contents](../README.md) · [Next: Selfcheck and fixtures](02-selfcheck-and-fixtures.md)

## Scenario-driven unit coverage

The unit-only line gate is **97.01%**, enforcing strictly more than 97% with
`--lib --bins --all-features`. It runs independently of integration tests and
keeps its own LCOV artifact. The existing all-target 90% gate remains required.
Do not merge integration profiles into the unit measurement or exclude uncovered
production modules to meet the threshold.

Unit cases assert observable decisions, retained evidence and unchanged inputs
for success, violations, incomplete execution, timeouts, policy changes and
snapshot mismatches. Native boundary tests use disposable Git repositories and
bounded executable protocol doubles. These do not establish real compiler,
provider, Maven, Bazel or end-to-end behavior; the separate integration gates
remain necessary. The selfcheck unit corpus exercises in-memory evaluator
scenarios; native workflow fixtures remain separate integration evidence.

Measure slow unit cases separately from compilation and repeat them with one test thread.
Budget scenario matrices may inject a small budget into the same private parser,
provided public-entry tests still verify acceptance and rejection at the real 16 MiB
boundary for every affected format. Do not skip scenarios or reduce production limits.

A saved passing report does not establish successful process completion. Retain both
the CLI exit status and any outer wrapper status: shell status 143 usually denotes
SIGTERM, but does not identify its sender. Child process-group termination must remain
an incomplete check with CLI exit 2, without terminating the CLI or caller. Use a
separate Cargo target directory for a materialized snapshot; sharing it with another
checkout can reuse executables containing a deleted compile-time resource path.
