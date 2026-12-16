# Projects and tool reports

[简体中文](../../zh/02-reference/03-projects-and-tool-reports.md) · [Volume index](README.md)

Project adapters provide facts that cannot be inferred safely from a single
source file. Maven analysis resolves modules, declared dependencies, producer
relationships, and compiled usage evidence. Python analysis compares installed
distributions with declared requirements and retains environment/interpreter
identity. Missing manifests, ambiguous module ownership, unresolved artifacts,
or unsupported requirement syntax remain incomplete.

Installed Python `METADATA` entries must be regular files of at most 2 MiB.
Collection checks file type and size before opening, validates the opened handle,
and keeps a bounded read to detect growth. An existing FIFO, socket, directory,
or oversized entry makes the producer incomplete even after a successful install
command. Collected command logs and the install report remain available; dependent
checks stay blocked. This preflight does not provide an OS filesystem deadline or
protection against every concurrent path replacement. Live pip acceptance is
verified separately from synthetic malformed-output regressions.

## Agents as Tool Builders

Choose the output from the rule's evidence needs. A project-owned Python, Node.js, or Rust checker can publish a supported diagnostic report for a single check. When several rules reuse one measurement, a producer can publish a supported versioned tool-facts collection. Register its invocation in `checks[].argv`, its version probe and source inputs in `checks[].tools`, and its required status in the project policy. Use independent fixtures to verify that a replacement tool preserves the meaning and scope of the evidence. [ASan driver and policy example](../../../templates/asan/README.md)

## Unified report contract

External checks declare a fixed command, working directory, timeout, accepted
statuses, tool/version evidence, report paths, parser profile, and mode. Reports
are read only from the materialized snapshot execution and have bounded size,
file count, diagnostics, and parse time. Missing, stale, malformed, truncated,
or snapshot-mismatched reports never pass silently.

All XML adapter entrypoints share a maximum element depth of 32, counting the
root, and a 100,000-node limit, including the document root. This covers JUnit,
Checkstyle, PMD, SpotBugs, Cobertura, JaCoCo, paired JUnit, Maven snapshot manifests,
effective models and usage analysis, and japicmp comparison and API inventory.
An iterative token preflight checks depth before the recursive tree parser runs.
Comments, CDATA, processing instructions and escaped attribute values do not add
depth. Each caller retains its byte budget: generated reports/models are limited
to 2 MiB; snapshot manifests use the selected snapshot acquisition budget.
Excessive depth or node counts return incomplete evidence (exit 2); collected
raw reports remain available and dependent checks stay blocked. Report-specific
DOCTYPE handling remains with the report profile.

The normalized result retains tool and rule IDs, severity, message, URI,
location, fingerprints, counts, raw report digest, command evidence, and
completeness. Exit code and report content are evaluated together; an accepted
producer exit code cannot override a fatal or incomplete report.

Declared report and project-output files must not overlap checked snapshot
inputs. Normalized path conflicts, including `./` aliases and baseline outputs,
are rejected before report preparation changes files; `doctor` reports the
corresponding current or baseline conflict. A stdout report's path is only an
evidence label and does not reserve a writable file. Input integrity is verified
after tool probes and report preparation, before the producer starts. Generated
outputs from earlier commands are still cleared, so each producer must supply
fresh reports. Keep generated reports outside checked inputs, for example in an
ignored build directory.

Within a check, report paths (including stdout labels) and project-output paths
must be distinct after repository-relative normalization: `target/report.json`
and `./target//report.json` name the same output. Configuration loading rejects
duplicates before probes or producers run. When baseline execution is required,
its file outputs, including current-path fallbacks, are checked independently;
current and baseline runs may use the same path in their separate workspaces.
A single valid alias remains accepted, and declared paths are not rewritten.

Test counts and selected coverage-line counts contribute to a check's
`matched_entities`. Each addition must fit the runtime's unsigned counter;
overflow makes the check incomplete instead of wrapping or panicking. Earlier
findings and raw report artifacts remain available, and dependent checks stay
blocked until the producer supplies representable evidence. Debug and release
builds apply the same rule.

JUnit validates every supplied `tests`, `failures`, `errors` and `skipped`
counter against the testcase records in that suite, including nested suites.
Case-based counters remain optional. A testcase must belong directly to a testsuite and
have one outcome kind; multiple failure records count as one failed testcase.
Contradictory counts or outcomes, duplicate errors/skips and detached outcome
records make validation incomplete (exit 2), retain the raw report and block
dependents. Consistent failing cases remain violations (exit 1 when all required
checks complete; a blocked required dependent still yields exit 2). Ordinary JUnit
still accepts missing file, classname, name and failure-type metadata; paired
test-effectiveness evidence keeps its additional identity and source requirements.
For an empty failure message, feedback uses the assertion text if present,
otherwise the available class and case identity. A bare marker still fails.

### Runner inventory

Opt into `reports.test-inventory.v1` for an exact join between the selected
sources and a fresh report. Use a full report on a command with success exit
code zero. Pin the trimmed output of a declared tool probe. Choose the probe
and protect the producer so they measure the actual runner used by the build.
For example, this Node.js check writes one JSON event per line to stdout.

```yaml
schema_version: 1
requires:
  capabilities: [reports.test-inventory.v1]
checks:
  - id: node-orders
    argv:
      - node
      - --test
      - "--test-reporter=data:text/javascript,export default async function*(events){for await (const event of events)yield JSON.stringify(event)+'%5Cn'}"
      - orders.test.cjs
    tools:
      - id: node
        argv: [node, --version]
    reports:
      - path: orders.events
        from_stdout: true
        format: test_inventory
        minimum_tests: 5
        inventory:
          runner: node_test
          tool_id: node
          tool_version: v22.22.1
          paths: [orders.test.cjs]
          minimum_instances: 5
```

| `inventory.runner` | Input and identity | Counted evidence |
| --- | --- | --- |
| `node_test` | Native reporter events as above. A statically bound `node:test` import, require or callback context establishes a registration. The ID is `file:line:column#sequence title`, using one-based UTF-16 columns and dot-separated test numbers. | Paired outcomes, plans, file summaries and the terminal run summary must agree. Unescaped literal titles must agree with the source. Suite failures need a failing child in that suite. Skip and todo count as skipped. |
| `junit_jupiter` | Console Launcher legacy `TEST-junit-jupiter.xml` with a unique ID and display name for each case. Class, enclosing types, method signature, invocation kind and index must agree. Use the full engine ID. | Ordinary tests, repeated or parameterized calls and factory children, including dynamic containers. Ambiguous simple parameter names, unsupported signatures and retries make the report incomplete. |
| `google_test` | `--gtest_list_tests --gtest_output=json:listed.json`. Bind the file, line, suite, method and value or type suffix to `TEST`, `GTEST_TEST`, `TEST_F`, `TEST_P`, `TYPED_TEST` or `TYPED_TEST_P`. IDs include all prefixes and suffixes, e.g. `Sizes/Checks.Renders/2`. | All tests in one typed suite must report the same type. Use a separate execution report for pass/fail counts. This format rejects `minimum_tests` for a listing. |

- `paths` selects the runner's entire test source set from the snapshot. Each of
  1–128 repository-relative globs must match. Runner paths resolve from the command
  directory or an absolute path inside its workspace. Traversal and unbound cases
  are errors. Include Java composition sources in the snapshot. They need not be
  selected test files. Keep generated or transpiled locations out of this check
  unless they match the captured sources exactly.
- Every supported registration must appear. To detect individual missing cases in
  data-dependent loops, supply `required_instances` with up to 4,096 distinct exact
  IDs of up to 4,096 bytes. IDs can change with ordering. Presence includes skipped
  cases. Use [required JUnit cases](#required-cases-and-retries) separately when
  a specific case must execute. Counts alone cannot prove all possible input values.
- `minimum_instances` defaults to one and includes skipped cases. Execution reports
  additionally apply `minimum_tests` (default one). Optional `name_pattern` follows
  the ordinary diagnostic scope and matches the Node title, Jupiter display name or
  GoogleTest ID. A failed test, insufficient count or bad name is a finding. Missing
  or contradictory evidence, including a version mismatch, prevents a complete pass.
- See `metadata["orders.events:inventory"]` for the snapshot and report digests,
  tool version, counts, missing items and up to 16 examples per list. The
  `report-0-inventory.json` artifact contains the complete normalized instance list
  for the first report. The separate raw report may contain sensitive logs or Java
  system properties. Keep it within the evidence boundary.
- Limits per inventory include 2 MiB raw, 32 MiB selected source, 8 MiB index keys,
  50,000 registrations and 50,000 instances, 16 MiB normalized JSON and 30 seconds
  for evaluation. Node is limited to 200,000 events and 64 levels. Unknown framework
  shapes and deliberately omitted registrations outside the supported syntax cannot
  be verified. Freshness checks cannot authenticate producer honesty.

### Required cases and retries

A command or task can require an exact case in an ordinary full JUnit report.
Copy the decoded XML attributes, including any parameter suffix. See the
[task example](../../../skills/qualitygate-cli/references/junit-evidence.md)
and the producer's [pytest exit codes](https://docs.pytest.org/en/stable/reference/exit-codes.html).

```yaml
reports:
  - path: target/orders.xml
    format: junit
    mode: full
    minimum_tests: 1
    expected_cases:
      - {classname: tests.test_orders, name: test_duplicate_request}
    maximum_flaky_tests: 0
```

`expected_cases` requires `reports.junit.expected-cases.v1`. Omit it for count-only
checks or supply 1–256 distinct pairs. Each field is case-sensitive, nonempty,
at most 1024 UTF-8 bytes without surrounding whitespace or control characters.
Match across every suite in this report. Record outcomes in declaration order
at `metadata["target/orders.xml:expected_cases"]`. A duplicate, missing,
skipped or disabled target leaves a required check incomplete even if its
minimum count is met. An executed failure is a violation. A separate confirmed
failure in the same valid report remains visible alongside a gap.

With `reports.junit.execution-outcomes.v1`, the following conventions apply.

- [GoogleTest](https://github.com/google/googletest/blob/main/googletest/src/gtest.cc)
  can report `status="notrun" result="suppressed"` or `result="skipped"`.
  Both are excluded from executed counts. The optional suite `disabled`
  counter can include explicitly run tests. Unknown or contradictory status,
  result or counter values leave evidence incomplete.
- [Surefire](https://maven.apache.org/surefire/maven-surefire-plugin/examples/rerun-failing-tests.html)
  and [Gradle](https://docs.gradle.org/current/userguide/java_testing.html#sec:java_test_reporting)
  can merge failed attempts. `flakyFailure` or `flakyError` with eventual
  success counts as one executed, flaky case. `maximum_flaky_tests` is a
  nonnegative per-report limit. Omission records flakes without imposing a
  threshold. A final failure or error with reruns still fails. Detached retry
  records or rerun failures with no final outcome leave evidence incomplete.
- With `reports.junit.retry-counters.v1`, a suite may report **attempts**.
  Its `tests`, `failures` and `errors` must all match the case totals plus
  the corresponding `flakyFailure`, `flakyError`, `rerunFailure` and
  `rerunError` records. Each suite is checked independently. In our Surefire
  3.5.4 fixture one pass, one skip and one pass after two failed attempts
  yield `tests="5"` and only two executed cases. A minimum of three fails.
  For merged retries, `metadata["target/orders.xml:junit_retries"]` records
  `extra_failures`, `extra_errors` and the number of suite headers counted
  by attempt (`attempt_counter_sets`). Never add these to executed cases.
- `metadata["target/orders.xml:tests"]` shows the individual counts.
  `metadata.tests` sums report records, including repeated cases across
  different reports. `disabled` is part of `skipped` and `flaky` is part of
  successful executions. Zero values for these two subcounts are omitted.
  Thresholds apply independently to each report, including stdout.

Table and Markdown rows show observed execution and failure counts. `disabled`
is part of `skipped` and `flaky` counts eventual passes. A blocked row can
retain counts from an earlier report. Check its execution status before using
the numbers. Diagnostic controls are escaped or folded to spaces in table
cells. JSON preserves the original strings.

### Require an assertion to expose the old defect

The [paired check](../../../skills/qualitygate-cli/references/test-effectiveness.md)
requires comparable single attempts, captured test files and explicit assertion
types. It rejects `expected_cases` and `maximum_flaky_tests`. A generic runner
failure, compilation error or missing failure type cannot prove the regression.

With `reports.junit.required-counterexamples.v1` a command or task verification
can add the following field under `test_effectiveness`.

```yaml
required_counterexamples:
  - {file: tests/orders.case, classname: Orders, name: duplicate}
```

Use 1–256 distinct triples with the same field limits as `expected_cases`.
`file` must be a normalized repository-relative path matching `test_paths`.
Each changed test file still needs its own counterexample. Omit the field for
the existing file-level check, which skips an unchanged production scope.

For explicit targets, inspect `metadata.test_effectiveness.required_counterexamples`
after input selection. Missing production changes or target file changes block
before launch. Missing current identities block before the baseline run. A skip,
merged retry or mismatched inventory leaves a required check incomplete (2).
A confirmed current assertion failure is a violation (1). Only a comparable pair
produces `metadata.required_counterexamples` in declaration order alongside
`metadata.test_effectiveness_files`. A target that also passed on the old code
has `counterexample: false` and fails the default required check (1) even if
another case in the same file exposed an old defect. Review the actual assertion
and the two retained reports before attributing the difference to the fix.

### Python module invocations

With `reports.pytest.module.v1`, both `pytest` and `python -m pytest`
require a configured JUnit report or a report with `minimum_tests`.
This covers the discovery suggestion `python -E -P -m pytest` and
versioned interpreters such as `python3.12`. The recognizer stops at the
[interpreter interface boundary](https://docs.python.org/3/using/cmdline.html#interface-options).
For a script, shell or another module, configure the report explicitly.
Writing an XML file alone does not register it as evidence. A required check
without the report is incomplete. A valid report with zero executed tests
violates the default minimum even when pytest exits successfully.

### Recognized test commands

With `reports.test-command-selection.v1`, the following commands require a
JUnit report or a report with `minimum_tests`. If an existing command used
only its exit code, map its fresh output before relying on it for acceptance.

| Command | Evidence boundary |
| --- | --- |
| `node --test`, `npm test`, `npm t` and `run test` with npm, pnpm, Yarn or Bun | Map the test reporter explicitly. `npm run build -- test` passes an argument to the build script. See [npm test](https://docs.npmjs.com/cli/v11/commands/npm-test/) and [npm run](https://docs.npmjs.com/cli/v11/commands/npm-run/). |
| `gradle test`, `./gradlew :orders:test` and `verify` tasks | Recognize qualified [Gradle tasks](https://docs.gradle.org/current/userguide/command_line_interface.html). `build -x test` explicitly excludes the task. |
| `mvn test`, `mvn verify`, direct `surefire:test`, `failsafe:integration-test` and `failsafe:verify` goals | Map every suite needed for the claim. The same applies to Maven wrappers. Option values such as the module in `mvn -pl test compile` do not select a test goal. |
| `go test` and `go -C app test` | `go run . test` passes an argument. [go mod verify](https://go.dev/ref/mod#go-mod-verify) checks dependencies. |

Check the actual XML. The [Node 24 JUnit reporter](https://nodejs.org/docs/latest-v24.x/api/test.html#test-reporters)
can produce a passing file-level record after all tests are filtered out.
In this project's fixture, `suite('Orders', ...)` emits cases directly inside
a `testsuite`. A bare `testcase` under `testsuites` is unsupported, including
for ungrouped tests. Retain that gap and use a compatible reporter with
the agreed case identities. Command recognition never examines arbitrary
scripts, tasks or wrapper behavior. Configure their reports explicitly.

### Cargo test summaries

With `reports.cargo-test.outcomes.v1`, a recognized `cargo test` command
without JUnit or a report with `minimum_tests` needs complete, plain libtest
summaries on stdout. With `reports.test-command-selection.v1`, the built-in
[`cargo t` alias](https://doc.rust-lang.org/cargo/reference/config.html#alias)
uses the same check. `cargo run -- test` and `cargo build --bin test`
remain ordinary commands. See [Cargo target selection and filters](https://doc.rust-lang.org/cargo/commands/cargo-test.html)
and [libtest output](https://doc.rust-lang.org/rustc/tests/index.html).
Every line beginning with `test result:` must contain
a consistent status, five counters and elapsed seconds. Counts include all
suites. Only passed and failed tests count as executed. Inspect `metadata.tests`
for `executed`, `failures`, `skipped` (ignored), `measured`, `filtered_out`
and `suites`. A confirmed failure or no execution violates the gate even if
the process exits zero. A missing, malformed or contradictory summary or
counter overflow leaves the check incomplete. Stdout remains available.
If an additional diagnostics report also supplies counts, `metadata.cargo_tests`
preserves the libtest summary and `metadata.tests` holds structured counts.
The populations can overlap. Never add them together.

This evidence covers the summaries actually observed. It cannot show that
an absent suite or a specific case ran. Use an explicit structured report
for custom output formats or exact case requirements.

## Coverage and static analysis

Coverage producers support native coverage.py JSON, Cobertura XML, JaCoCo XML,
and LCOV within documented profiles. Thresholds use covered and total line
facts; zero counters are retained. Empty or internally inconsistent reports,
missing source mappings, duplicate incompatible entries, and parse limits are
incomplete. A high percentage is not proof of behavior.

LCOV summary mismatches identify the `SF` source, counter (`LF`, `LH`, `BRF`
or `BRH`), declared value and value derived from the detailed records. The raw
report is retained and the check remains incomplete. This also applies to real
producer inconsistencies: the pinned Rust/LLVM exporter can report `LF:5` for
four `DA` records when a closure overlaps its enclosing function. Inspect the
named source section and regenerate consistent producer evidence; changing a
coverage threshold does not resolve a contradictory report.

Coverage decisions compare exact covered/total counts with the configured
threshold's canonical decimal value before rounding display percentages. A
100% threshold requires every measured item to be covered; a 99.9% threshold
accepts exactly 999/1000. Large counts cannot pass by rounding a deficit away.
Diagnostics include exact counts even when the displayed percentage rounds to
the threshold. Empty measured inventories retain null percentages.

SARIF support preserves runs, tool versions, rules, result kinds, messages,
locations, and partial fingerprints. A ratchet reruns the same analyzer against
both immutable snapshots and compares `(tool, rule)` counts or stable identities
as configured. Suppressed, absent, or baseline-only findings stay distinguishable.

If baseline execution, input validation or report parsing fails, current file
and stdout reports are still collected within the usual byte limits and retained
as raw artifacts. They are not compared against an empty baseline: the check
remains incomplete and dependents remain blocked. If current report collection
also fails, its error is retained together with the baseline failure. Reports
successfully collected before that error remain available. This applies to both
`ratchet` and `new_diagnostics` checks.

Reference ratchets cover Clippy, ESLint, golangci-lint, Ruff, GCC/Clang analyzer
SARIF, Checkstyle, PMD, and SpotBugs. Their producer-specific completion markers,
file inventories, error records, path mappings, and version agreement are part
of completeness, not optional metadata.

## Project deprecation checks

The [language policies](../../../skills/qualitygate-cli/references/deprecation-policies.md)
cover Java, Rust, C, C++, Go, TypeScript, JavaScript, Python and selected Bash
syntax. Each example runs the language's analyzer on project-selected inputs
and applies project diagnostic mode. Analyzer coverage depends on its symbol
resolution and the selected tool, targets and dependency inventory.

### Java deprecation and forbidden annotations

The [JDK 17 and 21 example](../../../skills/qualitygate-cli/references/java-deprecation.yaml)
blocks ordinary deprecation and removal warnings. The
[JDK 8 example](../../../skills/qualitygate-cli/references/java-deprecation-jdk8.yaml)
checks ordinary deprecation, the category available in that compiler.
Collect detailed English javac output in a fresh UTF-8 file with `-Xstdout`.
Enable the example's lint categories, set the warning cap high, and let Qualitygate
apply blocking severity after compilation. Use the project's actual source
list, classpath, module path, processor configuration and release. Source
paths must stay beneath the command directory without parent segments.
Java's warning exemptions and the selected inputs set coverage.

The [PMD example](../../../skills/qualitygate-cli/references/java-forbidden-annotations.yaml)
checks annotation applications independently. Copy the
[ruleset](../../../skills/qualitygate-cli/references/java-forbidden-annotations.xml)
and configure forbidden annotation types by fully qualified name. Run it after
a successful build against the same source list with all needed types on
its auxiliary classpath. The
`pmd_with_suppressed` format includes records emitted by `--show-suppressed`
as file-level findings. Both examples use project report mode so an unchanged
use site can block delivery.

## Typed tool observations

Commands can declare one `tool_facts` output instead of diagnostic reports or
project reports. Its closed contract specifies `adapter`, `schema`, `path`,
`from_stdout`, `tool_id`, `tool_version`, `scope`, and the exact source `paths`.
Tool-facts protocol v1 fixes its inventory universe to Rust `function_item`
nodes with a body, using `crate_root` and `crate_name`. Closures, functions local
to blocks and functions inside a module named `tests` are outside that universe.
Ambiguous identities and unsupported generic/scoped impl self types reject the
collection; they are not silently excluded. Non-Rust input is unsupported. Project,
optional target and configuration identities are explicit and never inferred
from a Bazel cache or workspace scan. This does not introduce a Cargo workspace.

`adapter: tool_facts` accepts the exported `schema tool-facts-v1` JSON protocol.
Metric outputs declare every expected metric, unit and measurement definition;
every inventoried function must supply each metric. Clone outputs declare their
measurement and acquisition filters. The report must reproduce the independently
checked inventory. An optional `context_path` receives a bounded JSON input with
`producer`, `snapshot_digest` and `spec` before execution; configure the tool's
arguments to read that file. It cannot overwrite snapshot inputs or outputs,
and modifying it invalidates the producer. Declared identities are checked
against the actual command, probes and snapshot, then raw bytes are bound by
their retained artifact digest.

The native adapters accept crapper commit
`c757ec79a6c15dc815238bbd9c2f4601eb54d3cc` and dryer commit
`66ff6d21a42c04afcad89c78a80066176d1294b0`. Installation is an explicit caller
step. Declare executable version probes and inputs for the upstream source,
interpreter and dependency lock; a source commit alone does not pin Python or
its parsing dependencies. Native commands run from the repository root with
each declared source file as an explicit argument. Unsupported invocation flags
are rejected before the tool runs.

Native execution is currently verified for Linux x86_64 with
`tree-sitter-language-pack` 1.25.2. Declare a `tools` probe with ID
`tree-sitter-language-pack` using the analyzer's interpreter; its output must be
exactly `1.25.2`. The `native_runtime` output field declares `pack_version`,
`parser_path` in the selected snapshot, and `parser_digest`. This profile accepts
only the official Rust parser digest
`sha256:43b4551eedd58c54397f9571cacdefdac2ec077eaceb00a43977563c605d03f6`.
Retain that parser as an explicit verification input. The gate copies it into a
private cache, overrides all three package cache/library/manifest paths for the
child process, and supplies an invalid local manifest. Missing parsers fail
locally instead of downloading. The cache and retained evidence are rechecked;
other native platforms are explicitly unsupported. Offline normalization and
the bridge remain portable and do not require a native runtime profile.

Crapper requires `--use-existing-coverage` and an explicit `coverage_producer`
dependency that successfully produced validated full LCOV observations. Only
the verified LCOV files may be discoverable under `target/coverage` and
`coverage`; HTML reports that would override them are rejected. File hashes are
checked before and after execution. A recorded zero remains zero; missing
function coverage is incomplete. Coverage and CRAP retain upstream four-place
rounding in their measurement definitions. An explicitly configured threshold
may return the declared findings exit without failing complete fact collection.

Dryer requires explicit `--threshold`, `--min-lines`, and `--min-nodes` matching
the acquisition contract; stdout additionally needs `--edn`. Both clone endpoints
and node counts are retained, with the upstream twelve-place score definition.
A source requesting similarity floor 0.80 cannot consume collection at 0.82.
Dryer filters unrounded scores before serializing twelve decimal places. For
this pinned measurement, a consumer floor `t` requires acquisition at zero or
at/below `ceil(t * 10^12) / 10^12 - 0.5 * 10^-12`, as well as ordinary scope
containment. This exact rounding-preimage check prevents omitted pairs that
round upward onto the consumer boundary; it does not change numeric comparison
or introduce an epsilon. For a source floor of `0.82`, declare and execute
acquisition at `0.819999999999`, or collect at zero. Acquisition at `0.82` cannot
support that same serialized source floor. Generic envelopes claiming the same
measurement obey the same guard. The [native validation record](../../../codespec/test/tool-facts-native-validation.md)
includes an observed counterexample and the separate producer-only smoke run.
Requested size restrictions must also be covered by acquisition. The supported
entity universe excludes closures and test-module functions; these exclusions
are not proof of absence outside that universe.

Facts are published internally as typed values only after complete collection.
High metric values do not fail the producer. V4 rules apply independent policy
thresholds, explicitly depend on their producer, and reuse a producer once per
run. Final input, executable or retained-artifact invalidation blocks dependent
assertions before the gate is aggregated. Existing lint report semantics remain
unchanged. Start native tool policies as warning/shadow candidates and use the
existing adoption workflow before blocking delivery. Mutator strict acceptance,
model checking and GUI integration are outside this first-stage implementation.

`qualitygate-tool-bridge --format dryer --input captured.edn --context context.json`
uses the same normalization library without running tools. Its context uses the
`NormalizeContext` contract and its facts always have `complete: false` because
offline conversion cannot authenticate execution. Build/install inventory and
the explicit binary-archive exclusions are documented in
[development and quality gates](../04-contributor-guide/01-development-and-quality-gates.md).

## Compatibility, Bazel, and incremental meaning

Java compatibility checks build paired snapshots and use configured binary and
source compatibility tooling. Failure to build either side, resolve the API
surface, or run the selected tool is incomplete.

Bazel is an additional reproducible build surface using Bzlmod and Cargo-aligned
dependencies; it does not replace Cargo's required quality gates. Cache state,
lockfile behavior, platform, and selected targets belong in evidence.

Select `new_diagnostics`, `changed_lines`, `affected_scope`, `ratchet`,
`project` or `full` to match the required evidence. A changed file does not make every historical
finding new. When a comparable baseline is unavailable, a required ratchet is
incomplete unless trusted policy explicitly allows a disclosed full fallback.

For diagnostic reports, `mode: project` (`reports.project-diagnostics.v1`)
retains findings from unchanged consumers and historical lines. The delivery
line filter still applies to `mode: full`. A full profile selects checks and
does not override report selection. Use project mode only for diagnostics,
without a baseline, test counts or coverage. Validate every source location
before filtering. An explicit `--path` limits located findings to that path.
Any matching location suffices and unlocated findings remain visible.
Inspect `<report>:mode` and `<report>:filtered`. The
[Clippy example](../../../skills/qualitygate-cli/references/rust-deprecation.yaml)
checks deprecated uses within the targets actually built. The Rust compiler
documents the [forced warning level](https://doc.rust-lang.org/rustc/lints/levels.html).

For `new_diagnostics`, unchanged current occurrences consume matching baseline
counts before selecting delivery findings. Adding an identical finding on a
changed line therefore remains new when the historical occurrence is retained;
moving an existing occurrence alone does not make it new. For a single
location without a tool name, fingerprints preserve the boundaries between
rule, source path, symbol and message, even if JSON supplies an embedded
NUL. Existing fingerprints with ordinary fields are unchanged.

Coverage metadata `<report>:mode` records the effective measurement mode:
delivery uses `changed_lines`, including when policy configures `full`.
`<report>:configured_mode` retains the configured value. Reusable-core repository evaluations keep
the configured coverage mode. Counts and thresholds follow the effective mode.

---

[Previous: Built-in and custom rules](02-rules.md) · [Contents](../README.md) · [Next: Policy, task, and signed evidence](04-policy-task-and-signed-evidence.md)

## Coverage floor and target

Set `minimum_coverage: 80` and `target_coverage: 95` on a coverage report to
block below 80% and emit a warning from 80% up to 95%. An explicit command
`severity: error` makes a target shortfall blocking. The target requires a
floor and both must be within 0–100 in ascending order. Line coverage and
required branch coverage are compared independently using exact counts. The
report records the floor, target, percentages and status for the effective
`full` or `changed_lines` scope. A policy with just a floor retains its
single-threshold behavior.
