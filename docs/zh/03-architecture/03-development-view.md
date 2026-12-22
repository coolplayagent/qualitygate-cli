# 开发视图

[English](../../en/03-architecture/03-development-view.md) · [本卷目录](README.md)

开发视图把逻辑职责映射到 Rust 源码 owner、允许 import、测试面和构建期约束。它回答“修改应放在哪里、
允许依赖什么”。

Rust crate 使用显式顶层 owner 和无环依赖图。crate root 只声明 owner；可执行入口仅委托给接口层。


业务领域模块直接位于 `src/qualitygate` 第一层。内聚的多模块实现直接放在对应领域目录内，
单模块领域如 `content_digest` 使用 `content_digest.rs`，
不再嵌套 `application`、`config`、`domain`、`interfaces`、`adapters` 包装目录。
原有 API 通过同层的 `application.rs`、`config.rs`、`domain.rs`、`interfaces.rs`、
`adapters.rs` 文件保持兼容。每个具体实现模块都有明确的能力归属：契约保持纯计算，
配置负责加载与规划，应用负责编排，接口负责解析与呈现。兼容导出不改变能力权限。

## 按工作流查找源码

| 工作流 | 源码位置 | 职责 |
| --- | --- | --- |
| 声明规则 | `rule_catalog` | 发现规则定义、描述参数与 Schema、校验版本化表达式。`check_planning::model` 定义 `CustomRule` 和 `RuleSetting` 配置契约。 |
| 准备检查输入 | `check_inputs.rs` | 为 `check` 和 `doctor` 准备配置、规则来源与快照选项。 |
| 诊断检查就绪状态 | `check_preflight` | `doctor` 检查所选策略、计划、工作区、采集预算及可选工具探针。 |
| 确定快照范围 | `snapshot_scope` | 定义文件排除、采集预算和受保护输入。 |
| 捕获快照 | `snapshot` | 检查 Git 元数据，捕获并物化不可变输入。 |
| 规划检查 | `check_planning` | `validation.rs` 分别校验命令、项目、工具、报告和依赖。规划器按依赖排序，再根据快照变更、`when_changed` 和命令依赖选择检查。 |
| 执行检查并生成报告 | `gate_execution` | `workflow.rs` 准备输入并复核证据。`plan_execution.rs` 调度检查。生产者执行完成后，若仅有覆盖率目标警告，仍保留诊断并向依赖方提供证据。阻断性问题或执行不完整都会阻止发布。`rule_dispatch.rs` 求值并应用交付范围。`check_report.rs` 绑定重放命令、求值约束条款并保存 `gate.rs` 作出的门禁裁决。 |
| 复核命令执行 | `gate_execution` | `commands.rs` 检查工作区输入、工具身份和截止时间。`command_output.rs` 先保存两个输出流的日志，再解读退出码、测试计数和报告。 |
| 求值自定义规则 | `rule_engine` | 应用选择器和声明，求值版本化算子及断言，维护两类规则共用的求值输入。 |
| 执行内置规则 | `builtin_rules` | `dispatch.rs` 根据 implementation ID 选择算法，各实现模块检查文本、语言语法或项目事实。 |
| 提取事实 | `source_analysis`、`maven_analysis`、`python_analysis` | 提取语法、语言绑定、变更实体与项目事实。`python_analysis::project_model` 将项目声明与 pip 安装记录逐项比对，并检查依赖闭包。 |
| 收集与呈现证据 | `tool_evidence`、`tool_bridge`、`report_evidence` | 归一化工具事实并对接外部工具。`report_gate.rs` 先记录测试和覆盖率数据，再按增量策略筛选诊断。 |
| 生成修复反馈 | `repair_feedback` | 从验证报告提取可执行的修复反馈。 |
| 导出已验证的交付物 | `delivery_export`、`snapshot::delivery` | 运行完整且无路径过滤的检查，门禁通过且证据完整时归档同一快照。`snapshot::delivery` 负责写入归档。 |
| 治理策略与约束 | `policy_lifecycle`、`constraint_coverage`、`architecture_model` | 将仓库路径映射到已声明的架构元素。验证、激活、提升和回滚策略版本，将约束条款绑定到执行证据。 |
| 审查与验收 | `external_acceptance`、`pilot_acceptance`、`judgment_review` | 认证证明和人工证据，验证试点记录，获取咨询判断。 |
| 验证行为 | `compatibility_verification`、`test_effectiveness`、`selfcheck` | 对照生产者与消费者，验证当前及先前代码上的测试反例，检查内置评估器语料。 |
| 运行 CLI 与 Agent | `cli_dispatch`、`agent_runtime` | `cli.rs` 根据子命令选择并等待对应的 Future。`check.rs` 选择快照并处理导出和反馈。`rule_commands.rs` 分派规则操作。`schema_commands.rs` 离线导出 Schema。`agent_runtime` 投影义务并运行有界宿主。 |
| 提供有界能力 | `runner`、`env`、`paths`、`net`、`content_digest`、`xml_parsing` | 负责进程执行、环境读取、路径限制、网络访问、摘要计算与 XML 工作预算。 |

顶层 `rule_evaluation.rs` 重导出既有规则 API。兼容导出还保留旧的 `snapshot_preflight`、
`resource_selection` 及 `repair_feedback` 下的交付路径。能力兼容文件和 Bazel 入口保留各自已公开的契约。
`contract_tests` 通过测试模块挂在对应入口下。

内置规则可调用规则引擎中的事实与声明辅助模块。架构门禁在能力归属图之外检查这个依赖方向，
并覆盖经由旧规则导出的引用。
`source_analysis::declaration_fields` 负责解析规则声明和 Git trailer 共用的字段。

`policy_lifecycle::policy_commands` 负责分派策略命令，并将同步归档操作交给阻塞线程。
本地配置和归档候选策略都通过 `rule_catalog::rule_management::prepare_edit` 验证修改后的配置并解析所选规则。
如果配置语义不变，本地文件保留原始字节，候选策略沿用原有版本。

`check_planning::snapshot_inputs` 从配置和规则定义解析必需路径。检查输入准备和策略验证共同调用
`snapshot_scope`，保护这些路径免受排除规则影响。架构门禁同时检查这些模块的依赖方向及能力归属图。

V4 表达式类型、类型化记录与断言求值归 domain。适配器从执行证据中选择记录，并向求值器提供截止时间检查。应用按规则声明的生产者 ID 查找并共享不可变集合，项目清单保持发布顺序。每个消费者独立计算运算、扫描及物化预算。

下图列出 `tests/quality/architecture.rs` 中 `OWNERS` 允许的全部依赖方向。
当前源码实际引用的依赖见 `target/architecture/graph.dot`。架构门禁把每个 `feature::module`
映射到已审查的能力归属，并把旧兼容路径解析为相同归属，拒绝未登记模块。
领域根模块只能声明 `tests/quality/architecture_owners.rs` 中登记的具体模块，不能隐藏
实现或宽泛重导出。例如 `agent_runtime::host_decisions` 保持纯计算，
`agent_runtime::host_controller` 负责编排。Bazel 通过 `bazel/owners/*.rs` 与
`//src/qualitygate:<owner>` 目标按能力分别编译，防止纯契约引入编排依赖。
Cargo 和 Bazel 各自保留原有公开 API。架构报告保留源文件摘要及文件、行号证据。

```mermaid
flowchart TD
    main --> interfaces
    interfaces --> application
    interfaces --> config
    interfaces --> snapshot
    application --> adapters
    application --> config
    application --> snapshot
    application --> runner
    application --> net
    application --> env
    application --> paths
    adapters --> config
    adapters --> paths
    adapters --> snapshot
    snapshot --> net
    snapshot --> paths
    snapshot --> runner
    config --> paths
    config --> env
    paths --> env
    net --> env
    runner --> env
    interfaces --> domain
    application --> domain
    adapters --> domain
    config --> domain
    snapshot --> domain
    net --> domain
    runner --> domain

    classDef pure fill:#eef7ee,stroke:#2f6f3e,color:#183d22
    classDef boundary fill:#fff4df,stroke:#9a6700,color:#4d3500
    classDef orchestration fill:#eaf2ff,stroke:#315f9b,color:#17365d
    class domain pure
    class env,paths,net,runner,snapshot boundary
    class application,interfaces,main orchestration
```

箭头表示“允许依赖”。所有 owner 都可使用纯 domain 契约，但只有命名的边界 owner 才能访问相应外部
能力。依赖图有意保持非对称：adapter 可消费 snapshot 事实，snapshot 不能反向导入 adapter；
interfaces 调用 application 用例，application 不解析 CLI 参数。

| Owner | 职责 |
| --- | --- |
| `domain` | 可序列化契约与纯 gate 决策；禁止进程、文件系统、网络和环境 I/O。 |
| `env` | 环境变量读取及其派生值。 |
| `paths` | 受限路径验证与安全解析。 |
| `net` | 有界网络访问和远端获取契约。 |
| `runner` | 有界异步进程执行与证据捕获。 |
| `snapshot` | Git 选择器、不可变文件获取、变更映射与物化。 |
| `config` | 严格的策略/任务加载、验证与计划。 |
| `adapters` | 语言/项目事实与外部报告归一化。 |
| `application` | 检查编排、反馈、复验和用例协调。 |
| `interfaces` | CLI 参数解析与输出渲染。 |
| `main` | 只委托给 `interfaces` 的进程入口。 |

共享契约放在对应业务领域的纯模块中，架构归属表将这些模块标记为 `domain` 能力。
接口层不直接执行外部 I/O。阻塞的文件系统与
解析工作和异步编排隔离；网络、环境和路径访问各有专门 owner，便于能力审核。

`check_planning::dependencies` 为每次图操作建立标识和邻接索引，验证、profile 前置依赖闭包及命令
适用性均使用迭代遍历。拓扑顺序始终选取策略声明中最早且已就绪的节点；未知、重复、禁用或有环的
依赖仍然报错。深反向链不消耗递归栈，也不需要反复扫描整张图。

`snapshot::ScopeIndex` 在单次操作中借用快照，只索引一次旧路径。清单、诊断、覆盖率及保留标记
循环复用索引，无需为每个路径扫描全部变更。当前键优先，重复旧路径保持快照顺序首个匹配项，
仓库/交付与反馈范围语义不变。公开可变的快照不缓存索引；后续操作根据当前变更重新构建。

`xml_parsing::xml_budget` 负责配置发现与适配器共享的纯命名空间工作量计数，只接收计数、限制作用域
栈并检查算术。XML token 化、树解析和各 profile 的错误语义仍归各自的消费层负责。

`report_evidence::tool_reports::sarif_locations` 负责引用步骤、文本工作量和保留位置预算，解析表引用时借用
逻辑名称，位置保留前先计量。`report_evidence::json_budget` 在序列化时累计紧凑 JSON 的字节数。
同一份报告内的所有文件共享预算，适配器先检查每条诊断的大小，再保留诊断。

`generated_reports.rs` 先保存原始报告，再交给阻塞线程解析并归一化源码位置。
`coverage_observation.rs` 对多份报告的类型化覆盖率使用独立的 32 MiB 总预算。
每次合并前直接计算转义后的字节数，无需创建 JSON 副本。若覆盖范围重叠或预算耗尽，
后续检查无法使用这份覆盖率证据，常规报告门禁仍会继续执行。

`report_evidence::report_sources` 负责诊断、受影响范围和覆盖率路径对捕获输入的解析。完整路径直接查询
快照映射；简写路径为当前版本和基线版本分别按需建立索引，借用原有字符串并按反向字节顺序排序。
二分查找定位首个目录边界匹配项，存在第二项即拒绝歧义。覆盖率和诊断门禁均依赖这一独立模块，
不再相互调用路径辅助函数；路径限制、大小写敏感性及基线重命名处理保持不变。
同一解析器在原始源文件行号验证后，按需索引基线重命名。索引借用旧路径和当前路径，忽略其他
变更类型，并复用空结果。重复旧路径保持快照顺序中的首个目标，不递归追踪重命名链。

`check_planning::yaml_budget` 统一负责 YAML 展开预检，在既有重复键和类型化解码前访问值，
不物化集合，也不复制别名字符串。配置、任务、规则和验证套件共享该边界；application
的策略信任加载在既有阻塞工作中调用公开、类型化的 `policy_lifecycle::policy_acceptance::parse_trust`。
Bazel 将 owner 编译为独立 crate 时也使用该边界，通用 YAML 解码器保持在配置层内部。

`check_planning::yaml_scalar_work` 先通过 Saphyr 解析器事件累计标量文本，再进入数值解析。它缓存
已完成锚点的成本并跟踪尚未关闭的集合，拒绝递归别名，保留源码位置，不构建 YAML Value 树。
既有 Serde 解码器继续负责值和类型化语义（包括重复键拒绝）；解析错误和事件预算错误统一进入
配置诊断边界。

`xml_parsing::document` 统一负责报告、Maven 模型和兼容性证据的有界 XML 树解析。
调用方执行各自的字节预算，报告特有的 DOCTYPE 归一化留在 `reports`。迭代预检在树解析器比较
重复名称之前，限制每个元素 1,024 个属性、整个文档 100,000 个属性，命名空间声明计入。
项目和兼容性适配器
依赖这个共享叶模块，无需导入报告格式处理代码。

配置发现的建议性 Maven 清单校验由 `check_planning::discovery::maven_manifest` 负责，在生成命令
候选前限制 XML 深度、节点和属性数量，并把不支持的清单记录为发现缺口。该 profile 位于 `config` 内，
不导入适配器，也不产生已解析的项目事实；适配器报告失败继续使用独立的执行状态语义。

CLI 根路径解析委托给 `check_preflight::repository_root`，通过 `spawn_blocking` 调用 `paths`，
保留原生 canonicalize 结果和错误上下文。Clap 类型化参数转换仅归 `interfaces` 所有；domain
保留序列化契约。`content_digest` 统一字节摘要和格式校验，调用方仍负责序列化及流式哈希分帧。
`rule_catalog::rule_parameters` 为配置发现、校验和适配器模式编译提供共享纯契约；规则诊断文案由
builtin 定义提供，执行器无需按规则 ID 分支。依据与边界见
[Clean contract 评审](../../../knowledge/best-practices/engineering-standards/guides/clean-contracts.md)。

`rule_catalog::catalog` 在每个进程中只校验一次编译进程序的标准注册表、生命周期矩阵和补充文件。
每次加载规则目录仍会读取并校验安装目录里的规则，按配置选择规则包，再解析本次快照的项目规则。
同一路径的规则内容发生变化时必须重新通过校验。

架构门禁禁止 domain 依赖 Clap，并在 domain/interfaces 保留路径 I/O 方法名：`canonicalize`、
`try_exists`、`exists`、`metadata`、`symlink_metadata`、`read_dir`、`read_link`、`is_file`、`is_dir`。
普通方法调用、宏 token 和显式 `std::path::Path`/`PathBuf` 调用均在检查范围内。这是保守的语法约束，
不进行接收者类型推断，也不证明检测了所有可能的 I/O。

架构测试解析全部生产 Rust 源码，解析模块与 import 路径（含分组、别名、宏和条件引用），检查 owner
边、禁止能力和环，并输出可审核的源码摘要/行号报告及 DOT 图。隐藏根导出、歧义模块文件、未知 owner、
宽泛外部 glob 和纯 domain 中的 I/O 都会被拒绝。

文档、示例、测试与构建元数据可调用公共接口，但不会形成新的生产 owner。修改模块所有权或 import 后，
除编译外还必须运行架构门禁并审核其边证据。

这种划分让审核者分别回答三个问题：决策是否纯且可序列化，外部动作是否受限有界，以及编排是否在不
产生依赖环的前提下组合能力；同时也让可复用 library 不依赖可执行接口。

源码目录与命名属于架构契约。领域、子模块和文件统一采用描述明确的
`snake_case`，不新增 `common`、`utils` 等含糊归属。叶模块使用 `name.rs`，
有子模块的模块使用 `name/mod.rs`；单元测试使用 `name_tests.rs` 或模块目录内
的 `tests.rs`，拆分场景测试时按具体场景命名。协议适配器以真实格式命名，
例如 `sarif.rs`、`cobertura.rs`；`xml_reports.rs` 明确承担多种 XML 报告分派。
旧适配器 API 保留为同层文件兼容出口，实现和测试直接放在业务领域目录中。
原同名职责使用具体名称区分，例如 `rollback_contracts`、`rollback_store`、
`rollback_workflow`。删除空目录和只包装角色的目录，不为转接用的 `mod.rs` 保留一层目录；
`tool_reports`、`syntax` 等包含内聚子模块的实现仍使用子目录。兼容出口的共享测试放入
`contract_tests`，迁移后的 Bazel 入口统一放入 `bazel/owners`。`env`、`paths` 等单文件
基础能力也使用同层 `.rs` 文件。架构门禁验证命名，
禁止角色包装目录和空目录，并拒绝适配器依赖 CLI 或应用编排。

Miri 使用工作流中已审查的纯模块清单，架构门禁要求该清单与所有纯模块的能力归属表
完全一致。五个任务各列出一次完整的 Miri 测试清单，由宿主侧 Rust 程序按模块前缀选择测试并
拒绝空组。`evolution` 使用单进程，其他任务在 40 分钟时限内各使用最多两个进程。
`feedback` 运行反馈投影测试，最大字节预算单独成例。`pilot-versions` 在分配测试前
对相邻版本模块交替使用名称正序与逆序，让两个进程分担排在开头的审计用例。
按完整名称精确执行可减少解释器内反复搜索子串的开销。每个任务分别上传发现清单、所选清单和
进程的实际输出。核对任务状态时，命令必须成功，所选用例也必须恰好通过一次。
Miri 和 ASan 各自独立于稳定工具链检查。


生产入口评审清单同时包含 `qualitygate-tool-bridge`。其 main 委托
`tool_bridge::cli`（interfaces），`tool_bridge::conversion`（application）
负责有界读取已采集文件并调用共享工具事实归一化器（adapters）。格式转换不执行进程，
也不把调用方自报来源升级为可信执行证据。Cargo metadata 清单及完整声明模块扫描覆盖
两个 binary；Bazel 保留独立 owner target 和公开的 `production_binaries` 聚合入口。

---

[上一章：进程视图](02-process-view.md) · [全书目录](../README.md) · [下一章：物理视图](04-physical-view.md)
