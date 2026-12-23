# Requirement-to-test evidence

[简体中文](../../zh/04-contributor-guide/03-requirements-to-test-evidence.md) · [Volume index](README.md)

The normative requirements live in
[CodeSpec requirements](../../../codespec/requirements/qualitygate-cli.md).
This chapter is the stable evidence index; it replaces date-stamped
implementation ledgers and phase-by-phase progress notes. Test names identify
repeatable repository evidence, not production deployment or pilot acceptance.


## Rust and Shell rule packages

For issue #100, `enabling_rust_or_shell_selects_only_its_own_language_package` in
`tests/rule_management.rs` verifies independent selection, rejection of a
shared-only policy naming a moved rule, and the selected rule's asset origin.
`tests/issue12_rules.rs`, `tests/issue13_rules.rs` and
`tests/internal_language_rules.rs` exercise discovery and findings through the CLI.

## Added-source syntax and configuration

- `tests/issue10_rules.rs::sleep_recognizes_executable_calls_in_eight_languages_without_matching_examples` checks eight grammars, other text, malformed inputs and explicit regexes.
- `tests/issue11_rules.rs::added_python_rules_follow_aliases_and_exclude_documentation_and_local_names` checks aliases, local names, documentation, continuation lines, modified-file exclusion and finding locations.

## Added-file artifact checks

[ARTIFACT-01–04](../../../codespec/requirements/artifact-hygiene.md) map to
the following tests and fixtures.

| Contract | Repeatable evidence |
| --- | --- |
| Opt-in shared rules and CLI results | `tests/artifact_hygiene.rs::artifact_rules_are_discoverable_and_opt_in` checks discovery and defaults. `binary_extension_and_content_findings_block_added_files` verifies suffix and content findings with file-level JSON and gate exits. |
| Scope, exceptions and acquisition | `retained_media_obeys_rule_local_allow_paths` in `tests/artifact_hygiene.rs` covers retained media with and without a rule-local exemption. `size_warnings_are_distinct_from_snapshot_limits` checks size warnings and the `doctor` acquisition diagnostic. `only_added_snapshot_paths_are_classified` checks the change-kind boundary. |
| Bounded detection | Unit tests in `builtin_rules::artifact_hygiene::tests` exercise suffix comparison, byte-prefix classification, sample truncation, and incomplete execution under limits. |
| Bundled defaults | `issue77-binary-pass`, `issue77-binary-fail`, `issue77-size-pass` and `issue77-size-fail` run in the minimal, typical and stress selfcheck suites with independent golden outcomes. |

## Java deprecation guards

`JAVA-DEPRECATION-01` uses `tests/java_deprecation.rs` to compile a project
against a replacement JAR. Unchanged source uses of deprecated classes,
interfaces, annotations and members block delivery, and compilation failure
leaves the gate incomplete. `JAVA-DEPRECATION-02` uses
`tests/java_forbidden_annotation.rs` to verify that PMD resolves a configured
annotation type, allows a different type with the same short name, and still
blocks findings reported by PMD as suppressed.
The `java-deprecation` CI matrix runs both on JDK 8, 17 and 21.

The Rust, C/C++, and Go analyzer tests in `tests/clippy_ratchet.rs`,
`tests/c_family_ratchet.rs`, and `tests/golangci_ratchet.rs` cover unchanged
consumers after provider changes. `tests/language_deprecation.rs` exercises
typed ESLint on JavaScript and TypeScript and ShellCheck on legacy Bash
syntax. `tests/python_deprecation.rs` runs PEP 702 cases with Pyright.

## Task evidence and delivery

The [acceptance requirements](../../../codespec/requirements/agent-acceptance-evolution.md#8-任务证据与交付判据)
link independent checks to an observed result on the selected snapshot.

| Requirement | Repeatable evidence |
| --- | --- |
| HAR-01, JUNIT-EVIDENCE-02 | `tests/execution/junit_counts.rs::named_junit_cases_bind_task_delivery_to_exact_report_identities` checks substitution, duplicates, skipped and disabled cases, verdicts and ZIP export. |
| HAR-02 | `tests/rule_management.rs::import_boundary_cli_distinguishes_declared_forbidden_and_uncovered_imports` compares optional and required gaps with the same confirmed error. `unverified_producer_diagnostics_cannot_become_blocking_findings` checks invalid state transitions. |
| HAR-03 | `tests/decision_envelope.rs::delivery_eligibility_is_opt_in_and_matches_the_exporter` compares check, feedback and the exporter. `feedback_eligibility_rejects_rebound_scope_and_pending_conflicts` checks inconsistent claims after recomputing the ID. |
| HAR-04 | `tests/feedback.rs::minimum_feedback_budget_shows_the_single_repair_and_its_source` and `feedback_envelopes_keep_repair_pointers_under_partial_budget_pressure` verify limits and pointers. `unused_bytes_keep_incomplete_reasons_acceptance_and_deferred_replays` and `named_junit_cases_bind_task_delivery_to_exact_report_identities` check restored context at 4096 bytes. `bounded_feedback_removes_only_the_rows_needed_and_never_splits_argv` exercises decimal boundaries and intact commands. `delivery_replay_is_reinstated_only_when_escaped_bytes_fit` covers UTF-8 and JSON escaping. `bounded_feedback_discloses_the_first_omission_and_keeps_the_timeout_visible` checks one-byte pressure, verified shapes and gap priority. |
| HAR-05 | `tests/quality.rs::authored_inventory_keeps_new_and_indexed_files_but_excludes_ignored_receipts` covers tracked, visible, ignored and materialized inputs. |
| HAR-06, JUNIT-EVIDENCE-02 | `tests/execution/junit_counts.rs::junit_flaky_budget_counts_cases_per_report_and_requires_coherent_attempts`, `tests/execution/report_counts.rs` and `tests/test_effectiveness.rs::execution_gaps_and_non_assertion_failures_never_establish_effectiveness` cover retries, overflow and incomparable attempts. |
| HAR-07 | `projection_maps_task_items_to_their_own_commands_without_executing_them` and `tests/quality/skill_package.rs::skill_capability_examples_match_runtime_validation` exercise task binding and the published example. |
| HAR-08 | `report_evidence::sarif_output::tests`, `sarif_distinguishes_incomplete_checks_and_report_level_gaps_after_filtering` and `tests/rule_management.rs` check URIs, fingerprints, display filters and failures. |
| HAR-09 | `tests/benchmarks.rs::independent_plan_checks_large_inventories_in_input_order` and `wide_junit_matches_only_requested_cases_and_preserves_policy_order` check 10,000 independent obligations and 20,000 suites with 256 targets. |
| HAR-10 | `report_evidence::test_counts::tests::every_cargo_suite_must_be_consistent_and_complete` and `tests/execution/report_counts.rs::cargo_stdout_must_support_a_successful_process_exit` cover contradictory and truncated summaries, counter overflow, raw logs, zero execution and a failing suite with exit zero. |
| HAR-11 | `tests/cli.rs::unfiltered_json_is_the_saved_report_while_display_filters_leave_the_original_intact`, `feedback_rejects_inconsistent_sources_invalid_artifacts_and_rebound_counts`, `sealed_identity_keeps_the_original_empty_id_wire_format`, `tests/feedback.rs`, `junit_empty_failure_messages_keep_the_case_identity_or_assertion_text` and `tests/delivery.rs::missing_and_file_export_destinations_explain_the_gap_without_writing` check byte identity, preview integrity, empty messages and destination errors. |
| HAR-12 | `normalized_diagnostics_share_one_limit_and_keep_the_bounded_prefix` and `report_batches_account_for_existing_rows_separators_and_cutoffs` exercise aggregate limits across files, retained artifacts, incomplete counts and the final replay budget. |
| HAR-13 | `tests/junit_live.rs` runs the actual Skill task with pytest in the producer CI job. `tests/sarif.rs::exported_sarif_round_trips_literal_messages_and_rejects_filtered_clean_views` and `qualitygate_reimport_requires_the_original_gate_and_entire_finding_inventory` require location and text fidelity, a matching decision and counts, and reject filtered or legacy views without evidence. |
| HAR-14 | `pytest_module_launches_require_counts_without_guessing_script_arguments` tests option boundaries. `tests/junit_live.rs::module_and_console_pytest_require_evidence_even_with_a_successful_exit` compares absent evidence, all skipped and a real pass. `cargo_stdout_must_support_a_successful_process_exit` preserves independent populations. `missing_case_keeps_other_findings_only_when_the_producer_exit_is_valid` checks evidence after declared and unexpected exits. |
| HAR-15 | `capture_and_preflights_preserve_whitespace_at_the_repository_boundary` tests the three readers. `revision_pins_expire_between_acquisitions_and_cannot_be_raw_tree_arguments` covers moved refs and nonempty history. `tests/delivery.rs::trailing_space_selects_the_requested_repository_for_check_and_zip` checks two neighboring repositories and the actual ZIP contents. |
| HAR-16 | `visible_counts_are_separate_and_controls_cannot_create_another_result_row` and `junit_flaky_budget_counts_cases_per_report_and_requires_coherent_attempts` cover both human formats, original JSON and retry counts with and without a blocking limit. |
| HAR-17 | `benchmark_populations_and_nearest_rank_are_fixed` and `samples_with_different_inputs_or_missing_evidence_are_rejected` in `examples/guardrail_cli_benchmark.rs` check the fixture, percentile and original evidence. The [paired CLI comparison](01-development-and-quality-gates.md) checks the evidence for each measured run. |
| HAR-18 | `junit_retry_headers_reconcile_cases_and_attempts_per_suite`, `junit_rejects_partial_or_mixed_attempt_headers_and_forged_retry_metadata` and `tests/execution/junit_counts.rs` check counters, thresholds and retained XML. `tests/maven.rs::surefire_retries_keep_case_counts_distinct_from_attempt_counters` runs Surefire 3.5.4 in the Maven job. |
| HAR-19 | `tests/delivery_scope.rs` covers `content_pinned_delivery_recheck_refuses_changed_bytes_while_default_follows_worktree`, `pinned_feedback_and_envelopes_refuse_stale_inputs_before_producers_run` and `expected_content_digest_requires_the_canonical_sha256_spelling`. |
| HAR-20 | `cargo_subcommands_stop_before_another_commands_arguments` and `test_tasks_require_counts_without_interpreting_script_values_or_exclusions` verify command boundaries. `maven_options_cannot_select_or_hide_test_goals` covers project, profile and path arguments alongside real goals. `tests/execution/report_counts.rs::cargo_alias_requires_execution_while_program_arguments_stay_opaque` and `tests/node_junit_live.rs::node_and_package_tests_require_real_case_evidence` use real Cargo and Node 24. |
| HAR-21 | `required_cases_cannot_borrow_another_assertion_from_the_same_file`, `required_counterexamples_are_optional_bounded_and_within_test_paths`, `required_counterexamples_need_an_active_change_before_either_execution` and `per_file_and_per_case_diagnostics_share_one_output_budget` check comparison, policy, selection and limits. `selected_file_counts_are_ordered_and_unselected_failures_still_block_current` verifies sorted file totals and failures outside the selection. `tests/test_effectiveness.rs::an_unrelated_counterexample_cannot_qualify_the_required_case_for_delivery` checks task and policy evidence, feedback and ZIP eligibility. `skill_capability_examples_match_runtime_validation` verifies the paired example. |
| HAR-22 | `skill_operations_match_the_executable_and_policy_requirements` compares documented capabilities with the CLI and strict policy loader. `tests/junit_live.rs::skill_task_rejects_missing_skipped_and_failed_orders_with_real_pytest` exercises the actual task, a missing runner on Unix, verified ZIP bytes and an independent SQLite read after three submissions. The weak-assertion control must expose an extra row even after a nominal pass. |
| HAR-23 | `repair_feedback::feedback_verification::tests` checks planned identities, summaries and recoverable blockers. `offline_receipt_reproduces_raw_and_enveloped_feedback_without_a_repository` covers filtering and both protocols. `tests/feedback.rs` checks relocated archives, original exits, substitutions, byte limits, task and path selection. `feedback_task_identity_ready_flag_and_retained_commands_must_match_the_source` and `tests/decision_envelope.rs` cover resealed contradictions and exported schema validation. |
| HAR-24 | `tests/command_applicability.rs::task_tool_inputs_are_protected_before_selection_and_shared_by_doctor_and_check` checks a literal PDF name, a decoy, staged and worktree digests, quick selection and explicit exclusions. `active_policy_requires_live_trust_and_rollback_authorizes_exact_current_state` and `preparation_rejects_changed_parent_unauthorized_evaluator_and_resource_budget` cover archived tasks and policy comparison. |
| HAR-25 | `tests/agent_host.rs::ambiguous_or_stale_agent_output_cannot_mutate_the_target_or_authorize_a_delivery` checks the original bytes and recorded stdout. `rejected_and_stale_replacement_messages_leave_the_original_file_untouched` and `usage_preview_keeps_the_latest_completed_turn_separate_from_failed_and_large_events` cover nested items, overlapping turns, messages after completion and bounded usage. `delivery_requires_current_receipt_policy_scope_snapshot_and_recomputed_complete_checks` rejects inconsistent plans, summaries and decisions. |
| HAR-26 | `report_gate::tests::project_diagnostics::project_mode_keeps_unchanged_callers_and_checks_all_locations_before_filtering` and `project_mode_requires_diagnostics_in_both_policy_and_actual_input` cover scope, invalid sources and mixed reports. `affected_membership_preserves_finding_order_and_duplicate_occurrences` checks set lookup. `tests/clippy_ratchet.rs::skill_project_policy_rejects_a_deprecated_use_in_an_unchanged_consumer` checks the shipped policy, raw Clippy finding, control, repair and ZIP in the live job. `repeated_locations_validate_each_range_against_its_original_snapshot` checks repeated files, invalid ranges, relative and absolute forms, and rename sides. |
| HAR-27 | `report_gate::tests::embedded_separators_cannot_shift_baseline_credit_across_fields` checks the legacy fingerprint and line moves. `tests/report_sources.rs::different_symbol_and_message_boundaries_cannot_borrow_a_pass_from_the_base` checks both raw reports, retained fields, delivery refusal and a matching control. |
| HAR-28 | `projection_maps_task_items_to_their_own_commands_without_executing_them` checks mixed report modes, paths, thresholds and environment names. `tests/agent_contracts.rs::task_evidence_uses_the_selected_snapshot_without_injecting_values_or_running_probes` compares the staged and worktree contracts, prompt digests and excluded values. |
| HAR-29 | `tests/quality/miri_inventory.rs` checks exact, disjoint module selection, bounded discovery and same-count substitution in execution receipts. `architecture_business_ownership_inventory_is_unique_and_miri_covers_pure_modules` checks ownership. Compare each Miri job log with its uploaded plan. |
| HAR-30 | `tests/feedback.rs::offline_replay_rejects_rebound_verification_claims_even_with_a_matching_digest` changes six claims in a real report and updates both the preview and the digest. `delivery_requires_current_receipt_policy_scope_snapshot_and_recomputed_complete_checks` denies host authorization on a missing or invented boundary. |
| HAR-31 | `offline_replay_binds_the_actual_delivery_and_both_exclusion_inventories` replays a real delivery with default and explicit exclusions. `selected_changes_and_resource_exclusions_must_form_disjoint_complete_inventories` checks 15 inconsistent variants. `selection_limits_follow_empty_delivery_exclusions_and_observed_project_reports` checks the applicable scope notes. |
| HAR-26, CLI | `tests/report_sources.rs::project_diagnostics_on_unchanged_files_block_export_and_malformed_reports_stop_the_check` follows an unchanged diagnostic through path feedback, an empty delivery, mixed input, invalid location and repair. |

## Production incident guards

The [IG-01–20 matrix](../../../codespec/requirements/production-incident-guards.md) links each control to its observation boundary. Reproduce [crash, heap, descriptor and boundary cases](../../../codespec/test/production-incident-native.md), [publication and configuration models](../../../codespec/test/production-incident-models.md), and [syntax, historical regressions and owner dependency cycles](../../../codespec/test/production-incident-regressions.md). Additional experiments verify [reachable retention and retry amplification](../../../codespec/test/production-incident-retention-and-retry.md) and [capacity limits during configuration updates](../../../codespec/test/production-incident-capacity.md).

## Public review knowledge pack

`REVIEW-PACK-01`: `tests/issue64_rules.rs` verifies opt-in warning behavior, language scope,
file/line evidence, parameter rejection and repair; the three issue64 selfcheck suites retain
independent pass/fail goldens. `tests/review_pack.rs` consumes the shipped cards and obligations
through schema/source validation, independent fixture adoption, role selection and stale-input
handling. Documentation and Skill packaging gates cover published assets. Instruction projection
is not semantic verification; these tests do not establish concurrency or lifetime correctness.

## Clean contract maintenance

The following tests cover [CLEAN-01–11](../../../codespec/requirements/clean-contracts.md).

| Contract | Repeatable evidence |
| --- | --- |
| Framework independence and CLI compatibility | `cli_dispatch::cli::tests::schema_exports_are_json_without_repository_or_configuration_discovery` checks offline routing. `tests/init/stack.rs` runs the dispatcher on a 768 KiB stack. `cli_dispatch::value_parsers::tests`; `architecture_rejects_cli_framework_and_path_io_in_pure_owners` and the full production-source graph. |
| Shared language/pattern constraints and diagnostic ownership | `rule_catalog::rule_parameters::tests`, `rule_catalog::rule_guidance::tests`, config parameter/catalog tests, adapter rule tests, `tests/issue64_rules.rs` and full selfcheck. Invalid direct-adapter C/C++ import patterns remain incomplete. |
| Exact canonical identities | `content_digest::tests`, `net::tests::maximum_provider_body_preserves_decoded_values_and_exact_wire_identity`, attestation public-key digest assertions and policy binding tests. |
| Single package inventory and typed fixture registry | `tests/selfcheck.rs`, config selfcheck/catalog-asset tests and same-checkout corpus comparison; independent goldens are not generated from actual evaluator output. |
| Root resolution at the blocking boundary | `check_preflight::repository_root::tests`, `paths::tests::repository_roots_keep_native_resolution_and_errors`, Unix symlink-root test and architecture regression fixtures. |
| Portable fixture preconditions | Policy/agent-host fixtures create canonical temporary roots and preserve exact committed CRLF bytes; CLI tests inspect index bytes. Command/probe tests separately assert Unix content tampering and Windows write denial followed by attribute invalidation. `env::tests` covers 4,096/4,097 variables and 1 MiB/+1 byte using the same digest function as the live inherited-environment test. |
| CLEAN-08 · Version and source contracts | [Public library tests](../../../tests/rule_api_compatibility.rs) distinguish blocked inputs, real violations and a passing V1 direct file call. They exercise reserved names, duplicate syntax/tool names, a constant assertion, absent bindings and the existing `for_source` API. |
| CLEAN-09 · Acquisition and moved tests | `every_selector_shares_entity_and_byte_allowances_with_the_next_source`, `a_declared_project_capability_needs_current_facts_even_for_an_empty_v1_selection` and `moved_tests_keep_the_matched_baseline_declaration_when_equal_bodies_reorder` cover shared limits, snapshot mismatch and test identity. [Operator tests](../../../tests/operators.rs) retain fixed findings on exhaustion, compare V3/V4 path sets to independent Rust sets and check that a decisive operand cannot hide a later budget error. |
| CLEAN-10 · V4 producer coverage | `producers_require_explicit_dependencies_and_exact_scope_and_measurement`, `metric_sources_check_the_contract_and_validate_records_before_filtering` and `clone_source_filters_preserve_both_locations_and_refuse_broader_acquisition_claims` cover both sides of the selection contract. |
| CLEAN-11 · Schema publication and syntax dispatch | `published_family_resolves_each_pinned_schema_and_rejects_unsupported_versions` compares documents and digests. `syntax_dispatch_rejects_unknown_ids_and_wrong_languages_before_scanning`, [language cases](../../../tests/internal_language_rules.rs) and [selfcheck](../../../tests/selfcheck.rs) cover registration and independent expected outcomes. |
| CLEAN-12 · Expression evidence | [Cross-version cases](../../../tests/operators.rs) cover the 64th observation, root, nested path replacements, source indices after filtering and lexical scope. [Budget tests](../../../src/qualitygate/rule_engine/scalar_collections_tests.rs) check omitted counts, location lookups and the final deadline. [V4 tests](../../../src/qualitygate/rule_engine/operators_v4_tests.rs) cover exact thresholds and related locations. |
| CLEAN-13 · File inventory | `file_inventory_assertions_cannot_be_skipped_by_a_delta_selection` covers invalid delta scopes and adjacent line limits for V1–V4. `file_selection_distinguishes_missing_changed_bytes_from_deletions_and_exclusions` distinguishes missing evidence from deletions and exclusions. |
| CLEAN-14 · Executable declarations | [Public API tests](../../../tests/rule_api_compatibility.rs) compare V1–V4 reports and serialized catalogs after restoration. They reject mismatched IDs, missing or conflicting definitions and malformed assertions. A separate control preserves the legacy V1 direct selector. |
| CLEAN-15 · V2 reuse and fresh facts | [Catalog tests](../../../src/qualitygate/rule_catalog/execution_catalog.rs) check allocation identity, release and missing programs. `prepared_v2_uses_fresh_facts_and_a_new_policy_even_for_the_same_id_and_version` changes both the policy and the files. `parallel_v2_selections_bind_patterns_by_rule_id_in_live_and_frozen_catalogs` runs two rules with opposite outcomes concurrently. [V4 acquisition](../../../src/qualitygate/rule_engine/custom_rules/expression_v4_tests.rs) alternates valid, stale and partial evidence. |
| CLEAN-16 · Shared walk | [Operator tests](../../../tests/operators.rs) independently count 16 operations, 31 scanned bytes and 26 materialized bytes in a decided branch. They accept 100,000 steps and reject 100,001. Membership checks distinguish booleans and adjacent integers above 2⁵³. A true branch cannot hide mixed types or a field read from a scalar. [Pure V4 tests](../../../src/qualitygate/rule_engine/assertion_v4.rs) inject a deadline partway through nested bindings and check both origins on a fresh run. The V3 and V4 adapter suites charge preparation time even on reuse. |
| CLEAN-17 · Catalog lifetime | [Catalog tests](../../../src/qualitygate/rule_catalog/execution_catalog.rs) check sharing and bounded restoration. [Parallel and editable rules](../../../tests/rule_api_compatibility.rs) change selectors, snapshots, count bounds and required paths. [V2 conversion tests](../../../tests/operators/v3.rs) compare the legacy decoder and check resource limits. [Nested conversions](../../../src/qualitygate/rule_catalog/operator_v3_tests.rs) retain operand names and argument indices on rejection. |
| CLEAN-18 · Expression coverage | [Operator tests](../../../tests/operators/v3.rs) compare the exercised operator set with each published V2–V4 schema and run both entry points. [Source tests](../../../src/qualitygate/rule_catalog/operator_tests.rs) stop at the first invalid name or the seventeenth source. |
| CLEAN-19 · Field availability | [Public API tests](../../../tests/rule_api_compatibility.rs) cover empty commits, scope declarations and nested variables. [CLI tests](../../../tests/rule_authoring.rs) check the pointer to a rejected operand, pattern or language without adopting the declaration. |
| CLEAN-20 · Producer coverage | [V4 evidence tests](../../../src/qualitygate/rule_engine/custom_rules/expression_v4_tests.rs) exercise acquisition bounds on empty metric reports, filtered and missing records, duplicate pairs, digest format, shared producers and per-source budgets. [Normalization tests](../../../src/qualitygate/tool_evidence/normalization_tests.rs) reject ambiguous same-line clone endpoints. |
| CLEAN-21 · Snapshot inventory | [Inventory tests](../../../src/qualitygate/tool_evidence/inventory_tests.rs) vary ranges, methods, module prefixes and cache inputs. [Collection tests](../../../src/qualitygate/tool_evidence/collection_validation.rs) check physical lines, byte limits and deadlines with an empty inventory. |
| CLEAN-22 · Repeated membership | [Membership tests](../../../tests/operators/membership.rs) cover 4,096 queries, outer bindings, observation order, long text and the scan limit. [V3 tests](../../../src/qualitygate/rule_engine/operators_v3_tests.rs) catch fields missing in later rows. [V4 tests](../../../src/qualitygate/rule_engine/operators_v4_tests.rs) check exact decimals and changed inputs. |

Coverage, Bazel and the final snapshot report supplement these focused tests.
They do not turn heuristic review signals into semantic proof. Stable local
checks and nightly Miri/ASan results are recorded separately.


## Skill guidance and design review

[SKILL-GUIDANCE-01–09](../../../codespec/requirements/skill-guidance.md) separate
instruction routing, deterministic rule evidence and contextual principle review.
The [research record](../../../knowledge/best-practices/engineering-standards/guides/skill-contracts.md)
maps the original gaps to four cards and their executable limits.

| Requirement | Evidence and boundary |
| --- | --- |
| Modes and one verification owner | `tests/quality/skill_package.rs` checks real Markdown-link reachability and the canonical initialization/final-check contract rather than requiring duplicate instructions in every document. |
| Runtime-only and explicit selection | `tests/quality/skill_startup.rs` executes packaged examples with the real CLI: no repository/configuration for runtime-only mode, separate configuration inspection, preserved explicit executable/assets, failure distinctions and platform selection. Native platform evidence remains separate.  `tests/cli.rs` checks the plain and JSON version output outside Git. |
| Four source-bound design cards | `tests/review_pack.rs` consumes the original public pack and design pack through exported schema/source bindings, optional unadopted defaults, fixture adoption, selected roles, stale inputs and relocation. It proves instruction handling, not semantic design quality. |
| Init and final evidence invariants | `tests/init.rs` covers custom configuration, selected policy refs, index/commit availability and malformed inputs; `tests/feedback.rs` preserves full-report scope, snapshot/policy binding, pending acceptance and incomplete execution through repair feedback. |
| Skill workspace | `tests/quality/skill_startup.rs` exercises packaged setup and isolated runs in a target path containing spaces. `tests/rule_authoring.rs` verifies that a draft in the workspace generates the project rule at its contracted path. |
| Principle coverage and agent behavior | Independent forward testing uses requested and adjacent tasks, retaining prompt, Skill revision/runtime/model, action trace, raw artifacts and outcome. This evidence is recorded separately; package/schema success is not a behavioral result. |
| Development evidence | [Repository documentation task](../../../qualitygate/tasks/documentation.yaml) selects the actual documentation tests. `tests/agent_contracts.rs` exercises task injection. Run `cargo test --locked --all-features --test coverage coverage_thresholds_use_exact_counts_before_rounding_percentages -- --exact` for IG-12 and its adjacent control. For delivery, record PR Checks and Bazel results for the release SHA. |
| Rule compatibility on upgrade | `tests/custom_rules.rs::upgraded_cli_keeps_the_reviewed_v1_project_rule_without_migration` loads the v1.7.3 fixture in its existing rule directory, checks passing and violating inputs, verifies the project files are unchanged and rejects a changed rule with the old review. |

The four samples are optional, unadopted, instruction-only obligations. Neither
their projection nor a review's conclusion changes the deterministic gate.
Record forward-test and final-check results only after execution; absent traces
remain unverified. The mapping above is an acceptance inventory, not a claim
that all listed checks or model behaviors have already passed.

## Skill and rule evidence boundaries

[SKILL-BOUNDARY-01–07](../../../codespec/requirements/skill-rule-boundaries.md)
address demonstrated syntax false positives and instructions that replace selected
inputs or overstate scope. The [research record](../../../knowledge/best-practices/engineering-standards/guides/skill-rule-boundaries.md)
separates primary sources, local Bash help and repository counterexamples.

| Requirement | Repeatable evidence and limit |
| --- | --- |
| Versioned SQL/Shell operand boundaries | `builtin_rules::language_syntax::tests::{sql_formatting_distinguishes_python_operators_from_database_placeholders, shell_brackets_are_checked_only_in_test_commands, shell_assignment_review_uses_command_position_instead_of_physical_lines, shell_traps_check_signal_operands_instead_of_action_text, bounded_comparison_recovery_cannot_hide_other_syntax_errors}`; `tests/issue12_rules.rs::{shell_spacing_and_traps_respect_shell_operand_boundaries, shell_syntax_recovery_is_specific_and_invalid_evidence_stays_incomplete}`; `tests/issue16_rules.rs::sql_query_review_accepts_bound_parameters_and_reports_actual_formatting`. Syntax signals do not prove query safety or complete shell correctness. |
| Frozen version-1 compatibility | `builtin_rules::language_syntax::tests::frozen_v1_review_definitions_keep_their_original_source_pattern_behavior` round-trips 20 version-1 definitions and preserves their old matcher outcomes. New catalog definitions advance to version 2 without weakening severity or requiredness. `tests/selfcheck.rs::full_corpus_runs_real_evaluators_and_keeps_negative_cases_green_only_on_golden_agreement` checks the original 36 outcomes and the selected versions and verdicts of 78 additional fixtures for the 13 migrated rules. `selfcheck::fixture_execution::tests::builtin_observations_preserve_selected_definition_versions_for_every_execution_outcome` verifies version propagation for passing, violating and incomplete observations. |
| Active/ref/local authority and repairable initialization | `tests/policy_promotion.rs::only_independent_signed_exact_validation_can_activate_a_policy_and_history_is_immutable` preserves signed-active source/trust with missing local/default and alternate configuration paths, without creating either file. `tests/init.rs::{explicit_policy_reference_never_suggests_local_initialization, snapshot_guidance_depends_on_local_policy_and_selection, unreadable_or_malformed_configuration_does_not_suggest_init}` retains reference/snapshot/error distinctions. |
| Captured lookup versus delivery findings | `tests/file_contracts.rs::cli_file_contracts_distinguish_complete_lookup_from_delivery_findings` contrasts historical missing/overlong files in CLI full and core repository scope, selected deletions/changes and path feedback. Whole-repository obligations need additional adequate evidence. |
| Existing rule packages and runtime capability | `tests/custom_rules.rs::{private_rule_runs_on_java_and_python_with_stable_diagnostics_and_snapshot_isolation, project_rule_directory_is_loaded_from_selected_policy_snapshot}`; `tests/quality/skill_startup.rs`; `tests/operators/v3.rs`. These prove their executable contracts; preservation/migration and legacy/no-install decisions need separate forward traces. |
| Sealed nondefault pilot controls | `pilot_acceptance::pilot_contracts::tests::v6::v6_preserves_nondefault_sealed_controls_and_uses_the_selected_stop_limit` preserves a 1+1 mix and limit 3, accepts the third attempt's verified progress, retains incomplete overall evidence and rejects post-seal mutation. |
| Feedback and provider execution scope | `tests/feedback.rs::compact_feedback_retains_full_unfiltered_evidence_and_pinned_delivery_commands`; `tests/agent_host.rs::consuming_agent_receives_the_current_prompt_on_start_and_repair_before_immutable_delivery`; `tests/judgment_provider.rs::advisory_provider_retains_original_gate_and_binds_calibrated_warning_evidence`. Feedback rendering does not invoke a model; host/provider execution does not replace the original gate. |

This is an acceptance mapping, not a full-check or forward-test pass record.
Record final snapshot checks and independently retained behavioral traces after
execution; omitted platforms and incomplete runs remain explicit gaps.

## Native syntax review rules

`NATIVE-SYNTAX-01` maps to `builtin_rules::native_syntax::tests` (syntax shapes,
comments/literals, unrelated names, numeric macros, malformed/oversize/expired
parsing) and `tests/issue18_rules.rs` / `tests/issue19_rules.rs` (CLI opt-in,
language restrictions, braces, modified headers, changed-line selection,
parse failures, path exclusion, rejected regex overrides). The issue18/19
fixtures and independent goldens run the same evaluator in all three selfcheck
suites. Syntax evidence is not semantic compiler evidence.

## Snapshots, initialization and acquisition

The resource/concurrency audit also has a focused [CodeSpec validation record](../../../codespec/test/README.md).

| Requirement area | Principal repeatable evidence |
| --- | --- |
| Release version, packaged Skill and published website links | `tests/quality/site.rs::pages_site_links_resolve_and_match_the_release_version`, `pages_workflow_deploys_only_the_static_site_from_main`; `tests/quality/skill_package.rs::skill_package_contract_is_complete_and_matches_the_cli_version`; documentation link and bilingual-book gates in `tests/quality/documentation.rs` |
| Snapshot selectors, execution, reports, and exit semantics | `tests/cli.rs`, `tests/execution.rs`, `tests/policy.rs`, native domain tests |
| YAML-EXPANSION-01: pre-allocation expansion budgets, UTF-8 accounting, aliases, mapping keys, depth, preserved failures and recovery | `check_planning::yaml_budget::tests`; `tests/doctor/yaml.rs`; `tests/rule_authoring.rs::expanded_rule_yaml_is_rejected_before_generation_and_preserves_inputs`; `tests/policy_promotion.rs::external_yaml_trust_expansion_is_rejected_before_policy_store_access` |
| YAML-SCALAR-WORK-01: pre-resolution scalar text budget, numeric aliases, nested anchor costs, keys/tags, encodings and diagnostic locations | `check_planning::yaml_scalar_work::tests`; numeric cases in the YAML-EXPANSION-01 configuration, task, rule and external-trust regressions above |
| [EVO-02-04](../../../codespec/requirements/agent-acceptance-evolution.md) · optional candidate-content check | [`tests/delivery_scope.rs`](../../../tests/delivery_scope.rs) · `content_pinned_delivery_recheck_refuses_changed_bytes_while_default_follows_worktree` exercises the advertised recheck on an edited worktree under the same Git base. A mismatch returns exit 2 before report persistence or delivery export. The unpinned command checks the edited files. `expected_content_digest_requires_the_canonical_sha256_spelling` rejects malformed pins. |
| SNAP-RENAME-01: deterministic one-to-one rename sources, surplus additions and unmatched deletions | `snapshot::tests::rename_sources_are_consumed_once_in_path_order`: text/binary/empty content, retained originals and modes; `tests/delivery_scope.rs::surplus_rename_copies_remain_added_and_subject_to_delivery_rules`: worktree/staged/path/diff findings and repair; `tests/benchmarks.rs::duplicate_content_rename_storm_consumes_each_old_path_once`: 18,000 identical sources plus an added copy; existing acquisition timeout tests remain required |
| SCOPE-INDEX-01: borrowed operation-local scope index with unchanged aliases, current-key priority and feedback semantics | `snapshot::scope_index::tests`: comparison with single-call decisions, duplicate aliases, public snapshot mutation and a 2,000-change/5,000-unchanged-path inventory; existing delivery, report and coverage integration targets |
| HISTORY-WORK-01: batched 8 MiB message capture and shared 60-second declaration history deadline | `snapshot::messages::tests`: Git order, UTF-8 encoding, newline/NUL behavior, malformed framing, commit count and aggregate bytes; `snapshot::history::tests`: pre-execution and final-completion deadlines, interning and charge-before-decode; `snapshot::git::tests::expired_git_parsing_stops_before_returning_partial_inputs` |
| Initialization and capability gaps | `tests/init.rs` |
| XML-DISCOVERY-01: bounded advisory Maven discovery, isolated metadata gaps and preserved policy | `check_planning::discovery::maven_manifest::tests`: exact 32-level/100,000-node boundaries, literal markup, malformed XML and namespaces; `tests/init/maven_xml.rs`: retained input digests, missing-policy candidates, existing-policy bytes, other projects and recovery |
| CONFIG-FILE-01: bounded regular configuration/discovery inputs, preserved missing-policy semantics and no publication after invalid input | `config::tests::configuration_file_size_budget_is_inclusive_and_precedes_parsing`; `tests/init.rs::fifo_configuration_is_rejected_without_initialization_or_replacement`, `fifo_ignore_file_blocks_discovery_before_candidate_publication` (Unix); existing unreadable/malformed-policy regressions |
| RULE-ASSET-01: aggregate actual-byte accounting, inclusive byte/file limits and regular asset targets | `rule_catalog::catalog_assets::tests`: 1 MiB/256 boundaries, stable order, regular/special symlink targets and zero-length metadata; `tests/selfcheck.rs::underestimated_asset_lengths_are_incomplete_before_parsing_and_recover_after_repair`: Linux procfs bytes exceed the allowance before parsing, structured incomplete selfcheck and restored rule/corpus identity |
| Reuse only embedded standards and validate every snapshot | `rule_catalog::catalog::scenario_tests::only_embedded_standards_are_shared_across_catalog_loads` rejects a malformed replacement with the same path and byte count. |
| Large-file test overlays, protected capacity authorization, escaped human guidance | `tests/test_effectiveness.rs::raised_file_budget_reaches_both_test_effectiveness_executions`; `tests/policy_validation.rs::protected_file_capacity_is_bounded_authorized_and_used_for_both_policies`; `report_evidence::render::tests::preflight_guidance_escapes_controls_without_changing_json_paths` |
| Oversized acquisition stays incomplete and reports actual bytes plus the minimum retry budget | `fixtures/golden/stress.json`: `snapshot-oversized` pins the acquisition diagnostic; the incomplete outcome and 2 MiB default are unchanged |
| First-run formats, advisory HEAD/worktree preflight, explicit large-file capacity and unchanged policy semantics | `tests/init.rs::first_run_errors_honor_formats_and_show_an_action`, `init_preflights_tracked_ignored_and_untracked_large_files_without_reading_content`, `init_retains_incomplete_preflight_and_cannot_recommend_an_unsupported_budget`; `tests/large_repository.rs::legacy_large_blobs_are_acquired_explicitly_without_hiding_policy_or_source_changes`, `raised_file_budget_preserves_full_snapshot_bytes_and_digest_under_path_filtering`; `snapshot::git::tests::explicitly_permitted_large_blobs_use_nonempty_bounded_batches` |
| Missing-policy guidance, literal command arguments, explicit policy references and safe Windows path display | `tests/init.rs::first_run_errors_honor_formats_and_show_an_action`, `missing_custom_configuration_is_carried_into_the_command` (executes returned arguments with spaces/apostrophes), `explicit_policy_reference_never_suggests_local_initialization`, `snapshot_guidance_depends_on_local_policy_and_selection`, `unreadable_or_malformed_configuration_does_not_suggest_init`; `paths::tests::displays_ordinary_windows_paths_without_verbatim_prefix` (Windows) |
| DIST-04 Skill configuration prerequisite, automatic init, failure stop and post-init recheck | `tests/quality/skill_package.rs::skill_initialization_contract_requires_auto_init_stop_and_recheck` checks entry metadata, read-only bootstrap examples, initialization boundaries and operational instructions |
| DIST-05 Skill paths, native runtime selection and read-only startup | `tests/quality/skill_startup.rs` executes packaged Bash/PowerShell examples against the real CLI with space-containing paths, custom configuration, PATH fallback, preserved/invalid asset overrides and missing/malformed configuration; Linux also tests non-Linux asset selection. Package and initialization contracts remain in `tests/quality/skill_package.rs`. |
| Large-repository acquisition and performance bounds | `tests/large_repository.rs`, `tests/benchmarks.rs`, `tests/policy_performance.rs` |

## Rules, policy and tool evidence

| Requirement area | Principal repeatable evidence |
| --- | --- |
| Capability dependencies | `architecture_development_diagrams_match_permitted_dependencies` compares both development diagrams with the permitted edges. `architecture_module_graph_is_acyclic_and_respects_owners` checks observed dependencies and records source digests and locations. |
| Combined typed coverage | `combined_coverage_counts_escaped_bytes_before_merging_each_report` checks the exact fit and one-byte overrun. `combined_coverage_enforces_the_real_thirty_two_mib_limit` checks the production limit. `overlapping_coverage_cannot_feed_typed_facts_or_erase_later_reports` checks independent findings after overlap. |
| Check input, snapshot scope, command applicability, and verified delivery boundaries | `architecture_keeps_snapshot_scope_and_input_boundaries_acyclic` tests allowed and forbidden references. `architecture_module_graph_is_acyclic_and_respects_owners` applies the same checks to production sources. `check_workflow_paths_preserve_public_module_identity` checks legacy Rust imports in Cargo and Bazel `//:check_workflow_compatibility_test`. `active_policy_requires_live_trust_and_rollback_authorizes_exact_current` verifies rejection when captured protected paths differ from the active policy. [Doctor](../../../tests/doctor.rs), [resource scope](../../../tests/delivery_scope/resources.rs), [command applicability](../../../tests/command_applicability.rs), and [verified export](../../../tests/delivery.rs) cover the workflow behavior. |
| GRAPH-WORK-01: indexed iterative prerequisite traversal and stable policy ordering | `check_planning::dependencies::tests`: first-eligible equivalence, cycles/unknown/repeated prerequisites, a 10,000-node reverse chain, profile closure, pending checks and disabled prerequisites; existing `check_planning::trigger_selection::tests` and `tests/command_applicability.rs` |
| Rule implementation boundaries and existing Rust API | `architecture_rejects_rule_engine_dependencies_on_builtin_implementations` checks direct and legacy-path references. `architecture_keeps_trailer_analysis_independent_of_rule_evaluation` allows trailer analysis to import shared declaration fields and rejects dependencies on evaluation. `architecture_checks_exact_public_rule_compatibility_exports` verifies the old rule facade. [Shared compatibility fixture](../../../tests/rule_api_compatibility.rs) checks historical rule paths and diagnostics in Cargo and in Bazel `//:rule_api_compatibility_test`. |
| BUILTIN-WORK-01: shared 10,000-record/8 MiB reservation and 30-second analysis deadline | `builtin_rules::dispatch::builtin_limits_tests`: expanded diagnostic bytes, structural count, shared parallel reservations and multiline changed ranges; `report_evidence::diagnostic_budget::tests::builtin_workers_reject_expired_deadlines_before_retaining_findings`; `rule_engine::markers::tests`: indexed adjacency, marker boundaries and 2,000 distinct entities |
| FACT-WORK-01: schema 1/2/3 fact acquisition includes repeated marker declarations and local selector budgets | `rule_engine::custom_rules::selection::tests::every_rule_version_bounds_repeated_marker_declaration_bytes`, `selectors_without_an_external_budget_still_reject_excess_subjects`; existing shared named-source and incomplete acquisition tests |
| COMMAND-SCOPE-01: opt-in language/path/input command selection, preserved dependencies and conservative global-input invalidation | `application::tests::command_selection_precedes_environment_and_prerequisite_checks` checks skip and blocker precedence with no process launch. `check_planning::trigger_selection::tests`; `tests/command_applicability.rs`: isolated Git repositories, mixed languages, selectors, old/new paths, empty delivery, unchanged defaults, policy changes, dependencies, path feedback and incomplete execution; `c_headers_activate_both_c_and_cpp_consumers` verifies conservative `.h` header selection |
| SYNTAX-REUSE-01: per-check bounded syntax facts and built-in declared-language defaults | `source_analysis::syntax::cache::tests`; `builtin_rules::structure_rules::tests::declared_builtin_languages_avoid_unrelated_syntax_without_overriding_policy`, `shared_syntax_facts_preserve_cross_file_moves_and_rule_diagnostics`; existing `tests/issue9_rules.rs`, `tests/custom_rules.rs` and syntax/entity-change unit tests preserve findings, malformed-input failures and cross-file moves |
| IMPORT-BOUNDARY-01: declared and forbidden syntax imports, uncovered languages and incomplete execution | `tests/rule_management.rs::import_boundary_cli_distinguishes_declared_forbidden_and_uncovered_imports` asserts the full CLI decision, exit code, diagnostic classification and blocked language in an isolated Git repository. `import_boundary_cli_modes_keep_counts_and_require_language_coverage` covers mode overrides. `import_boundary_cli_schema_agrees_with_description_and_preserves_project_schema` checks both schema exports. Unit tests cover scope, grouped imports and the shared deadline. |
| RULE-LANGUAGE-78 project rule language registration, capability subsets and rejection before entity selection | `tests/rule_authoring.rs::project_rule_language_and_syntax_capabilities_agree_across_cli_entry_points` covers validation, generation, catalog reads and check preflight. `named_project_rule_sources_share_the_syntax_declaration_contract` covers V3/V4 named sources. `rule_engine::custom_rules::scenario_tests::syntax_declaration_gaps_block_rules_that_bypass_the_catalog` distinguishes invalid declarations from a valid rule with zero matching entities. |
| ARCH-GRAPH-01 Snapshot-bound dependency cycles, edge permissions, unresolved ratio, budgets, delivery attribution and frozen replay | `tests/dependency_graph.rs`, `builtin_rules::dependency_graph`, `builtin_rules::graph_cycles`, `source_analysis::graph_imports`, `source_analysis::graph_rust`, `policy_lifecycle::validation_workflow` |
| ARCH-MAP-01 snapshot-bound mapping for moves and edited moves, independent field errors, v1/v2 preflight, and frozen policy assets | `tests/architecture_coverage.rs`, `tests/policy_candidates.rs`, `tests/doctor.rs`, `architecture_model::inventory::tests`, `policy_lifecycle::policy_loading::tests` |
| CONSTRAINT-01 source-bound inventory, adoption, snapshot coverage and explicit gaps | `tests/constraint_coverage.rs`; `constraint_coverage::constraint::tests` |
| RULE-OUTPUT-01: bounded diagnostic records, serialized bytes and replay expansion | `report_evidence::diagnostic_budget::tests`; `tests/custom_rules/output_budget.rs`: v1/v2/v3 incompleteness, retained findings, expression/fixed allowance and repair |
| OPERATOR-01 strict v2 composition, complete facts, shared budgets and bounded source observations | `tests/operators.rs`; `rule_catalog::operator::tests`; `rule_engine::operators_v2::tests`; existing `tests/rule_authoring.rs` and `tests/custom_rules.rs` preserve v1 |
| OPERATOR-01/02 and V4 full-depth paths, exhaustive branches and observation counts | `tests/operators.rs::full_depth_paths_retain_argument_indices_even_in_decided_boolean_branches`, `examples/operator_benchmark.rs::operator_benchmark_checks_complete_outcomes_for_both_verdicts` |
| V3 and V4 retain source-relative indices and clear inner bindings when siblings reuse a variable | `tests/operators.rs::sibling_bindings_keep_source_relative_indices_and_release_inner_names` |
| V3 and V4 compare borrowed and computed text by content and restrict previews to paths | `borrowed_and_computed_text_compare_by_content_and_only_paths_have_previews`, `missing_previews_are_bounded_and_do_not_echo_general_strings` |
| OPERATOR-SET-01: bounded indexed set operations, first origins/order, exact Unicode equality, duplicates and complete empty operands | `tests/operators/v3.rs::v3_file_correspondence_scales_without_relaxing_shared_budgets`; `rule_engine::operators_v3::tests`: membership oracle, stable observations, 20,000 duplicate scalars, small left/large right subsets, unused-index avoidance and index work/scan exhaustion |
| OPERATOR-SET-01/02 V3 and V4 ordered projections, 4,096 source files, repairs, backward jumps, repeated 4,000-byte values and unchanged budgets | `tests/operators/v3.rs::ordered_file_sets_report_all_missing_counts_and_repair_within_the_same_budget`, `ordered_sets_keep_duplicates_and_recover_from_late_inversions`, `ordered_prefix_includes_odd_tails_without_reordering_equal_origins`, `reversed_sets_still_fit_the_previous_operation_budget`, `ordered_index_charges_comparisons_and_only_allocates_needed_buffers`, `ordered_lookup_keeps_long_repeated_values_within_the_scan_budget`, `nearby_probes_keep_the_predecessor_of_repeated_gaps` |
| OPERATOR-SET-02 V3/V4 anchored path replacement, stable difference, bounded missing paths and dimensional checks | `tests/operators/v3.rs::{anchored_paths_and_missing_origins_agree_across_both_operator_versions, anchored_and_set_operations_are_strict_about_shapes_and_scalar_types}`, `set_operations_agree_with_a_linear_oracle_across_index_thresholds`, `empty_and_invalid_inputs_cannot_bypass_evaluation_errors`, `rule_engine::scalar_collections::tests`, `rule_catalog::operator_v4::tests::difference_preserves_measurement_dimensions_for_later_operators` |
| OPERATOR-02 | `tests/operators/v3.rs` (via `tests/operators.rs`): named source correspondence, unchanged tests, staged/path scope, source/policy changes, schema/generation compatibility, missing facts and exhaustion; `rule_catalog::operator_v3::tests` and `rule_engine::operators_v3::tests`: lexical typing, projection, set operations, UTF-8, provenance and shared budgets; `rule_engine::custom_rules::selection::tests`: shared acquisition limits, reservations before copying and inherited syntax deadlines; `v3_acquisition_exhaustion_keeps_prior_violations_and_never_claims_complete_inputs`: incomplete acquisition retains fixed findings. |
| TFA-A03 · Exact decimal ordering | [Decimal tests](../../../src/qualitygate/tool_evidence/decimal_tests.rs) compare signs, zeros, matching prefixes, 38-digit coefficients and scales through 18. [V4 tests](../../../src/qualitygate/rule_engine/operators_v4_tests.rs) distinguish projected measurements differing only at the eighteenth decimal place. |
| TFA-02/03/04/05: typed V4 facts, exact observations and declared producer dependencies | `rule_catalog::operator_v4::tests`, `rule_catalog::tool_source_validation::tests`, `rule_engine::operators_v4::{tests,regression_tests}` cover closed fields, dimensions, decimal thresholds, scope validation, complete empty collections and bounded lexical/set work. `rule_engine::custom_rules::expression_v4::tests` covers both clone locations, 0.80/0.82 acquisition limits, malformed or missing evidence and per-rule envelope/record budgets. `gate_execution::workflow::fact_workflow_tests` runs a real generic producer once for two rules, preserves producer pass versus consumer violation, forces needed dependencies and rejects stale/undeclared facts. These are engineering fixtures, not native-tool effectiveness or production adoption evidence. The `fanout_{1,10,100}_consumer*` cases run one producer over 128 metrics and verify each threshold verdict. `project_dependencies_share_only_declared_groups_in_publication_order` checks shared allocation identity and order. `architecture_rejects_forbidden_dependencies_in_each_supported_reference_form` covers imports, aliases, re-exports and direct calls. |
| Built-in and project rules | `tests/issue9_rules.rs` through `tests/issue20_rules.rs`, `tests/custom_rules.rs`, `tests/rule_authoring.rs` |
| OPERATOR-PORTABLE-01: Python/TypeScript file correspondence without language runtimes | `tests/operators/portable.rs::python_and_typescript_lambdas_need_only_the_cli_and_git` (Unix, via `tests/operators.rs`): Git-only child `PATH`, runtime absence, schema validation, unchanged counterparts, violations, snapshot changes and stale source bindings; this does not execute project tests or prove Windows runtime isolation |
| Built-in parameter contracts | `descriptor_names_defaults_and_schema_properties_stay_in_sync` checks ordered names, absent and null defaults, and exported schemas. `invalid_builtin_settings_report_the_first_actionable_problem_in_order` checks which configuration error is reported first. |
| Rule validation under a signed policy | `policy_dispatch_keeps_signed_transition_and_lifecycle_evidence_separate_from_proposals` checks the trust fields and payload before and after promotion. Invalid drafts fail and missing inputs stay incomplete. |
| Rule categories, mutation, candidates, promotion, and lifecycle | `local_and_archived_edits_agree_on_changes_retries_and_invalid_parameters` compares both stores after edits, retries and invalid input. `parameter_edits_collect_distinct_roots_and_allow_sibling_prefixes` checks that only edited parameter groups override defaults. See also `tests/rule_management.rs`, `tests/policy_categories.rs`, `tests/policy_candidates.rs`, `tests/policy_promotion.rs`, `tests/policy_lifecycle.rs`. |
| File contracts and independent test counterexamples | `tests/file_contracts.rs`, `tests/test_effectiveness.rs` |
| Maven, Python, compatibility, coverage, and SARIF adapters | `tests/maven.rs`, `tests/python.rs`, `tests/compatibility.rs`, `tests/coverage.rs`, `tests/sarif.rs` and explicit live variants |
| SARIF-EXPANSION-01: cumulative reference text, borrowed logical names, bounded retained locations and serialized results | `report_evidence::tool_reports::sarif::tests`: duplicate/cross-run logical references, escaped symbols and repeated URI tables; `report_evidence::json_budget::tests`: exact and escaped JSON budgets; `tests/sarif.rs::excessive_location_expansion_is_incomplete_preserves_inputs_and_recovers`: incomplete delivery, retained raw evidence, unchanged inputs and recovery |
| REPORT-EXPANSION-01: bounded diagnostic retention across files and JSON escaping | `report_evidence::tool_reports::diagnostic_budget_tests`: ESLint, Checkstyle and PMD shared paths, aggregate files and escaping; `report_evidence::json_budget::tests`: rejection before append; `tests/diagnostic_expansion.rs`: incomplete evidence, raw bytes/digests, preserved inputs and recovery to ordinary violations or pass |
| REPORT-SOURCE-01: shared indexed path resolution with exact-path precedence and unique suffixes | `report_evidence::report_sources::tests`: component boundaries, Unicode, isolated current/base inventories and exhaustive equivalence; existing `report_evidence::report_gate::tests`: line ranges, rename and affected scope; `tests/report_sources.rs`: diagnostic/coverage mapping, ambiguity, retained evidence and repair |
| REPORT-RENAME-01: indexed baseline renames after original-source validation | `report_evidence::report_sources::tests::baseline_rename_*`: unchanged/copy paths, Unicode, empty results, first target and one-step mapping; `report_evidence::report_gate::tests::baseline_line_validation_precedes_rename_mapping_to_a_longer_current_source`; `tests/report_sources.rs::renamed_baselines_validate_original_lines_preserve_evidence_and_recover`: incomplete baseline range, retained raw evidence, rename multiplicity and repair |
| PYTHON-METADATA-01: regular installed metadata, bounded file reads and incomplete producer evidence | `gate_execution::python_install::tests`: exact 2 MiB boundary, oversized files, directories and symlink confinement; `tests/execution/python_metadata.rs`: bounded child CLI with FIFO/socket/directory/oversized producer outputs, retained artifacts, blocked dependents and regular-file recovery; live pip remains in `tests/python.rs` |
| REPORT-COUNT-01: checked totals across test and coverage reports, retained evidence and blocked dependents | `report_evidence::report_gate::tests::matched_entity_totals_reject_overflow_across_test_and_coverage_reports`; `tests/execution/report_counts.rs` |
| JUNIT-EVIDENCE-01: shared suite/outcome validation, optional ordinary metadata, retained contradictory reports and blocked dependents | `report_evidence::tool_reports::tests::junit_validates_optional_counters_in_every_suite`, `junit_rejects_contradictory_outcomes_and_detached_records`, `junit_nested_summaries_count_each_case_once`; `report_evidence::tool_reports::test_cases::tests`; `tests/execution/junit_counts.rs`: incomplete versus violation, retained bytes/digest and recovery |
| XML-DEPTH-01: iterative element-depth limit before recursive report parsing | `xml_parsing::document::tests`: exact 32-level boundary, rejected 128/2,000/50,000 levels and literal markup; `report_evidence::tool_reports::tests::xml_reports_reject_excessive_nesting_before_tree_parsing`: all six XML report formats; paired JUnit unit tests and `tests/execution/junit_counts.rs`: retained oversized-depth evidence and blocked dependents |
| XML-ADAPTER-01: shared depth/node bounds across five Maven and compatibility entrypoints | `xml_parsing::document::tests`: exact 100,000-node boundary; `maven_analysis::project_model::tests::manifest_and_effective_model_obey_xml_depth_and_node_limits`, `maven_analysis::dependency_usage::tests::usage_model_obeys_xml_depth_and_node_limits`, `compatibility_verification::verifier::tests::compatibility_and_inventory_obey_xml_depth_and_node_limits`; `tests/execution/maven_xml.rs` and `tests/compatibility/xml_limits.rs`: retained raw bytes/digests, blocked dependents and recovery |
| XML-ATTRIBUTES-01: per-element and document attribute budgets before tree parsing | `xml_parsing::document::tests` and `check_planning::discovery::maven_manifest::tests`: exact 1,024/100,000 limits, namespaces, literal text and counter reset; report, paired JUnit, Maven, usage and compatibility unit tests verify every XML route; `tests/init/maven_xml.rs` and `tests/execution/junit_counts.rs`: gaps, preserved policy/artifacts, blocked dependents and recovery |
| XML-NAMESPACE-01: shared pure namespace-work budget before XML parsing | `xml_parsing::xml_budget::tests`: exact budget, checked arithmetic, stack bounds and sibling accounting; `xml_parsing::document::tests::xml_namespace_work_bounds_inherited_scopes_and_qualified_names` and `check_planning::discovery::maven_manifest::tests::discovery_namespace_work_bounds_scope_expansion_and_name_resolution`: expansion, lookup and ordinary repeated declarations; XML route tests, `tests/init/maven_xml.rs` and `tests/execution/junit_counts.rs` preserve gaps, evidence and recovery |
| COVERAGE-THRESHOLD-01: exact count decisions, inclusive decimal thresholds, optional branches and empty inventories | `report_evidence::coverage::tests`; `tests/coverage.rs::coverage_thresholds_use_exact_counts_before_rounding_percentages` |
| LCOV-SUMMARY-01: source-specific declared/observed counter diagnostics, retained raw evidence and incomplete verdicts | `report_evidence::tool_reports::tests::lcov_sections_merge_by_identity_and_validate_source_summaries` covers all four counters after a valid source section; `tests/coverage_llvm_live.rs::rust_lcov_reports_require_measured_branches_and_consistent_source_summaries` uses the pinned LLVM exporter in the separate `coverage-producers` job. |
| OUTPUT-INPUT-01: reject normalized report/project input collisions before preparation, static preflight, baseline protection, fresh reports and producer launch integrity | `tests/execution/preparation.rs`; stale-report regressions in `tests/cli.rs` and `tests/execution.rs` |
| OUTPUT-PATH-01: canonical output-name uniqueness, separate baseline inventory, preserved aliases and no duplicate report counting | `config::tests::report_output_names_are_unique_after_normalization_without_rewriting_policy`; adjacent baseline/project unit tests; `tests/execution/output_aliases.rs` |
| SHARED-EXECUTION-01: base-derived scope binding, shared immutable inputs/digests, isolated workspaces and replacement detection | `snapshot::tests::derived_baseline_preserves_binding_and_isolates_shared_execution_inputs`: base/current digest binding, rejection of equal-length content changes during guard creation and permanent invalidation; `snapshot::input_guard::tests`; `tests/ratchet.rs`; `tests/compatibility.rs` |
| SHARED-EXECUTION-01 ordered input batches, literal policy paths and unchanged wire digest | `dynamic_batches_preserve_indices_and_report_the_first_failed_path`, `literal_bootstrap_preserves_untracked_and_deleted_inputs_and_full_inventory`, `streamed_verification_matches_the_original_wire_identity` |
| SHARED-EXECUTION-01 shared Git blobs, per-tree limits, deterministic renames and framed digests | `shared_objects_keep_paths_modes_and_independent_tree_budgets`, `sha256_listings_share_bytes_and_duplicate_paths_are_rejected_per_side`, `ordered_merge_matches_path_lookup_and_first_available_rename`, `tree_digests_match_serial_framing_for_empty_and_mode_only_changes` |
| SHARED-EXECUTION-01 Git batch framing and bounded stdout allocation | `preflight_bounds_bytes_and_file_counts_before_acquiring_content`, `explicitly_permitted_large_blobs_use_nonempty_bounded_batches`, `stdout_reservation_neither_truncates_replies_nor_raises_stream_limits` |
| SHARED-EXECUTION-01 fresh comparison of all source bytes, modes, refs, scope and exclusions | `final_comparison_rereads_all_paths_and_preserves_scope_and_failures`, `final_comparison_checks_index_modes_and_reresolves_commits_with_identical_files`, `final_source_revalidation_blocks_stale_results_even_when_the_command_passed` |
| CONFIG-FILE-01 independent policy bootstrap and execution catalogs | `capture_and_execution_resolve_fresh_catalogs_and_preserve_declarations`, `all_policy_entry_points_reject_invalid_layout_and_unresolvable_builtins` |
| EXECUTABLE-FILE-01 fresh command and tool identities, independent logs and failed probes | `repeated_programs_keep_every_probe_and_reject_conflicting_identities`, `successful_probe_retains_exact_output_identity_and_snapshot_inputs_on_each_side` |
| HAR-17 staged and worktree full delivery timing with checked evidence | [Paired snapshot benchmark](../../../examples/guardrail_cli_benchmark/snapshots.rs), `snapshot_samples_reject_changed_inputs_skipped_probes_and_shared_logs`, [reproduction commands](01-development-and-quality-gates.md) |
| SHARED-EXECUTION-01 Linux workspace observation, fallback and command boundaries | `snapshot::input_events::tests`, `adjacent_commands_reject_replacements_and_writes_through_external_aliases`, `large_command_workspace_blocks_a_mutating_probe_and_all_followers`, `adjacent_commands_share_frozen_dependencies_but_keep_their_own_evidence` |
| SHARED-EXECUTION-01 staged and worktree full checks, independent probe logs and worker delays | `tests/large_repository.rs::full_profile_keeps_each_probe_and_independent_log_for_many_inputs`, `handoff_age_includes_worker_wait_and_intervening_checks_cancel_reuse`, `adjacent_commands_must_reprobe_tool_pins_and_recheck_output_paths`, `native_commands_require_fresh_invocation_parser_and_coverage_evidence` |
| SYNTAX-REUSE-01 complete symbol sets, negative lookups, eviction and work limits | `complete_symbol_sets_only_prove_absence_on_exact_inputs`, `candidates_preserve_nested_changed_tokens_and_the_full_work_budget` The Go workload in `examples/syntax_benchmark.rs` checks identical ordered fingerprints for five rules across 64 files in `sparse_go_reuse_preserves_every_finding_and_its_order`. |
| Diagnostic ratchets | `tests/ratchet.rs`, language/tool-specific ratchet targets, `tests/c_family_ratchet.rs` |
| RATCHET-EVIDENCE-01: retain current file/stdout reports after baseline failure, preserve both errors and block dependents | `tests/ratchet.rs::ratchet_retains_current_file_and_stdout_reports_when_baseline_fails`: both baseline-dependent modes, multiple current reports, combined failures and recovery; `ratchet_baseline_failures_timeouts_mutation_and_tool_mismatch_are_incomplete`: retained bytes/digests across baseline execution and identity failures |
| INPUT-PROTECTION-01: Windows shared readers, rejected in-place writes and replacements, permanent attribute invalidation, bounded handles and release on constructor failure/drop | `snapshot::input_guard::tests`: restored in-place write counterexample, sharing violations, overlapping guards, existing writers and failed initial inspection; `snapshot::tests`; `check_preflight::doctor_context::tests::exhausted_shared_budget_and_invalid_guard_never_start_another_probe`; `tests/selfcheck.rs`; `.github/workflows/windows-snapshot.yml` |
| INPUT-PROTECTION-01: producer refusal preserves verified inputs, nonzero exit and raw sharing-error evidence; actual attribute mutation invalidates coverage, baseline and paired test executions | `tests/coverage.rs::native_coverage_repairs_preserve_raw_reports_and_reject_inconsistent_or_absent_evidence`; `tests/ratchet.rs::ratchet_baseline_failures_timeouts_mutation_and_tool_mismatch_are_incomplete`; `tests/test_effectiveness.rs::execution_gaps_and_non_assertion_failures_never_establish_effectiveness` |

## Agent and task acceptance

| Requirement area | Principal repeatable evidence |
| --- | --- |
| ASYNC-WORK-01: command futures on the heap, blocking response/test-summary parsing and report rendering without evidence changes | `net::tests::maximum_provider_body_preserves_decoded_values_and_exact_wire_identity`; `report_evidence::render::tests::report_output_preserves_evidence_and_limits_severity_filter_to_diagnostics`; `repair_feedback::feedback_rendering::tests::retaining_feedback_preserves_report_and_exact_artifact_identity`; existing CLI, feedback, decision-envelope and host integration targets; `report_evidence::test_counts::tests::counting_keeps_captured_buffers_and_metadata_when_parsing_fails`; [bounded dispatcher regression](../../../tests/init/stack.rs) `rust_check_dispatch_preserves_outcomes_on_a_bounded_stack` |
| AGENT-01 — Source-bound consuming-agent obligations, scoped Prompt projection, stale/missing evidence and conflict handling | `tests/agent_contracts.rs`; `domain/agent_contract.rs` scope unit test |
| AGENT-HOST-01 — Consuming-agent injection, repair/resume/handoff, unsupported controls, forged reports, policy changes, immutable delivery and canonical output confinement | `tests/agent_host.rs`; `tests/delivery.rs`, including `equivalent_repository_paths_cannot_bypass_delivery_confinement`; `tests/agent_loop.rs` verifies the repair fixture consumed the complete prompt; `runner::tests::closed_stdin_is_incomplete_even_when_the_child_exits_successfully` preserves failed input delivery; pure `domain/agent_host_tests.rs` |
| Tasks, manual acceptance, provenance, and Git trailers | `tests/manual.rs`, `tests/provenance.rs`, `tests/case_provenance.rs`, `tests/git_trailers.rs` |
| Agent feedback and bounded repair loop | `tests/feedback.rs`, `tests/agent_loop.rs`, explicitly invoked repair/live targets |
| FEEDBACK-WORK-01: deferred diagnostic JSON construction with preserved greedy selection | `repair_feedback::feedback_projection::tests::smaller_later_members_and_checks_survive_an_exhausted_inventory`: skip an oversized member, retain a smaller later one and a shorter later check, keep independent timeout evidence and exact omission counts; existing feedback unit/integration tests preserve UTF-8 truncation, report pointers, commands, filtering and gate authority. Performance comparisons require source-bound measurements separate from semantic regression tests. |
| Pilot sealing, authorization, evidence, and acceptance | `tests/pilot_*`, `tests/pilot_seal/v8.rs` through `v10.rs`, native pilot domain tests. `v9_execution_receipts_cannot_reuse_initial_or_model_evidence` checks cross-type digest reuse. `v9_execution_window_includes_the_observed_second_and_rejects_overflow` checks the inclusive millisecond boundary and overflow. |
| Decision envelopes and optional judgment | `tests/decision_envelope.rs`, `tests/judgment_provider.rs` |

## Documentation and distribution

| Requirement area | Principal repeatable evidence |
| --- | --- |
| TEST-ISOLATION-01: fixture Cargo outputs cannot share the parent build cache | `tests/pilot_baseline.rs::cargo_fixture_builds_ignore_parent_target_directory` replays real defect/repair/refactor assertions and verifies the parent cache remains untouched |
| Architecture, documentation, site, and Skill release | `tests/quality/architecture.rs`, `documentation.rs`, `site.rs`, `skill_package.rs` |
| CI-NODE-01: Node 24 action runtime with explicit npm cache opt-out | `eslint-project` in `.github/workflows/pr-checks.yml` runs the real ESLint ratchet and repair test; `.github/workflows/release.yml` uses the same setup inputs. `tests/quality/skill_package.rs` validates release packaging; it does not execute publication. |
| CI-WINDOWS-01 and macOS target coverage | `tests/quality/gates.rs::documentation_repository_integration_gate_covers_cargo_targets` checks the native partition against Cargo metadata. Compare full and ignored-only `--list` output per target with `--all-targets`. All four jobs per platform and both Windows shell preflights must pass. Cancellation remains incomplete. |
| PR queue order and independent failure evidence | `tests/quality/gates.rs::slow_pr_gates_queue_immediately_and_format_failure_keeps_short_checks_runnable` checks dependencies, format and integration commands and cancellation conditions. Compare workflow creation with job start and finish times. |
| DIST-01 release ordering | `tests/quality/gates.rs::release_builds_wait_for_every_parallel_gate_and_only_pushes_publish` checks the dependency graph. Run the release workflow in dry-run mode and check the archive inventory with intact, incomplete and truncated archives. |
| CI-ARTIFACT-01: Node 24 evidence uploads and static Pages delivery | `tests/quality/site.rs::pages_workflow_deploys_only_the_static_site_from_main` binds the site path and hidden-file exclusion; `tests/quality/skill_package.rs` checks packaging. Actual architecture/coverage uploads, three-platform `.github/workflows/selfcheck.yml` artifacts and `.github/workflows/pages.yml` deployment require separate execution evidence. |
| CI-INVENTORY-01: integration target discovery follows Cargo | `tests/quality/gates.rs::documentation_repository_integration_gate_covers_cargo_targets` compares the repository policy with bounded, offline Cargo metadata and rejects target omissions or filtering. `qualitygate.yaml` and the CI `rust-integration` job use a literal `*` target selector; real execution and `--list` inventories verify the selected tests. Ignored tests require their documented environments and separate execution. |

Rule regression tests retain positive, negative, malformed-input, boundary,
and incomplete-evidence cases. Report-adapter tests separately cover parser
normalization and real producer invocation; an unavailable live producer is not
represented as passing integration evidence.

## Evidence interpretation

Pilot fixtures prove the machine contracts for plan sealing, source artifacts,
run order, stopping rules, per-attempt model/execution records, old-schema
compatibility, and v10 nonfinancial thresholds. They do not supply the declared
real-task inventory, external owner/reviewer signatures, observation window, original
provider logs, or human benefit measurements.

For a change, link each requirement to the narrowest pure/unit test and an
integration counterexample where appropriate. Record unsupported platforms,
unavailable tools, performance environment, and all incomplete results. The
current Git commit and gate report—not a historical prose status line—identify
what was actually verified.

## Delivery scope and evidence identity

| Behavior | Repeatable evidence |
| --- | --- |
| Selector-derived delivery, immutable context, exclusions, empty delivery and unlocated command failures | `tests/delivery_scope.rs`; selector recheck argv preserves the verification digest and rejects the removed scope option. |
| Separate inputs for differing policy exclusions, within the two-tree budget | `tests/policy_validation.rs`; equal exclusions retain independently executed parallel checks. |
| Content digests cannot replace scope-bound verification identities | `tests/decision_envelope.rs`; round-trips check/feedback on every platform and distinguishes two path filters over identical bytes. |
| Effective/configured coverage modes and empty denominators | `tests/coverage.rs`; explicit live JaCoCo/ESLint comparisons retain delivery versus reusable-core repository contracts. |
| No-production-change applicability uses retained context | `tests/test_effectiveness.rs`. |
| Historical versus changed findings, retained multiplicity in either producer order and producer errors | `tests/sarif.rs`, `tests/execution.rs`, `report_evidence::report_gate::tests`. |
| Unavailable repository replay is omitted while delivery recheck remains executable | Feedback unit tests and `tests/decision_envelope.rs`. |

## Runtime and preflight

| Requirement | Unit / pure evidence | Integration / platform evidence |
| --- | --- | --- |
| ENV-39-01/02: offline fingerprint, requirements and parser diagnostics | `check_planning::runtime_validation::tests`, `check_preflight::readiness_contracts::tests` | `tests/doctor.rs`: offline capabilities/schema and compatibility counterexamples |
| ENV-39-03: exact plan and environment requirements | `check_planning::plan::tests` | `tests/doctor.rs`: dependency expansion, task environment, missing/empty values, staged/diff/policy selection; `tests/policy_promotion.rs`: active signed policy |
| ENV-39-04: static execution boundary and bounded probes | `check_preflight::doctor_context::tests` | `tests/doctor/probes.rs`: timeout, overflow, empty version, changed script/input/policy and secret output |
| ENV-39-05: exact per-side budgets | `snapshot::selected_preflight::tests` | `tests/doctor/budgets.rs`: base-only oversize, 2/8 MiB, above maximum, total bytes, protected exclusions, index and truncation |
| ENV-39-06: preflight protocol and executable next steps | `check_preflight::readiness_contracts::tests` | `tests/doctor.rs` schema validation and replay of suggested argv |
| ENV-39-07: packaged workflow, compatibility and native shells | `tests/quality/skill_package.rs` | `pr-checks.yml` complete native Windows target partition with debug assertions/overflow checks enabled and debug symbols omitted; PowerShell/Git Bash steps with paths containing spaces |
| DOCTOR-56: bounded summaries, retained private temporary reports, original exit codes, write failures and full JSON compatibility | `check_preflight::doctor_output::tests`, `check_preflight::doctor_summary::tests` | `tests/doctor/output.rs`: large blocked report, unique directories, digest/size/schema, malformed policy, invalid selector, unavailable storage and human/JSON formats |
| EXECUTABLE-FILE-01: regular-file identity before open, retained size/digest checks and symlink compatibility | `runner::identity::tests` | `tests/agent_host.rs::fifo_evaluator_is_rejected_before_opening_or_launching_the_agent` (Unix): bounded old-code counterexample, incomplete ledger, no Agent launch or delivery |

Run `cargo test --test doctor --all-features` independently of native unit tests.
The Windows CI result, full selfcheck, architecture source/line digest evidence,
Cargo/Bazel checks and >=90% coverage remain separately required. Miri exercises
pure domain; ASan exercises native unit tests. A Linux pass does not establish
Windows shell acceptance. See [runtime/preflight](../02-reference/06-runtime-and-preflight.md).

---

[Previous: Selfcheck and fixtures](02-selfcheck-and-fixtures.md) · [Contents](../README.md) · [Next: Pilot evaluation](04-pilot-evaluation.md)

## RESOURCE-43: Default document and media exclusions

| Requirement | Evidence |
| --- | --- |
| Versioned suffix classification, precedence and bounded reason counts | `snapshot_scope::resource_exclusions::tests` |
| Reuse acquired listings, bound the combined inventory, and omit unselected intermediate HEAD entries | `snapshot::limits::tests::shared_exclusion_inventory_bounds_the_union_and_ignores_bootstrap_omissions`; `tests/delivery_scope/resources.rs::resource_inventory_uses_acquired_trees_without_unselected_head_entries` |
| Exclude before per-file/aggregate budgets; base-only, changed, renamed, deleted, staged and diff resources | `tests/delivery_scope/resources.rs::default_resources_are_excluded_before_budgets_in_every_local_selector`, `aggregate_resources_do_not_consume_content_budget_and_unknown_types_still_fail` |
| Retention, opt-out, protected inputs, explicit exclusion conflicts, strict policy and selected policy | `tests/delivery_scope/resources.rs::retain_disable_and_protected_inputs_restore_acquisition_without_bypassing_limits`, `policy_selection_and_strict_configuration_apply_to_default_exclusions` |
| Missing command evidence stays incomplete; retained and declared tool dependencies remain available | `tests/delivery_scope/resources.rs::command_dependencies_need_retention_and_missing_evidence_stays_incomplete` |
| Policy/inventory identity, history consistency and timeout | `tests/delivery_scope/resources.rs::resource_policy_and_inventory_bind_snapshot_identity_and_history` |
| MR resources do not hide source violations | `tests/merge_request.rs::merge_request_excludes_large_documents_from_source_without_hiding_source_findings` |
| Bootstrap/custom source protection and retained resource read failures | `tests/custom_rules.rs::custom_rule_sources_are_protected_even_with_a_document_suffix`; `tests/delivery_scope/resources.rs::bootstrap_protects_configuration_with_a_resource_suffix`, `restored_resources_do_not_bypass_confined_path_failures` (Unix) |
| Complete counts with bounded details and restored over-budget resources | `snapshot::selected_preflight::tests::resource_counts_and_protected_overrides_survive_detail_truncation` |

## LANGUAGE-SYNTAX-01: Structured optional language reviews

| Requirement | Evidence |
| --- | --- |
| Syntax, bindings, interpolations, comment-only edits and bounded incomplete execution | `builtin_rules::language_syntax::tests` |
| [Issue #117](https://github.com/coolplayagent/qualitygate-cli/issues/117) · `py-no-global-in-function` scope, multiline and same-line declarations | `python_globals_belong_to_the_nearest_scope_and_count_once_per_statement` covers nested and async functions, methods, module and class suites, `nonlocal`, comments, strings and retained lines. `global_declarations_require_complete_source_and_a_live_deadline` covers timeout, missing bytes and invalid UTF-8. |
| Issue #117 · discovery, policy, repair and incomplete execution | [Python CLI tests](../../../tests/issue16_rules.rs) include `python_rules_are_discoverable_opt_in_and_reject_scope_drift`, `python_patterns_find_changed_lines_then_repair` and `python_global_declarations_follow_the_selected_snapshot_and_policy`. Seven `issue117-*` cases in `tests/selfcheck.rs` check independent goldens across minimal, typical and stress suites. |
| CLEAN-03 · literal syntax guidance | `syntax_guidance_preserves_evidence_for_statements_and_buffered_calls` checks presentation. `literal_guidance_is_closed_and_bounded_by_utf8_bytes` and `syntax_guidance_is_charged_at_its_serialized_size` check the UTF-8 and JSON output limits. |
| CLEAN-03 and BUILTIN-WORK-01 · repeated syntax guidance | `literal_guidance_matches_compact_json_at_the_byte_boundary` compares matching and changed text with compact JSON at the exact limit and one byte below it. `parallel_literal_reservations_share_one_budget` verifies that concurrent workers share the same limit. |
| Rule inventory and packaging | `python_review_guide_and_lifecycle_match_the_rule_catalog` checks evidence types, severities and outcomes. `executable_catalog_reads_skill_reference_rules_without_compiled_manifests` checks the release inventory against packaged rule paths. |
| Six v2 syntax reviews, text decoys, repair and incomplete parses | `builtin_rules::language_syntax::tests::upgraded_review_rules_select_parsed_defaults_imports_and_statements` and `tests/internal_language_rules.rs::{syntax_reviews_bind_the_trigger_to_code_inside_the_changed_file, migrated_syntax_rules_reject_legacy_regex_overrides}` |
| Seven v2 call reviews, lexical shadowing, changed tokens, repairs and parse failures | `builtin_rules::language_syntax::tests::calls` and `tests/internal_language_rules.rs::call_reviews_require_static_owners_and_report_the_changed_invocation` |
| Three further v2 call reviews, 18 expected calls and 18 decoys, staged and worktree selection | [Labeled examples and exact ranges](../../../tests/call_targets.rs), `tempfile_calls_follow_imports_and_rebindings_but_only_changed_callees_count`, `dynamic_calls_bind_global_aliases_and_limit_edits_to_the_trigger` |
| Python tuple and list unpacking, swaps, unknown iterables, shadowing and sparse edits | `fixed_unpacking_reads_the_pre_assignment_values_and_reserves_uncertain_targets`, `tests/issue16_rules.rs::python_unpacking_preserves_call_targets_across_swaps_and_sparse_edits` |
| Browser globals, 16 target spans, 16 decoys and repeated local names | `tests/call_targets.rs::browser_call_targets_match_the_labeled_global_values_and_exclude_replacements`, `browser_lookups_stay_local_among_many_identically_named_parameters`, `guardrail_cli_benchmark --browser` |
| Replaced browser functions, independent local names, saved aliases and reassignment between rule targets | `global_replacements_preserve_captured_aliases_and_local_bindings`, `tests/issue14_rules.rs::sparse_browser_replacements_route_each_call_to_its_current_rule` |
| Late edits, cyclic aliases and writes in call arguments | `sparse_calls_only_follow_assignments_reachable_from_a_changed_target`, `module_edits_agree_with_full_binding_resolution_for_each_pair_of_lines`, `sparse_calls_agree_with_full_resolution_for_each_pair_of_changed_rows`, `guardrail_cli_benchmark --edits` |
| Scope-local lookups and first-argument dependencies in sparse timer edits | `repeated_parameter_names_do_not_consume_the_budget_of_unrelated_scopes`, `sparse_dynamic_calls_keep_later_aliases_shadowing_and_unedited_parse_errors`, `sparse_calls_agree_with_full_resolution_for_each_pair_of_changed_rows` |
| SYNTAX-REUSE-01, NATIVE-SYNTAX-01 assignment order, positional swaps, qualified calls and pointer construction | `tests/call_targets.rs::call_variants_keep_exact_rule_and_source_locations_across_nine_checks` compares 208 locations and 216 exclusions in a staged snapshot. |
| NATIVE-SYNTAX-01 parenthesized qualified names, argument order and multiple declarators | `parenthesized_native_calls_keep_global_qualification_and_skip_members`, `cpp_smart_pointer_review_covers_braced_and_parenthesized_construction`, `smart_pointer_edits_only_select_the_changed_declarator_or_its_shared_type` |
| NATIVE-SYNTAX-01, SYNTAX-REUSE-01 native sites after tree eviction, exact edits and per-rule budgets | `native_facts_survive_tree_eviction_but_never_cross_inputs_or_deadlines`, `native_groups_share_locations_but_recheck_selection_and_macro_values`, `exhausted_selection_is_not_partial_evidence_or_an_error_for_an_unrelated_rule`, `guardrail_cli_benchmark --large-headers` |
| NATIVE-SYNTAX-01, BUILTIN-WORK-01 C and C++ comment runs, original offsets, full node charges and ambiguous syntax | `dense_comments_preserve_native_counts_locations_and_exact_tree_identity`, `native_comments_in_ambiguous_contexts_require_the_original_parse` |
| BUILTIN-WORK-01 native batch order, malformed syntax and shared diagnostic limits | `native_batches_preserve_snapshot_order_and_share_the_output_limit`, `guardrail_cli_benchmark --headers` |
| BUILTIN-WORK-01 uneven sizes, minimum peak bytes across contiguous partitions and first error in input order | `source_batches_match_an_exhaustive_contiguous_partition_oracle`, `adjacent_large_sources_are_split_without_changing_failure_order`, `guardrail_cli_benchmark --mixed` |
| Sparse binding searches distinguish short aliases from substrings, skip inert edits and keep the work limit for dense inputs | `sparse_tempfile_calls_skip_substrings_and_unrelated_assignments`, `sparse_constructor_aliases_skip_longer_identifiers_and_inert_edits`, `large_module_selection_is_bounded_even_for_short_names_and_dense_edits` |
| Constructor and timer aliases, conditional writes, text values and sparse TypeScript edits | `dynamic_browser_calls_resolve_value_bindings_and_static_members`, `dynamic_call_writes_respect_execution_order_and_unknown_assignments`, `timer_callbacks_require_a_known_string_value`, `source_analysis::typescript_calls::tests` |
| Adding only a split `new` preserves constructor spans in a chain and excludes subsequent calls | `split_new_requires_adjacent_tokens_and_keeps_original_locations`, `tests/issue14_rules.rs::sparse_dynamic_calls_keep_later_aliases_shadowing_and_unedited_parse_errors` |
| Go import and call locations, sleep calls, and 1,600 sibling Go and Java scopes | `tests/internal_language_rules.rs::many_sibling_scopes_keep_only_the_unshadowed_java_and_go_targets`, `changed_go_imports_review_retained_calls_and_local_shadowing_removes_the_signal`, `source_analysis::go_bindings::tests::filtered_go_nodes_preserve_package_and_sleep_evidence_for_every_changed_line` |
| Direct-call binding and Java exception routing | `tests/issue14_rules.rs::typescript_eval_uses_lexical_values_and_static_global_members`, `tests/issue16_rules.rs::python_default_constructors_and_direct_calls_use_the_enclosing_binding`, `tests/issue16_rules.rs::sparse_python_call_edits_preserve_bindings_and_validate_unedited_syntax`, `module_edits_agree_with_full_binding_resolution_for_each_pair_of_lines`, `examples/guardrail_cli_benchmark.rs::rule_benchmark_rejects_skipped_checks_and_misplaced_findings`, `aliases_observe_complete_outer_scopes_and_local_binding_order`, `tests/issue20_rules.rs::java_finally_follows_internal_handlers_and_explicit_thread_types` and `finally_catches_require_a_protected_throw_and_a_covering_type`, `annotation_only_statements_reserve_locals_but_do_not_assign_module_or_class_values`, `script_bindings_and_literal_commands_preserve_references`, `java_timer_receivers_and_imported_constants_obey_their_own_scopes`, `filtered_browser_calls_keep_every_visible_binding_from_the_full_tree`, `explicit_generic_bounds_follow_the_local_java_type_hierarchy` |
| Three v2 exception rules, changed headers, empty handlers and local transfer targets | `builtin_rules::language_syntax::tests::exceptions`, `tests/internal_language_rules.rs::exception_reviews_distinguish_code_from_docs_and_local_control_flow` and the unchanged pass/fail expectations in `fixtures/golden/issue16-*.json` and `issue20-*.json` |
| Unrelated edits preserve the scope of comparison pairs and SQL arguments | `python_review_triggers_are_local_to_the_relevant_operands` and `tests/internal_language_rules.rs::retained_python_findings_do_not_reappear_for_unrelated_argument_changes` |
| TEST-INVENTORY-01, snapshot composition, shadows, wildcards and ambiguous imports | `tests/internal_language_rules.rs::{junit_composed_annotations_use_each_selected_snapshot_across_files, junit_ambiguous_cross_file_composition_is_incomplete_only_when_used}` and `source_analysis::syntax::tests` |
| TEST-INVENTORY-01, version pins, positions, identities, fixed titles, nested suite outcomes, typed suites, counts and incomplete evidence | `check_planning::validation::scenario_tests::test_inventory_pins_a_runner_and_rejects_ambiguous_or_unbounded_settings`, `report_evidence::tool_reports::inventory_tests` and [CLI scenarios](../../../tests/execution/test_inventory.rs). [Runner contracts](../02-reference/03-projects-and-tool-reports.md#runner-inventory) |
| Five-language test discovery, scopes, composed annotations and parameterization | `source_analysis::syntax::tests` and `builtin_rules::structure_rules::tests::composed_parameterization_exempts_only_the_bound_test_methods` |
| Static registration names, literal keys and destructuring defaults. Dynamic keys, type-only imports and shadowed names are negative controls. | `source_analysis::syntax::tests::{typescript_registration_uses_static_import_and_property_names, typescript_registration_rejects_dynamic_and_shadowed_property_keys}` |
| Offline agreement with 16 declarations collected from JUnit, Go, Rust, Node.js and Python unittest | `tests/internal_language_rules.rs::test_naming_agrees_with_five_runner_inventories` checks files, symbols and starting lines. Parameterized instances count once per declaration. |
| Built-in and project selection, renames, copies and missing snapshot evidence | `tests/custom_rules.rs::{composed_and_shadowed_tests_agree_across_builtin_and_custom_selection, typescript_title_renames_keep_body_identity_but_copies_count_as_new}` and `test_selection_requires_both_declared_sides_of_the_change` |
| LF positions, exact bytes, sparse edits and repeated-line equivalence | `snapshot::tests::{changed_rows_keep_physical_lf_coordinates_and_exact_bytes, changed_rows_match_text_diff_for_repeated_lines_and_sparse_edits}` and `source_patterns_visit_only_mapped_lines_and_preserve_pattern_order` |
| Missing selected bytes, actual deletions and excluded files | `builtin_rules::dispatch::tests::line_endings_only_default_to_lf_for_new_files_and_require_recorded_inputs` and `rule_engine::custom_rules::scenario_tests::file_selection_distinguishes_missing_changed_bytes_from_deletions_and_exclusions` |
| SYNTAX-REUSE-01 review tree retention, budgets, recovery isolation and changed lines | `source_analysis::syntax::cache::tests`, `review_cache_shares_parse_only_and_rechecks_changed_tokens` and `changed_tokens_match_physical_rows_across_multiline_leaves_and_comments` |
| SYNTAX-REUSE-01 candidate filtering, nested changes and equivalent work limits | `source_analysis::syntax::review::tests::candidates_preserve_nested_changed_tokens_and_the_full_work_budget` |
| SYNTAX-REUSE-01 unbound Python names, late calls, annotation-only locals and redirects | `unbound_names_avoid_scope_walks_without_losing_late_aliases_or_budget_checks`, `unbound_fallback_respects_redirects_and_annotation_only_locals` |
| SYNTAX-REUSE-01 Python targets, changed rows and cache order | `python_resolutions_share_only_complete_calls_on_the_same_input_and_budget`, `cached_python_calls_never_reuse_changed_rows_or_a_filtered_target_set`, `guardrail_cli_benchmark --bindings` |
| SYNTAX-REUSE-01 Calls in added Python files after tree eviction | `added_python_calls_need_no_retained_tree_until_a_partial_multiline_edit`, `guardrail_cli_benchmark --calls` |
| SYNTAX-REUSE-01 and BUILTIN-WORK-01 exact edits, ordered workers, incomplete parses and shared output budget | `changed_calls_require_the_same_edits_and_only_retain_complete_evidence`, `dynamic_call_cache_keeps_both_operations_and_the_exact_changed_tokens`, `parallel_call_rules_preserve_file_order_filters_and_incomplete_execution`, `a_small_batch_of_large_sources_preserves_order_limits_and_failures`, `guardrail_cli_benchmark --calls` |
| BUILTIN-WORK-01 Local Bazel runs retain the syntax deadlines and run the complete adapter suite | `bazel test --lockfile_mode=error --nocache_test_results //...`, `exhausted_selection_is_not_partial_evidence_or_an_error_for_an_unrelated_rule`, `sparse_calls_only_follow_assignments_reachable_from_a_changed_target` |
| Local factories for explicit Java throws and Python mutable defaults, including unknown results and shadowing | `local_factory_throws_require_a_unique_non_virtual_constructor_body`, `local_factory_defaults_require_a_direct_mutable_result_and_matching_binding` |
| SYNTAX-REUSE-01 C/C++ symbol tables, positions and full traversal equivalence | `builtin_rules::native_syntax::tests::cached_native_positions_match_full_walks_after_literals_and_nested_calls`, `native_index_rejects_a_foreign_grammar_before_classifying_symbols` and `numeric_macro_subtrees_share_the_file_node_budget` |
| HAR-17 rule workload counts, locations, completion and fingerprint comparison | `examples/guardrail_cli_benchmark.rs::rule_benchmark_rejects_skipped_checks_and_misplaced_findings` and [reproduction commands](01-development-and-quality-gates.md) |
| Ignore documentation, properties and filenames | `tests/internal_language_rules.rs::review_rules_ignore_documentation_properties_and_non_command_arguments` |
| Changed import bindings and local shadowing | `tests/internal_language_rules.rs::changed_go_imports_review_retained_calls_and_local_shadowing_removes_the_signal` |
| Immutable selected policy and source | `tests/internal_language_rules.rs::syntax_rules_use_selected_source_and_policy_not_dirty_worktree_bytes` |
| Malformed source, strict parameters and path exclusions | `tests/internal_language_rules.rs::syntax_errors_and_regex_overrides_are_incomplete_but_excluded_sources_are_not_parsed` |
| Independent node-kind expectations across minimal, typical and stress cases | `fixtures/golden/issue12-typical.json`, `fixtures/golden/issue14-stress.json`, `fixtures/golden/issue15-stress.json`, `fixtures/golden/issue16-typical.json`; full selfcheck |

### Evidence for #121 and #122

All 22 reviews require explicit selection and use warning severity. In #121, A1, A2, A3 and A5
default to required. A4 and all #122 reviews default to optional. #122 A13–A17 are pilots.
These changes cover category A in each issue. See the [rule guide](../02-reference/02-rules.md)
for scope and the [sample and timing record](../../../codespec/design/rule-engine-and-tool-builders.md#issue-121-和-122-的语法复核)
for the selection method, observed false positives and limits.

| Issue | Builtin | Main positive and negative cases |
| --- | --- | --- |
| #121 A1 | `go-unchecked-type-assertion` | [`go_assertions_require_a_single_rhs_and_switch_defaults_are_local`](../../../src/qualitygate/builtin_rules/language_review_tests.rs) |
| #121 A2 | `go-switch-missing-default` | [`go_assertions_require_a_single_rhs_and_switch_defaults_are_local`](../../../src/qualitygate/builtin_rules/language_review_tests.rs) |
| #121 A3 | `ts-exported-function-return-type` | [`exports_track_local_declarations_and_header_edits_only`](../../../src/qualitygate/builtin_rules/language_review_tests.rs) |
| #121 A4 | `shell-unquoted-variable` | [`shell_operands_exclude_non_splitting_contexts_and_deferred_programs`](../../../src/qualitygate/builtin_rules/language_review_tests.rs) |
| #121 A5 | `py-unsafe-tar-extractall` | [`tar_archives_follow_aliases_rebindings_filters_and_actual_member_guards`](../../../src/qualitygate/builtin_rules/language_review_tests.rs) |
| #122 A1 | `shell-trap-local-variable` | [`shell_traps_match_delayed_references_to_a_preceding_local_in_the_same_function`](../../../src/qualitygate/builtin_rules/language_review_tests.rs) |
| #122 A2 | `c-buffer-missing-terminator` | [`string_consumers_need_a_terminator_unless_precision_bounds_the_read`](../../../src/qualitygate/builtin_rules/native_context_tests.rs) |
| #122 A3 | `c-format-type-mismatch` | [`format_checks_only_types_supported_by_local_evidence`](../../../src/qualitygate/builtin_rules/native_context_tests.rs) |
| #122 A4 | `c-format-argument-count` | [`format_arity_includes_width_precision_positions_and_project_log_directives`](../../../src/qualitygate/builtin_rules/native_context_tests.rs) |
| #122 A5 | `c-unchecked-allocation` | [`non_null_guards_expire_at_control_and_assignment_boundaries`](../../../src/qualitygate/builtin_rules/native_context_tests.rs) |
| #122 A6 | `c-shared-struct-layout` | [`shared_record_tokens_preserve_prefixes_and_bit_fields`](../../../src/qualitygate/builtin_rules/native_context_tests.rs) |
| #122 A7 | `c-atomic-read-then-write` | [`separate_atomic_operations_match_by_object_and_reset_on_cas`](../../../src/qualitygate/builtin_rules/native_context_tests.rs) |
| #122 A8 | `c-partial-initialization` | [`partial_writes_use_declared_fields_or_the_single_slot_heuristic`](../../../src/qualitygate/builtin_rules/native_context_tests.rs) |
| #122 A9 | `c-protocol-case-sensitive` | [`protocol_fields_are_reselected_when_reusing_the_same_context`](../../../src/qualitygate/builtin_rules/native_context_tests.rs) |
| #122 A10 | `c-unsigned-subtraction` | [`bounds_expire_after_writes_and_only_recover_with_a_new_guard`](../../../src/qualitygate/builtin_rules/native_context_tests.rs) |
| #122 A11 | `cpp-shared-test-state` | [`test_state_requires_a_previous_mutation_and_an_observable_use`](../../../src/qualitygate/builtin_rules/native_state_tests.rs) |
| #122 A12 | `shell-single-quoted-variable` | [`shell_operands_exclude_non_splitting_contexts_and_deferred_programs`](../../../src/qualitygate/builtin_rules/language_review_tests.rs) |
| #122 A13 | `c-tristate-negative-only` | [`negative_only_checks_follow_the_same_result_until_reassignment`](../../../src/qualitygate/builtin_rules/native_context_tests.rs) |
| #122 A14 | `c-macro-loop-variable` | [`macro_replacement_counters_respect_parameter_and_declaration_scope`](../../../src/qualitygate/builtin_rules/native_context_tests.rs) |
| #122 A15 | `c-inconsistent-byte-order` | [`byte_order_groups_receivers_but_excludes_assignments_and_sizeof`](../../../src/qualitygate/builtin_rules/native_context_tests.rs) |
| #122 A16 | `c-timer-missing-data` | [`timer_contract_is_per_event_and_ends_at_reassignment`](../../../src/qualitygate/builtin_rules/native_context_tests.rs) |
| #122 A17 | `yaml-numeric-semicolon` | [`yaml_uses_plain_value_events_and_real_line_markers`](../../../src/qualitygate/builtin_rules/yaml_review.rs) |

The `assert_language_reviews` helper in [selfcheck tests](../../../tests/selfcheck.rs)
verifies 132 cases. Each suite pairs a finding with a clean example for every rule and
stores expectations separately. Tests check completion, required flags, severity, “需确认”
wording, fixes and locations. Negative examples include lookalikes in comments and
strings as well as valid exceptions.

| Issue | Minimal | Typical | Stress |
| --- | --- | --- | --- |
| [#121](https://github.com/coolplayagent/qualitygate-cli/issues/121) | [minimal](../../../fixtures/minimal/issue121-cases.json) / [golden](../../../fixtures/golden/issue121-minimal.json) | [typical](../../../fixtures/typical/issue121-cases.json) / [golden](../../../fixtures/golden/issue121-typical.json) | [stress](../../../fixtures/stress/issue121-cases.json) / [golden](../../../fixtures/golden/issue121-stress.json) |
| [#122](https://github.com/coolplayagent/qualitygate-cli/issues/122) | [minimal](../../../fixtures/minimal/issue122-cases.json) / [golden](../../../fixtures/golden/issue122-minimal.json) | [typical](../../../fixtures/typical/issue122-cases.json) / [golden](../../../fixtures/golden/issue122-typical.json) | [stress](../../../fixtures/stress/issue122-cases.json) / [golden](../../../fixtures/golden/issue122-stress.json) |

[CLI tests](../../../tests/language_review_rules.rs) cover the shipped YAML against the schema,
invalid parameters, project name lists, pack discovery and enablement, staged versus worktree
input and incomplete parses.
`trial_policy_distinguishes_all_22_warnings_and_their_repairs_in_one_snapshot`
runs the [shipped example](../../../skills/qualitygate-cli/references/examples/syntax-reviews.yaml) against a mixed-language
repository before and after repairs, checking every verdict and the overall gate.
`review_batches_keep_path_order_and_refuse_partial_evidence`
and `batch_layout_diffs_keep_baseline_and_head_paired` check ordered parallel output and
baseline pairing. `trap_actions_distinguish_declarations_arguments_and_edit_locations` checks
edits to the declaration and to the deferred command. The [benchmark](../../../examples/syntax_benchmark.rs)
compares ordered diagnostic fingerprints for identical inputs.
`member_filters_and_iteration_paths_preserve_the_checked_value` covers reversed
predicates and reassigned archives. `exports_track_local_declarations_and_header_edits_only`
covers type-only exports, ambient declarations and multiline initializers.
The [CLI comparison](../../../examples/guardrail_cli_benchmark/shell.rs) includes
`shell_measurements_pin_both_catalogs_and_the_selected_rule`. It rejects changes
to the active definition or either resolved policy.

## Scenario-driven unit evidence

`UT-SCENARIO-01` uses the independent `--lib --bins --all-features` coverage gate
at 97.01%. Integration profiles are not included in this measurement. The rows
below identify observable contracts; protocol doubles do not replace live tool
or end-to-end acceptance.

| Scenario contract | Unit evidence |
| --- | --- |
| Invalid configuration, bounded discovery, immutable candidate packages and source changes | `config::input_scenarios`, `check_planning::project_inventory::scenario_tests`, `rule_catalog::rule_authoring::tests`, `policy_lifecycle::candidate_store::tests`, `rule_catalog::custom_validation::scenario_tests` |
| Syntax versus comments/literals, framework discovery, retained declaration and dependency obligations | `rule_engine::markers::tests`, `builtin_rules::language_syntax::tests`, `builtin_rules::native_syntax::tests`, `builtin_rules::structure_rules::tests`, `rule_engine::custom_rules::scenario_tests`, `external_acceptance::trailer_analysis::tests` |
| Commands fail, time out, exceed output limits or mutate inputs/executables; current and baseline reports remain independently bound | `gate_execution::commands::tests`, `report_evidence::generated_reports::tests`, `check_preflight::readiness_check::tests`, `gate_execution::rule_dispatch::tests`, `application::tests` |
| Missing history, paired evaluation timeout, different acquisition policies, live trust and archived verification assets | `policy_lifecycle::validation_workflow::tests`, `policy_lifecycle::promotion_workflow::tests`; disposable Git and signed synthetic records |
| Bounded agent repair, contract/checkout changes, incomplete evaluator protocol and immutable delivery | `agent_runtime::host_controller::scenario_tests`, `cli_dispatch::cli::tests::agent_dispatch_keeps_invalid_evaluator_protocol_incomplete_with_retained_ledger`; fixed executable protocol doubles |
| Negative review labels, abstention, calibrated review priority, failed attempts and pilot matrix integrity | `judgment_review::assessment_workflow::tests`, `judgment_review::assessment_workflow::pilot::tests`, `pilot_acceptance::pilot_contracts::tests`, `pilot_acceptance::pilot_workflow::tests`; no automatic gate changes or real pilot acceptance claimed |
| Staged/diff/MR identities, dirty worktrees, resource budgets and report/CLI boundaries | `snapshot::merge_request::tests`, `snapshot::selected_preflight::scenario_tests`, `snapshot::delivery::tests`, `report_evidence::report::comparison_tests`, `report_evidence::render::tests`, binary `tests::process_boundary_distinguishes_help_parser_failure_success_and_execution_gap` |
| Small-budget shared-path, cross-file and escaping scenarios retain real public 16 MiB boundaries | `report_evidence::tool_reports::diagnostic_budget_tests`, `report_evidence::json_budget::tests` |
| Child-group SIGTERM does not terminate the runner; CLI emits incomplete evidence and exits 2, then a passing run exits 0 | `runner::tests::child_group_sigterm_does_not_terminate_the_runner_or_its_next_command`; integration `tests/execution.rs::unix::child_group_sigterm_leaves_cli_alive_with_an_incomplete_report_and_exit_two` |

## Rule health (#85)

The three retained reports in `tests/fixtures/rule_health/three_runs` drive the
CLI test in `tests/rule_health.rs`. It checks the counts, both text headers,
exported schema and incomplete output for malformed, missing and empty input.
`report_evidence::rule_health::tests` exercises run-directory discovery,
duplicate and conflicting IDs, older reports, confinement and resource limits.
See the [aggregation contract](../../../codespec/design/rule-health.md).

## Language policy and adapter matrix

The CLI tests in `tests/language_policy.rs` cover exit codes 0, 1 and 2,
allowlist evidence, snapshot selection, unknown files, initialization with
unsupported languages and repeatable schema-valid output. The planning and
CLI unit tests check duplicate and unknown names, synthetic ID collisions
and every published row against the registry used for rule validation.

SARIF output (#81) is exercised by `sarif_preserves_gate_exits_locations_and_artifact_selection` and `levels_ranges_and_unlocated_findings_follow_diagnostic_evidence`. Two-level coverage (#84) is exercised by `coverage_floor_target_and_explicit_severity_use_selected_counts` in both delivery and repository scopes.

`gate_execution::execution_outcome::tests` checks that explicit advisories preserve the failed verdict and measured coverage. A blocking finding or timeout withholds the evidence. `tests/coverage.rs::coverage_target_advisories_permit_consumers_while_mixed_findings_block_them` verifies which dependent commands run and which findings reach the report.

### #82 / #83

Fingerprint match, retained evidence, unmatched and expired entries, full/partial scope, listing and envelope schema — `tests/quality_ledger.rs`, `quality_ledger::entries::tests`.

### #99

`tests/agent_contracts.rs::category_specs_and_agent_prompt_use_the_rule_enforced_by_full_check` follows a packaged spec through category context and prompt delivery, checks that a disabled spec stays out of the prompt, and exercises a failing then passing full check for the same rule ID.
