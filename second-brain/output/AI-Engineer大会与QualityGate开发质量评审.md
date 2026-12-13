# QualityGate 开发质量评审

最值得先改的是交付确认。在 GitHub `main` 提交 `d4bd9ab` 上，Bazel 通过，PR Checks 的 36 个任务中有 5 个失败。文档测试明确指出上次提交的两个 Wiki 链接缺少引用定义。此前的本地链接检查漏掉了仓库 Markdown 解析器的这条规则。[Bazel 运行](https://github.com/coolplayagent/qualitygate-cli/actions/runs/47103333545) · [文档失败日志](https://github.com/coolplayagent/qualitygate-cli/actions/runs/47103333516/job/144242503142)

| 时机 | 对本项目的最小改进 | 已核对的依据 |
| --- | --- | --- |
| 开工时注入规约 | 在现有任务描述里写一句可见行为和一条本仓能运行的命令。例如，文档内的相对链接须能由仓库解析器解析，改完即跑 `cargo test --locked --all-features --test quality documentation`。 | 在该提交上，以 implementer 角色加载通用文档模板，提示里只有一条内置换行规约。模板使用的 `documentation_contract` 需要按消费仓库替换，本仓的 Cargo 测试目标是 `quality`。这对应 Sentry 把重复提醒写成可执行检查的做法。[项目模板](../../templates/pilot/rust-v1/documentation.yaml) · [Greg Pstrucha 大会分享](https://ai.engineer/talks/E3KbFLAGD6A-stop-prompting) |
| 编码中验证行为 | 修缺陷时，先用已有具名用例重放失败输入，再用相邻的合法输入验证修复。比如改分支覆盖率计算，开发中直接运行 `cargo test --locked --all-features --test coverage coverage_thresholds_use_exact_counts_before_rounding_percentages -- --exact`。 | 默认 `quick` 只查换行和格式。IG-12 的历史反例是少命中一个分支仍显示 90%。旧报告误判通过，修复后判定失败。本次重跑仓库回归通过，另用 QualityProbe 从 CLI 入口核对恰达 90% 退出 0、少一次退出 1，以及报告保留原始计数。[仓库检查配置](../../qualitygate.yaml) · [IG-12 回归](../../tests/coverage.rs) · [Matt Pocock 大会分享](https://ai.engineer/talks/v4F1gFy-hqg-software-fundamentals-for-ai-coding) |
| 开发后核对交付 | 推送后按提交 SHA 查看现有 CI，等相关检查结束，交付说明分别写明“已推送”和实际检查结果。出现多个红灯时，先看失败断言。 | 该次 coverage 任务也记录了相同的文档断言。在隔离副本为两处 Wiki 链接补标准 Markdown 引用定义后，原文档测试从 8 过 1 败变为 9 项全过。这个结果只覆盖本地文档测试；远端状态以对应提交的 CI 为准。[coverage 任务日志](https://github.com/coolplayagent/qualitygate-cli/actions/runs/47103333516/job/144242502467) · [Andrew Finch 大会分享](https://ai.engineer/code/2026/talks/andrew-finch) |
