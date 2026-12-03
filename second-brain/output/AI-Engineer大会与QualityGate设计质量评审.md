# QualityGate 设计质量评审

用现有任务描述和测试就能做三处改进。

| 时机 | 做法 | 项目例子 |
| --- | --- | --- |
| 起草时 | 引用一条这次改动可能破坏的规约，写明谁负责。 | TFA-02 要求生产者在发布前拒绝 `minimum_lines = 0`，即使没有消费者也适用。[项目规约](../../codespec/requirements/tool-facts-and-assertions.md) · [Hanchett 大会分享](https://ai.engineer/talks/IddXPepIAS4-using-spec-driven-development-production-workflows) |
| 设计中 | 拿一个容易漏掉的输入，问方案会给出什么结果。 | 去掉最后一个消费者后，谁来拒绝零值？若答案仍是消费者，设计就漏了一条路径。这与 Kotyal 在订单示例中用具体条件揭示规格冲突的方法相同。[Kotyal 大会分享](https://ai.engineer/code/2026/talks/online-aws-specification-analyzer) |
| 评审时 | 用调用者能观察到的结果核对这条承诺，优先复用已有断言。 | IG-08 的显式捕获后重抛与吞错都通过了两条语法规则。直接调用 `parse("x")`，检查是否抛出 `ValueError`，就能区分两种实现。[项目复现](../../codespec/test/production-incident-regressions.md) · [Heiner 大会分享](https://ai.engineer/talks/-npY6XjM8CQ-when-will-benchmaxxing-plague-end) |

本次已把设计索引中关于 TFA-02 的记录标明为修复前的行为。此前在隔离仓库用已有 CLI 1.3.0 复验，无消费者时，零值退出 2，合法值 1 退出 0 并产出报告。[设计索引](../../codespec/design/README.md) · [零值回归用例](../../src/qualitygate/tool_evidence/normalization_tests.rs)
