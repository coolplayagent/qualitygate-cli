# QualityGate 的 harness 护栏验收

2026-12-12，Linux x86_64。优先修任务验收的证据绑定。在一个期望订单数为 1、实际值为 2 的夹具中，运行指定用例时门禁正确阻断。换成同样数量的无关用例，同一份任务契约得到完整通过，导出的 ZIP 中订单数仍为 2。这个反例同时影响任务结论和实际交付物。[知识页](../wiki/用例身份与测试计数.md) · [任务验收约定](../../codespec/requirements/qualitygate-cli.md)

## 业界实践如何落到本次验收

| 实践 | 针对 QualityGate 的判据 | 本次怎么查 |
| --- | --- | --- |
| Anthropic 用任务执行后的环境状态评价 Agent，建议复查 grader 的判分。[Agent evals](https://www.anthropic.com/research/demystifying-evals-for-ai-agents) | 即使测试数和退出码看似正常，也要能证实任务点名的行为。 | 固定任务和业务输入，只换所执行的用例，再读 JUnit 和 ZIP 内文件。 |
| OpenAI 用确定性检查执行架构约束，让错误消息告诉 Agent 怎样修复。[Harness engineering](https://openai.com/index/harness-engineering/) | 违反约束、证据不足和待做检查应使 Agent 采取不同动作。 | 对照 import 规则、完整报告和两个预算下的精简反馈，核对结论和可见的修复信息。 |
| SLSA 的产物验证把产物及其来源与消费方的预期比较。[Verifying artifacts](https://slsa.dev/spec/v1.2/verifying-artifacts) | 接收方要知道验证的范围及导出资格，能核对原件。 | 比较 quick、路径过滤 full、无过滤 full 的 envelope 与实际导出，复核反馈所指报告的字节数与摘要。 |

## P0 · 让任务能声明要证明的用例

需求 §3.4 要求确认目标测试确实运行。§3.2 的 JUNIT-EVIDENCE-01 允许普通 JUnit 缺少文件、类名和用例名。当前任务把用例名写在 description 中，命令调用项目的测试包装器，报告条件只写 `minimum_tests: 1`。只要运行了足够多的成功用例，机器条件就能满足。自然语言目标与机器条件之间缺了一项可以核对的约定。[任务需求](../../codespec/requirements/qualitygate-cli.md) · [报告配置](../../src/qualitygate/check_planning/model.rs) · [计数判定](../../src/qualitygate/report_evidence/report_gate.rs)

| 命令选取的测试 | 夹具订单数 | full/task 实测 | 导出 |
| --- | ---: | --- | --- |
| 包装器运行幂等和冒烟测试 | 2 | `fail / 1`，幂等断言失败 | 无 ZIP |
| 同一包装器运行状态码和冒烟测试 | 2 | `pass / 0`，两项成功，无待办 | ZIP 内为 2 |
| 验证命令直接指定幂等用例，包装器的选取清单仍指向无关测试 | 2 | `fail / 1` | 无 ZIP |
| 同一直接命令，订单数改为正确值 | 1 | `pass / 0` | ZIP 内为 1 |
| 命令直接指定一个不存在的用例 | 2 | `incomplete / 2` | 无 ZIP |

这些订单数是隔离 Git 夹具中的确定输入。前两行任务摘要相同，各自的快照包含对应的选取清单。**现有项目可以先把关键用例的精确选择器写进验证命令**。本次直接调用 pytest 的 `test_orders.py::test_duplicate_request`，声明新鲜 JUnit 为必需报告，并将断言失败退出码 1 与工具错误区分。还需执行任务原有的回归检查。

**建议的产品契约**。由任务作者在需要具名证明的验收项声明预期用例。配置层校验选择器及生产者能力，JUnit 适配器提取实际用例身份和结果，判定层匹配，报告给出验收项、缺失用例和原始报告引用。可从能稳定产生类名和用例名的单个生产者开始。参数化、重名、重试如何区分需有明确规则，身份有歧义时保持未完成。普通计数契约继续支持匿名 JUnit。配对 `test_effectiveness` 用于证明同一用例在当前实现通过、在旧实现上出现获准类型的断言失败，可复用其身份处理经验。[普通与配对 JUnit 的边界](../../src/qualitygate/report_evidence/tool_reports/test_cases.rs)

**修订后的验收线**。在其他必需项均已完成且无其他阻塞时，目标通过并只调整用例次序应为 0，目标断言失败应为 1。目标缺席、只跳过目标或无法唯一识别目标时，即使另有成功测试也应为 2，归档实际能采集的原始 XML。另有必需证据缺失时，整体优先返回 2。无身份约束的存量任务沿用原语义。对每种结果核对门禁、反馈和 ZIP，避免只修一种输出。以上是拟议合同，目前已实测的是表中的五种行为。

## P1 · 裁定同一条可选规则一部分有结果、另一部分缺证时怎么办

未提交工作树的 `import-boundary` 可以同时检查多种语言。设置一条可选、严重级别为 error 的导入规则，另保留一条通过的必需换行检查，得到下面的对照。两份含 Rust 违规的可选规则报告保留了同一诊断指纹。[规则语义](../../docs/en/02-reference/02-rules.md) · [总门禁判定](../../src/qualitygate/gate_execution/gate.rs)

| 导入规则与输入 | 规则观察 | 总门禁 |
| --- | --- | --- |
| 可选，只有已知禁止的 Rust 导入 | 已完成，报告该违规 | `fail / 1` |
| 可选，Java 有新增导入，该语言没有配置任何边界模式 | 阻塞，披露 Java 缺口 | `pass / 0` |
| 可选，上述输入同时存在 | 同一 Rust 诊断仍在，规则因 Java 缺口而阻塞 | `pass / 0` |
| 改成必需，上述输入同时存在 | 同一诊断仍在，门禁列出 Java 缺口 | `incomplete / 2` |

需求 §6.3 规定可选检查无法完成时披露缺口，也规定已完成的 error 违规要阻塞。**单个检查内部分结果能否独立成立，需规则负责人裁定**。建议对能逐实体完成验证的规则，为已确定的违规保留独立判定。若采纳，表中第三行应退出 1 并同时披露 Java 缺口，其余三行保持。对必须等完整报告才能判定的生产者，继续将诊断作为待核实记录。第三行实测为 0。其 Rust 诊断应否独立阻塞属于待裁定的契约。原始诊断和缺口是否保留已有对应断言。

## P1 · 把交付资格告诉 envelope 消费者

在 quick 和 full 启用相同检查、两个文件都改动的夹具中，quick、路径过滤的 full、无过滤的 full 均得到 `route=accept`、无待办、退出 0。使用同样选择器请求 `--export-delivery`，前两种退出 2 且无 ZIP，第三种退出 0 并导出两个文件和策略。现有导出入口正确保护了交付范围。只读取 envelope 通用路由的外层 Agent 容易过早结束。[路由计算](../../src/qualitygate/report_evidence/decision_envelope.rs) · [导出条件](../../src/qualitygate/delivery_export/verified_delivery.rs)

现有消费者可以核对 `payload.profile`、`payload.scope`、门禁和待办。真正交付时沿用原任务、基准与策略，在对应的快照上运行完整导出。例如工作树检查使用 `check --worktree --profile full --export-delivery <目录>`，追加原有的 `--task`、`--base`、`--policy-ref` 等选项，并核对输出的交付引用。任务交付还要求 `scope=task` 和匹配的任务摘要。协议改进可由导出和机器决策共用同一份资格判定，对新协议消费者给出能否交付及原因，保留旧协议的路由语义。验收时对照上面三个输入，再加入失败、证据不全和有待办的输入，逐项检查资格在可写目标目录下与实际导出结果一致。

## P2 · 在反馈预算内优先保留可操作的诊断

QualityLens 用 MTH-ACC-01 回放修复 Agent 可读的 CLI JSON，核对选择下一步动作所需的信息。现有合同下四组观察相符。成功、单项违规、单项违规收紧预算、违规与必需 JUnit 缺失并存分别退出 0、1、1、2。混合样本同时记录一项违规和一项缺口，原始报告可按摘要与长度复核。[修复反馈约定](../../skills/qualitygate-cli/references/agent-feedback.md)

在 4096 字节预算下，单违规反馈用了 2917 字节，唯一诊断的文件位置和修复提示被省略。把同一快照默认预算下的这条诊断放回紧凑 JSON 后为 3570 字节，仍余 526 字节。这是对候选排布的序列化实测。当前实现为各类条目分别预留预算，显式省略符合现行合同。[预算分配](../../src/qualitygate/repair_feedback/feedback_projection.rs)

建议先保留决定、缺口、待办计数和原件引用，再把闲置字节给第一条能放得下的诊断。验收时分别测试单违规、混合缺口和单条记录本身超限，核对实际含换行的 UTF-8 字节数、分类和省略计数。启用前测量修复 Agent 是否少读一次原件、能否正确行动。本次样本测到了输出字节。

## 仓库自身的护栏也要区分源文件和运行证据

本仓的 `documentation_authored_file_lengths_are_valid` 直接遍历目录。本次运行按 Skill 约定把工具回执保存在 `.ai/`，并用运行目录自己的 `.gitignore` 隔离。工作树的长度检查仍因生成的 `rules-testing.json` 超过 1000 行而失败。把相同的 Git 可见文件逐字节复制到隔离目录，保留未提交的源改动和未跟踪的知识页，同一测试通过。原工作区还留有上次验收的 413 MiB 二进制。把这些文件当作手写文档会使本地质量检查受历史运行影响。[遍历与长度检查](../../tests/quality.rs)

建议由文档测试明确手写文件清单，将已跟踪输入、应交付的未跟踪文件与运行证据区分。验收时，把相同的大回执留在已忽略的运行目录，手写文件检查应通过。再加入一份要交付的超长 Markdown，原门槛应阻断。测试原始日志在 `.ai/qualitygate/run-tSG39GXL/doc-length-worktree.log` 和 `doc-length-clean-inputs.log`。

仓库规定的 `cargo fmt --all -- --check`、`cargo check --all-targets --all-features` 和 `cargo clippy --all-targets --all-features -- -D warnings` 均退出 0。原工作树的 `cargo test --all-targets --all-features` 退出 101，停在上述长度检查。单独复核当前文档链接通过。隔离副本以相同 Rust 输入执行 `cargo llvm-cov --all-targets --all-features --fail-under-lines 90` 退出 0，测试汇总 1230 通过、17 忽略，Rust 行覆盖率 **97.61%**（45922 行，1097 行未命中）。两次运行记录分别在 `stable-test.log` 和 `copy-coverage.log`。副本输入核对见 `copy-inputs.txt`，报告最后的文字修订另在主工作树用文档门禁复核。

## 哪些设计应保留

在任务验收批次中，缺失或损坏的必需报告均返回 2，已完成的阻塞性断言失败返回 1。quick 省去的交付项出现在待办中，修复后重新运行无过滤 full 才取得完整的任务结果。反馈与同一次保存的报告给出一致的决定，归档字节和摘要可核对。改进上面的四处时，应将这些相邻场景一起纳入回归。[门禁约定与修复闭环](../../codespec/requirements/agent-acceptance-evolution.md)

要判断这些改进能为团队省多少时间，项目已有可用的试点设计。现行 v10 协议预登记 8 项真实任务、两个请求模型、两种工作流，共 32 个单元，观察 7 天。可在其中记录独立确认的误放行、误阻断、首次修复成功、补读报告和人工耗时，保留失败与未完成尝试。产品改进的优先级按本次样本后果排序。团队收益、跨 Agent 产品推广和生产环境表现仍需相应的真实运行证据。[试点协议及收尾条件](../../codespec/design/pilot.md)

## 构建、样本与复核

被测对象为当前工作树从源码构建的 QualityGate 1.3.0，含已有未提交改动。HEAD 为 `4088f09c5a5baa3a7f22796cba02c32963ad4d49`，`git diff --binary HEAD` 的 SHA-256 为 `6a501b996fbcfa64f6419972130f51b4670b403fb1c060278fd687f9db3bee69`，被测二进制 SHA-256 为 `ff903d18a788d06e74026b4d55c14ce18b28770394e8074c2c3213c78c57ee92`。审计工具为 QualityLens 1.0.0 和 QualityProbe 0.10.0。原始数据位于本工作区的以下目录。

| 复核对象 | 当前批次及证据 |
| --- | --- |
| 任务用例的独立预期及其判别力 | `.ai/qualitylens/run-r0r0n7c6/`。MTH-TST-01 沿用上轮先行冻结的三项期望。当前样本的原顺序与换序相符，同数量替换目标的样本不符。见 `lineage.json`、`result.json`。 |
| 任务、缺证、修复与待办 | `.ai/qualityprobe/harness-recheck-20261212-7bU1120X/`。Coverage 10/11，Reach 11/11，唯一 FAIL 为 GATE-01。同一项的原顺序、换序均通过，替换目标的断言失败。见 `coverage.txt`、`source-trace.tsv` 与 `observations/substituted/`。 |
| 导入规则与部分结果 | `.ai/qualityprobe/harness-audit-20261212-nzQnrOvn/`。Coverage 8/8，Reach 8/8，另有一项 HGR-09-Q 待裁定。首次校验误把不同临时仓的复验命令也要求为相同，且归档导入失败。原件保存在 `attempt-1/`。校正后的断言核对同一业务诊断和各自的复验基准。构建及源清单见 `build.json`，用例映射见 `source-trace.tsv`，可直接比较 `observations/optional-baseline/` 和 `observations/optional-mixed/` 的退出码、门禁与诊断。 |
| 反馈预算 | `.ai/qualitylens/run-4l34s1l2/`。当前合同 4/4 样本相符。新增的首条诊断展示判据 1 例相符、1 例不符。见 `result-confirmed.json`、`result-proposal.json` 和 `provenance.json`。 |
| 最终产物与范围 | `.ai/qualitygate/run-tSG39GXL/`。五个订单场景见 `order-acceptance.json` 及各自的输入、原始报告和 ZIP。范围对照见 `scope/results.json`、各场景的 `envelope.json` 和 `export.json`。 |

在仓库根目录，用本机已安装的 CLI 复核归档。例如以下命令分别检查已冻结的三种预期和任务批次。第二条在 GATE-01 仍失败时预期退出 1。

```sh
lens="$HOME/.codex/skills/qualitylens-cli/bin/qualitylens"
probe="$HOME/.codex/skills/qualityprobe-cli/assets/linux-$(uname -m)/qualityprobe-cli"
lens_dir=.ai/qualitylens/run-r0r0n7c6
probe_dir=.ai/qualityprobe/harness-recheck-20261212-7bU1120X
"$lens" validate --session "$lens_dir/session" --contract design_evidence_review --artifact "$lens_dir/review.json"
"$probe" coverage --design "$probe_dir/design" --artifacts "$probe_dir"
```

QualityProbe 的 Coverage 和 Reach 分别统计已确认规格中断言全部通过、取得通过或失败结论的数量。QualityLens 的回执记录预期与观察是否相符，`quality_decision=incomplete` 保留了独立接受责任人的裁定。以上证据的范围为本机所选 CLI、快照和夹具。
