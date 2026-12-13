# CLI 命令

[English](../../en/02-reference/01-cli-commands.md) · [本卷目录](README.md)

通过 `qualitygate --help` 和子命令帮助确认所装运行时的精确选项。仓库命令支持 `--root`，下例均
在仓库根目录执行。自动化使用 `--format json`，同时检查退出码与报告字段。大写标识符和示例路径
需要替换为实际输入。

## 初始化与查看

在任意目录执行 `qualitygate version`，输出与 `--version` 相同。脚本可通过 `qualitygate version --format json` 读取 `version` 字段。

```bash
qualitygate init --format json
qualitygate config --show --format json
qualitygate capabilities --format json
qualitygate doctor --worktree --profile full --format json
```

`init` 创建缺失的候选配置，`init --with-checks` 还会加入命令候选。`config --show` 和
`capabilities` 只读；默认 `doctor` 不运行项目命令，`doctor --probe-tools` 会执行声明的工具探针。
诊断、兼容性和初始化行为见[运行时与预检](06-runtime-and-preflight.md)。

自动化交付使用 `check --envelope --delivery-eligibility --format json`，同时读取当前门禁结果、`delivery_eligibility.eligible` 及其 `reason`。[决策与导出契约](04-policy-task-and-signed-evidence.md)

## 变更文件的架构归属

在 `qualitygate.yaml` 中声明可选配置，即可在 quick 和 full 计划中启用必需检查 `architecture-coverage`。

```yaml
architecture:
  path: architecture.yaml
  source_paths: ["src/**"]
  require_mapping: true
```

清单只定义一次元素，接口和边通过元素 ID 引用它们。

```yaml
schema_version: 1
elements:
  - {id: billing, kind: module, paths: ["src/billing/**"]}
  - {id: ledger, kind: module, paths: ["src/ledger/**"]}
interfaces:
  - {id: balances, direction: provided, element: ledger}
edges:
  - {from: billing, to: ledger, kind: uses}
```

清单允许 1–256 个元素、最多 1024 条边、最多 1 MiB YAML。接口方向为 `provided` 或 `required`。路径和 glob 以仓库根目录为基准，使用 `**` 跨越目录层级。清单字节来自所选策略快照或冻结策略包。

`doctor --format json` 在 v2 报告中一起列出独立的清单错误，`field` 指向出错的 ID。未配置清单时，v1 报告通过 `next_steps` 给出非阻塞建议 `architecture.model_missing`。配置了无效清单时，`check` 在执行检查前返回 2。

`check` 对范围内的变更路径按元素 ID 去重。默认 `require_mapping: true`，缺少归属时返回 1，证据包含 `code: unmapped_element`、`path` 和 `matched_elements: []`。设为 false 时允许缺少归属。多个元素同时命中始终返回 2。移动文件且字节内容相同时，只检查新路径。移动时同时修改内容，即使 Git 显示为重命名，快照也会按删除和新增分别检查旧、新路径，两者都使用所选清单。删除检查旧路径，`--path` 限定反馈范围。范围内零变更时检查成功。只改清单或缩小范围不会重新检查未变更的源码。

检查结果中的 `metadata.architecture.elements` 和 `.interfaces` 分别给出元素数和接口数。未配置模型时计划和结果中省略该检查，消费者按零读取计数。运行时能力标识为 `architecture.coverage.v1`。

## 规则发现与编写

```bash
qualitygate rules categories --format json
qualitygate rules list --language rust --source all --format json
qualitygate rules describe RULE_ID --format json
qualitygate rules schema --format json
qualitygate rules schema --builtin import-boundary
qualitygate rules source --document AGENTS.md --section "Quality contract" --format json
qualitygate rules validate candidate.yaml --format json
qualitygate rules generate --input candidate.yaml --format json
```

使用 `rules describe RULE_ID` 读取单条内置规则的开发规范，使用
`rules context --specs --category core --format json` 按类别逐步加载。`selected` 可包含未启用的规则，
`mandatory` 包含跨类别已启用的必需规则。项目规则定义和必需命令检查也会保留。
开发前使用 `agent-contract` 获取完整计划所选内置规则的提示。开发后使用相同策略和任务执行
`check --profile full` 获取检查结论。

`generate` 写入结构化规则候选，不会把任意自然语言直接变成已采用规则。`rules enable`、
`rules disable` 和 `rules configure` 修改候选策略；查看、描述、来源绑定、Schema 导出与验证均只读。
详见[规则参考](02-rules.md)和[编写教程](../01-user-guide/06-schema-guided-repository-rules.md)。

`rules validate`、`rules generate` 和加载项目规则的 `rules list` 遇到格式合法但没有登记适配器的语言名，
或语言缺少声明的语法能力时，退出码为 1。未登记语言的错误含 `no syntax adapter` 并列出支持的语言名。
若选定策略加载了无效声明，或必需规则带着无效声明进入求值，`check` 退出码为 2。
见[语言适配器能力](02-rules.md#语言适配器能力)。

## 快照检查

```bash
qualitygate check --staged --profile full --format json
qualitygate check --worktree --profile quick --feedback --format json
qualitygate verify-feedback --feedback saved.json --report report.json --format json
qualitygate check --worktree --profile full --envelope --delivery-eligibility --format json
qualitygate check --worktree --profile full --format sarif
qualitygate check --diff BASE..HEAD --profile full --task task.yaml --format json
qualitygate check --mr URL --profile full --format markdown
```

选择一种快照选择器，省略时使用工作区。`--path` 缩小反馈范围。`--policy-ref` 选择解析后的策略提交，
但不证明它已获批准。`--trust-store` 和 `--evidence-dir` 提供调用方控制的签名证据输入。
检查命令会执行策略选中的项目工具。结果含义见[退出码与限制](05-exit-codes-and-resource-limits.md)。

普通 `check --format json` 未过滤时，去掉标准输出最后的换行，即为 `context.report_path`
保存的原件。过滤展示不改写该文件。运行时并行读取快照和计算评估器摘要，两项都成功后才执行检查。

导出前查看[交付资格](04-policy-task-and-signed-evidence.md)。有 `reports.sarif-output.v1` 时，
`--format sarif` 仅支持 `check`，与 `--feedback`、`--envelope`、`--export-delivery` 互斥。
SARIF 2.1.0 的 results 保留已确认诊断的指纹和仓库相对 URI。执行缺口记录在 invocation 通知中。
即使必需项完整，可选缺口也会使 `executionSuccessful` 为 false。可从
`runs[0].properties.qualitygate` 读取原门禁结论、诊断总数 `diagnostics_total` 和
展示过滤数 `diagnostics_filtered`。严重级别过滤不改变判定。
复核时请保留未过滤的 JSON 报告。
具备 `reports.sarif-reimport.v1` 的运行时重新导入 `qualitygate` 的 SARIF 时，要求有成功的调用记录、
完整的门禁结论、零过滤、与原诊断总数相等的记录数和一致的阻塞结果。旧版导出若缺少这些字段，
须重新生成，因为无法区分过滤后的空视图和确实无诊断的运行。其他生产者沿用各自的完成约定。
这些校验无法确认生产者真实性或实际比较范围。`%SRCROOT%` 表示选定源码根目录，可只声明描述以避免嵌入机器路径。消息正文中的
花括号通过双写保留原意。参见 [SARIF 2.1.0 勘误版](https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html)
第 3.4.4、3.11.5、3.14.14 节。

## Schema 与 Agent 集成

```bash
qualitygate schema capabilities --format json
qualitygate schema feedback-verification --format json
qualitygate schema doctor --format json
qualitygate schema constraint --format json
qualitygate schema operator-rule --format json
qualitygate schema operator-rule-v4 --format json
qualitygate schema tool-facts-v1 --format json
qualitygate schema project-rule-family --format json
qualitygate schema agent-obligation --format json
qualitygate agent-contract --worktree --role implementer --format json
qualitygate agent-run --help
qualitygate check --worktree --profile full --export-delivery /external/delivery --format json
```

使用前查询能力 ID。Schema 导出和契约投影只读，投影不执行检查。`agent-run` 会启动配置的 Agent，
可能修改其检出目录并写入证据；交付导出在仓库外写工件。必需输入与限制见
[Agent 契约](09-agent-contracts.md)和[宿主接入](10-agent-host-and-delivery.md)。

## 自检与试点评估

```bash
qualitygate selfcheck --format json
qualitygate pilot seal --input pilot-plan.json --format json
qualitygate pilot authorization-subject --input observations.json --format json
qualitygate pilot acceptance-subject --input observations.json --trust-store /external/trust.json --authorization /external/start.dsse.json --format json
qualitygate pilot summarize --input observations.json --format json
```

selfcheck 执行随包 fixtures 并与独立 golden 对照。试点命令校验输入的计划和记录，不代签主题，
也不补造观察数据。详见[自检](../04-contributor-guide/02-selfcheck-and-fixtures.md)和
[试点评估](../04-contributor-guide/04-pilot-evaluation.md)。

---

[上一章：在真实仓库评估采用效果](../01-user-guide/05-real-repository-pilot.md) · [全书目录](../README.md) · [下一章：内置与自定义规则](02-rules.md)

### 规则健康报告

运行 `qualitygate rules health --reports evidence --format json` 可按检查 ID
汇总已保留的完整报告。将 JSON 文件直接放入仓库内的 `evidence/`，或保留
`check --output-dir` 生成的 `evidence/run-*/report.json` 结构。请选用已写完的报告集合，并在读取期间保持祖先目录位置稳定。支持
`table` 和 `markdown`，用 `qualitygate schema rule-health` 导出 JSON Schema。

每行给出运行数、判定数、活动和已抑制诊断数、匹配实体数及未匹配抑制项数。
跳过的检查只计入运行数。任一次缺少抑制账本时，汇总的 `suppressed` 为 null。
`first_seen` 和 `last_seen` 取已记录的最早、最晚执行时间，单位为 Unix 毫秒。
缺少时间证据时两者为 null。这些统计用于评估规则，不做个人排名。

最多读取 256 个文件，单个文件上限 16 MiB，共用 30 秒时限。相同运行 ID、
相同字节的报告只计一次。冲突、损坏或超出预算会返回退出码 2，不输出部分统计。

## SARIF 代码扫描

`qualitygate check --format sarif` 将结果写到标准输出。指定 `--output-dir DIR` 时，本次运行的目录中还会保存 `report.sarif`。退出码 0、1、2 分别表示通过、发现违规、检查不完整。缺少工具和执行超时的原因可在 `toolExecutionNotifications` 中查看。GitHub 和 GitLab 的接入示例见[英文命令参考](../../en/02-reference/01-cli-commands.md#sarif-code-scanning)。
