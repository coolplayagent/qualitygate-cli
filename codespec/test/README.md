# Test

This directory is governed by `codespec/codespec-map.yaml`. Update its map entry through `relay-knowledge map directory` and keep reviewed source material within the declared content scope.

The [acceptance evidence index](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md) separates
unit, integration, architecture, documentation, coverage, Miri and ASan gates.
The [native tool-facts validation](tool-facts-native-validation.md) records pinned
crapper/dryer acquisition, dependency and parser failures, and offline conversion
on an isolated Rust fixture. It does not claim production detection effectiveness.
The production incident experiments cover [process crashes and resource lifetimes](production-incident-native.md), [configuration and interleaved publication](production-incident-models.md), and [rule signals, historical defects and dependency cycles](production-incident-regressions.md).

Additional incident evidence covers [reachable retention and retry amplification](production-incident-retention-and-retry.md) and [capacity limits during configuration updates](production-incident-capacity.md).

The [evolution matrix](../../docs/en/02-reference/04-policy-task-and-signed-evidence.md) maps policy behavior to
tests; [performance fixtures](../../docs/en/01-user-guide/02-snapshots-and-check-workflow.md) establish
serial/parallel agreement and report observed costs under explicit budgets.
The [bundled corpus](../../docs/en/04-contributor-guide/02-selfcheck-and-fixtures.md) contains 85 policy-evolution
fixtures with independently authored golden assertions. Its native Git,
signature, lifecycle and failure cases run in the shipped CLI; a mutation test
must detect a weakened evaluator without editing either acceptance or goldens.

`file_contracts` and `ratchet` are distinct integration targets for the new
file/report assertions. Pure count decisions remain in the native domain unit
target and Miri selection; adapter bounds remain in native unit tests.

`command_applicability` is a separate integration target for opt-in command
selection. Its isolated Git repositories distinguish non-applicable commands from
failed or incomplete execution and retain dependency and policy-change behavior.
Per-check syntax reuse has separate native adapter tests for cache bounds and
input identity; existing structure-rule regressions retain cross-file semantics.

The [Skill release contract](../../docs/en/03-architecture/04-physical-view.md) checks
that published Markdown links and the v10 pilot template resolve inside the
Skill package, in addition to CLI/schema and release-archive checks.

`test_effectiveness` is a separate Rust integration target with actual assertion
execution in temporary repositories; [its evidence matrix](../../docs/en/02-reference/02-rules.md)
links the pure decision, JUnit profile, immutable composition and failure cases.
The four `custom-contract-*` selfcheck fixtures cover required text and nonempty
entity matching, including malformed syntax as incomplete evidence.

The [pilot design](../design/pilot.md) indexes requirements and counterexamples by phase.

| Evidence under test | Regression entry points |
| --- | --- |
| A–C. Paired baselines, feedback and repair, case provenance, observation grouping and task templates | [Baseline](../../tests/pilot_baseline.rs), [feedback](../../tests/feedback.rs), [agent loop](../../tests/agent_loop.rs), [case provenance](../../tests/case_provenance.rs), [summary](../../tests/pilot_summary.rs), [templates](../../tests/pilot_templates.rs). Live [model probes](../../tests/pilot_codex_live.rs) and [repair trials](../../tests/pilot_repair_live.rs) require explicit invocation. |
| D–G. Frozen plan, owner authorization, reviewer acceptance/rejection and historical monetary thresholds | [Seal](../../tests/pilot_seal.rs), [authorization](../../tests/pilot_authorization.rs), [acceptance](../../tests/pilot_acceptance.rs). |
| H–O. Task mix, source artifacts, run order, attempt budgets, model and clock evidence, v10 nonfinancial acceptance | [Domain contracts](../../src/qualitygate/pilot_acceptance/pilot_contracts/mod.rs), [seal integration cases](../../tests/pilot_seal.rs), [eight-threshold evaluator](../../src/qualitygate/pilot_acceptance/pilot_contracts/acceptance.rs). |

`doctor` is a separate Rust integration target. Its `doctor/budgets.rs` and
`doctor/probes.rs` modules cover selected-snapshot budgets, native producer
execution boundaries and incomplete evidence. `doctor/native_probe.rs` is a
small Rust producer compiled into temporary storage by the test harness;
production executable identity limits remain unchanged. Windows PowerShell and
Git Bash invocations have a distinct native CI step and require its actual result.

## Resource, concurrency and work audit

The requirements in [§19](../requirements/qualitygate-cli.md#19-资源并发与工作量约束)
have separate semantic regressions and resource-shape evidence. The bilingual
[evidence index](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md)
is the maintained cross-reference; these tests do not claim a universal runtime
or process-memory bound.

| Contract | Repeatable native evidence |
| --- | --- |
| SHARED-EXECUTION-01 | `snapshot::input_events::tests`, `snapshot::input_guard::tests` and `gate_execution::commands::tests` cover observation failure, restored writes, a mutating probe, one-use handoffs and independent command evidence. `streamed_verification_matches_the_original_wire_identity` compares the complete digest with the original JSON encoding. |
| SHARED-EXECUTION-01 | `shared_objects_keep_paths_modes_and_independent_tree_budgets` and `sha256_listings_share_bytes_and_duplicate_paths_are_rejected_per_side` cover shared Git objects. `ordered_merge_matches_path_lookup_and_first_available_rename` checks 4,096 tree pairs. `tree_digests_match_serial_framing_for_empty_and_mode_only_changes` compares one, two and four readers. |
| SHARED-EXECUTION-01 | `final_comparison_rereads_all_paths_and_preserves_scope_and_failures` and `final_comparison_checks_index_modes_and_reresolves_commits_with_identical_files` cover scope, equal-length writes, excluded paths, missing files, modes, moved refs and exhausted budgets. |
| CONFIG-FILE-01 | `capture_and_execution_resolve_fresh_catalogs_and_preserve_declarations` and `all_policy_entry_points_reject_invalid_layout_and_unresolvable_builtins` cover defaults, policy edits, missing project rules and matching errors. |
| EXECUTABLE-FILE-01 | `repeated_programs_keep_every_probe_and_reject_conflicting_identities` checks independent attempts, partial evidence, conflicting identities and command error precedence. |
| HAR-17 | `guardrail_cli_benchmark --snapshots` compares both delivery selectors and retained logs. `snapshot_samples_reject_changed_inputs_skipped_probes_and_shared_logs` rejects invalid samples. |
| SHARED-EXECUTION-01 | `stdout_reservation_neither_truncates_replies_nor_raises_stream_limits` checks undersized and excessive reservations. `preflight_bounds_bytes_and_file_counts_before_acquiring_content` and `explicitly_permitted_large_blobs_use_nonempty_bounded_batches` check the wire bounds. |
| SHARED-EXECUTION-01 | `tests/large_repository.rs::full_profile_keeps_each_probe_and_independent_log_for_many_inputs` verifies 1,024 module files, both delivery selectors, four commands per run and all 32 artifacts. `handoff_age_includes_worker_wait_and_intervening_checks_cancel_reuse` exercises expiry without sleeps. The command regressions `adjacent_commands_must_reprobe_tool_pins_and_recheck_output_paths` and `native_commands_require_fresh_invocation_parser_and_coverage_evidence` reject stale tools, output collisions and missing prerequisites before starting the producer. |
| SYNTAX-REUSE-01 | `complete_symbol_sets_only_prove_absence_on_exact_inputs` covers grammar, path and content changes, work exhaustion, deadline and eviction. `examples/syntax_benchmark.rs::sparse_go_reuse_preserves_every_finding_and_its_order` compares 40 findings from shared and independent runs over 64 Go files. |
| GRAPH-WORK-01 | `check_planning::dependencies::tests`: stable first-eligible policy order, invalid graph rejection, 10,000-node reverse-chain closure and profile/pending/disabled behavior; command applicability regressions retain prerequisite semantics. |
| SCOPE-INDEX-01 | `snapshot::scope_index::tests`: indexed versus single-call answers for current/old paths, duplicate aliases, changed lines and feedback scopes; rebuilding after public mutation; 2,000 changes queried against 5,000 unchanged paths. |
| BUILTIN-WORK-01 | `builtin_rules::dispatch::builtin_limits_tests`: a small source that expands beyond 8 MiB, 10,001 structural findings, shared reservations across 32 parallel files and multiline range intersections; `report_evidence::diagnostic_budget::tests::builtin_workers_reject_expired_deadlines_before_retaining_findings`; marker adjacency and 2,000-entity binding tests. |
| FACT-WORK-01 | `rule_engine::custom_rules::selection::tests::every_rule_version_bounds_repeated_marker_declaration_bytes` checks all three schema versions; `selectors_without_an_external_budget_still_reject_excess_subjects` rejects excessive local collections. Existing named-source tests retain shared allowance and prior findings. |
| HISTORY-WORK-01 | `snapshot::messages::tests`: real isolated Git commits with order, alternate encoding, newline and NUL cases; 9 MiB aggregate rejection without partial success; parser framing/count/byte boundaries. `snapshot::history::tests`: injectable short deadlines for pending work and late completion, unique-content interning and pre-expansion accounting; `snapshot::git::tests::expired_git_parsing_stops_before_returning_partial_inputs`. |
| ASYNC-WORK-01 | `net::tests::maximum_provider_body_preserves_decoded_values_and_exact_wire_identity`: exact 1 MiB wire identity; `report_evidence::render::tests::report_output_preserves_evidence_and_limits_severity_filter_to_diagnostics`; `repair_feedback::feedback_rendering::tests::retaining_feedback_preserves_report_and_exact_artifact_identity`. `report_evidence::test_counts::tests::counting_keeps_captured_buffers_and_metadata_when_parsing_fails`; [bounded dispatcher regression](../../tests/init/stack.rs) `rust_check_dispatch_preserves_outcomes_on_a_bounded_stack`. |

The dispatcher regression runs real generated Rust checks through failed, repaired
and zero-test states on a 768 KiB thread in an isolated child process, with a
180-second child deadline. It catches the previous stack-overflow counterexample
without changing the original native init regression, Windows stack settings or
required gates. The thread size is a regression-fixture allowance, not a universal
stack guarantee. The summary-parsing unit test independently verifies retained
stdout/stderr buffer identities, process metadata and parsing-failure behavior.

The audit includes snapshot selectors, worktree/Git acquisition, history,
materialization/input guards, delivery archives, path confinement, declaration
and syntax processing, command scheduling, network decoding and report ownership.
Existing bounds remain relevant: four snapshot I/O workers, per-file/tree limits,
joined scoped workers, cancellation-held permits, regular-file and symlink checks,
and immutable input/delivery digests. The new tests exercise the changed paths;
the complete stable suite and architecture evidence cover integration boundaries.

Runner cancellation retains its Unix process-group / Windows Job boundary.
`runner::tests::timeout_kills_descendants_and_does_not_wait_for_inherited_pipes_forever`
and `cancelling_the_future_kills_descendants` exercise ordinary descendants.
They do not prove containment of a Unix descendant that starts another session
or group. Native Windows CI is separate evidence. Cooperative deadline checks
also cannot forcibly interrupt an OS filesystem call already in progress.

Performance observations must name the compared source revisions, fixture size,
command, build mode and measured quantity. Do not turn diagnostic benchmarks into
timing pass thresholds or infer production benefit from synthetic unit fixtures.
Stable checks, >=90% line coverage, Miri and ASan remain distinct required records;
this matrix states coverage, not an assertion that those runs have completed.

### Bounded before/after observations

The baseline is `bafce79` (`origin/main` before this audit); the comparison uses
this audit's working-tree implementation. Both use an unoptimized development
library built with `cargo build --lib` and standalone Rust harnesses linked by
`rustc --edition=2024 <source> -L dependency=target/debug/deps --extern qualitygate=<rlib> --extern serde_json=<rlib> -o <temporary-binary>`.
Each cell is one observation on the same environment, not a timing threshold or
a claim about real-repository latency. Times exclude compilation.

| Fixture / measured operation | Size | Before (ms) | After (ms) |
| --- | ---: | ---: | ---: |
| Reverse prerequisite chain / `Plan::build` | 500 checks | 598.207 | 10.712 |
| Reverse prerequisite chain / `Plan::build` | 1,000 checks | 2,364.111 | 18.604 |
| Reverse prerequisite chain / `Plan::build` | 2,000 checks | 11,180.592 | 42.008 |
| `comment-language` evaluation | 2,000 lines | 145 | 11.221 |
| `comment-language` evaluation | 4,000 lines | 560 | 21.292 |
| `comment-language` evaluation | 8,000 lines | 2,206 | 42.421 |

The plan fixture declares `c0..cN-1`, each check depending on the next, and the
final check has no prerequisites. All use argv `["git", "--version"]`; the full-profile
plan is measured without executing commands. The comment fixture is `src/a.rs`
containing repeated `// comment\n`, all lines added, with `language: english`.

A separate `source-pattern` amplification fixture contains 9,000 `x\n` lines
and one Rust prohibited pattern formed by repeating `a?` 256 times. Previously
it completed with 9,000 records and about 12.9 MB of diagnostic JSON. The bounded
implementation returns blocked with no verdict, 5,839 retained records and
8,388,430 serialized bytes (within 8 MiB). Check identifiers differ between the
two harnesses, so the old byte size is intentionally approximate. This fixture
demonstrates failure behavior at the cap, not a finding-count compatibility
promise once evidence is incomplete.

First-level business-module ownership is verified by
`architecture_business_modules_preserve_capability_and_dependency_boundaries`
and `architecture_module_graph_is_acyclic_and_respects_owners` in
`tests/quality/architecture.rs`. The first checks pure-domain I/O rejection,
interface I/O delegation, forbidden domain-to-application dependencies and
unregistered business modules. The second scans the actual production graph, including
compatibility facades, and writes `target/architecture/report.json` and its DOT
graph with source digests and file/line evidence. Existing Cargo integration
contracts retain historical API imports; Bazel separately compiles and tests
capability owners from the same business-owned files. Stable checks, full
selfcheck, 90% line coverage and the full snapshot gate remain required.

`architecture_keeps_snapshot_scope_and_input_boundaries_acyclic` tests allowed
and forbidden dependencies for snapshot scope, planning, check input preparation,
and policy validation. The production graph check applies the same dependency
rules. `check_workflow_paths_preserve_public_module_identity` checks historical
imports in Cargo and Bazel `//:check_workflow_compatibility_test`.
[Verified export tests](../../tests/delivery.rs) bind archive contents to the
passing check and require failed, incomplete, quick, and filtered checks to leave
the destination without a delivery artifact.

Adapter decomposition additionally uses
`architecture_adapter_features_cannot_depend_on_cli_or_orchestration` to reject
upward imports from first-level adapter features. The layout test
`architecture_source_layout_has_consistent_names_and_no_empty_directories`
checks snake_case names, folder-backed `mod.rs` modules, flat compatibility
facades and removal of role-wrapper and empty source directories. Existing adapter parser, malformed/oversized report, syntax,
project-fact and CLI integration suites retain their assertions after relocation.

The Miri workflow lists all pure `feature::module::` prefixes in
`jobs.miri.env.PURE_DOMAIN_MODULES`; `architecture_business_ownership_inventory_is_unique_and_miri_covers_pure_modules`
compares this inventory with every module assigned to the pure owner. The five
shards are `evolution`, `pilot-base`, `pilot-versions`, `feedback` and
`other-domain`. The `feedback` shard runs all feedback projection tests. The host
compiles `tests/quality/miri_inventory.rs` with rustc. Each job lists the entire
Miri library test binary once and matches module prefixes from the start of each
qualified name. Each job uploads discovery (`miri-all-<shard>.txt`), the
selection (`miri-tests-<shard>.txt`) and bounded stdout for each finished
process (`miri-run-<shard>-<lane>.log`) independently from stable and ASan.
A partial log or a plan alone does not prove successful execution.

The `evolution` job runs in one process. The other jobs distribute names
round-robin between at most two processes within the same 40-minute budget.
In `pilot-versions`, alternate modules reverse their sorted name order first
so leading audits in even-sized modules can run in parallel. The feedback
suite exercises the maximum byte budget in its own test using the same dense
report as the smaller budgets.
Each process receives a nonempty `--exact` selection and runs one test thread.
The host checks the individual names, passing outcomes, totals and filtered
count against the plan. Shell `pipefail` and explicit waits propagate failures
of both Cargo and the verifier. A changed libtest format requires review. Each
listing or execution stream is limited to 4 MiB, discovery to 10,000 tests and
each process to 128 KiB of name arguments. Run `cargo test --locked --test quality miri`
for the membership, input limit and receipt rejection tests. This native check
does not replace execution under Miri.
