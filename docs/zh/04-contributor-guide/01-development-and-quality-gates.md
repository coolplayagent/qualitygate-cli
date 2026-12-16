# 开发与质量门禁

[English](../../en/04-contributor-guide/01-development-and-quality-gates.md) · [本卷目录](README.md)

仓库自有实现使用 Rust。测试可在文档化 CLI 边界调用 Git 和 fixture 项目已配置的工具。必须使用隔离
临时 Git 仓库，不得修改参考仓库、用户 Git 配置或无关运行时状态。

## 从源码构建

仓库的 `rust-toolchain.toml` 选择贡献者工具链。安装其中声明的组件后，构建并查看本地可执行文件：

```bash
cargo build --locked
cargo run -- --version
```

这是开发构建，与安装的发布版或 Skill 运行时分别标识。

## 必需检查

运行稳定本地契约：

```bash
cargo fmt --all -- --check
cargo check --all-targets --all-features
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
cargo llvm-cov --lib --bins --all-features --fail-under-lines 97.01
cargo llvm-cov --all-targets --all-features --fail-under-lines 90
```

单元与集成门禁保持分离。纯 domain 另用 Miri；native 单元测试单独用 ASan。依赖外部工具链或网络的
live producer 测试，未实际运行时不能算入稳定本地套件。

仓库的 `integration` 命令检查与 CI 的 `rust-integration` 作业使用
`cargo test --locked --test '*' --all-features`，CI 同时保留 `--no-fail-fast`。
由 Cargo 展开带引号的目标 glob，使新增集成目标自动进入门禁。单元门禁保持 `--lib --bins`，
benchmark、文档与架构门禁仍分别报告结果。仓库质量测试通过有界、离线的 `cargo metadata`
输出核对策略选择器，拒绝漏选目标、混入单元目标或按测试名过滤。默认运行仍跳过忽略测试，
这些测试需要在文档规定的环境中单独执行。现有 live producer CI 作业继续提供各自工具的执行证据。

PR 工作流先排入跨平台原生测试、Linux 集成测试、Miri、ASan 和覆盖率检查。
部分短作业等格式检查结束后再排队。[`!cancelled()` 条件](https://docs.github.com/en/actions/reference/workflows-and-actions/expressions#status-check-functions)
让格式检查失败时这些作业仍能运行。格式检查本身仍须通过。

Windows 和 macOS 各用四个并行作业执行相同的三组目标。耗时最长的 a–m 组拆为两个作业。
Cargo 展开带引号的互补 glob，自动纳入新增集成目标。

| 分组 | Cargo 选择器 |
| --- | --- |
| 核心目标 | `--lib --bins --examples --benches` |
| 集成目标 a–m | `--test '[a-d]*'`、`--test '[e-m]*'` |
| 其余集成目标 | `--test '[!a-m]*'` |

每个作业使用 `cargo test --locked --all-features` 和对应选择器，保留 30 分钟预算。
Windows 的 a–d 作业还执行 PowerShell 和 Git Bash 原生预检。所有作业均须通过。
调整分组时，逐目标比较各组与本地 `--all-targets` 的 `-- --list` 和
`-- --ignored --list` 清单，包含空目标。每个目标必须恰好出现一次。
详见 [Cargo 目标选择](https://doc.rust-lang.org/cargo/commands/cargo-test.html#target-selection)。

[Cargo 测试配置](https://doc.rust-lang.org/cargo/reference/profiles.html)关闭调试符号生成，
减少链接和反复计算可执行文件摘要的开销。调试断言与溢出检查仍显式启用。
测试构建对反复校验规则用到的三个 YAML 依赖（`saphyr-parser`、`serde_norway` 和
`unsafe-libyaml-norway`）使用 2 级优化。
仓库自检使用单个参数 `--profile=test`，避免旧版 CLI 将自检误判为 Cargo 测试命令。
需要完整调试信息时可设置 `CARGO_PROFILE_TEST_DEBUG=2`，
与 CI 中的 Miri 和 ASan 一致。本地 dev 和 release 配置保持不变。

发布流程先核验版本和格式，再并行执行三项作业。编译、Clippy 与包校验共用一个作业，
全目标测试和覆盖率分别独立运行。每项作业都检查受跟踪输入是否被改写。全部通过后才开始
各平台构建。打包时只读取一次压缩包清单，再逐项核对必需路径。手动运行 `workflow_dispatch`
并将 `dry_run_tag` 设为与清单一致的版本，即可验证构建与打包流程，且不会发布。

ESLint 验收与 ClawHub 发布步骤使用 action 运行时为 Node 24 的 `actions/setup-node@v7`，
并为工具选择 Node 24。两处均显式设置 `package-manager-cache: false`，保留 v4 关闭工作流
缓存的行为；依赖由临时夹具或全局 CLI 安装步骤准备。
版本变化见[上游迁移说明](https://github.com/actions/setup-node/blob/v7/README.md)。

架构、覆盖率和完整 selfcheck 证据使用 `actions/upload-artifact@v6`，与发布工作流的 Node 24
运行时一致。检查失败后的证据上传仍执行，证据文件缺失仍使上传失败。静态 Pages 工作流使用
`configure-pages@v6`、`upload-pages-artifact@v5` 和 `deploy-pages@v5`；上传保留 `path: site`，
并显式排除隐藏文件。本地验证站点/打包契约后，还需分别检查实际 artifact 和 Pages 工作流结果；
本地测试不能证明远程上传或部署成功。

每项行为变化都要更新相关文档和需求—测试证据。按适用情况覆盖通过、违规、未完成、超时、策略变化和
快照不匹配。绝不能削弱失败检查或测试来宣称完成。

所有人工维护的源码、测试、文档和 workflow 文件最多 1,000 行、2 MiB；文档声明的生成 lockfile
例外。Rust 文档门禁解析 Markdown 链接、锚点、引用、HTML 链接和代码围栏；双语书还强制路径同构、
语言切换、目录完整和 `docs/` 根目录整洁。
Git 工作区的手写文件清单纳入 `.ai/` 内已跟踪文件和 Git 可见的新文件。运行目录的忽略规则可以排除生成回执。无 Git 元数据的源码快照检查其中实际提供的文件。

Git 工作区中，`.ai/` 下的手写文件清单包括已跟踪文件和可见的新文件。运行目录的忽略规则
可排除未跟踪的生成回执。对不含 Git 元数据的物化源码树，直接检查目录中的文件。

夹具必须建立自身的平台前提：受保护的外部证据目录基于规范临时根路径创建；验证精确 Git 字节时，
换行转换仅在隔离仓库内配置。不能为适应临时路径别名放宽生产符号链接拒绝检查。
Windows 拒写本身是保护证据；Unix 内容变更和 Windows 属性变更各自保留独立的失效断言。
操作系统可能在子进程启动前拒绝过大的环境，因此计数/字节边界通过共用摘要函数验证，同时保留
有界真实子进程测试，覆盖环境继承和凭据不泄漏。

owner/import 变化后运行架构测试；Skill、发布、版本或文档入口变化后运行包与站点测试。Bazel 是额外
支持的构建面，不替代上述 Cargo 命令。

## 复测护栏性能

在两个对照工作树运行 `cargo run --locked --release --example guardrail_benchmark`。
两边使用同一份示例源码、固定 Rust 工具链、相同 CPU 亲和性与构建参数。分开构建并交替运行。
每组预热 3 次，采样 31 次，以微秒输出中位数和最近秩法 p95。先核对计数、决策、
修复预览非空及工件大小的断言，再比较完成相同工作的耗时。

- 两份 JUnit 输入各有 3 万个通过用例，分别位于一个和 3 万个套件。
- `paired-20k` 比对两侧各 2 万个顺序相反的用例。200 个变更文件各含 100 个用例，
  其中 10 个在旧代码触发列表中第 256 种断言失败。只计逐文件判定，排除 XML 解析和两次执行。
- 对 1 万个已完成检查分别使用独立必需项计划与空计划。前者的必需性由计划单独决定。
- 使用 2 千条诊断，将 32 KiB 反馈预览生成、检查决策构造和反馈决策构造分别计时。
  反馈决策计入已生成预览的有界复制。上述计算测量排除报告落盘、信封最终渲染、Git、进程启动和工具执行。

端到端测量先分别用 `cargo build --release --locked --bin qualitygate` 构建两个可信的二进制文件。
记录源码、构建参数、可执行文件摘要及主机负载，使用同一个测试程序执行下列命令。

```bash
cargo run --release --locked --example guardrail_cli_benchmark -- \
  "$CONTROL_CLI" "$CANDIDATE_CLI"
```

每对轮换先运行的版本，核对相同 Git 快照、策略、门禁结论和计数，按 JSON Lines 输出每个
微秒样本。分别比较两种负载。第一种将全部通过的 5000 个用例输出为完整 JSON。第二种包含
5000 个用例中的 1000 个失败，输出 32 KiB 预算内的反馈信封。计时从进程启动到捕获完有界输出，
覆盖 Git、夹具生产者和报告写入。计时结束后逐次核对两端 CLI 与夹具的可执行文件摘要、
执行前后的输入、原始 XML 字节及诊断数量。完整 JSON 须与原件一致，反馈须指向大小与摘要一致的
原件。任何不符都使测量失败。每次 CLI 运行限时
60 秒，预热 3 对后采样 31 对，分别报告中位数和最近秩法 p95。该合成测量不能推出真实项目的耗时。

按同样的配对和计时方式测量规则检查。

```bash
cargo run --release --locked --example guardrail_cli_benchmark -- \
  --rules "$CONTROL_CLI" "$CANDIDATE_CLI"
```

两端使用基准程序所在仓库的同一套规则资产。选择两端均支持的定义，隔离仓库内的测试策略将其
设为必需的 error 级规则。头文件场景新增 8 个 C++ 头文件，每个含 480 个函数。违规时 10 条
原生语法规则必须在每个文件各命中 1 处。稀疏修改场景只改 6 个 Python 文件的首行，每个文件
保留 60,000 行。9 条 Python 文本规则、`security-sensitive-api` 和 `todo-marker` 各检查 6 行。
违规时只有 `security-sensitive-api` 命中变更的 `eval` 调用，使稀疏变更负载继续使用 v1 文本规则。两组通过场景均要求
零诊断。每对样本核对落盘的完整报告、诊断位置、计数、诊断摘要、快照、策略、交付范围和完成状态。
跳过或未完成的检查会使对照失效。保留原始 JSON Lines 供复核。

两端都支持相同 v2 定义时，使用 `--bindings` 替换 `--rules`。新增的 4 个 Python 测试文件各含
1,400 个用参数遮蔽 `print` 的函数。违规组每个文件各有 1 处打印、路径拼接、休眠、动态求值和
可变默认值构造器的别名调用。对照组使用其他调用目标。先验证零条或 20 条诊断，以及各规则的文件或实体
计数，再比较耗时。

使用 `--sparse-syntax` 单独测量 `py-eval-exec` v2。六个文件各保留 60,000 行，
分别在文件开头、末尾、依赖后置导入的函数中修改一行，每种两份。
通过组要求零个调用命中，违规组要求每个文件仅在预期的第 1、60,002 或 2 行报告一次。
工作量超限时测量无效。

保留 `cargo test --locked --test benchmarks` 和完整的正确性
门禁。要实际运行 Skill 的任务示例，在 PATH 中提供 pytest 8.4.2，执行
`cargo test --locked --test junit_live -- --ignored`。CI 的真实工具作业使用同一任务验证
基于 SQLite 的重复订单夹具。

## 独立工具桥接入口

同一 Cargo package 声明 `qualitygate` 和 `qualitygate-tool-bridge`。
`default-run = "qualitygate"` 保持 `cargo run -- ...` 行为；转换器使用
`cargo run --bin qualitygate-tool-bridge -- --help`。它只归一化已采集的常规文件，
不执行或安装上游工具；未绑定输出不能证明已在验收快照上执行分析。

`cargo build --bins` 或 `bazel build //:production_binaries` 构建两个入口。
`//:qualitygate-tool-bridge` 可单独构建桥接程序，`//:qualitygate` 保持原有语义。
`bazel test //...` 包含桥接集成测试及现有 capability 单元测试；Cargo 的 `--bins`
和 `--all-targets` 门禁同时覆盖两个入口。

`cargo package` 包含两个 binary target；`cargo install --path . --locked --bins
--root <isolated-directory>` 安装两者，`--bin qualitygate` 仅安装主 CLI。
CI package 作业在临时目录内验证两个已安装入口的版本。GitHub 发布附件和 Skill 归档
目前只包含主 CLI；桥接程序会针对发布平台构建，可使用 Cargo 从本仓库源码安装。
上游工具仍是独立运行前提。

架构门禁将 Cargo 实际生产 target 清单与评审入口逐项比对，扫描所有 binary 与 library，
拒绝未登记入口和位于已声明生产/测试模块树之外的源码。

## 维护文档

本书使用普通 Markdown，无需生成器。中英文路径、含义、语言切换和章节导航应保持对应。
教程负责操作顺序，参考手册负责精确契约，架构负责设计依据；其他章节链接到主要说明，避免复制。
清除已经完成的路线图表述，同时保留仍受支持的兼容性和证据边界。

```bash
cargo test --test quality --all-features
```

该目标检查文档、架构、站点入口和 Skill 包契约，与前面的稳定检查共同使用。
验证命令示例时使用隔离 Git 仓库，并确认所选运行时，不修改用户 Git 配置。

## 需求与仓库导航

[CodeSpec 需求](../../../codespec/requirements/qualitygate-cli.md)是规范性产品契约，
[证据索引](03-requirements-to-test-evidence.md)将需求关联到测试。
历史实施记录留在 [CodeSpec 设计](../../../codespec/design/README.md)。
[CodeSpec Map](../../../codespec/codespec-map.yaml) 与
[Knowledge Map](../../../knowledge/knowledge-map.yaml)管理仓库导航。
项目采用 MIT 许可证。

---

[上一章：规则能力与 Agent 行为契约](../03-architecture/07-rule-capabilities-and-agent-contracts.md) · [全书目录](../README.md) · [下一章：自检与 fixtures](02-selfcheck-and-fixtures.md)

## 面向场景的单元覆盖率

仅 UT 的行覆盖率门槛为 **97.01%**，使用 `--lib --bins --all-features`，保证严格高于 97%。
该门禁独立于集成测试运行，并保留单独的 LCOV 产物；原有 all-target 90% 门禁仍然必需。
不得把集成测试 profile 合并进 UT 测量，也不得排除未覆盖的生产模块来满足门槛。

单测针对通过、违规、执行未完成、超时、策略变化和快照不匹配，断言可观察的决策、保留证据和输入完整性。
原生边界场景使用临时 Git 仓库和有界的可执行协议替身。这些单测不能证明真实编译器、供应商、Maven、
Bazel 或端到端行为，独立集成门禁仍需通过。selfcheck 单元语料验证内存中的求值场景，原生工作流夹具
仍属于独立的集成证据。

慢 UT 需排除编译时间，并使用单测试线程复测。预算场景矩阵可以向同一个私有解析器
注入小预算，但每种受影响格式的公开入口必须保留真实 16 MiB 边界的接受与拒绝测试；
不得通过跳过场景或降低生产限制提速。

保存的通过报告不能单独证明进程成功结束。必须分别保留 CLI 与外层包装器退出状态：
shell 状态 143 通常表示 SIGTERM，但不能据此识别信号发送方。子进程组终止必须保持为
未完成检查和 CLI 退出码 2，不得终止 CLI 或调用者。物化快照需使用独立的 Cargo target
目录；与其他检出目录共享缓存可能复用包含已删除编译期资源路径的可执行文件。
