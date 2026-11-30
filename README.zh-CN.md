# Qualitygate CLI

[English](README.md) · [完整文档](docs/zh/README.md)

Qualitygate CLI 是面向开发者、CI 和编程 Agent 的仓库质量与任务验收门禁。
它依据仓库策略检查选定的 Git 快照，运行项目已有工具，为交付决策提供可复验的证据。

## 关键竞争力

CI 全绿能告诉评审者哪些任务通过了。要验收 Agent 的改动，还需要知道这些任务覆盖了哪些要求、
检查的是哪一版代码。Qualitygate 把仓库规则、现有工具和本次任务的验收要求汇入同一份报告。

- **通过结论可追溯**。每次结果都关联具体的 Git 快照、策略和任务。代码修复后重新运行完整检查，
  评审者拿到的是修复版本的证据。
- **知道下一步要处理什么**。阻塞违规说明改动违反了哪项要求。工具超时或报告缺失说明哪项检查仍缺验证证据。

## Qualitygate 如何引导开发并验证交付

1. **规约注入**。每条随包内置规则都有开发规约（Spec）和对应的可执行检查。开发前将
   `agent-contract` 生成的提示交给编程 LLM，让它在写代码时就能看到本次选中的规则和生效参数。
2. **确定性强校验**。代码生成后，对最终 Git 快照运行 `check --profile full`。相同的规则 ID
   将开发规约与检查结果关联起来。报告绑定快照、策略和任务，区分阻塞违规与验证未完成。
3. **仓库级自定义规则**。Agent 可以把反复出现的评审问题沉淀为 `qualitygate/rules/` 下有来源的规则。
   缺少检测手段时，Agent 可以在仓库中编写检测工具和回归用例。经策略采纳后，团队后续变更都能复用，
   这就是 *agents as tool builders*。

[以一条 Shell 规则为例，看规约如何引导开发并验证结果](docs/zh/02-reference/02-rules.md#从规则-spec-到交付验证)。

## 上手步骤

从[项目站点](https://coolplayagent.github.io/qualitygate-cli/)下载 CLI 或匹配的 Agent Skill。
确保 Git 和 `qualitygate` 在 PATH 中可用，然后初始化待检查仓库：

```bash
qualitygate --root /path/to/repository init --format json
```

检查生成的候选 `qualitygate.yaml`，然后验证变更：

```bash
qualitygate --root /path/to/repository check --worktree --profile quick --format json
qualitygate --root /path/to/repository check --worktree --profile full --format json
```

编辑期间用 `quick` 获取反馈，交付前对最终快照运行无路径过滤的 `full` 检查。
退出码 `0` 表示完整通过，`1` 表示阻塞违规，`2` 表示验证未完成。
接下来阅读[安装与首次检查](docs/zh/01-user-guide/01-installation-and-first-check.md)。
