# 需求到测试证据

[English](../../en/04-contributor-guide/03-requirements-to-test-evidence.md) · [本卷目录](README.md)

规范需求位于 [CodeSpec requirements](../../../codespec/requirements/qualitygate-cli.md)。本章是稳定的
证据索引，取代带日期的实现台账和逐阶段进度记录。测试名代表可重复的仓库工程证据，不代表生产部署
或真实试点已验收。


## Rust 和 Shell 语言规则包

Issue #100 由 `tests/rule_management.rs` 中的
`enabling_rust_or_shell_selects_only_its_own_language_package` 验证独立选包、拒绝仅选择
`shared` 却引用已迁移规则的策略，以及所选规则的资产来源。`tests/issue12_rules.rs`、
`tests/issue13_rules.rs` 和 `tests/internal_language_rules.rs` 通过 CLI 验证发现与诊断。

## 新增源码的语法与配置

- `tests/issue10_rules.rs::sleep_recognizes_executable_calls_in_eight_languages_without_matching_examples` 对照八种语法、未知文本、损坏语法和显式正则。
- `tests/issue11_rules.rs::added_python_rules_follow_aliases_and_exclude_documentation_and_local_names` 核对别名、局部同名、文档、续行、修改文件排除和诊断位置。

## 新增文件产物检查

[ARTIFACT-01–04](../../../codespec/requirements/artifact-hygiene.md) 对应以下测试和夹具。

| 契约 | 可重复证据 |
| --- | --- |
| 共享规则发现、启用与 CLI 结果 | `tests/artifact_hygiene.rs::artifact_rules_are_discoverable_and_opt_in` 检查发现和默认值。`binary_extension_and_content_findings_block_added_files` 验证后缀和内容诊断、文件级 JSON 证据与门禁退出码。 |
| 范围、豁免和采集 | `tests/artifact_hygiene.rs::retained_media_obeys_rule_local_allow_paths` 比较保留媒体文件是否获得规则内豁免。`size_warnings_are_distinct_from_snapshot_limits` 检查大小告警与 `doctor` 采集诊断。`only_added_snapshot_paths_are_classified` 验证变更分类边界。 |
| 有界检测 | `builtin_rules::artifact_hygiene::tests` 覆盖后缀、字节前缀分类、采样边界截断和限额耗尽后的未完成结果。 |
| 随包默认值 | minimal、typical、stress 三组自检分别执行 `issue77-binary-pass`、`issue77-binary-fail`、`issue77-size-pass`、`issue77-size-fail`，并与独立的 golden 结果比对。 |

## Java 废弃用法与禁用注解

`JAVA-DEPRECATION-01` 由 `tests/java_deprecation.rs` 更换依赖 JAR 验证。
未修改代码中的废弃类、接口、注解和成员引用应阻断交付，编译失败应使门禁未完成。
`JAVA-DEPRECATION-02` 由 `tests/java_forbidden_annotation.rs` 验证 PMD
能按全限定名识别禁用注解，放行短名相同的其他类型，并保留被 PMD 抑制的违规。CI 的
`java-deprecation` 矩阵在 JDK 8、17 和 21 上使用真实工具运行两组测试。

`tests/clippy_ratchet.rs`、`tests/c_family_ratchet.rs` 和 `tests/golangci_ratchet.rs`
验证 Rust、C/C++、Go 的声明变更可阻断未修改的用法。`tests/language_deprecation.rs`
验证类型感知 ESLint 的 TypeScript 和 JavaScript 检查及 ShellCheck 的 Bash 旧语法检查。
`tests/python_deprecation.rs` 以 Pyright 验证 Python PEP 702 用法。

## 任务证据与交付

[验收条款](../../../codespec/requirements/agent-acceptance-evolution.md#8-任务证据与交付判据)
把独立检查与同一选定快照上的观测结果对应起来。

| 条款 | 可复验证据 |
| --- | --- |
| HAR-01、JUNIT-EVIDENCE-02 | `tests/execution/junit_counts.rs::named_junit_cases_bind_task_delivery_to_exact_report_identities` 覆盖同数替换、重复、跳过、禁用、判定和 ZIP 导出。 |
| HAR-02 | `tests/rule_management.rs::import_boundary_cli_distinguishes_declared_forbidden_and_uncovered_imports` 比较同一确定错误叠加可选或必需缺口的结果。`unverified_producer_diagnostics_cannot_become_blocking_findings` 覆盖非法状态转换。 |
| HAR-03 | `tests/decision_envelope.rs::delivery_eligibility_is_opt_in_and_matches_the_exporter` 对照检查、反馈和导出。`feedback_eligibility_rejects_rebound_scope_and_pending_conflicts` 在重算 ID 后检查不一致声明。 |
| HAR-04 | `tests/feedback.rs::minimum_feedback_budget_shows_the_single_repair_and_its_source` 和 `feedback_envelopes_keep_repair_pointers_under_partial_budget_pressure` 验证预算和原件指针。`unused_bytes_keep_incomplete_reasons_acceptance_and_deferred_replays` 和 `named_junit_cases_bind_task_delivery_to_exact_report_identities` 验证 4096 字节下可恢复的上下文。`bounded_feedback_removes_only_the_rows_needed_and_never_splits_argv` 验证计数进位及完整命令。 `delivery_replay_is_reinstated_only_when_escaped_bytes_fit` 覆盖中文和转义字符。`bounded_feedback_discloses_the_first_omission_and_keeps_the_timeout_visible` 核对单字节超限、已验证形态与执行缺口优先级。 |
| HAR-05 | `tests/quality.rs::authored_inventory_keeps_new_and_indexed_files_but_excludes_ignored_receipts` 覆盖跟踪、新增、忽略与物化输入。 |
| HAR-06、JUNIT-EVIDENCE-02 | `tests/execution/junit_counts.rs::junit_flaky_budget_counts_cases_per_report_and_requires_coherent_attempts`、`tests/execution/report_counts.rs` 与 `tests/test_effectiveness.rs::execution_gaps_and_non_assertion_failures_never_establish_effectiveness` 验证重试、溢出及不可比较的执行。 |
| HAR-07 | `projection_maps_task_items_to_their_own_commands_without_executing_them` 和 `tests/quality/skill_package.rs::skill_capability_examples_match_runtime_validation` 验证任务投影和随包示例。 |
| HAR-08 | `report_evidence::sarif_output::tests`、`sarif_distinguishes_incomplete_checks_and_report_level_gaps_after_filtering` 和 `tests/rule_management.rs` 核对 URI、指纹、展示过滤和执行错误。 |
| HAR-09 | `tests/benchmarks.rs::independent_plan_checks_large_inventories_in_input_order` 与 `wide_junit_matches_only_requested_cases_and_preserves_policy_order` 覆盖一万个独立必需项、两万个套件与 256 个目标。 |
| HAR-10 | `report_evidence::test_counts::tests::every_cargo_suite_must_be_consistent_and_complete` 和 `tests/execution/report_counts.rs::cargo_stdout_must_support_a_successful_process_exit` 检查摘要矛盾、截断、计数溢出、原始日志、零执行及失败套件退出码为零。 |
| HAR-11 | `tests/cli.rs::unfiltered_json_is_the_saved_report_while_display_filters_leave_the_original_intact`、`feedback_rejects_inconsistent_sources_invalid_artifacts_and_rebound_counts`、`sealed_identity_keeps_the_original_empty_id_wire_format`、`tests/feedback.rs`、`junit_empty_failure_messages_keep_the_case_identity_or_assertion_text` 与 `tests/delivery.rs::missing_and_file_export_destinations_explain_the_gap_without_writing` 核对原件字节、预览完整性、空断言消息和目标路径错误。 |
| HAR-12 | `normalized_diagnostics_share_one_limit_and_keep_the_bounded_prefix` 与 `report_batches_account_for_existing_rows_separators_and_cutoffs` 验证跨报告的计数与字节上限、原件保留、未完成计数及最终复验预算。 |
| HAR-13 | `tests/junit_live.rs` 在真实工具 CI 作业中用 pytest 执行 Skill 示例。`tests/sarif.rs::exported_sarif_round_trips_literal_messages_and_rejects_filtered_clean_views` 和 `qualitygate_reimport_requires_the_original_gate_and_entire_finding_inventory` 验证位置与消息保真、记录数、阻塞结果及结论，拒绝过滤或缺证的旧版视图。 |
| HAR-14 | `pytest_module_launches_require_counts_without_guessing_script_arguments` 覆盖解释器选项边界。`tests/junit_live.rs::module_and_console_pytest_require_evidence_even_with_a_successful_exit` 对照无配置报告、全部跳过和有效通过。`cargo_stdout_must_support_a_successful_process_exit` 保留不同来源计数。`missing_case_keeps_other_findings_only_when_the_producer_exit_is_valid` 对照已声明和异常退出时证据的有效性。 |
| HAR-15 | `capture_and_preflights_preserve_whitespace_at_the_repository_boundary` 覆盖三种读取入口。`revision_pins_expire_between_acquisitions_and_cannot_be_raw_tree_arguments` 覆盖引用移动和非空历史。`tests/delivery.rs::trailing_space_selects_the_requested_repository_for_check_and_zip` 对照两个相邻仓库并打开实际 ZIP 验证。 |
| HAR-16 | `visible_counts_are_separate_and_controls_cannot_create_another_result_row` 和 `junit_flaky_budget_counts_cases_per_report_and_requires_coherent_attempts` 验证两种人读输出、JSON 原文及是否设限时的重试计数。 |
| HAR-17 | `examples/guardrail_cli_benchmark.rs` 内的 `benchmark_populations_and_nearest_rank_are_fixed` 与 `samples_with_different_inputs_or_missing_evidence_are_rejected` 核验夹具、分位数和原件。[端到端对照](01-development-and-quality-gates.md) 逐次核对命令的实际证据。 |
| HAR-18 | `junit_retry_headers_reconcile_cases_and_attempts_per_suite`、`junit_rejects_partial_or_mixed_attempt_headers_and_forged_retry_metadata` 和 `tests/execution/junit_counts.rs` 核对计数、门槛和保留的 XML。Maven 作业通过 `tests/maven.rs::surefire_retries_keep_case_counts_distinct_from_attempt_counters` 运行 Surefire 3.5.4。 |
| HAR-19 | `tests/delivery_scope.rs` 内的 `content_pinned_delivery_recheck_refuses_changed_bytes_while_default_follows_worktree`、`pinned_feedback_and_envelopes_refuse_stale_inputs_before_producers_run` 和 `expected_content_digest_requires_the_canonical_sha256_spelling` 核对候选绑定、工具未启动和格式。 |
| HAR-20 | `cargo_subcommands_stop_before_another_commands_arguments`、`test_tasks_require_counts_without_interpreting_script_values_or_exclusions` 验证命令边界。`maven_options_cannot_select_or_hide_test_goals` 核对模块名、配置名和路径参数与实际目标的区分。`tests/execution/report_counts.rs::cargo_alias_requires_execution_while_program_arguments_stay_opaque` 和 `tests/node_junit_live.rs::node_and_package_tests_require_real_case_evidence` 分别使用 Cargo 和 Node 24 实跑。 |
| HAR-21 | `required_cases_cannot_borrow_another_assertion_from_the_same_file`、`required_counterexamples_are_optional_bounded_and_within_test_paths`、`required_counterexamples_need_an_active_change_before_either_execution` 和 `per_file_and_per_case_diagnostics_share_one_output_budget` 校验判定、配置、选择与预算。`selected_file_counts_are_ordered_and_unselected_failures_still_block_current` 验证逐文件统计的顺序和范围外失败的处理。`tests/test_effectiveness.rs::an_unrelated_counterexample_cannot_qualify_the_required_case_for_delivery` 核对任务及策略证据、反馈与交付。`skill_capability_examples_match_runtime_validation` 验证配对示例。 |
| HAR-22 | `skill_operations_match_the_executable_and_policy_requirements` 核对 Skill、运行时与严格策略解析。`tests/junit_live.rs::skill_task_rejects_missing_skipped_and_failed_orders_with_real_pytest` 使用真实任务、Unix 缺工具环境、经核验的 ZIP 和三次请求后的 SQLite 独立读取。同名弱断言通过时，独立观察必须发现多余记录。 |
| HAR-23 | `repair_feedback::feedback_verification::tests` 核查计划、汇总与可重算阻断项。`offline_receipt_reproduces_raw_and_enveloped_feedback_without_a_repository` 覆盖过滤及两个协议。`tests/feedback.rs` 核对归档搬迁、原退出码、替换、预算、任务和路径范围。`feedback_task_identity_ready_flag_and_retained_commands_must_match_the_source` 与 `tests/decision_envelope.rs` 复验重新封装后的矛盾和公开 Schema。 |
| HAR-24 | `tests/command_applicability.rs::task_tool_inputs_are_protected_before_selection_and_shared_by_doctor_and_check` 核对 PDF 字面路径、相似文件、暂存区和工作区摘要、快速调度、显式排除。`active_policy_requires_live_trust_and_rollback_authorizes_exact_current_state` 与 `preparation_rejects_changed_parent_unauthorized_evaluator_and_resource_budget` 核对归档任务及策略对照。 |
| HAR-25 | `tests/agent_host.rs::ambiguous_or_stale_agent_output_cannot_mutate_the_target_or_authorize_a_delivery` 核对原始文件与留存输出。`rejected_and_stale_replacement_messages_leave_the_original_file_untouched` 和 `usage_preview_keeps_the_latest_completed_turn_separate_from_failed_and_large_events` 覆盖嵌套消息、重叠轮次、轮次结束后的消息和用量预算。`delivery_requires_current_receipt_policy_scope_snapshot_and_recomputed_complete_checks` 拒绝计划、汇总或门禁矛盾。 |
| HAR-26 | `report_gate::tests::project_diagnostics::project_mode_keeps_unchanged_callers_and_checks_all_locations_before_filtering` 和 `project_mode_requires_diagnostics_in_both_policy_and_actual_input` 覆盖路径、来源和混合报告。`affected_membership_preserves_finding_order_and_duplicate_occurrences` 检查索引优化。`tests/clippy_ratchet.rs::skill_project_policy_rejects_a_deprecated_use_in_an_unchanged_consumer` 用真实 Clippy 核对随包策略、原始诊断、对照组、修复与 ZIP。 `repeated_locations_validate_each_range_against_its_original_snapshot` 验证重复位置、非法区间、绝对与相对路径和重命名前后的行数。 |
| HAR-27 | `report_gate::tests::embedded_separators_cannot_shift_baseline_credit_across_fields` 检查兼容指纹和换行位置。`tests/report_sources.rs::different_symbol_and_message_boundaries_cannot_borrow_a_pass_from_the_base` 核对基线与当前原件、字段、阻止导出和相同记录的对照。 |
| HAR-28 | `projection_maps_task_items_to_their_own_commands_without_executing_them` 区分多报告模式、阈值、输入路径与变量名。`tests/agent_contracts.rs::task_evidence_uses_the_selected_snapshot_without_injecting_values_or_running_probes` 核对暂存区和工作区的不同契约、提示摘要和未注入内容。 |
| HAR-29 | `tests/quality/miri_inventory.rs` 核验分组互斥且完整、输入有界并拒绝执行清单同数替换。`architecture_business_ownership_inventory_is_unique_and_miri_covers_pure_modules` 校验模块归属。用各 Miri 任务的日志核对上传的计划。 |
| HAR-30 | `tests/feedback.rs::offline_replay_rejects_rebound_verification_claims_even_with_a_matching_digest` 对实际报告做六种改动并同步更新预览和摘要。`delivery_requires_current_receipt_policy_scope_snapshot_and_recomputed_complete_checks` 验证宿主拒绝缺失或虚构的声明。 |
| HAR-31 | `offline_replay_binds_the_actual_delivery_and_both_exclusion_inventories` 复核实际交付中的两类排除。`selected_changes_and_resource_exclusions_must_form_disjoint_complete_inventories` 核查 15 种清单矛盾。`selection_limits_follow_empty_delivery_exclusions_and_observed_project_reports` 验证范围说明。 |
| HAR-26，CLI | `tests/report_sources.rs::project_diagnostics_on_unchanged_files_block_export_and_malformed_reports_stop_the_check` 核对未改动的诊断、路径反馈、空交付、混杂证据、失效位置与修复。 |

## 现网事故防护

[IG-01 至 IG-20](../../../codespec/requirements/production-incident-guards.md) 逐项记录防护条件和观测范围。可独立复查[崩溃、堆内存、句柄与边界](../../../codespec/test/production-incident-native.md)、[发布交错与配置模型](../../../codespec/test/production-incident-models.md)以及[语法规则、仓库回归与 owner 循环依赖](../../../codespec/test/production-incident-regressions.md)。新增实验覆盖[可达对象滞留与重试放大](../../../codespec/test/production-incident-retention-and-retry.md)以及[配置更新时的资源上限](../../../codespec/test/production-incident-capacity.md)。

## 公共评审知识包

`REVIEW-PACK-01`：`tests/issue64_rules.rs` 验证按需启用、warning 行为、语言范围、文件/行证据、
参数拒绝与修复；三套 issue64 selfcheck 保留独立 pass/fail golden。
`tests/review_pack.rs` 使用真实随包卡片和义务，验证 Schema/来源、独立夹具采用、角色选择和输入失效。
文档与 Skill 打包门禁验证发布资产。指令投影不是语义验证；这些测试不证明并发或生命周期正确性。

## Clean contract 维护

下列测试覆盖 [CLEAN-01–11](../../../codespec/requirements/clean-contracts.md)。

| 契约 | 测试证据 |
| --- | --- |
| 领域独立与 CLI 兼容 | `cli_dispatch::cli::tests::schema_exports_are_json_without_repository_or_configuration_discovery` 验证离线分派。`tests/init/stack.rs` 在 768 KiB 栈上运行分派流程。`cli_dispatch::value_parsers::tests`，`architecture_rejects_cli_framework_and_path_io_in_pure_owners` 及完整生产源码依赖图。 |
| 语言/模式共享约束与诊断归属 | `rule_catalog::rule_parameters::tests`、`rule_catalog::rule_guidance::tests`、配置参数/catalog 测试、适配器规则测试、`tests/issue64_rules.rs` 和完整 selfcheck。直接适配器的 C/C++ import 模式缺少支持时保持 incomplete。 |
| 精确摘要 | `content_digest::tests`、`net::tests::maximum_provider_body_preserves_decoded_values_and_exact_wire_identity`、签名公钥摘要断言和策略绑定测试。 |
| 包清单与具名夹具登记 | `tests/selfcheck.rs`、配置 selfcheck/catalog-asset 测试和同一 checkout 的 corpus 比较；独立 golden 不由实际执行结果生成。 |
| 根路径解析的阻塞边界 | `check_preflight::repository_root::tests`、`paths::tests::repository_roots_keep_native_resolution_and_errors`、Unix symlink-root 测试和架构回归样例。 |
| 跨平台夹具前提 | policy/agent-host 夹具使用规范临时根目录并断言 Git 提交的 CRLF 原始字节；CLI 测试检查索引字节。command/probe 测试分别验证 Unix 内容篡改、Windows 拒写后属性变更导致失效。`env::tests` 使用真实环境入口共用的摘要函数验证 4,096/4,097 项和 1 MiB/+1 字节边界。 |
| CLEAN-08 · 版本及来源约束 | [公共库测试](../../../tests/rule_api_compatibility.rs)区分执行阻塞、实际违规和 V1 文件规则直接调用成功。覆盖保留名、语法与工具来源重名、恒真断言、缺失绑定及既有 `for_source` 接口。 |
| CLEAN-09 · 采集与测试移动 | `every_selector_shares_entity_and_byte_allowances_with_the_next_source`、`a_declared_project_capability_needs_current_facts_even_for_an_empty_v1_selection` 和 `moved_tests_keep_the_matched_baseline_declaration_when_equal_bodies_reorder` 分别验证共享预算、快照不匹配和测试身份。[算子测试](../../../tests/operators.rs)验证预算耗尽时保留固定断言违规，用 Rust 集合核对 V3/V4 路径运算，并检查首项结果已确定时后续超限仍会阻塞执行。 |
| CLEAN-10 · V4 生产者范围 | `producers_require_explicit_dependencies_and_exact_scope_and_measurement`、`metric_sources_check_the_contract_and_validate_records_before_filtering` 和 `clone_source_filters_preserve_both_locations_and_refuse_broader_acquisition_claims` 覆盖生产者声明与实际事实的筛选条件。 |
| CLEAN-11 · Schema 发布与语法分派 | `published_family_resolves_each_pinned_schema_and_rejects_unsupported_versions` 比对文档和摘要。`syntax_dispatch_rejects_unknown_ids_and_wrong_languages_before_scanning`、[语言样例](../../../tests/internal_language_rules.rs)和[自检](../../../tests/selfcheck.rs)验证规则登记及独立预期结果。 |
| CLEAN-12 · 表达式证据 | [跨版本对照](../../../tests/operators.rs)检查第 64 条观测、根表达式、嵌套路径替换、筛选后实体序号和变量作用域。[预算单测](../../../src/qualitygate/rule_engine/scalar_collections_tests.rs)核对省略计数、位置解析次数和最终超时。[V4 单测](../../../src/qualitygate/rule_engine/operators_v4_tests.rs)验证精确阈值及关联位置。 |
| CLEAN-13 · 文件清单 | `file_inventory_assertions_cannot_be_skipped_by_a_delta_selection` 核对四个版本的增量误用及行数边界。`file_selection_distinguishes_missing_changed_bytes_from_deletions_and_exclusions` 区分证据缺失、删除和排除。 |
| CLEAN-14 · 可执行声明 | [公共接口测试](../../../tests/rule_api_compatibility.rs)比较四个版本的完整报告和恢复前后的目录序列化字节。拒绝 ID 错配、缺少定义、同项双定义和非法断言，另设对照保留 V1 直接选择文件的兼容行为。 |
| CLEAN-15 · V2 复用与当次事实 | [目录测试](../../../src/qualitygate/rule_catalog/execution_catalog.rs)检查编译结果的共享、释放及丢失时的报错。`prepared_v2_uses_fresh_facts_and_a_new_policy_even_for_the_same_id_and_version` 分别更换文件和同名同版本策略。`parallel_v2_selections_bind_patterns_by_rule_id_in_live_and_frozen_catalogs` 并发核对两条结果相反的规则。[V4 采集测试](../../../src/qualitygate/rule_engine/custom_rules/expression_v4_tests.rs)交替传入有效、过期及不完整的证据。 |
| CLEAN-16 · 共享遍历 | [算子测试](../../../tests/operators.rs)手工核对布尔结果已确定的表达式仍消耗 16 次操作、31 个扫描字节和 26 个物化字节。100,000 步完成，100,001 步中止。集合判断覆盖布尔值和 2⁵³ 附近的相邻整数。恒真分支不能掩盖集合类型混用或对标量读取字段。[纯 V4 测试](../../../src/qualitygate/rule_engine/assertion_v4.rs)在嵌套绑定中途注入超时，并检查重新执行时的两个来源位置。V3 和 V4 适配器测试验证复用时仍扣除准备耗时。 |
| CLEAN-17 · 目录生命周期 | [目录测试](../../../src/qualitygate/rule_catalog/execution_catalog.rs)检查共享范围与还原上限。[并发和可编辑规则](../../../tests/rule_api_compatibility.rs)更换选择器、快照、计数上下界和必需路径。[V2 转换测试](../../../tests/operators/v3.rs)与旧解码器对照并检查资源边界。[嵌套转换](../../../src/qualitygate/rule_catalog/operator_v3_tests.rs)在拒绝时保留操作数名称与参数下标。 |
| CLEAN-18 · 表达式覆盖 | [算子测试](../../../tests/operators/v3.rs)逐版本对照 V2–V4 发布的 Schema，核对每个算子均走过两个入口。[来源测试](../../../src/qualitygate/rule_catalog/operator_tests.rs)在首个非法名称或第 17 个来源停止。 |
| CLEAN-19 · 字段可用性 | [公开接口测试](../../../tests/rule_api_compatibility.rs)覆盖空提交集合、范围声明与嵌套变量。[命令行测试](../../../tests/rule_authoring.rs)检查被拒绝的操作数、模式或语言的指针，保留原策略。 |
| CLEAN-20 · 生产者覆盖 | [V4 证据测试](../../../src/qualitygate/rule_engine/custom_rules/expression_v4_tests.rs)覆盖空指标报告的采集下限、筛选前的记录、缺项、重复配对、摘要格式、共享生产者和各来源预算。[归一化测试](../../../src/qualitygate/tool_evidence/normalization_tests.rs)拒绝同一行中有歧义的克隆端点。 |
| CLEAN-21 · 快照库存 | [库存测试](../../../src/qualitygate/tool_evidence/inventory_tests.rs)更换范围、方法、模块前缀和缓存输入。[集合测试](../../../src/qualitygate/tool_evidence/collection_validation.rs)核对物理行、空库存的字节上限与期限。 |
| CLEAN-22 · 循环成员查询 | [成员查询测试](../../../tests/operators/membership.rs)覆盖 4,096 次查询、外层绑定、观测顺序、长文本和扫描上限。[V3 测试](../../../src/qualitygate/rule_engine/operators_v3_tests.rs)检查后续缺失字段，[V4 测试](../../../src/qualitygate/rule_engine/operators_v4_tests.rs)核对精确小数和更换输入后的结果。 |

覆盖率、Bazel 与最终快照报告补充上述测试，不将启发式审查信号变为语义证明。
稳定工具链本地检查和 nightly Miri/ASan 结果单独记录。


## Skill 指引与设计评审

[SKILL-GUIDANCE-01–09](../../../codespec/requirements/skill-guidance.md) 区分指令路由、
确定性规则证据与需要上下文的原则评审。[研究记录](../../../knowledge/best-practices/engineering-standards/guides/skill-contracts.md)
将原有缺口映射到四张卡片及其可执行边界。

| 需求 | 证据及边界 |
| --- | --- |
| 模式与单一验证流程归属 | `tests/quality/skill_package.rs` 验证真实 Markdown 链接可达性及唯一初始化/最终检查契约，不要求每份文档重复完整指令。 |
| 独立运行时与显式选择 | `tests/quality/skill_startup.rs` 使用真实 CLI 执行随包示例：runtime-only 不需要仓库/配置，配置检查独立执行，保留显式可执行文件/资产、失败分类与平台选择。各原生平台证据分别记录。  `tests/cli.rs` 在 Git 仓库外验证纯文本和 JSON 版本输出。 |
| 四张来源绑定设计卡 | `tests/review_pack.rs` 通过导出的 Schema/来源绑定使用原公共包与设计包，覆盖默认可选且未采用、夹具采用、角色选择、来源失效与迁移。它证明指令处理，不证明语义设计质量。 |
| 初始化和最终证据不变式 | `tests/init.rs` 覆盖自定义配置、指定策略引用、index/commit 可用性及格式错误；`tests/feedback.rs` 验证修复反馈仍保留完整报告范围、快照/策略绑定、待完成验收与未完成执行。 |
| Skill 工作目录 | `tests/quality/skill_startup.rs` 在含空格的目标路径执行随包示例，核对各次运行的证据隔离。`tests/rule_authoring.rs` 验证工作目录里的草稿能生成到约定的项目规则路径。 |
| 原则覆盖与 Agent 行为 | 独立前向测试使用目标任务及相邻任务，保留提示、Skill 版本/运行时/模型、动作轨迹、原始产物与结果。此证据单独记录；打包/Schema 成功不等于行为验证成功。 |
| 开发过程证据 | [本仓库文档任务](../../../qualitygate/tasks/documentation.yaml) 选择实际文档测试。`tests/agent_contracts.rs` 验证任务验收进入提示。IG-12 的边界回归及相邻对照使用 `cargo test --locked --all-features --test coverage coverage_thresholds_use_exact_counts_before_rounding_percentages -- --exact`。发布前记录待发布 SHA 的 PR Checks 和 Bazel 结果。 |
| 升级后的规则兼容性 | `tests/custom_rules.rs::upgraded_cli_keeps_the_reviewed_v1_project_rule_without_migration` 从项目原目录加载 v1.7.3 夹具，验证通过及违规用例、规则文件内容不变，并在修改规则后判定旧评审失效。 |

四条示例义务默认可选、未采用且仅传递指令，其投影或评审结论均不改变确定性门禁。
前向测试和最终检查执行后才能记录结果；缺少轨迹仍是未验证。本表是验收证据索引，
不宣称列出的所有检查或模型行为已经通过。

## Skill 与规则证据边界

[SKILL-BOUNDARY-01–07](../../../codespec/requirements/skill-rule-boundaries.md) 对应已复现的语法误报，
以及替换所选输入或夸大验证范围的指令。[研究记录](../../../knowledge/best-practices/engineering-standards/guides/skill-rule-boundaries.md)
区分一手资料、本机 Bash 帮助和仓库反例。

| 需求 | 可重复证据及限制 |
| --- | --- |
| 版本化 SQL/Shell 操作数边界 | `builtin_rules::language_syntax::tests::{sql_formatting_distinguishes_python_operators_from_database_placeholders, shell_brackets_are_checked_only_in_test_commands, shell_assignment_review_uses_command_position_instead_of_physical_lines, shell_traps_check_signal_operands_instead_of_action_text, bounded_comparison_recovery_cannot_hide_other_syntax_errors}`；`tests/issue12_rules.rs::{shell_spacing_and_traps_respect_shell_operand_boundaries, shell_syntax_recovery_is_specific_and_invalid_evidence_stays_incomplete}`；`tests/issue16_rules.rs::sql_query_review_accepts_bound_parameters_and_reports_actual_formatting`。语法信号不证明查询安全或完整 Shell 正确性。 |
| 冻结 version 1 兼容性 | `builtin_rules::language_syntax::tests::frozen_v1_review_definitions_keep_their_original_source_pattern_behavior` 往返 20 条 v1 定义并保留原匹配结果。新 catalog 定义升为 version 2，不降低 severity 或 requiredness。`tests/selfcheck.rs::full_corpus_runs_real_evaluators_and_keeps_negative_cases_green_only_on_golden_agreement` 在完整案例库中保留原有 36 个语言评审结果，另逐项核对本次 13 条规则的 78 个迁移样例及其所选版本。`selfcheck::fixture_execution::tests::builtin_observations_preserve_selected_definition_versions_for_every_execution_outcome` 验证通过、违规和 incomplete 结果均传播所选版本。 |
| Active/ref/local 权威及可修复初始化 | `tests/policy_promotion.rs::only_independent_signed_exact_validation_can_activate_a_policy_and_history_is_immutable` 验证本地默认配置缺失、另选不存在的配置路径时，仍保留 signed-active source/trust，且不创建任何配置文件。`tests/init.rs::{explicit_policy_reference_never_suggests_local_initialization, snapshot_guidance_depends_on_local_policy_and_selection, unreadable_or_malformed_configuration_does_not_suggest_init}` 保留引用、快照与配置错误的区别。 |
| 完整采集查找与交付诊断 | `tests/file_contracts.rs::cli_file_contracts_distinguish_complete_lookup_from_delivery_findings` 对比历史缺失/超长文件在 CLI full 与 core repository 范围的结果，覆盖所选删除/修改和路径反馈。全仓义务仍需额外的充分证据。 |
| 既有规则包与运行时能力 | `tests/custom_rules.rs::{private_rule_runs_on_java_and_python_with_stable_diagnostics_and_snapshot_isolation, project_rule_directory_is_loaded_from_selected_policy_snapshot}`、`tests/quality/skill_startup.rs`、`tests/operators/v3.rs` 证明各自执行契约；保留/迁移、legacy 检查及不擅自安装的决策需单独前向轨迹。 |
| 封存的非默认试点参数 | `pilot_acceptance::pilot_contracts::tests::v6::v6_preserves_nondefault_sealed_controls_and_uses_the_selected_stop_limit` 保留 1+1 mix 和阈值 3，接受第三次尝试的已验证进展，保留整体证据未完成，并拒绝封存后修改。 |
| Feedback 与服务商执行范围 | `tests/feedback.rs::compact_feedback_retains_full_unfiltered_evidence_and_pinned_delivery_commands`；`tests/agent_host.rs::consuming_agent_receives_the_current_prompt_on_start_and_repair_before_immutable_delivery`；`tests/judgment_provider.rs::advisory_provider_retains_original_gate_and_binds_calibrated_warning_evidence`。Feedback 渲染不调用模型；host/provider 执行不替代原门禁。 |

本节是验收映射，不是完整检查或前向测试通过记录。最终快照检查和独立保留的行为轨迹须执行后
记录；未覆盖平台和未完成运行仍是明确的证据缺口。

## 原生语法审查规则

`NATIVE-SYNTAX-01` 对应 `builtin_rules::native_syntax::tests`（语法形状、注释/字面量、无关名称、数值宏、
格式错误/过大/超时输入）与 `tests/issue18_rules.rs`、`tests/issue19_rules.rs`（CLI 显式启用、固定语言、
花括号初始化、已有头文件修改、新增行选择、解析失败、路径排除与拒绝正则覆盖）。三组 selfcheck 中
issue18/19 的样例及独立 golden 使用同一执行器。语法证据不等于编译器语义证据。

## 快照、初始化与采集

资源与并发审计另有集中维护的 [CodeSpec 验证记录](../../../codespec/test/README.md)。

| 需求领域 | 主要可重复证据 |
| --- | --- |
| 发布版本、Skill 包与网站链接一致性 | `tests/quality/site.rs::pages_site_links_resolve_and_match_the_release_version`、`pages_workflow_deploys_only_the_static_site_from_main`；`tests/quality/skill_package.rs::skill_package_contract_is_complete_and_matches_the_cli_version`；`tests/quality/documentation.rs` 文档链接和双语目录门禁 |
| YAML-EXPANSION-01：分配前展开预算、UTF-8、别名、映射键、深度、错误保留与恢复 | `check_planning::yaml_budget::tests`；`tests/doctor/yaml.rs`；`tests/rule_authoring.rs::expanded_rule_yaml_is_rejected_before_generation_and_preserves_inputs`；`tests/policy_promotion.rs::external_yaml_trust_expansion_is_rejected_before_policy_store_access` |
| YAML-SCALAR-WORK-01：类型解析前的标量文本预算、数值别名、嵌套锚点成本、键/标签、编码与诊断位置 | `check_planning::yaml_scalar_work::tests`；上述 YAML-EXPANSION-01 配置、任务、规则和外部信任回归中的数值场景 |
| 快照选择、执行、报告与退出语义 | `tests/cli.rs`、`tests/execution.rs`、`tests/policy.rs`、domain 单元测试 |
| [EVO-02-04](../../../codespec/requirements/agent-acceptance-evolution.md) · 可选候选内容核对 | [`tests/delivery_scope.rs`](../../../tests/delivery_scope.rs) 中的 `content_pinned_delivery_recheck_refuses_changed_bytes_while_default_follows_worktree` 在相同 Git 基线下执行建议的复检命令。摘要失配时在保存报告或导出交付包前返回退出码 2。默认命令检查改动后的文件。`expected_content_digest_requires_the_canonical_sha256_spelling` 覆盖参数格式错误。 |
| SNAP-RENAME-01：确定性一一配对重命名来源、多余副本为新增、未配对旧路径为删除 | `snapshot::tests::rename_sources_are_consumed_once_in_path_order`：文本/二进制/空内容、保留原文件及权限；`tests/delivery_scope.rs::surplus_rename_copies_remain_added_and_subject_to_delivery_rules`：worktree/staged/path/diff 诊断及修复；`tests/benchmarks.rs::duplicate_content_rename_storm_consumes_each_old_path_once`：18,000 个相同来源及多余副本；既有采集超时测试继续执行 |
| SCOPE-INDEX-01：借用单次操作索引，保留别名、当前键优先及反馈范围语义 | `snapshot::scope_index::tests`：与单次查询逐项比较、重复别名、公开快照变更，以及 2,000 个变更/5,000 个未变更路径清单；既有 delivery、report、coverage 集成目标 |
| HISTORY-WORK-01：8 MiB 批量消息获取与声明历史共享 60 秒截止时间 | `snapshot::messages::tests`：Git 顺序、UTF-8 编码、换行/NUL 语义、非法 framing、提交数量及累计字节；`snapshot::history::tests`：执行前和完成时截止时间、内容驻留及解码前计量；`snapshot::git::tests::expired_git_parsing_stops_before_returning_partial_inputs` |
| 初始化与能力缺口 | `tests/init.rs` |
| XML-DISCOVERY-01 有界 Maven 建议性发现、独立元数据缺口及策略保留 | `check_planning::discovery::maven_manifest::tests`：精确 32 层/100,000 节点边界、字面标记、XML 格式与命名空间；`tests/init/maven_xml.rs`：输入摘要、缺失策略时创建候选、已有策略字节保留、其他项目发现和修复恢复 |
| CONFIG-FILE-01 配置与发现输入限于有界普通文件，保留缺失策略语义，非法输入后不发布候选 | `config::tests::configuration_file_size_budget_is_inclusive_and_precedes_parsing`；`tests/init.rs::fifo_configuration_is_rejected_without_initialization_or_replacement`、`fifo_ignore_file_blocks_discovery_before_candidate_publication`（Unix）；既有不可读/格式错误策略回归 |
| RULE-ASSET-01：实际读取总量、文件/字节包含边界值、普通资产目标 | `rule_catalog::catalog_assets::tests`：1 MiB/256 边界、稳定顺序、普通/特殊文件符号链接及元数据长度为零的反例；`tests/selfcheck.rs::underestimated_asset_lengths_are_incomplete_before_parsing_and_recover_after_repair`：Linux procfs 实际字节在解析前触发额度、结构化未完成及修复后的规则/语料身份恢复 |
| 仅复用编译期内嵌的标准，逐次校验快照内容 | `rule_catalog::catalog::scenario_tests::only_embedded_standards_are_shared_across_catalog_loads` 验证同一路径、相同字节数的非法新规则会被拒绝。 |
| 大文件测试 overlay、受保护容量授权、人读引导转义 | `tests/test_effectiveness.rs::raised_file_budget_reaches_both_test_effectiveness_executions`；`tests/policy_validation.rs::protected_file_capacity_is_bounded_authorized_and_used_for_both_policies`；`report_evidence::render::tests::preflight_guidance_escapes_controls_without_changing_json_paths` |
| 超大文件采集仍为 incomplete，并报告实际字节数与最小重试预算 | `fixtures/golden/stress.json` 的 `snapshot-oversized` 精确约束 采集诊断；incomplete 结论与默认 2 MiB 限制不变 |
| 首次错误格式、HEAD/工作区建议性预检、大文件显式容量和策略约束 | `tests/init.rs::first_run_errors_honor_formats_and_show_an_action`、`init_preflights_tracked_ignored_and_untracked_large_files_without_reading_content`、`init_retains_incomplete_preflight_and_cannot_recommend_an_unsupported_budget`；`tests/large_repository.rs::legacy_large_blobs_are_acquired_explicitly_without_hiding_policy_or_source_changes`、`raised_file_budget_preserves_full_snapshot_bytes_and_digest_under_path_filtering`；`snapshot::git::tests::explicitly_permitted_large_blobs_use_nonempty_bounded_batches` |
| 缺失策略引导、原始命令参数、显式策略引用和 Windows 路径安全展示 | `tests/init.rs::first_run_errors_honor_formats_and_show_an_action`、`missing_custom_configuration_is_carried_into_the_command`（直接执行包含空格和单引号的返回参数）、`explicit_policy_reference_never_suggests_local_initialization`、`snapshot_guidance_depends_on_local_policy_and_selection`、`unreadable_or_malformed_configuration_does_not_suggest_init`；`paths::tests::displays_ordinary_windows_paths_without_verbatim_prefix`（Windows） |
| DIST-04 Skill 配置前置检查、自动初始化、失败停止与初始化后复查 | `tests/quality/skill_package.rs::skill_initialization_contract_requires_auto_init_stop_and_recheck` 验证入口元数据、只读启动示例、初始化边界和操作说明 |
| DIST-05 Skill 路径、原生运行时选择和只读启动 | `tests/quality/skill_startup.rs` 对真实 CLI 执行打包的 Bash/PowerShell 示例，覆盖含空格路径、自定义配置、PATH 回退、保留/无效资产覆盖及缺失/损坏配置；Linux 额外验证非 Linux 平台不会选择 Linux 资产。初始化和发布契约继续由 `tests/quality/skill_package.rs` 验证。 |
| 大仓库获取和性能边界 | `tests/large_repository.rs`、`tests/benchmarks.rs`、`tests/policy_performance.rs` |

## 规则、策略与工具证据

| 需求领域 | 主要可重复证据 |
| --- | --- |
| 能力依赖方向 | `architecture_development_diagrams_match_permitted_dependencies` 对照中英文开发视图与允许的依赖边。`architecture_module_graph_is_acyclic_and_respects_owners` 检查实际依赖，记录源文件摘要与引用位置。 |
| 多份报告的类型化覆盖率 | `combined_coverage_counts_escaped_bytes_before_merging_each_report` 验证刚好用完预算和超出 1 字节的边界。`combined_coverage_enforces_the_real_thirty_two_mib_limit` 检查实际的 32 MiB 上限。`overlapping_coverage_cannot_feed_typed_facts_or_erase_later_reports` 验证覆盖范围重叠后仍保留后续报告的独立发现。 |
| 检查输入、快照范围、命令适用性与验证交付边界 | `architecture_keeps_snapshot_scope_and_input_boundaries_acyclic` 验证允许和禁止的引用。`architecture_module_graph_is_acyclic_and_respects_owners` 对生产源码执行相同检查。`check_workflow_paths_preserve_public_module_identity` 在 Cargo 与 Bazel `//:check_workflow_compatibility_test` 中核对原有 Rust 导入路径。`active_policy_requires_live_trust_and_rollback_authorizes_exact_current` 验证捕获的受保护路径与启用策略不一致时拒绝执行。[预检](../../../tests/doctor.rs)、[资源范围](../../../tests/delivery_scope/resources.rs)、[命令适用性](../../../tests/command_applicability.rs)及[验证交付](../../../tests/delivery.rs)覆盖工作流行为。 |
| GRAPH-WORK-01：索引化迭代依赖遍历与稳定策略顺序 | `check_planning::dependencies::tests`：首个就绪节点等价、有环/未知/重复依赖、10,000 节点反向链、profile 闭包、待完成检查及禁用依赖；既有 `check_planning::trigger_selection::tests` 和 `tests/command_applicability.rs` |
| 规则实现边界与既有 Rust API | `architecture_rejects_rule_engine_dependencies_on_builtin_implementations` 检查直接引用和经由兼容路径的引用。`architecture_keeps_trailer_analysis_independent_of_rule_evaluation` 验证 trailer 分析可导入共享声明字段，并拒绝对求值模块的依赖。`architecture_checks_exact_public_rule_compatibility_exports` 核对旧规则导出。[共用兼容性夹具](../../../tests/rule_api_compatibility.rs) 在 Cargo 和 Bazel `//:rule_api_compatibility_test` 中检查历史路径与诊断。 |
| BUILTIN-WORK-01：共享 10,000 条/8 MiB 预留预算与 30 秒分析截止时间 | `builtin_rules::dispatch::builtin_limits_tests`：展开诊断字节、结构诊断数量、并行共享预留及多行变更范围；`report_evidence::diagnostic_budget::tests::builtin_workers_reject_expired_deadlines_before_retaining_findings`；`rule_engine::markers::tests`：索引邻接、标记边界与 2,000 个独立实体 |
| FACT-WORK-01：Schema 1/2/3 事实采集计入重复标记声明，并为独立选择器提供本地预算 | `rule_engine::custom_rules::selection::tests::every_rule_version_bounds_repeated_marker_declaration_bytes`、`selectors_without_an_external_budget_still_reject_excess_subjects`；既有共享命名来源及未完成采集测试 |
| COMMAND-SCOPE-01：显式语言/路径/输入命令选择、依赖保留及全局输入变化保守失效 | `application::tests::command_selection_precedes_environment_and_prerequisite_checks` 验证跳过与阻塞的顺序及进程未启动。`check_planning::trigger_selection::tests`；`tests/command_applicability.rs`：隔离 Git 仓库、混合语言、选择器、旧/新路径、空交付、默认兼容、策略变化、依赖、路径反馈与未完成执行；`c_headers_activate_both_c_and_cpp_consumers` 验证 `.h` 头文件的保守语言选择 |
| SYNTAX-REUSE-01：单次检查有界语法事实与内置声明语言默认值 | `source_analysis::syntax::cache::tests`；`builtin_rules::structure_rules::tests::declared_builtin_languages_avoid_unrelated_syntax_without_overriding_policy`、`shared_syntax_facts_preserve_cross_file_moves_and_rule_diagnostics`；既有 `tests/issue9_rules.rs`、`tests/custom_rules.rs` 和语法/实体变更单元测试保留诊断、非法输入失败和跨文件移动语义 |
| IMPORT-BOUNDARY-01：语法导入允许和禁止边界、缺失语言与未完成执行 | `tests/rule_management.rs::import_boundary_cli_distinguishes_declared_forbidden_and_uncovered_imports` 在隔离 Git 仓库断言完整 CLI 门禁、退出码、诊断分类及阻塞语言。`import_boundary_cli_modes_keep_counts_and_require_language_coverage` 验证显式指定模式时的行为。`import_boundary_cli_schema_agrees_with_description_and_preserves_project_schema` 检查两类 Schema 导出。单元测试覆盖范围、组合导入和共享截止时间。 |
| RULE-LANGUAGE-78 项目规则语言登记、能力子集及实体选择前拒绝 | `tests/rule_authoring.rs::project_rule_language_and_syntax_capabilities_agree_across_cli_entry_points` 覆盖规则验证、生成、目录读取及检查预检。`named_project_rule_sources_share_the_syntax_declaration_contract` 覆盖 V3/V4 命名来源。`rule_engine::custom_rules::scenario_tests::syntax_declaration_gaps_block_rules_that_bypass_the_catalog` 区分无效声明与合法规则零匹配。 |
| ARCH-GRAPH-01 快照依赖环、边许可、未解析比例、预算、交付定位和冻结重放 | `tests/dependency_graph.rs`, `builtin_rules::dependency_graph`, `builtin_rules::graph_cycles`, `source_analysis::graph_imports`, `source_analysis::graph_rust`, `policy_lifecycle::validation_workflow` |
| ARCH-MAP-01 移动及移动并修改的快照归属、独立字段诊断、v1/v2 预检与冻结策略包输入 | `tests/architecture_coverage.rs`、`tests/policy_candidates.rs`、`tests/doctor.rs`、`architecture_model::inventory::tests`、`policy_lifecycle::policy_loading::tests` |
| CONSTRAINT-01 来源绑定清单、采用、快照覆盖与显式缺口 | `tests/constraint_coverage.rs`；`constraint_coverage::constraint::tests` |
| RULE-OUTPUT-01: bounded diagnostic records, serialized bytes and replay expansion | `report_evidence::diagnostic_budget::tests`; `tests/custom_rules/output_budget.rs`: v1/v2/v3 incompleteness, retained findings, expression/fixed allowance and repair |
| OPERATOR-01 严格 v2 组合、完整事实、共享预算和有界来源观察记录 | `tests/operators.rs`；`rule_catalog::operator::tests`；`rule_engine::operators_v2::tests`；既有 `tests/rule_authoring.rs`、`tests/custom_rules.rs` 保持 v1 回归 |
| OPERATOR-01/02 与 V4 深层表达式路径、完整分支和观测计数 | `tests/operators.rs::full_depth_paths_retain_argument_indices_even_in_decided_boolean_branches`、`examples/operator_benchmark.rs::operator_benchmark_checks_complete_outcomes_for_both_verdicts` |
| V3 与 V4 在同级表达式复用变量名时保留来源内下标并清除内层绑定 | `tests/operators.rs::sibling_bindings_keep_source_relative_indices_and_release_inner_names` |
| V3 与 V4 按内容比较借用与计算得到的字符串，只允许路径预览 | `borrowed_and_computed_text_compare_by_content_and_only_paths_have_previews`、`missing_previews_are_bounded_and_do_not_echo_general_strings` |
| OPERATOR-SET-01 有界集合索引、首次来源/顺序、Unicode 精确相等、重复值与完整空集合操作数 | `tests/operators/v3.rs::v3_file_correspondence_scales_without_relaxing_shared_budgets`；`rule_engine::operators_v3::tests`：成员关系对照、稳定观察记录、20,000 个重复标量、小左集合/大右集合子集、无用索引避免与索引操作/扫描耗尽 |
| OPERATOR-SET-01/02 V3 与 V4 有序投影、4,096 个源码文件、补齐、尾部乱序、重复的 4,000 字节长值及原预算边界 | `tests/operators/v3.rs::ordered_file_sets_report_all_missing_counts_and_repair_within_the_same_budget`, `ordered_sets_keep_duplicates_and_recover_from_late_inversions`, `ordered_prefix_includes_odd_tails_without_reordering_equal_origins`, `reversed_sets_still_fit_the_previous_operation_budget`, `ordered_index_charges_comparisons_and_only_allocates_needed_buffers`, `ordered_lookup_keeps_long_repeated_values_within_the_scan_budget`, `nearby_probes_keep_the_predecessor_of_repeated_gaps` |
| OPERATOR-SET-02 V3/V4 首尾替换、有序差集、缺项预览上限及量纲校验 | `tests/operators/v3.rs::{anchored_paths_and_missing_origins_agree_across_both_operator_versions, anchored_and_set_operations_are_strict_about_shapes_and_scalar_types}`, `set_operations_agree_with_a_linear_oracle_across_index_thresholds`, `empty_and_invalid_inputs_cannot_bypass_evaluation_errors`, `rule_engine::scalar_collections::tests`, `rule_catalog::operator_v4::tests::difference_preserves_measurement_dimensions_for_later_operators` |
| OPERATOR-02 | `tests/operators/v3.rs` (via `tests/operators.rs`): named source correspondence, unchanged tests, staged/path scope, source/policy changes, schema/generation compatibility, missing facts and exhaustion; `rule_catalog::operator_v3::tests` and `rule_engine::operators_v3::tests`: lexical typing, projection, set operations, UTF-8, provenance and shared budgets; `rule_engine::custom_rules::selection::tests`: shared acquisition limits, reservations before copying and inherited syntax deadlines; `v3_acquisition_exhaustion_keeps_prior_violations_and_never_claims_complete_inputs`: incomplete acquisition retains fixed findings. |
| TFA-A03 · 精确小数排序 | [十进制测试](../../../src/qualitygate/tool_evidence/decimal_tests.rs)核对符号、零、相同前缀、38 位系数及最多 18 位小数。[V4 测试](../../../src/qualitygate/rule_engine/operators_v4_tests.rs)区分只在第 18 位小数不同的投影测量值。 |
| TFA-02/03/04/05：V4 类型化事实、精确观测与显式 producer 依赖 | `rule_catalog::operator_v4::tests`、`rule_catalog::tool_source_validation::tests`、`rule_engine::operators_v4::{tests,regression_tests}` 覆盖封闭字段、测量单位、十进制阈值、范围验证、完整空集合及有界词法/集合工作。`rule_engine::custom_rules::expression_v4::tests` 覆盖 clone 两端位置、0.80/0.82 采集边界、缺失或畸形证据以及逐规则 envelope/记录预算。`gate_execution::workflow::fact_workflow_tests` 实际执行一次通用 producer 供两条规则消费，区分 producer pass 与 consumer 违规，保留所需依赖，并拒绝过期/未声明事实。这些工程 fixtures 不构成原生工具效能或生产采用证据。 `fanout_{1,10,100}_consumer*` 分别用一个生产者的 128 条指标验证各消费者的阈值裁决。`project_dependencies_share_only_declared_groups_in_publication_order` 核对共享分配身份与顺序；`architecture_rejects_forbidden_dependencies_in_each_supported_reference_form` 验证普通导入、别名、重导出和直接调用。 |
| 内置与项目规则 | `tests/issue9_rules.rs` 到 `tests/issue20_rules.rs`、`tests/custom_rules.rs`、`tests/rule_authoring.rs` |
| OPERATOR-PORTABLE-01：Python/TypeScript 文件对应规则无需语言运行时 | `tests/operators/portable.rs::python_and_typescript_lambdas_need_only_the_cli_and_git`（Unix，通过 `tests/operators.rs`）：子进程 `PATH` 仅保留 Git，验证语言工具不可用、Schema 校验、未修改对应文件、违规、快照变化及来源过期；不执行项目测试，也不证明 Windows 运行时隔离 |
| 内置规则参数契约 | `descriptor_names_defaults_and_schema_properties_stay_in_sync` 核对名称顺序、缺失与显式为空的默认值和导出 Schema。`invalid_builtin_settings_report_the_first_actionable_problem_in_order` 验证同时出现多个问题时先报告的错误。 |
| 签名策略下的规则校验 | `policy_dispatch_keeps_signed_transition_and_lifecycle_evidence_separate_from_proposals` 核对策略生效前后普通报告与决策封装的信任来源和载荷。无效草稿判失败，缺失输入判执行不完整。 |
| 规则类别、修改、候选、推广与生命周期 | `local_and_archived_edits_agree_on_changes_retries_and_invalid_parameters` 对照本地文件与候选策略在修改、重试和无效输入后的结果。`parameter_edits_collect_distinct_roots_and_allow_sibling_prefixes` 验证只有编辑过的参数组才会覆盖默认值。另见 `tests/rule_management.rs`、`tests/policy_categories.rs`、`tests/policy_candidates.rs`、`tests/policy_promotion.rs`、`tests/policy_lifecycle.rs`。 |
| 文件契约与独立测试反例 | `tests/file_contracts.rs`、`tests/test_effectiveness.rs` |
| Maven、Python、兼容性、覆盖率与 SARIF | `tests/maven.rs`、`tests/python.rs`、`tests/compatibility.rs`、`tests/coverage.rs`、`tests/sarif.rs` 及显式 live 目标 |
| SARIF-EXPANSION-01：累计引用文本、借用逻辑名、有界位置保留与结果序列化 | `report_evidence::tool_reports::sarif::tests`：重复/跨 run 逻辑引用、转义符号、重复 URI 表；`report_evidence::json_budget::tests`：精确与转义 JSON 预算；`tests/sarif.rs::excessive_location_expansion_is_incomplete_preserves_inputs_and_recovers`：交付未完成、原始证据保留、输入不变及修复恢复 |
| REPORT-EXPANSION-01：跨文件及 JSON 转义的有界诊断保留 | `report_evidence::tool_reports::diagnostic_budget_tests`：ESLint、Checkstyle、PMD 共享路径、跨文件累计及转义；`report_evidence::json_budget::tests`：追加前拒绝；`tests/diagnostic_expansion.rs`：未完成、原始字节/摘要、输入保留、恢复到正常违规或通过 |
| REPORT-SOURCE-01：完整路径优先、简写唯一的共享索引解析 | `report_evidence::report_sources::tests`：目录边界、Unicode、当前/基线隔离及穷举等价；既有 `report_evidence::report_gate::tests`：行范围、重命名及受影响范围；`tests/report_sources.rs`：诊断/覆盖率映射、歧义、证据保留及修复 |
| REPORT-RENAME-01：原始源位置验证后的基线重命名索引 | `report_evidence::report_sources::tests::baseline_rename_*`：未变更/复制路径、Unicode、空结果、首个目标与单步映射；`report_evidence::report_gate::tests::baseline_line_validation_precedes_rename_mapping_to_a_longer_current_source`；`tests/report_sources.rs::renamed_baselines_validate_original_lines_preserve_evidence_and_recover`：基线行号未完成、原始证据、重命名重复诊断及修复 |
| PYTHON-METADATA-01 安装元数据为普通文件、有界读取与未完成 producer 证据 | `gate_execution::python_install::tests`：精确 2 MiB 边界、超大文件、目录与符号链接隔离；`tests/execution/python_metadata.rs`：有界子进程验证 FIFO/socket/目录/超大产物、证据保留、依赖阻断及普通文件恢复；真实 pip 仍由 `tests/python.rs` 验证 |
| REPORT-COUNT-01 测试与覆盖率报告累计计数的溢出检查、证据保留与依赖阻塞 | `report_evidence::report_gate::tests::matched_entity_totals_reject_overflow_across_test_and_coverage_reports`；`tests/execution/report_counts.rs` |
| JUNIT-EVIDENCE-01 共享套件/结果校验、普通报告可选元数据、矛盾报告保留与依赖阻塞 | `report_evidence::tool_reports::tests::junit_validates_optional_counters_in_every_suite`、`junit_rejects_contradictory_outcomes_and_detached_records`、`junit_nested_summaries_count_each_case_once`；`report_evidence::tool_reports::test_cases::tests`；`tests/execution/junit_counts.rs`：未完成与违规区分、原始字节/摘要保留及修复恢复 |
| XML-DEPTH-01 递归报告解析前的迭代元素深度限制 | `xml_parsing::document::tests`：精确 32 层边界、拒绝 128/2,000/50,000 层与字面标记；`report_evidence::tool_reports::tests::xml_reports_reject_excessive_nesting_before_tree_parsing`：六种 XML 报告格式；配对 JUnit 单元测试及 `tests/execution/junit_counts.rs`：超深报告证据保留与依赖阻塞 |
| XML-ADAPTER-01 五个 Maven/兼容性入口共用深度和节点限制 | `xml_parsing::document::tests`：精确 100,000 节点边界；`maven_analysis::project_model::tests::manifest_and_effective_model_obey_xml_depth_and_node_limits`、`maven_analysis::dependency_usage::tests::usage_model_obeys_xml_depth_and_node_limits`、`compatibility_verification::verifier::tests::compatibility_and_inventory_obey_xml_depth_and_node_limits`；`tests/execution/maven_xml.rs` 与 `tests/compatibility/xml_limits.rs`：原始字节/摘要保留、依赖阻断及修复恢复 |
| XML-ATTRIBUTES-01 树解析前的元素级和文档级属性预算 | `xml_parsing::document::tests` 与 `check_planning::discovery::maven_manifest::tests`：精确 1,024/100,000 边界、命名空间、字面文本和计数重置；报告、配对 JUnit、Maven、usage 与兼容性单元测试覆盖各 XML 入口；`tests/init/maven_xml.rs` 和 `tests/execution/junit_counts.rs`：缺口、策略/产物保留、依赖阻塞及恢复 |
| XML-NAMESPACE-01 XML 解析前共享的纯命名空间工作预算 | `xml_parsing::xml_budget::tests`：精确预算、算术检查、栈边界与兄弟节点累计；`xml_parsing::document::tests::xml_namespace_work_bounds_inherited_scopes_and_qualified_names` 和 `check_planning::discovery::maven_manifest::tests::discovery_namespace_work_bounds_scope_expansion_and_name_resolution`：继承展开、名称查找和常规重复声明；各 XML 入口测试、`tests/init/maven_xml.rs` 与 `tests/execution/junit_counts.rs` 验证缺口、证据保留及恢复 |
| COVERAGE-THRESHOLD-01 精确计数判定、小数阈值相等、可选分支与空测量集合 | `report_evidence::coverage::tests`；`tests/coverage.rs::coverage_thresholds_use_exact_counts_before_rounding_percentages` |
| LCOV-SUMMARY-01 源文件与声明/观测计数诊断、原始证据保留和未完成判定 | `report_evidence::tool_reports::tests::lcov_sections_merge_by_identity_and_validate_source_summaries` 在合法源文件段之后验证四种计数器；`tests/coverage_llvm_live.rs::rust_lcov_reports_require_measured_branches_and_consistent_source_summaries` 在独立 `coverage-producers` 作业中执行锁定的 LLVM 导出器。 |
| OUTPUT-INPUT-01 报告及项目输出与输入冲突时准备前拒绝、静态预检、基线保护、报告新鲜度与命令启动完整性 | `tests/execution/preparation.rs`；`tests/cli.rs` 与 `tests/execution.rs` 的旧报告回归 |
| OUTPUT-PATH-01 规范化输出名唯一、基线清单独立、合法别名保留与报告计数不重复 | `config::tests::report_output_names_are_unique_after_normalization_without_rewriting_policy` 及相邻基线/项目单元测试；`tests/execution/output_aliases.rs` |
| SHARED-EXECUTION-01 基线派生范围绑定、不可变执行输入/摘要共享、独立工作区与输入替换检测 | `snapshot::tests::derived_baseline_preserves_binding_and_isolates_shared_execution_inputs`：基线/当前摘要绑定、创建时拒绝等长内容篡改及永久失败；`snapshot::input_guard::tests`；`tests/ratchet.rs`；`tests/compatibility.rs` |
| SHARED-EXECUTION-01 分批校验顺序、明确命名的策略文件与验证摘要兼容性 | `dynamic_batches_preserve_indices_and_report_the_first_failed_path`、`literal_bootstrap_preserves_untracked_and_deleted_inputs_and_full_inventory`、`streamed_verification_matches_the_original_wire_identity` |
| SHARED-EXECUTION-01 相同 Git 对象、两棵树的独立预算、稳定重命名配对和摘要格式 | `shared_objects_keep_paths_modes_and_independent_tree_budgets`、`sha256_listings_share_bytes_and_duplicate_paths_are_rejected_per_side`、`ordered_merge_matches_path_lookup_and_first_available_rename`、`tree_digests_match_serial_framing_for_empty_and_mode_only_changes` |
| SHARED-EXECUTION-01 Git 分批传输和有界标准输出预分配 | `preflight_bounds_bytes_and_file_counts_before_acquiring_content`、`explicitly_permitted_large_blobs_use_nonempty_bounded_batches`、`stdout_reservation_neither_truncates_replies_nor_raises_stream_limits` |
| SHARED-EXECUTION-01 完整重读并复核源码字节、执行位、引用、范围与排除项 | `final_comparison_rereads_all_paths_and_preserves_scope_and_failures`、`final_comparison_checks_index_modes_and_reresolves_commits_with_identical_files`、`final_source_revalidation_blocks_stale_results_even_when_the_command_passed` |
| CONFIG-FILE-01 策略预读与执行独立加载规则目录 | `capture_and_execution_resolve_fresh_catalogs_and_preserve_declarations`、`all_policy_entry_points_reject_invalid_layout_and_unresolvable_builtins` |
| EXECUTABLE-FILE-01 重新校验命令和工具身份、独立日志与探测失败 | `repeated_programs_keep_every_probe_and_reject_conflicting_identities`、`successful_probe_retains_exact_output_identity_and_snapshot_inputs_on_each_side` |
| HAR-17 校验证据的暂存区与工作区 full 交付性能对照 | [成对快照基准](../../../examples/guardrail_cli_benchmark/snapshots.rs)、`snapshot_samples_reject_changed_inputs_skipped_probes_and_shared_logs`、[复现命令](01-development-and-quality-gates.md) |
| SHARED-EXECUTION-01 Linux 工作区监控、直接复核与命令交接 | `snapshot::input_events::tests`、`adjacent_commands_reject_replacements_and_writes_through_external_aliases`、`large_command_workspace_blocks_a_mutating_probe_and_all_followers`、`adjacent_commands_share_frozen_dependencies_but_keep_their_own_evidence` |
| SHARED-EXECUTION-01 暂存区和工作区 full 检查、探测日志独立性与线程等待时间 | `tests/large_repository.rs::full_profile_keeps_each_probe_and_independent_log_for_many_inputs`、`handoff_age_includes_worker_wait_and_intervening_checks_cancel_reuse`、`adjacent_commands_must_reprobe_tool_pins_and_recheck_output_paths`、`native_commands_require_fresh_invocation_parser_and_coverage_evidence` |
| SYNTAX-REUSE-01 完整语法符号清单、候选缺席、淘汰及工作量上限 | `complete_symbol_sets_only_prove_absence_on_exact_inputs`、`candidates_preserve_nested_changed_tokens_and_the_full_work_budget` `examples/syntax_benchmark.rs` 中的 `sparse_go_reuse_preserves_every_finding_and_its_order` 核对 5 条 Go 规则在 64 个文件上的有序指纹。 |
| 诊断棘轮 | `tests/ratchet.rs`、各语言/工具 ratchet 目标、`tests/c_family_ratchet.rs` |
| RATCHET-EVIDENCE-01 基线失败后保留当前文件/stdout 报告、双方错误与依赖阻塞 | `tests/ratchet.rs::ratchet_retains_current_file_and_stdout_reports_when_baseline_fails`：两种依赖基线的模式、多份当前报告、组合失败与修复；`ratchet_baseline_failures_timeouts_mutation_and_tool_mismatch_are_incomplete`：基线执行及身份验证失败后的原始字节/摘要保留 |
| INPUT-PROTECTION-01 Windows 共享读取、阻止原地写入与替换、属性永久失效、句柄数量限制及创建失败/释放时关闭 | `snapshot::input_guard::tests`：原地改写恢复反例、共享冲突、并存校验器、已有写入句柄与初始检查失败；`snapshot::tests`；`check_preflight::doctor_context::tests::exhausted_shared_budget_and_invalid_guard_never_start_another_probe`；`tests/selfcheck.rs`；`.github/workflows/windows-snapshot.yml` |
| INPUT-PROTECTION-01 写入被拒绝保留输入已验证状态、非零退出码和原始共享冲突错误；实际属性变化使覆盖率、基线和成对测试执行失效 | `tests/coverage.rs::native_coverage_repairs_preserve_raw_reports_and_reject_inconsistent_or_absent_evidence`；`tests/ratchet.rs::ratchet_baseline_failures_timeouts_mutation_and_tool_mismatch_are_incomplete`；`tests/test_effectiveness.rs::execution_gaps_and_non_assertion_failures_never_establish_effectiveness` |

## Agent 与任务验收

| 需求领域 | 主要可重复证据 |
| --- | --- |
| ASYNC-WORK-01：堆上命令调度、阻塞响应/测试摘要解析与报告渲染，证据不变 | `net::tests::maximum_provider_body_preserves_decoded_values_and_exact_wire_identity`；`report_evidence::render::tests::report_output_preserves_evidence_and_limits_severity_filter_to_diagnostics`；`repair_feedback::feedback_rendering::tests::retaining_feedback_preserves_report_and_exact_artifact_identity`；既有 CLI、feedback、decision-envelope 及 host 集成目标；`report_evidence::test_counts::tests::counting_keeps_captured_buffers_and_metadata_when_parsing_fails`；[有界栈调度回归](../../../tests/init/stack.rs) `rust_check_dispatch_preserves_outcomes_on_a_bounded_stack` |
| AGENT-01 — 绑定来源的 Agent 义务、按范围投影 Prompt、过期/缺失证据与冲突处理 | `tests/agent_contracts.rs`；`domain/agent_contract.rs` 范围单元测试 |
| AGENT-HOST-01 — Agent 注入、修复/恢复/切换、能力缺口、伪造报告、策略变化、不可变交付与规范路径边界 | `tests/agent_host.rs`；`tests/delivery.rs`，包括 `equivalent_repository_paths_cannot_bypass_delivery_confinement`；`tests/agent_loop.rs` 验证修复 fixture 完整读取 Prompt；`runner::tests::closed_stdin_is_incomplete_even_when_the_child_exits_successfully` 保留输入交付失败语义；纯判定 `domain/agent_host_tests.rs` |
| 任务、人工验收、provenance 与 Git trailer | `tests/manual.rs`、`tests/provenance.rs`、`tests/case_provenance.rs`、`tests/git_trailers.rs` |
| Agent 反馈与有界修复闭环 | `tests/feedback.rs`、`tests/agent_loop.rs`、显式 repair/live 目标 |
| FEEDBACK-WORK-01：延后诊断 JSON 构建，保留按顺序容纳成员的语义 | `repair_feedback::feedback_projection::tests::smaller_later_members_and_checks_survive_an_exhausted_inventory`：跳过超大成员后保留较小成员及标识更短的后续检查，独立超时证据与省略数不变；现有反馈单元/集成测试保持 UTF-8 截断、报告指针、完整命令、过滤及门禁权威。性能比较单独记录实际源码与测量范围。 |
| 试点封存、授权、证据与接受 | `tests/pilot_*`、`tests/pilot_seal/v8.rs` 到 `v10.rs`、pilot domain 测试。`v9_execution_receipts_cannot_reuse_initial_or_model_evidence` 验证不同类型的证据不能复用摘要。`v9_execution_window_includes_the_observed_second_and_rejects_overflow` 验证毫秒上界和溢出处理。 |
| Decision envelope 与可选判断 | `tests/decision_envelope.rs`、`tests/judgment_provider.rs` |

## 文档与分发

| 需求领域 | 主要可重复证据 |
| --- | --- |
| CI-NODE-01：Node 24 action 运行时，显式关闭 npm 自动缓存 | `.github/workflows/pr-checks.yml` 的 `eslint-project` 实际执行 ESLint ratchet 与修复测试；`.github/workflows/release.yml` 使用相同 setup 输入。`tests/quality/skill_package.rs` 验证发布打包，不执行发布。 |
| CI-WINDOWS-01 与 macOS 目标覆盖 | `tests/quality/gates.rs::documentation_repository_integration_gate_covers_cargo_targets` 按 Cargo 元数据核对原生分组。对照 `--all-targets` 逐目标核对完整及仅忽略用例的 `--list` 清单。每个平台的四个作业与 Windows 两种原生 Shell 预检均须通过，取消仍属未完成。 |
| PR 排队顺序与独立的失败证据 | `tests/quality/gates.rs::slow_pr_gates_queue_immediately_and_format_failure_keeps_short_checks_runnable` 核对长作业的依赖、格式与集成命令、短作业的取消条件。对照工作流创建时间、作业开始时间和完成时间。 |
| DIST-01 发布顺序 | `tests/quality/gates.rs::release_builds_wait_for_every_parallel_gate_and_only_pushes_publish` 验证依赖关系。手动试运行发布工作流，并用完整、缺少成员和被截断的归档验证清单检查。 |
| CI-ARTIFACT-01：Node 24 证据上传与静态 Pages 交付 | `tests/quality/site.rs::pages_workflow_deploys_only_the_static_site_from_main` 绑定站点路径及隐藏文件排除；`tests/quality/skill_package.rs` 校验打包。架构/覆盖率实际上传、`.github/workflows/selfcheck.yml` 三平台产物及 `.github/workflows/pages.yml` 部署需分别保留执行证据。 |
| CI-INVENTORY-01：由 Cargo 发现集成目标 | `tests/quality/gates.rs::documentation_repository_integration_gate_covers_cargo_targets` 使用有界、离线的 Cargo 元数据核对仓库策略，拒绝目标遗漏或过滤。`qualitygate.yaml` 与 CI `rust-integration` 作业使用字面量 `*` 目标选择器；实际执行与 `--list` 清单验证所选测试。忽略测试仍需在文档规定的环境中单独执行。 |
| 架构、文档、站点与 Skill 发布 | `tests/quality/architecture.rs`、`documentation.rs`、`site.rs`、`skill_package.rs` |

规则回归测试保留正例、反例、非法输入、边界和未完成证据。报告适配器分别测试解析归一化与真实
producer 调用；live producer 不可用时不能写成集成通过。

## 证据解释

试点 fixtures 证明计划封存、来源工件、执行顺序、停止规则、逐尝试模型/执行记录、旧 Schema 兼容和
v10 非财务阈值的机器契约。它们不提供所声明的真实任务清单、外部 owner/reviewer 签名、观察窗口、服务商
原始日志或人工收益测量。

修改行为时，应把每项需求关联到最窄的纯/单元测试，并在适用时提供集成反例。记录不支持的平台、
不可用工具、性能环境和全部 incomplete。实际验证范围由当前 Git 提交与 gate 报告标识，而不是历史
散文状态行。
`tests/decision_envelope.rs` 还验证相同采集内容下全仓与两个不同 `--path` 的证据摘要不可互换；
`tests/coverage.rs` 验证两种范围及空分母场景的实际/配置模式元数据。

## 交付范围与证据身份

| 行为 | 可重复证据 |
| --- | --- |
| 选择器确定交付、不可变上下文、排除、空交付和无位置命令失败 | `tests/delivery_scope.rs`；选择器复验 argv 保持 verification digest，并拒绝已移除的 scope 参数。 |
| 不同策略排除分别绑定输入，并遵守两棵树预算 | `tests/policy_validation.rs`；相同排除保留独立并行检查。 |
| 内容摘要不能替代绑定范围的验证身份 | `tests/decision_envelope.rs`；跨平台往返 check/feedback，区分相同字节上的两种路径过滤。 |
| 覆盖率实际/配置模式及空分母 | `tests/coverage.rs`；显式 live JaCoCo/ESLint 对照保留 delivery 与核心 repository 契约。 |
| 无生产代码变化的适用性依赖保留上下文 | `tests/test_effectiveness.rs`。 |
| 历史与新增诊断、两种 producer 顺序中的实例计数及 producer 错误 | `tests/sarif.rs`、`tests/execution.rs`、`report_evidence::report_gate::tests`。 |
| 不可用的全仓复验标记 omitted，交付复验仍可执行 | 反馈单元测试与 `tests/decision_envelope.rs`。 |

## 运行时与预检

| 要求 | 单元 / 纯领域证据 | 集成 / 平台证据 |
| --- | --- | --- |
| ENV-39-01/02：离线指纹、运行时要求与解析诊断 | `check_planning::runtime_validation::tests`、`check_preflight::readiness_contracts::tests` | `tests/doctor.rs`：离线 capabilities/Schema、兼容性反例 |
| ENV-39-03：指定计划与环境变量要求 | `check_planning::plan::tests` | `tests/doctor.rs`：依赖展开、任务变量、缺失/空值、staged/diff/policy 选择；`tests/policy_promotion.rs`：活动签名策略 |
| ENV-39-04：静态边界与有界探针 | `check_preflight::doctor_context::tests` | `tests/doctor/probes.rs`：超时、超限、空版本、脚本/输入/策略变化、敏感输出 |
| ENV-39-05：分侧文件预算 | `snapshot::selected_preflight::tests` | `tests/doctor/budgets.rs`：仅 base 超限、2/8 MiB、最大容量、总量、受保护排除、index、计数与截断 |
| ENV-39-06：预检协议与可执行建议 | `check_preflight::readiness_contracts::tests` | `tests/doctor.rs`：Schema 校验与建议 argv 重放 |
| ENV-39-07：Skill 流程、兼容表与原生 Shell | `tests/quality/skill_package.rs` | `pr-checks.yml`：保留调试断言/溢出检查、关闭调试符号的完整 Windows 目标分组；带空格路径的 PowerShell/Git Bash 验证 |
| DOCTOR-56：有界摘要、私有临时报告保留、原有退出码、写入失败及完整 JSON 兼容性 | `check_preflight::doctor_output::tests`、`check_preflight::doctor_summary::tests` | `tests/doctor/output.rs`：大量受阻诊断、独立目录、摘要/大小/Schema、非法配置与选择器、不可用存储及人类/JSON 格式 |
| EXECUTABLE-FILE-01：打开前校验普通文件，保留大小/摘要限制与符号链接兼容性 | `runner::identity::tests` | `tests/agent_host.rs::fifo_evaluator_is_rejected_before_opening_or_launching_the_agent`（Unix）：有界旧代码反例、未完成台账、无 Agent 启动或交付 |

`cargo test --test doctor --all-features` 是独立于原生单元测试的集成目标。
Windows 实际 CI 结果、完整 selfcheck、架构源摘要/行号证据、Cargo/Bazel 和至少 90% 行覆盖率
仍须分别通过。Miri 验证纯领域，ASan 验证原生单元测试；Linux 结果不能替代 Windows Shell
实测。见[运行时与预检](../02-reference/06-runtime-and-preflight.md)。

---

[上一章：自检与 fixtures](02-selfcheck-and-fixtures.md) · [全书目录](../README.md) · [下一章：试点评估](04-pilot-evaluation.md)

## RESOURCE-43: Default document and media exclusions

| Requirement | Evidence |
| --- | --- |
| Versioned suffix classification, precedence and bounded reason counts | `snapshot_scope::resource_exclusions::tests` |
| 复用采集列表、限制合并清单大小、排除未选中的中间 HEAD 路径 | `snapshot::limits::tests::shared_exclusion_inventory_bounds_the_union_and_ignores_bootstrap_omissions`; `tests/delivery_scope/resources.rs::resource_inventory_uses_acquired_trees_without_unselected_head_entries` |
| Exclude before per-file/aggregate budgets; base-only, changed, renamed, deleted, staged and diff resources | `tests/delivery_scope/resources.rs::default_resources_are_excluded_before_budgets_in_every_local_selector`, `aggregate_resources_do_not_consume_content_budget_and_unknown_types_still_fail` |
| Retention, opt-out, protected inputs, explicit exclusion conflicts, strict policy and selected policy | `tests/delivery_scope/resources.rs::retain_disable_and_protected_inputs_restore_acquisition_without_bypassing_limits`, `policy_selection_and_strict_configuration_apply_to_default_exclusions` |
| Missing command evidence stays incomplete; retained and declared tool dependencies remain available | `tests/delivery_scope/resources.rs::command_dependencies_need_retention_and_missing_evidence_stays_incomplete` |
| Policy/inventory identity, history consistency and timeout | `tests/delivery_scope/resources.rs::resource_policy_and_inventory_bind_snapshot_identity_and_history` |
| MR resources do not hide source violations | `tests/merge_request.rs::merge_request_excludes_large_documents_from_source_without_hiding_source_findings` |
| Bootstrap/custom source protection and retained resource read failures | `tests/custom_rules.rs::custom_rule_sources_are_protected_even_with_a_document_suffix`; `tests/delivery_scope/resources.rs::bootstrap_protects_configuration_with_a_resource_suffix`, `restored_resources_do_not_bypass_confined_path_failures` (Unix) |
| Complete counts with bounded details and restored over-budget resources | `snapshot::selected_preflight::tests::resource_counts_and_protected_overrides_survive_detail_truncation` |

## LANGUAGE-SYNTAX-01：可选语言规则的结构证据

| Requirement | Evidence |
| --- | --- |
| 语法、绑定、插值、纯注释变更与有界未完成 | `builtin_rules::language_syntax::tests` |
| [Issue #117](https://github.com/coolplayagent/qualitygate-cli/issues/117) · `py-no-global-in-function` 作用域、续行和同一行多条声明 | `python_globals_belong_to_the_nearest_scope_and_count_once_per_statement` 对照嵌套函数、异步函数、方法、模块和类体、`nonlocal`、注释、字符串及未改行。`global_declarations_require_complete_source_and_a_live_deadline` 验证超时、缺失源码和无效 UTF-8。 |
| Issue #117 · 发现、策略、修复与未完成 | [Python CLI 测试](../../../tests/issue16_rules.rs)中的 `python_rules_are_discoverable_opt_in_and_reject_scope_drift`、`python_patterns_find_changed_lines_then_repair` 和 `python_global_declarations_follow_the_selected_snapshot_and_policy`。另由 `tests/selfcheck.rs` 核对 minimal、typical、stress 中 7 个 `issue117-*` 案例的独立预期。 |
| CLEAN-03 · 语法诊断文案 | `syntax_guidance_preserves_evidence_for_statements_and_buffered_calls` 验证文案。`literal_guidance_is_closed_and_bounded_by_utf8_bytes` 和 `syntax_guidance_is_charged_at_its_serialized_size` 分别验证 UTF-8 字节上限和 JSON 输出限额。 |
| CLEAN-03 和 BUILTIN-WORK-01 · 重复语法诊断文案 | `literal_guidance_matches_compact_json_at_the_byte_boundary` 用真实紧凑 JSON 核对文案相同或变化时预算正好足够和少一字节的结果。`parallel_literal_reservations_share_one_budget` 验证并行线程共享同一上限。 |
| 规则清单与打包 | `python_review_guide_and_lifecycle_match_the_rule_catalog` 核对证据类型、严重级和结果。`executable_catalog_reads_skill_reference_rules_without_compiled_manifests` 核对发布清单与随包规则路径。 |
| 6 条 v2 规则的真实触发点、文档反例、修复及语法失败 | `builtin_rules::language_syntax::tests::upgraded_review_rules_select_parsed_defaults_imports_and_statements`，`tests/internal_language_rules.rs::{syntax_reviews_bind_the_trigger_to_code_inside_the_changed_file, migrated_syntax_rules_reject_legacy_regex_overrides}` |
| 7 条 v2 调用规则的作用域遮蔽、变更 token、修复与解析失败 | `builtin_rules::language_syntax::tests::calls` 和 `tests/internal_language_rules.rs::call_reviews_require_static_owners_and_report_the_changed_invocation` |
| 另 3 条 v2 调用规则的 18 个应报、18 个反例及暂存区和工作区隔离 | [逐项标注的源码和位置](../../../tests/call_targets.rs)、`tempfile_calls_follow_imports_and_rebindings_but_only_changed_callees_count`、`dynamic_calls_bind_global_aliases_and_limit_edits_to_the_trigger` |
| Python 元组与列表解包、交换赋值、动态可迭代对象、同名遮蔽和稀疏修改 | `fixed_unpacking_reads_the_pre_assignment_values_and_reserves_uncertain_targets`、`tests/issue16_rules.rs::python_unpacking_preserves_call_targets_across_swaps_and_sparse_edits` |
| 浏览器全局调用的 16 个应报、16 个反例及多次同名遮蔽 | `tests/call_targets.rs::browser_call_targets_match_the_labeled_global_values_and_exclude_replacements`、`browser_lookups_stay_local_among_many_identically_named_parameters`、`guardrail_cli_benchmark --browser` |
| 改写全局函数、保留旧别名、局部遮蔽与调用目标在规则间的转换 | `global_replacements_preserve_captured_aliases_and_local_bindings`、`tests/issue14_rules.rs::sparse_browser_replacements_route_each_call_to_its_current_rule` |
| 文件末尾变更、循环别名和调用参数中的赋值 | `sparse_calls_only_follow_assignments_reachable_from_a_changed_target`、`module_edits_agree_with_full_binding_resolution_for_each_pair_of_lines`、`sparse_calls_agree_with_full_resolution_for_each_pair_of_changed_rows`、`guardrail_cli_benchmark --edits` |
| 按作用域查找与稀疏变更中定时器首个实参的绑定 | `repeated_parameter_names_do_not_consume_the_budget_of_unrelated_scopes`、`sparse_dynamic_calls_keep_later_aliases_shadowing_and_unedited_parse_errors`、`sparse_calls_agree_with_full_resolution_for_each_pair_of_changed_rows` |
| SYNTAX-REUSE-01、NATIVE-SYNTAX-01 赋值次序、位置交换、限定调用及指针构造 | `tests/call_targets.rs::call_variants_keep_exact_rule_and_source_locations_across_nine_checks` 核对暂存快照的 208 处命中和 216 个反例。 |
| NATIVE-SYNTAX-01 带括号的限定名、实参顺序和多个声明符 | `parenthesized_native_calls_keep_global_qualification_and_skip_members`、`cpp_smart_pointer_review_covers_braced_and_parenthesized_construction`、`smart_pointer_edits_only_select_the_changed_declarator_or_its_shared_type` |
| NATIVE-SYNTAX-01、SYNTAX-REUSE-01 逐出语法树后的原生位置复用、精确变更行与独立预算 | `native_facts_survive_tree_eviction_but_never_cross_inputs_or_deadlines`、`native_groups_share_locations_but_recheck_selection_and_macro_values`、`exhausted_selection_is_not_partial_evidence_or_an_error_for_an_unrelated_rule`、`guardrail_cli_benchmark --large-headers` |
| NATIVE-SYNTAX-01、BUILTIN-WORK-01 C 和 C++ 连续行注释的原始位置、完整节点计数与歧义处理 | `dense_comments_preserve_native_counts_locations_and_exact_tree_identity`、`native_comments_in_ambiguous_contexts_require_the_original_parse` |
| BUILTIN-WORK-01 原生批次顺序、语法失败和总体输出限制 | `native_batches_preserve_snapshot_order_and_share_the_output_limit`、`guardrail_cli_benchmark --headers` |
| BUILTIN-WORK-01 文件大小差异、连续分批的最小字节峰值与首个错误次序 | `source_batches_match_an_exhaustive_contiguous_partition_oracle`、`adjacent_large_sources_are_split_without_changing_failure_order`、`guardrail_cli_benchmark --mixed` |
| 稀疏变更区分短别名与子串、跳过无关修改，密集引用继续受工作量限制 | `sparse_tempfile_calls_skip_substrings_and_unrelated_assignments`、`sparse_constructor_aliases_skip_longer_identifiers_and_inert_edits`、`large_module_selection_is_bounded_even_for_short_names_and_dense_edits` |
| 构造与定时器别名、条件赋值、字符串与稀疏变更 | `dynamic_browser_calls_resolve_value_bindings_and_static_members`、`dynamic_call_writes_respect_execution_order_and_unknown_assignments`、`timer_callbacks_require_a_known_string_value`、`source_analysis::typescript_calls::tests` |
| 跨行构造只覆盖构造目标及其实参。仅新增 `new` 时保留原调用链位置 | `split_new_requires_adjacent_tokens_and_keeps_original_locations`、`tests/issue14_rules.rs::sparse_dynamic_calls_keep_later_aliases_shadowing_and_unedited_parse_errors` |
| Go 导入和调用的位置、休眠调用以及 Go 与 Java 各 1,600 个同级作用域 | `tests/internal_language_rules.rs::many_sibling_scopes_keep_only_the_unshadowed_java_and_go_targets`、`changed_go_imports_review_retained_calls_and_local_shadowing_removes_the_signal`、`source_analysis::go_bindings::tests::filtered_go_nodes_preserve_package_and_sleep_evidence_for_every_changed_line` |
| 直接调用绑定与 Java 捕获目标 | `tests/issue14_rules.rs::typescript_eval_uses_lexical_values_and_static_global_members`、`tests/issue16_rules.rs::python_default_constructors_and_direct_calls_use_the_enclosing_binding`、`tests/issue16_rules.rs::sparse_python_call_edits_preserve_bindings_and_validate_unedited_syntax`、`module_edits_agree_with_full_binding_resolution_for_each_pair_of_lines`、`examples/guardrail_cli_benchmark.rs::rule_benchmark_rejects_skipped_checks_and_misplaced_findings`、`aliases_observe_complete_outer_scopes_and_local_binding_order`、`tests/issue20_rules.rs::java_finally_follows_internal_handlers_and_explicit_thread_types` 与 `finally_catches_require_a_protected_throw_and_a_covering_type`, `annotation_only_statements_reserve_locals_but_do_not_assign_module_or_class_values`, `script_bindings_and_literal_commands_preserve_references`, `java_timer_receivers_and_imported_constants_obey_their_own_scopes`, `filtered_browser_calls_keep_every_visible_binding_from_the_full_tree`, `explicit_generic_bounds_follow_the_local_java_type_hierarchy` |
| 3 条 v2 异常规则的头部变化、空处理体与局部跳转目标 | `builtin_rules::language_syntax::tests::exceptions`、`tests/internal_language_rules.rs::exception_reviews_distinguish_code_from_docs_and_local_control_flow` 以及 `fixtures/golden/issue16-*.json`、`issue20-*.json` 原有的通过和违规预期 |
| 保留的比较对和 SQL 首个参数不因无关编辑重新触发 | `python_review_triggers_are_local_to_the_relevant_operands`，`tests/internal_language_rules.rs::retained_python_findings_do_not_reappear_for_unrelated_argument_changes` |
| TEST-INVENTORY-01，快照组合注解、遮蔽、通配与歧义导入 | `tests/internal_language_rules.rs::{junit_composed_annotations_use_each_selected_snapshot_across_files, junit_ambiguous_cross_file_composition_is_incomplete_only_when_used}` 和 `source_analysis::syntax::tests` |
| TEST-INVENTORY-01，版本约束、声明位置、实例身份、固定标题、嵌套套件结果、参数类型、计数与未完成证据 | `check_planning::validation::scenario_tests::test_inventory_pins_a_runner_and_rejects_ambiguous_or_unbounded_settings`、`report_evidence::tool_reports::inventory_tests` 和 [CLI 场景](../../../tests/execution/test_inventory.rs)。见[运行器契约](../02-reference/03-projects-and-tool-reports.md#运行器清单) |
| 五种语言的测试声明、作用域、组合注解和参数化判断 | `source_analysis::syntax::tests`，`builtin_rules::structure_rules::tests::composed_parameterization_exempts_only_the_bound_test_methods` |
| 静态注册名、字符串键与解构默认值，排除动态键、仅类型导入和同名遮蔽 | `source_analysis::syntax::tests::{typescript_registration_uses_static_import_and_property_names, typescript_registration_rejects_dynamic_and_shadowed_property_keys}` |
| JUnit、Go、Rust、Node.js、Python unittest 收集的 16 个声明 | `tests/internal_language_rules.rs::test_naming_agrees_with_five_runner_inventories` 离线核对文件、符号与起始行，参数化实例按声明合并。 |
| 内置及项目规则同源选择、改名与复制、快照缺失 | `tests/custom_rules.rs::{composed_and_shadowed_tests_agree_across_builtin_and_custom_selection, typescript_title_renames_keep_body_identity_but_copies_count_as_new}`，`test_selection_requires_both_declared_sides_of_the_change` |
| LF 行号、原始字节、稀疏变更和重复行等价性 | `snapshot::tests::{changed_rows_keep_physical_lf_coordinates_and_exact_bytes, changed_rows_match_text_diff_for_repeated_lines_and_sparse_edits}`，`source_patterns_visit_only_mapped_lines_and_preserve_pattern_order` |
| 缺失选中字节、真实删除和策略排除 | `builtin_rules::dispatch::tests::line_endings_only_default_to_lf_for_new_files_and_require_recorded_inputs`，`rule_engine::custom_rules::scenario_tests::file_selection_distinguishes_missing_changed_bytes_from_deletions_and_exclusions` |
| SYNTAX-REUSE-01 语法树复用、预算、恢复隔离及变更范围 | `source_analysis::syntax::cache::tests`，`review_cache_shares_parse_only_and_rechecks_changed_tokens`，`changed_tokens_match_physical_rows_across_multiline_leaves_and_comments` |
| SYNTAX-REUSE-01 候选节点筛选、嵌套变更与工作量上限等价性 | `source_analysis::syntax::review::tests::candidates_preserve_nested_changed_tokens_and_the_full_work_budget` |
| SYNTAX-REUSE-01 Python 未绑定名称、末尾调用、仅带注解的局部变量及重定向 | `unbound_names_avoid_scope_walks_without_losing_late_aliases_or_budget_checks`、`unbound_fallback_respects_redirects_and_annotation_only_locals` |
| SYNTAX-REUSE-01 Python 调用目标、变更行与缓存次序 | `python_resolutions_share_only_complete_calls_on_the_same_input_and_budget`, `cached_python_calls_never_reuse_changed_rows_or_a_filtered_target_set`, `guardrail_cli_benchmark --bindings` |
| SYNTAX-REUSE-01 新增 Python 文件的语法树被逐出后仍可复用调用点 | `added_python_calls_need_no_retained_tree_until_a_partial_multiline_edit`、`guardrail_cli_benchmark --calls` |
| SYNTAX-REUSE-01 和 BUILTIN-WORK-01 完整变更行集合、并行顺序、解析失败与共享输出上限 | `changed_calls_require_the_same_edits_and_only_retain_complete_evidence`、`dynamic_call_cache_keeps_both_operations_and_the_exact_changed_tokens`、`parallel_call_rules_preserve_file_order_filters_and_incomplete_execution`、`a_small_batch_of_large_sources_preserves_order_limits_and_failures`、`guardrail_cli_benchmark --calls` |
| BUILTIN-WORK-01 在本地 Bazel 调度中保留语法时限并运行完整适配器测试 | `bazel test --lockfile_mode=error --nocache_test_results //...`、`exhausted_selection_is_not_partial_evidence_or_an_error_for_an_unrelated_rule`、`sparse_calls_only_follow_assignments_reachable_from_a_changed_target` |
| Java 显式抛出与 Python 可变默认值的本地工厂、无法确定的返回值、同名遮蔽 | `local_factory_throws_require_a_unique_non_virtual_constructor_body`, `local_factory_defaults_require_a_direct_mutable_result_and_matching_binding` |
| SYNTAX-REUSE-01 C/C++ 符号对照表、位置索引与完整遍历等价性 | `builtin_rules::native_syntax::tests::cached_native_positions_match_full_walks_after_literals_and_nested_calls`、`native_index_rejects_a_foreign_grammar_before_classifying_symbols`、`numeric_macro_subtrees_share_the_file_node_budget` |
| HAR-17 规则负载的计数、位置、完整性与指纹对照 | `examples/guardrail_cli_benchmark.rs::rule_benchmark_rejects_skipped_checks_and_misplaced_findings`，参见[复现命令](01-development-and-quality-gates.md) |
| 排除文档、属性和文件名误报 | `tests/internal_language_rules.rs::review_rules_ignore_documentation_properties_and_non_command_arguments` |
| 变更导入绑定与局部遮蔽 | `tests/internal_language_rules.rs::changed_go_imports_review_retained_calls_and_local_shadowing_removes_the_signal` |
| 不可变选定策略与源码 | `tests/internal_language_rules.rs::syntax_rules_use_selected_source_and_policy_not_dirty_worktree_bytes` |
| 错误语法、严格参数与路径排除 | `tests/internal_language_rules.rs::syntax_errors_and_regex_overrides_are_incomplete_but_excluded_sources_are_not_parsed` |
| 最小、典型和压力案例的独立节点类型预期 | `fixtures/golden/issue12-typical.json`, `fixtures/golden/issue14-stress.json`, `fixtures/golden/issue15-stress.json`, `fixtures/golden/issue16-typical.json`; full selfcheck |

### #121 和 #122 的逐项证据

22 条规则均需显式启用，诊断级别为 warning。#121 A1、A2、A3、A5 默认必选。
#121 A4 和 #122 的规则默认非必选，#122 A13–A17 供试用。范围限于两项 Issue 的 A 类。
[规则指南](../02-reference/02-rules.md)列出各自的判定边界。
[样本、误报和性能记录](../../../codespec/design/rule-engine-and-tool-builders.md#issue-121-和-122-的语法复核)说明选取方法及限制。

| Issue | 内置规则 | 主要正反例 |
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

[自检测试](../../../tests/selfcheck.rs)中的 `assert_language_reviews` 逐项核对 132 个案例。
每条规则在每个套件均有命中和未命中输入，预期单独存放。检查执行状态、必选标志、严重级别、
“需确认”文案、修复提示及位置。注释和字符串中的相似文本、有效的例外写法也纳入反例。

| Issue | 最小样例 | 典型样例 | 压力样例 |
| --- | --- | --- | --- |
| [#121](https://github.com/coolplayagent/qualitygate-cli/issues/121) | [minimal](../../../fixtures/minimal/issue121-cases.json) / [golden](../../../fixtures/golden/issue121-minimal.json) | [typical](../../../fixtures/typical/issue121-cases.json) / [golden](../../../fixtures/golden/issue121-typical.json) | [stress](../../../fixtures/stress/issue121-cases.json) / [golden](../../../fixtures/golden/issue121-stress.json) |
| [#122](https://github.com/coolplayagent/qualitygate-cli/issues/122) | [minimal](../../../fixtures/minimal/issue122-cases.json) / [golden](../../../fixtures/golden/issue122-minimal.json) | [typical](../../../fixtures/typical/issue122-cases.json) / [golden](../../../fixtures/golden/issue122-typical.json) | [stress](../../../fixtures/stress/issue122-cases.json) / [golden](../../../fixtures/golden/issue122-stress.json) |

[CLI 测试](../../../tests/language_review_rules.rs)验证 Schema 能接受随包定义且拒绝越界参数，
项目名称列表、分包发现、启用、暂存区与工作区隔离，以及解析失败时的未完成状态。
`trial_policy_distinguishes_all_22_warnings_and_their_repairs_in_one_snapshot`
在多语言仓库上运行[随包试用策略](../../../skills/qualitygate-cli/references/examples/syntax-reviews.yaml)，核对修复前后的单项判定和整体门禁。
`review_batches_keep_path_order_and_refuse_partial_evidence` 和
`batch_layout_diffs_keep_baseline_and_head_paired` 核对并发结果顺序和基线配对。
`trap_actions_distinguish_declarations_arguments_and_edit_locations` 区分修改声明和修改延迟命令。
[性能样例](../../../examples/syntax_benchmark.rs)比较相同输入的有序诊断指纹。
`member_filters_and_iteration_paths_preserve_the_checked_value` 覆盖反向判断和归档重新赋值。
`exports_track_local_declarations_and_header_edits_only` 覆盖类型导出、环境声明和跨行初始化。
[CLI 对照](../../../examples/guardrail_cli_benchmark/shell.rs)中的
`shell_measurements_pin_both_catalogs_and_the_selected_rule` 检查已选定义一致，
并拒绝任一版本在测量时偏离已解析的策略。

## 面向场景的单元证据

`UT-SCENARIO-01` 使用独立的 `--lib --bins --all-features` 覆盖率门禁，门槛为 97.01%，
不计入集成测试 profile。下表对应可观察的行为契约；协议替身不能替代真实工具和端到端验收。

| 场景契约 | 单元证据 |
| --- | --- |
| 配置异常、有界发现、不可变候选包、规范来源变化 | `config::input_scenarios`、`check_planning::project_inventory::scenario_tests`、`rule_catalog::rule_authoring::tests`、`policy_lifecycle::candidate_store::tests`、`rule_catalog::custom_validation::scenario_tests` |
| 语法与注释/字面量区分、测试框架发现、保留声明与依赖义务 | `rule_engine::markers::tests`、`builtin_rules::language_syntax::tests`、`builtin_rules::native_syntax::tests`、`builtin_rules::structure_rules::tests`、`rule_engine::custom_rules::scenario_tests`、`external_acceptance::trailer_analysis::tests` |
| 命令失败、超时、输出超限、输入/可执行文件变化；当前和基线报告独立绑定 | `gate_execution::commands::tests`、`report_evidence::generated_reports::tests`、`check_preflight::readiness_check::tests`、`gate_execution::rule_dispatch::tests`、`application::tests` |
| 历史缺失、配对评估超时、采集策略不同、实时信任与归档验证资产 | `policy_lifecycle::validation_workflow::tests`、`policy_lifecycle::promotion_workflow::tests`；使用临时 Git 和签名合成记录 |
| 有界 Agent 修复、契约/checkout 变化、求值器协议未完成与不可变交付 | `agent_runtime::host_controller::scenario_tests`、`cli_dispatch::cli::tests::agent_dispatch_keeps_invalid_evaluator_protocol_incomplete_with_retained_ledger`；使用固定可执行协议替身 |
| 独立负标签、弃权、校准审查优先级、失败尝试与试点矩阵完整性 | `judgment_review::assessment_workflow::tests`、`judgment_review::assessment_workflow::pilot::tests`、`pilot_acceptance::pilot_contracts::tests`、`pilot_acceptance::pilot_workflow::tests`；不自动改变门禁，不宣称真实试点验收 |
| staged/diff/MR 身份、脏工作区、资源预算、报告与 CLI 边界 | `snapshot::merge_request::tests`、`snapshot::selected_preflight::scenario_tests`、`snapshot::delivery::tests`、`report_evidence::report::comparison_tests`、`report_evidence::render::tests`、二进制 `tests::process_boundary_distinguishes_help_parser_failure_success_and_execution_gap` |
| 小预算共享路径、跨文件和转义场景保留公开入口真实 16 MiB 边界 | `report_evidence::tool_reports::diagnostic_budget_tests`、`report_evidence::json_budget::tests` |
| 子进程组 SIGTERM 不终止 runner；CLI 输出未完成证据并返回 2，随后通过的检查返回 0 | `runner::tests::child_group_sigterm_does_not_terminate_the_runner_or_its_next_command`；集成 `tests/execution.rs::unix::child_group_sigterm_leaves_cli_alive_with_an_incomplete_report_and_exit_two` |

## 规则健康报告（#85）

`tests/rule_health.rs` 读取 `tests/fixtures/rule_health/three_runs` 下三份保留报告，
校验计数、两种文本表头、导出 Schema 及损坏输入、空目录和缺失目录的退出状态。
`report_evidence::rule_health::tests` 覆盖运行目录、去重、冲突、旧报告、路径边界和预算。
见[汇总契约](../../../codespec/design/rule-health.md)。

## 语言允许列表和能力矩阵

`tests/language_policy.rs` 覆盖退出码 0、1、2、允许列表证据、快照选择、未知文件、
包含未注册语言的仓库初始化，以及可重复且符合 Schema 的输出。规划和 CLI 单元测试
覆盖重复和未知语言、合成检查 ID 冲突，并逐行核对矩阵与规则校验所用的注册表。

#81 的 SARIF 输出由 `sarif_preserves_gate_exits_locations_and_artifact_selection` 和 `levels_ranges_and_unlocated_findings_follow_diagnostic_evidence` 验证。#84 的双阈值由 `coverage_floor_target_and_explicit_severity_use_selected_counts` 在交付与仓库两种范围中验证。

`gate_execution::execution_outcome::tests` 验证仅有显式警告或信息时保留失败裁决和覆盖率测量结果，出现阻断性问题或超时时停止提供证据。`tests/coverage.rs::coverage_target_advisories_permit_consumers_while_mixed_findings_block_them` 验证依赖命令是否运行，以及报告是否保留相应诊断。

### #82 / #83

指纹匹配、抑制证据、过期和未匹配条目、完整和部分覆盖、列表及 envelope schema — `tests/quality_ledger.rs`, `quality_ledger::entries::tests`.

### #99

`tests/agent_contracts.rs::category_specs_and_agent_prompt_use_the_rule_enforced_by_full_check` 核对类别规范、agent 提示及检查结果使用同一规则 ID，验证禁用规则不会进入提示，并覆盖违规后修复并通过完整检查的路径。
