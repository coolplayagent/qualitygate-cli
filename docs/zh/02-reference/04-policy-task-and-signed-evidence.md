# 策略、任务与签名证据

[English](../../en/02-reference/04-policy-task-and-signed-evidence.md) · [本卷目录](README.md)

仓库策略、任务验收和外部信任是三种不同权威。选中策略定义必需检查与严重级别；任务契约为一次请求
增加验收项；trust store 与签名记录认证特定人工或系统声明。三者都不能静默削弱另一方。

## 策略生命周期

候选修订记录父版本、来源输入、不可变工件、验证矩阵和观察差异。候选推广前应在相同 base/head 与
执行许可下完成独立成对验证。批准和回滚使用不同签名主题；active policy 历史可审计且只追加。
本地分支名或摘要本身不代表批准。

相同 base/head 指相同 Git 修订。各策略独立应用自己的 exclude；若执行输入不同，验证证据绑定
两份快照身份，不能共享某一策略裁剪后的内容。
相同 exclude 可以复用不可变树；不同 exclude 在单个用例内顺序执行，保持两棵树的内存预留上限。

创建候选策略时，CLI 从所选提交读取配置、架构清单、项目规则文件、策略引用的来源文档及
`verification_assets` 匹配的文件。工具输入在执行检查时读取。需要将工具输入冻结到策略包时，
请同时把它列入 `verification_assets`。

受保护套件的可选 `budget.snapshot_max_file_mib` 默认 2，允许整数 1–8；它共同约束基线/候选
采集及测试 overlay。该字段受外部授权的套件摘要约束，因此容量变更需要更新外部授权，不能
通过修改候选仓库策略覆盖。

诊断趋势、oracle 审核、gate 执行、下游收益和维护成本属于不同观察。分母或数据缺失时保持 unknown。
策略演进不能为了改善指标而把 warning 或未完成证据改写为通过。

## 任务计划与复验

任务文件包含稳定 task ID、验收项 ID、可观察行为、验证类型、关联检查、requiredness 与 severity。
报告把任务摘要与策略、快照一起保存。命令式验证保留精确调用，并证明预期测试/报告确实产生。

复验上下文绑定原报告、选择器、策略引用、任务、资源参数和证据输入。最终快照变化后必须生成新报告；
`quick`、路径范围或仍有待执行交付项的结果不能满足 full 验收。

## 签名记录与谱系

人工验收及试点授权/接受使用调用方控制、位于被测仓库外的 DSSE/Ed25519 信任输入。验证检查精确主题
字节、key scope、角色、有效期、最大年龄、撤销，以及与快照/策略/任务的绑定。记录缺失、过期、
来自错误主体、已撤销或格式错误时均为未完成。

`snapshot.content_digest` 标识采集后的执行文件。存在 `snapshot.verification_digest` 时，它还绑定
检查范围、exclude、变更行及路径过滤，签名快照绑定也必须包含该字段。文件内容相同不代表
delivery 与 repository 范围的证据可以互换。
可复用核心的 repository 评估带路径过滤时也必须绑定路径范围；只有没有 exclude 和路径过滤的
repository 评估才可仅使用 content digest。CLI 只验证交付范围，因此核心全仓评估的同范围
CLI 复查 argv 为空；独立的 delivery_recheck 明确用于交付范围验证。
反馈将不可用或空的复查命令保留为 `argv: null`、`omitted: true`，同时保留可执行的 delivery_recheck。

Agent provenance 认证所声明的输入、输出、变换和工具身份；Git trailer 把声明绑定到提交，并拒绝
歧义或缺失关联。这些机制证明谱系，不证明语义正确或独立审核。

版本化 decision/feedback envelope 保留原始确定性 payload，以及证据摘要、warning、gap、pending 与
omission。可选外部 judgment provider 只能在 shadow/advisory 模式评估 warning；概率结果、abstain、
非法输出或执行缺口都不能改变确定性 gate 或批准策略。

## 机器可读的交付资格

有 `decision.delivery-eligibility.v1` 时，`check --envelope --delivery-eligibility --format json`
显式选择决策协议 1.2.0，也可同时使用 `--feedback`。默认协议保持 1.1.0。
应核对命令类型、版本和导出的 Schema。两个版本均用 `summary.suppressed` 记录抑制的诊断数量。
生成报告前失败可能只返回不完整错误对象。

投影和导出按相同顺序选择第一个适用的原因。

| 判据 | `delivery_eligibility.reason` |
| --- | --- |
| 未运行 full | `full_profile_required` |
| 选区缺失、选区模式非 delivery，或范围不属于 delivery/task | `delivery_scope_required` |
| 未完整执行 | `incomplete` |
| 存在阻塞违规 | `blocking_findings` |
| 仍有待办 | `pending_checks` |
| 全部条件满足 | `eligible` |

快速或路径过滤的通过结果也可能出现 `gate.route: accept`。须同时读取 `eligible`、
`selection_mode` 和 `reason`。原有的 `feedback.delivery_ready` 仅描述任务验收。
导出目标须为仓库外已有目录，消费前核对实际导出的报告与 ZIP 摘要。
目标不存在、无法访问或指向文件时退出 2 并提示路径，导出器不会新建目录。

构造反馈决策时，CLI 核对同一次运行的策略、任务、快照、profile、范围和已保存报告位置。
每组保留条数、过滤数与省略数之和必须等于该组总数。即使重新计算了决策摘要，解析器仍会拒绝
重复或未知的省略项以及矛盾计数。摘要标识内容，仍须单独确认来源可信并核对引用报告的实际字节。

导入规则可以同时发现确定违规和另一种语言的声明缺口。有效 JUnit 也可同时记录独立失败和
目标用例缺失。`independent_findings: true` 表示已单独确认这些违规。可选检查中已确认的错误
仍然阻塞，单独的可选警告或缺口不影响其他已满足的必需项。必需缺口优先返回未完成。
工具执行错误和超时留下的部分诊断不能确认为违规。

反馈预算按含末尾换行的 UTF-8 字节计费。可把分类余量用于修复信息。决策信封可能省略部分预览、
已验证形态或整条复查命令。即使只超出一个字节，信封也须实际裁剪后才能标记为已裁剪。
未完成的门禁在只能容纳一项明细时优先保留执行缺口。核对省略数、指针和完整报告身份。
必要字段超出预算时返回展示错误，不改变已保存的检查结果。

### 离线核对归档反馈

运行时声明 `feedback.verify.v1` 时，用生成反馈的同一构建核验紧凑输出与未过滤的
`report.json`。两个文件可以分别搬迁，核验时显式指定各自位置。

```bash
qualitygate verify-feedback --feedback saved.json --report report.json --format json
```

反馈与完整报告必须是普通文件，上限分别为 256 KiB 和 32 MiB。保留原始字节，反馈末尾可有
一个 LF。若原检查指定了 `--severity`，核验时传入同一值。程序核对原件大小、SHA-256、
执行计划、汇总与门禁，再按原预算重建反馈 v1 或其 1.1.0、1.2.0 决策信封。
指针、命令、过滤计数或预览内容改变都会导致失配。程序不会打开内嵌位置或执行其中的命令。

离线核验和宿主授权还会按门禁结果和已完成检查重算结论与有序的 `verified_shapes`，
逐项核对检查 ID、匹配实体数和判定，并确认保留了标准限制与未核验假设。快速或路径检查
还须保留对应范围说明。清单与实录矛盾时，即使传入的摘要匹配该文件也会拒绝。
生产者追加的项目说明仍需独立复核。

执行上下文摘要须与快照内容摘要一致。显式排除与默认排除的两份完整明细必须覆盖全部排除路径，
不得重复或与变更路径重合。复核交付范围、空差异和排除数量说明。交付时已记录 `project` 模式
的报告还须保留作用范围扩大的说明。仅删除文件时可能没有新增行。离线核验无法重算实际差异、
排除模式的匹配结果或完整验证范围摘要。

可用 `qualitygate schema feedback-verification --format json` 导出匹配回执的 Schema。
只有 `kind: feedback_verification` 且 `matched: true` 才表示匹配。退出码 0、1、2 保留原门禁结论。
文件缺失或不一致时退出 2 且无匹配回执。可用独立可信记录中的 `--expect-report-digest sha256:…`
锁定目标运行，防止整对替换。匹配无法证明来源可信、候选仍相同或外部工件可用。
当前反馈只有在交付范围内完整执行任务、未按路径过滤、通过且没有待办时才能标记 `delivery_ready`。
候选变动后须重新检查。

---

[上一章：项目与工具报告](03-projects-and-tool-reports.md) · [全书目录](../README.md) · [下一章：退出码与资源限制](05-exit-codes-and-resource-limits.md)

## 默认排除文档与媒体资源

排除证据复用内容采集时的 base 和所选 target 文件列表，不再单独调用 Git 扫描。
仅存在于未选中中间 HEAD 的路径不计入排除清单。

`unstructured_documents` 缺省为 `enabled: true`、`retain: []`，已有配置（包括
`exclude: []`）也生效，因此升级会改变这些策略的采集覆盖范围。新初始化配置会显式
写出默认值。运行时通过 `snapshot.unstructured-documents.v1` 声明支持此能力。

```yaml
unstructured_documents:
  enabled: true
  retain: ['assets/required.pdf', 'tests/fixtures/**']
```

版本 1 分类器按文件名最后一个后缀识别，不区分 ASCII 大小写：

- 文档：`pdf doc docx xls xlsx ppt pptx odt ods odp rtf`。
- 图片：`png jpg jpeg gif webp bmp tif tiff ico avif heic heif`。
- 音视频：`mp3 wav flac aac ogg m4a mp4 mov avi mkv webm mpeg mpg`。

不检查内容，也不根据大小猜测类型。Markdown、纯文本、HTML、SVG、字体、压缩包、
未知 `.bin` 及其他未列出的后缀仍参与采集。因此 9 MiB PDF 可被排除，9 MiB `.bin`
仍导致采集 `incomplete`。本能力不提高单文件 8 MiB、总量 1 GiB 的容量上限。

默认排除发生在读取内容和计算字节预算之前，统一作用于 base/target、工作区、索引、
diff/MR 和历史快照。排除的资源不进入命令执行目录，不接受规则检查，也没有内容完整性
保证。命令依赖的资源须恢复采集；缺少命令证据不能判定通过。仅修改排除资源时，报告
受检交付为空，不声称资源通过检查。

`retain` 复用 `exclude` 的有界、区分大小写、仓库相对路径 glob，仅恢复默认排除。
策略、任务契约、规则来源、验证资产、来源证据和声明的工具输入自动保留。显式
`exclude` 优先于 `retain`，命中受保护输入仍报错。`enabled: false` 仅关闭默认排除。
恢复采集的文件仍受正常读取、类型和容量约束。

运行时提供 `snapshot.task-tool-inputs.v1` 时，所选任务中 `acceptance[].verification.tools[].inputs`
与策略命令声明的工具输入享有相同保护。路径按字面解释，方括号也属于文件名。此类输入变化会触发
计划内的条件命令，即使其语言选择器没有命中。快速检查也保留待执行任务的工具输入。
查看 `metadata.tools[].inputs` 核对实际内容摘要。如需固定验证夹具的内容，应在可信策略中声明
`verification_assets`。工具输入保护仅确保采集和调度，不会把候选字节自动视为可信版本。

`selection.resource_exclusions` 记录分类版本、有效配置、保护路径以及分别统计的
`default_excluded_*`、`explicit_excluded_*` 数量和路径；字段名区分默认及显式排除原因。
验证摘要绑定这些证据与完整排除清单，不哈希被排除的内容。doctor 预算及 init 预检提供
同样的分类证据，但路径详情有上限、总数完整，须查看 `details_truncated`。原有
`excluded_paths` 仍为两类排除的合并清单。

## 按指纹抑制诊断和按范围豁免规则

从 `check --format json` 复制 `checks[].id` 和
`checks[].diagnostics[].fingerprint`。在策略 `suppressions` 中填写
`id`、`rule_id`、`fingerprint`、`category`、`reason`，可选填
`owner` 和 `expires_on`。分类为 `false_positive`、`accepted_risk`、
`migration`、`tool_limitation`。命中项保存在 `suppressed_diagnostics`，
报告及 check envelope 的 `summary.suppressed` 提供总数。

`exceptions` 按规则的变更范围判定适用性。每项包含 `id`、`rule_id`、
`scope`、`owner`、`reason`、`expires_on`，可选填 `approval_ref`。
`scope.paths` 支持仓库相对 glob，`scope.languages` 接受注册语言。
两者同时声明时取交集。完整覆盖使检查跳过，部分覆盖时照常执行并记录
`metadata.exceptions.partial`。使用 `policy exceptions list --format json`
或 `--format table` 查看当前策略中的记录和状态。
截止日期包含当天（UTC）。已过期的抑制记录或完全覆盖的过期豁免会使门禁返回 2。
