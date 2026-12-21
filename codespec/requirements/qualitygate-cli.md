# qualitygate-cli 需求文档

> 版本：v0.2（草案）
> 状态：待评审
> 关联讨论：把 AGENTS.md / 团队规范从“提示词记忆”变成“可执行检查器”，作为 AI 编程 harness 的规范执行与验收层

## 1. 项目定位

qualitygate-cli 是 **AI 编程 harness 的规范执行与验收层**：将团队文档（AGENTS.md、开发规范、提交规范等）中的可判定约定转化为检查规则，结合本次任务的验收契约和现有构建、测试工具，输出可复验的结果与门禁结论。

**核心价值**：让 agent 在交付前发现并修复问题，让开发者与 CI 使用同一套验收规则，减少规范遗漏和人工检视返工。

### 1.1 在 harness 中的职责

```text
团队规范 + 任务验收契约
          ↓
生成检查计划 → agent 修改代码 → qualitygate 检查
                                  ↓
                         结构化诊断与执行证据
                                  ↓
                         agent 修复 → 重新检查
                                  ↓
                      必需检查完成、阻塞条件满足
                                  ↓
                       外层 harness 判定能否交付
```

qualitygate 负责检查计划、规则执行、验证命令运行、结果聚合和门禁判定。外层 harness 负责模型调用、任务拆分、上下文与进度管理、修复调度、重试预算和最终交付。

### 1.2 能力边界

- 仓库规范合规与任务完成分别判定；命名、注释、标记合规不能证明业务功能正确。报告必须说明覆盖了哪些验收项。
- 初期由团队维护“规范 → 规则”的映射，`init` 生成配置建议；不承诺自动、完整地理解任意自然语言规范。
- 复用现有编译器、测试框架和静态检查工具。自研规则优先覆盖团队反复遇到、现有工具未覆盖的约定。
- 统一配置和结果协议，逐步扩展已验证的生态能力；不承诺所有语言仅靠 YAML 和语法 query 即可支持。
- AI 来源标记用于检查声明完整性；真实执行来源的审计需要外部运行记录，见 §6.4。

## 2. 设计原则

本仓库自身的职责分离、DRY 与契约兼容要求见 [Clean contract 补充](clean-contracts.md)。

| 原则 | 说明 |
|---|---|
| **增量视角** | 区分检查范围与阻塞依据，明确新增诊断、变更行和受影响范围的语义，见 §3.5 |
| **规则声明式** | YAML 配置规则参数、适用范围和策略；复杂语义由适配器或生态工具实现 |
| **分级输出** | error（必须修）/ warning（建议修）/ info（提示），附修复建议 |
| **完整性优先** | “没有违规”与“必需检查已完成”分别判定；检查缺失不能被解释为通过 |
| **可进流水线** | exit code：0=门禁通过，1=存在阻塞违规，2=无法完成门禁判定，详见 §6.3 |
| **显式适用性** | 引擎不强加团队规范；明确不适用才允许 skipped，必需检查缺少能力或证据必须阻塞 |
| **证据绑定** | 结果绑定代码快照、规则与配置版本、实际执行记录；代码或策略变化后重新验证 |
| **生态解耦** | 文件语法分析与项目语义分析分别适配；能力不足时明确报告 |
| **策略可追溯** | 规则关联规范来源，CI 使用受信策略；配置变化不能静默降低验收要求 |

## 3. 功能需求

### 3.0 存量仓库接入（Issue 33）

| 编号 | 要求 | 验收证据 |
|---|---|---|
| INIT-33 | 首次运行错误遵循 JSON/table/Markdown 格式；未初始化时给出下一步。init 提供 HEAD/工作区元数据预检，大文件、不支持条目、截断及预检失败明确可见；候选创建不代表检查通过 | `tests/init.rs`；[验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md) |
| INIT-35 | 缺少本地配置或所选策略快照缺少配置时，保留原有完整错误报告字段；仅在能确定安全后续操作时输出 `next_steps`，不增加重复的 `error` 对象。命令以可直接执行的参数数组输出，人类格式标注 shell；显式策略引用缺失时不建议初始化本地文件。Windows 普通扩展路径在展示时还原为常用形式，特殊路径保留原形式 | `tests/init.rs`、`paths::tests`；[验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md) |
| SNAP-33 | 单文件采集容量默认 2 MiB，可显式调整至 1–8 MiB；Git/worktree 保留完整字节与摘要，总量、并发、超时和输出限制继续生效；diff/MR/path 不隐式排除历史文件；重检保留预算，策略变化与违规仍然阻塞 | `tests/large_repository.rs`、`snapshot::git::tests`、`snapshot::tests`；[快照语义](../../docs/zh/01-user-guide/02-snapshots-and-check-workflow.md) |
| SNAP-33-REVIEW | 测试 overlay 沿用单文件预算；受保护套件的可选 `snapshot_max_file_mib` 默认 2、范围 1–8，预算变更需要匹配外部信任；人读引导转义控制字符，JSON 保留原路径 | `tests/test_effectiveness.rs`、`tests/policy_validation.rs`、`report_evidence::render::tests`；[验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md) |

### 3.1 变更规范检查（diff 级，核心）

| 检查项 | 检测逻辑 | 说明 |
|---|---|---|
| AI 来源声明完整性 | 团队指定范围内的新增测试是否带约定标记（绑定见 §6.4） | 不根据代码风格猜测 AI 来源 |
| 配套依赖存在性 | 已要求使用或实际使用标记，但配套依赖缺失 → error | 如 Java 生态的 aitool；缺失不能使强制规则跳过 |
| 测试命名规范 | 新增测试是否匹配团队与框架约定，如 Java 的 `should_[ExpectedBehavior]_when_[Condition]` | Python、Go 等保留框架所需前缀，不套用同一命名模式 |
| 参数化测试建议 | 新增多个结构相似的独立测试时提示评估参数化 | 启发式规则，阈值可配；完成误报评估前不作为阻塞项 |
| 注释语言 | 新增注释是否符合团队语言约定（中文/英文/双语） | 明确术语、代码片段等豁免；不确定时提供建议 |
| 换行符保持 | 修改文件行尾与原文一致（LF/CRLF），新文件默认 LF | |
| 提交信息格式 | 匹配 `[ID]type: description` 风格（ID/type 集合可配置） | |
| 新依赖声明检查 | 由生态工具解析导入归属、模块边界与依赖清单，确认未声明后报 error | 不能仅按 import 文本猜测；不支持解析时报告能力缺失 |
| IMPORT-BOUNDARY-01 源码导入边界 | 对选定范围内与新增行相交的语法导入，先匹配禁止表，再匹配允许表。未命中按 `undeclared` 模式处理 | 导入所在语言缺少边界时记录 incomplete，必需规则退出 2 并报告语言。保留分类证据、覆盖语言和未声明计数。匹配粒度为解析节点 |
| 模块依赖边界 | 变更违反团队约定的模块访问或依赖方向 → error | 优先接入现有架构检查工具 |

Issue 9 扩展四个默认不启用的可配置内置规则：`commit-message-convention` 校验新增提交主题，`test-naming-strict` 校验新增 Java 测试方法名，`test-annotation-dependency` 仅对带指定注解的新增 Java 测试方法要求指定 Maven 依赖的声明及解析事实，`no-hardcoded-secrets` 检查新增 Java 文件中的字面凭据赋值。四者默认级别为 error；缺失或失效的必需事实、语法解析失败及预算超限均报告未完成。大仓库分析使用有界并行、固定截止时间和有序结果。需求到测试证据见 [Issue 9 验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md)。

Issue 10 扩展三个默认不启用、默认级别为 error 的新增文件规则：`no-printf-log` 和 `no-unsafe-string` 检查 C/C++ 源码中的调用文本模式，`no-test-sleep` v2 在可配置测试路径中按语法检查 Python、Java、Go、JS/TS、Rust、C、C++、Shell 休眠调用，含 Node.js 计时器的静态导入和字面量 CommonJS 别名。语言范围固定。其他格式、显式 `pattern` 和冻结的 v1 使用逐行文本信号。解析失败阻断判定。选中文件缺失、非 UTF-8、配置失效或预算超限报告未完成。需求到测试证据见 [Issue 10 验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md)。

Issue 11 扩展六个默认不启用的内置规则：`no-bare-except`、`no-os-path` 和默认 warning 的 `no-print` 检查新增 Python 文件，`no-emoji` 检查新增 UTF-8 文件的配置 Unicode 范围，`commit-message-format` 校验新增提交主题，`python-test-naming` 校验新增 pytest 可发现测试方法名。默认语言范围固定，路径或正则可按仓库政策调整。前三项 v2 按新增文件中的语法节点检查，识别 Python 别名和同名遮蔽，显式 `pattern` 或冻结 v1 继续按行匹配。`no-emoji` 不检查提交信息，也不涵盖全部 emoji 序列；PEP 8、PEP 428 和 Conventional Commits 并不强制这些更严格的项目约定。选中文件不可读取、语法错误、配置无效或预算超限仍报告未完成。需求到测试证据见 [Issue 11 验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md)。

Issue 12 扩展十八个默认不启用的 Shell 内置规则（Issue 100 起选择 `lang-shell` 包并按原 ID 启用），涵盖凭据、调试输出、SQL 插值、赋值和比较空格、重定向、信号处理、shebang、临时路径及连续注释代码。其中十三项针对新增行使用可配置文本正则，赋值空格、比较空格和不可捕获信号三项采用有界语法检查。`shell-missing-shebang` 检查新增脚本或变更后的首行，`shell-commented-dead-code` 检查含新增行的连续三行代码式注释。语言范围固定为 `shell`，识别 `.sh`、`.bash` 及带可识别 Shell shebang 的无扩展名文件；无法从无扩展名且无 shebang 的文件推断 Shell 类型。文本规则是需人工评估的信号，不宣称证实秘密泄漏、SQL 注入、密码算法用途或 Shell 运行结果。超出 30 秒、10000 条诊断、1000000 行范围以及选中输入失效均报告未完成。需求到测试证据见 [Issue 12 验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md)。

Issue 13 通过有界 stdout 报告和 Cargo JSON Lines 解析支持真实 Clippy 诊断数量棘轮：两个不可变快照分别运行相同工具，按 `(tool, rule)` 计数；缺失完成记录、编译错误、失效路径或版本不一致报告未完成。另增三个默认不启用的 Rust 单行文本审查规则（Issue 100 起选择 `lang-rust` 包并按原 ID 启用），分别提示未显式声明 ABI 的 extern 块、动态库非字面量路径、同一行宏定义中的 unsafe 块。文本信号不能证明攻击者输入或语义安全。需求到测试证据见 [Issue 13 验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md) 和 [Issue 100 语言包验收证据](../../docs/zh/04-contributor-guide/03-requirements-to-test-evidence.md#rust-和-shell-语言规则包)。

Issue 14 通过 ESLint JSON 文件结果适配和两个快照中的真实工具执行支持诊断数量棘轮，保留版本、命令、原始报告及源位置证据。空文件清单、致命解析错误、计数矛盾、路径无法映射或不认可的退出码报告未完成。另增十二个默认不启用的 TypeScript/JavaScript 变更审查规则，其中六条 v2 规则按语法检查，其余六条逐行匹配文本。四条全局调用检查按文件内可见的值解析静态成员、简单别名、解构和重新赋值。改写已知全局函数时保留先前保存的别名，局部声明只遮蔽对应名称。需显式选择 `lang-typescript` 规则包；它们不证明注入路径、随机数安全用途、消息目标安全或个人信息分类。需求到测试证据见 [Issue 14 验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md)。

Issue 15 通过 golangci-lint v2 JSON 报告适配和两个不可变快照中的真实工具执行支持 Go 诊断数量棘轮。必须禁用生产者的数量截断、逐行去重和 stdout 统计摘要；分析错误、警告、编译类型错误、缺失位置或不认可的退出码报告未完成。另增十二个默认不启用的 Go 变更审查规则，需显式选择 `lang-go` 包。点导入和相对导入路径按语法检查，其余十项按行匹配文本。这些规则不证明输入污染、凭据有效性、函数可见性、CGO 释放配对或实际日志敏感性。需求到测试证据见 [Issue 15 验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md)。

Issue 16 通过 Ruff JSON 报告适配和两个不可变快照中的真实 Ruff 执行支持 Python 规则数量棘轮。配置错误、解析失败、无效位置或不认可的退出码均报告未完成；Ruff JSON 没有已检查文件清单，空数组须结合明确目标路径审查。另增十三个默认不启用的 Python 变更审查规则，需显式选择 `lang-python` 包；调用、参数与变量名模式不证明污点来源、凭据有效性、安全 Loader、生产环境用途或日志敏感性。需求到测试证据见 [Issue 16 验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md)。

Issue 18 扩展七个默认不启用的 C/C++ 新增行审查规则，需显式选择 `lang-c` 包；文本匹配仅标记变长数组声明、断言副作用、无条件循环或浮点循环计数、`sizeof` 副作用、旧式临时文件名 API、终止或分配 API、易混淆的小写 `l` 后缀。不能据此判断越界、空指针、控制流完整性、权限、路径污染或符合 CERT 标准。外部 C/C++ 分析器可用已有 SARIF `ratchet` 模式在不可变基线和当前快照中分别执行；源位置、失败退出码、缺失及格式错误报告按现有契约报告未完成。需求到测试证据见 [Issue 18 验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md)。

Issue 19 增加九条默认不启用的 C++ 新增行审查规则和 Clang 静态分析器 SARIF 棘轮参考配置，须显式选择 `lang-cpp` 包及规则。正则仅标记可直接观察的调用、异常语句、锁方法和返回表达式，不证明指针大小、对象生命周期、竞态、随机数安全用途或异常传播；其余提案需要语义分析。棘轮基线始终由不可变 Git 快照重新执行产生，不建立可编辑的债务文件；数量和变化已在报告元数据中显示。需求到测试证据见 [Issue 19 验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md)。

Issue 20 增加十二条默认不启用的 Java 变更审查规则，固定 `languages: [java]`，聚焦线程、资源、编码、随机数、弱算法、异常及直接 SQL/命令调用的可见模式。它们不能证实污点、控制流、类型或运行时安全。Checkstyle、PMD、SpotBugs XML 棘轮参考配置使用已有不可变快照和 `(tool, rule)` 计数；无效输出、缺少编译输入或不认可的退出码报告未完成。未纳入内置规则的语义提案和类别棘轮边界见 [Java 规则评估](../../docs/en/02-reference/02-rules.md)，需求到测试证据见 [Issue 20 验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md)。

NATIVE-SYNTAX-01：内部 C/C++ 新增十条规则须使用有界语法节点而非源码行正则，排除注释、字符串、成员调用及无关命名空间的同名 API；支持跨行语法、带括号的全局及 std 限定 API 调用、已有头文件的新增行。圆括号或花括号构造智能指针时只检查首个实参的直接 new，按当前声明符及共享类型判断变更。原生语法位置仅在路径、语法、内容及变更行集合完全相同时复用，每条规则独立核算完整遍历及本规则的 token 与宏预算。固定语言范围，只允许路径筛选，不允许正则覆盖。语法错误、输入/节点/时间预算耗尽必须报告未完成。宏展开、条件编译、类型及符号解析不在能力范围内，保留复核级 warning。验收映射见双语需求到测试证据章节。

规则优先级由试点仓库的历史违规、影响和检测可靠性决定。AI 标记、注释语言、相似测试建议不作为所有仓库默认启用的强制规范。

YAML-EXPANSION-01：策略、任务、项目规则、验证套件、打包规则及外部策略信任 YAML 输入
在构造 Value 或类型化集合前执行共享预检：原文最多 1 MiB，展开后最多 100,000 个访问值
（包含映射键、标签名）、4 MiB UTF-8 字符串和根下 64 层。别名重复访问必须累计，保留普通
别名、字面文本、重复键拒绝和格式错误语义；错误不得降级为通过或修改原始输入。
项目规则既有 50,000 节点限制保留。配置/任务超限为未完成，规则静态验证保留 YAML 问题且
不能生成或加载该规则；外部信任超限不访问或修改策略状态。证据见 `check_planning::yaml_budget::tests`、
`tests/doctor/yaml.rs`、`tests/rule_authoring.rs::expanded_rule_yaml_is_rejected_before_generation_and_preserves_inputs`
与 `tests/policy_promotion.rs::external_yaml_trust_expansion_is_rejected_before_policy_store_access`。

YAML-SCALAR-WORK-01：上述 YAML 入口在数值类型解析前额外限制展开后的标量文本为 16 MiB，
包含数值写法、映射键及解析后的标签文本；重复别名按引用子树成本累计，不反复解析数值。
预检使用有界集合栈和已完成锚点成本，不构造 Value 树；保持 UTF-8/BOM、标签、普通别名与
锚点重绑定的既有语义，拒绝递归别名、无效编码和多文档输入。错误保留行列、原始输入及既有
未完成/规则无效语义。证据见 `check_planning::yaml_scalar_work::tests` 和 YAML-EXPANSION-01 的
配置、任务、规则生成及外部信任回归；工作量预算不等同于实际耗时保证。

### 3.2 构建 / 静态质量聚合

| 检查项 | 检测逻辑 | 说明 |
|---|---|---|
| 构建命令规范 | 检查配置中的命令是否带必需参数（如 Maven `-s settings.xml`）；执行时记录实际参数和结果 | 脚本中出现命令不能作为已运行的证据 |
| 编译 / 测试 / 构建 | 运行仓库已有命令，采集退出码、耗时、日志与报告 | 配置工作目录、超时、前置步骤；区分测试失败与工具故障 |
| 静态检查增量过滤 | 接入 checkstyle / spotbugs / pmd / CodeCheck 等结果，按规则配置的新诊断或变更范围过滤 | 不能用“改动文件全部告警”冒充新增问题，详见 §3.5 |
| 覆盖率增量 | 接入行 / 分支覆盖率工具，按配置阈值判定变更代码覆盖情况 | 缺少匹配快照的报告不能算通过；100% 覆盖不能证明行为正确 |
| 接口兼容性 | 接入已有兼容性工具，对比基准版本与当前版本 | 是否必需由仓库策略或任务契约声明 |

外部报告必须提供可校验的代码快照、生成命令和工具版本关联。无法验证来源、报告格式错误或必需报告缺失时，该检查不能标记为通过。

REPORT-COUNT-01：同一检查的测试报告与覆盖率报告累计匹配计数时，溢出必须报告未完成，
不能在 release 中回绕后通过或在 debug 中触发 panic；保留先前违规和原始报告工件，阻塞依赖检查。
证据见 `report_evidence::report_gate::tests::matched_entity_totals_reject_overflow_across_test_and_coverage_reports`、
`tests/execution/report_counts.rs` 及[工具报告契约](../../docs/zh/02-reference/03-projects-and-tool-reports.md)。

COVERAGE-THRESHOLD-01：覆盖率阈值按配置值的规范化十进制表示与精确计数比较，不能因展示百分比
舍入而误放行；小数阈值相等时通过，可选分支与空测量集合语义保持一致。
证据见 `report_evidence::coverage::tests` 与 `tests/coverage.rs::coverage_thresholds_use_exact_counts_before_rounding_percentages`。

JUNIT-EVIDENCE-01：普通与配对 JUnit 共用套件计数和结果结构校验。每层可选 `tests/failures/errors/skipped` 必须与后代用例一致。冲突结果、重复 error/skipped、游离结果或非法父节点使检查未完成，保留原报告并阻塞依赖。
同一用例可包含多个 failure，只计为一个失败用例。一致的失败明细属于违规。普通计数报告无需文件、类名、用例名或失败类型，配对证据继续要求独立身份。
回归必须覆盖嵌套计数、深层套件、退出码 2/1/0、原始字节与摘要及修复后依赖恢复。

JUNIT-EVIDENCE-02：逐份报告核验指定身份与重试约束。未执行的用例不计入执行数。识别合并重试，拒绝冲突或孤立的尝试记录。配对比较只接受可比的单次执行。
详见[任务证据与交付判据](agent-acceptance-evolution.md#8-任务证据与交付判据)与[执行证据](../../docs/zh/04-contributor-guide/03-requirements-to-test-evidence.md)。

XML-DEPTH-01：六种归一化 XML 工具报告（含配对 JUnit）在递归树解析前用迭代 token 检查
限制元素深度为 32，根元素计入；超限返回未完成并保留报告，不能导致栈溢出或进程中止。注释、
CDATA、处理指令与转义属性不计为嵌套元素。回归覆盖精确边界、128/2,000/50,000 层、
普通/配对解析及依赖阻塞；macOS 的 128 层栈溢出样本必须保留为明确拒绝的回归输入。

XML-ADAPTER-01：Maven 快照清单、effective model、依赖使用模型及 japicmp 比较/API 清单
必须与归一化报告共用适配器层的有界 XML 树解析器，限制 32 层元素与 100,000 节点（含文档根节点）。
调用方原有字节预算与格式专属 DOCTYPE 处理不变。超限必须报告未完成，保留已采集的原始产物，
不能产生有效项目/兼容性结论；依赖检查保持阻断，合法输入恢复后可通过。回归覆盖五个独立入口、
深层与宽层输入、精确节点边界、CLI 原始字节/摘要保留和修复恢复。

XML-DISCOVERY-01：`init` 的 Maven 清单发现在递归解析前限制 32 层元素及 100,000 节点
（分别含根元素和文档根节点），保留 2 MiB 获取预算与完整 XML/根元素校验。超限或格式错误
使该项目成为 `invalid_or_unsupported` 并产生 `manifest_metadata` 缺口，不能中止进程或
为该清单生成命令建议；其他项目继续被发现。发现仍为建议性操作，不执行项目命令；创建或查看
候选成功可返回 0，但不是门禁通过。修复后重新发现可恢复建议，不重写已有策略；`--with-checks`
同样不能覆盖已有策略。回归覆盖精确深度/节点边界、字面标记、格式与命名空间、输入摘要、
候选创建、已有策略保留、多项目隔离及修复恢复；配置层不能反向依赖适配器。

XML-ATTRIBUTES-01：XML 树解析前的迭代预检最多接受每个元素 1,024 个属性、整个文档
100,000 个属性，命名空间声明计入；元素计数在每个开始标签重置，文档计数不能被子节点或
兄弟节点重置。超限在底层解析器逐项比较重复名称之前返回错误；注释、CDATA、处理指令和
属性值中的字面属性文本不计入。限制覆盖普通/配对报告、五个 Maven/兼容性入口和建议性 Maven
发现；原有字节、深度、节点、DTD 和 XML 格式规则保持生效。报告解析超限保留原始字节/摘要，
返回未完成并阻塞依赖；发现超限保留独立元数据缺口和已有策略，修复后恢复。回归覆盖精确属性
边界、命名空间声明、跨元素累计、格式路由及 CLI 证据和恢复；不能把时间预算后的阻塞当作成功。

XML-NAMESPACE-01：命名空间继承展开和名称查找必须在树解析前累计检查 10,000,000 工作单位。
按祖先声明数（含遮蔽）`P`、本元素声明数 `D`、作用域上界 `S=P+D`、元素名称和带前缀属性名称
数量 `L`，计入 `S*L`，有新声明时再计入 `P*S`；关闭元素不能返还已消耗预算。计数必须检查
溢出、作用域栈最多 32 层，失败不能部分消耗状态；共享纯决策位于 domain，XML 解析保留原有
owner。回归覆盖精确工作预算、空作用域、兄弟元素累计、继承及查找放大、常规重复声明、各 XML
入口、保留报告/策略与依赖阻塞。该保守计数不是实际耗时预测。

LCOV-SUMMARY-01：LCOV 的 `LF`、`LH`、`BRF` 或 `BRH` 与明细矛盾时，诊断必须包含对应 `SF`
源文件、声明值和观测值；仍报告未完成并保留原始产物，不能忽略计数或用阈值掩盖矛盾。
证据见 `report_evidence::tool_reports::tests::lcov_sections_merge_by_identity_and_validate_source_summaries` 与
`tests/coverage_llvm_live.rs::rust_lcov_reports_require_measured_branches_and_consistent_source_summaries`。

RATCHET-EVIDENCE-01：基线失败不能丢失当前分析已生成且可采集的原始文件与 stdout 报告。
`ratchet` 与 `new_diagnostics` 仍保持未完成并阻塞依赖，不使用空基线计算比较结果；当前采集也失败时
须保留双方错误及此前已归档的报告，继续逐份有界读取。证据见
`tests/ratchet.rs::ratchet_retains_current_file_and_stdout_reports_when_baseline_fails` 及同文件的基线失败回归。

OUTPUT-INPUT-01：规范化的报告与项目输出路径不能覆盖已选输入；当前与基线冲突必须在准备修改文件前
拒绝，并在静态预检可见。stdout 报告路径仅作证据标签；前序命令生成的报告仍需清理重产。
生产命令仅在工具探测和报告准备后输入完整性验证通过时启动。证据见 `tests/execution/preparation.rs`。

OUTPUT-PATH-01：报告路径（含 stdout 标签）与项目输出按仓库相对路径规范化后去重，基线执行的
文件输出清单独立去重，防止同一报告通过路径别名被重复计数。当前与基线可以使用相同路径；单个
合法别名保留原声明。重复声明在探测及生产命令启动前拒绝。证据见 `config::tests` 的输出路径单元测试
与 `tests/execution/output_aliases.rs`。

COMMAND-SCOPE-01：命令检查可显式声明 `when_changed`，以语言与仓库相对路径的交集、或额外
`inputs` 的匹配结果判断交付适用性。至少一个条件非空；未知/重复语言及非法 glob 拒绝加载。
未声明条件时保持原有执行行为，顶层语言清单不隐式关闭检查。匹配使用完整捕获变更集中的旧/新路径
和语言，包含删除、重命名和语言改变；`.h` 头文件保守匹配 C 与 C++；反馈路径过滤不缩小调度。
策略、受保护验证资产、工具输入、
已识别 manifest/锁文件/构建配置变化时保守执行全部计划命令，repository 范围不做变更跳过。
适用检查及选中规则的命令依赖必须递归执行；人工验收与任务 verification 不支持该选择器。
不适用命令保留明确原因、`metadata.change_selection` 及 skipped 结果，不启动其工具或环境探测；
doctor 使用相同选择，在 `not_executed` 保留原因；全部检查跳过仍不构成完整通过。
策略无效、超时、执行失败、报告缺失和快照不匹配不能转为成功跳过。保持完整不可变命令输入、
原始 argv 和现有输入保护，不缓存跨快照命令结果。证据见 `tests/command_applicability.rs`
（含 `c_headers_activate_both_c_and_cpp_consumers`）、`check_planning::trigger_selection::tests`
和[配置说明](../../docs/zh/01-user-guide/03-rule-configuration.md)。

SYNTAX-REUSE-01：单次检查在结构规则间共享有界语法事实，缓存绑定该次不可变输入，避免重复解析
相同文件及其基线。结构事实、完整 Python 调用、变更调用、原生语法位置与完整审查语法树共用保留预算。语法树按路径、内容摘要与语言绑定。变更调用另绑定完整变更行集合，不得代替新增文件的完整调用清单。只在遍历预算一致时复用完整结果。逐条复核范围、时间和诊断预算。Python 仅在索引中完全没有绑定时跳过父作用域查找，函数内无初值的注解仍占用名称。稀疏 Python 与 TypeScript 调用检查只展开所需名称的赋值来源，保留同一语句中的后续写入。TypeScript 先解析调用目标，只有定时器需追踪首个实参。原生语法按候选组复用位置，保留完整遍历计数。语法树被逐出后，精确匹配的原生位置记录仍可复用。并行批次共享输出预算，按快照顺序合并。解析失败或特例恢复的语法树不得作为其他规则的可用事实。
跨文件移动仍在所选语言的完整变更集上匹配，不能因反馈路径过滤而误报新增实体。
内置规则缺少显式语言过滤参数时，使用其已声明支持语言作为默认值。
筛选候选节点时保持嵌套变更和原工作量上限。同一行的目标与左括号按当前变更行判断，跨行时核对实际 token。证据见 `source_analysis::syntax::cache::tests`、`candidates_preserve_nested_changed_tokens_and_the_full_work_budget`、
`builtin_rules::structure_rules::tests::declared_builtin_languages_avoid_unrelated_syntax_without_overriding_policy`、
`builtin_rules::structure_rules::tests::shared_syntax_facts_preserve_cross_file_moves_and_rule_diagnostics`
与既有结构规则集成回归。

SHARED-EXECUTION-01：基线派生由 snapshot 层在阻塞工作线程中完成，直接选择已捕获 base 文件并
保留父级验证范围绑定。报告与兼容性执行的物化、输入校验共享各自不可变快照；共享快照的输入校验器
复用已绑定的内容摘要，直接接收文件映射时仍在阻塞工作线程中计算摘要。两种路径都要检查创建时的
实际字节、权限及文件状态，后续篡改失败不能因恢复内容而清除。兼容性比较直接接收捕获归档，
不复制无关源码树。独立工作区、摘要绑定与输入替换检测保持有效。证据见
`snapshot::tests::derived_baseline_preserves_binding_and_isolates_shared_execution_inputs`、
`tests/ratchet.rs` 和 `tests/compatibility.rs`。

INPUT-PROTECTION-01：Windows 输入校验器在整个生命周期持有允许共享读取、拒绝数据写入和删除/
重命名访问的句柄，阻止原地改写恢复字节及修改时间后复用证据。已有不兼容写入句柄使创建失败，
禁止无保护回退。句柄获取与初始校验共享 30 秒预算和 100,000 文件上限，创建失败或释放校验器时关闭
句柄，正常读取和后续清理仍可执行。实际字节、文件身份及属性校验保持有效，属性变更恢复后仍永久失效。
预检对失效输入不启动工具探测。原生 selfcheck 对阻止或检测到的变更均给出未完成，保留底层错误。
证据见 `snapshot::input_guard::tests`、`snapshot::tests`、`check_preflight::doctor_context::tests`、
`tests/selfcheck.rs` 与 `.github/workflows/windows-snapshot.yml`。

EXECUTABLE-FILE-01：可执行身份在打开前验证路径解析到普通文件及大小预算，打开后继续复核句柄，
保留摘要、字节数与读取预算。普通文件符号链接继续可用；已存在的 FIFO、套接字和目录不得进入
阻塞打开。宿主选中 FIFO 时返回未完成，保留失败原因，不启动 Agent 或产生交付。
此预检不提供恶意文件替换竞态防护。证据见 `runner::identity::tests` 与
`tests/agent_host.rs::fifo_evaluator_is_rejected_before_opening_or_launching_the_agent`。

CONFIG-FILE-01：配置文件与发现阶段输入在打开前检查普通文件，打开后复核句柄。配置读取保持
1 MiB 限制，读取期间增长也不能绕过字节预算；发现保持既有单文件与累计字节预算。配置或根目录/
嵌套目录 `.gitignore` 是 FIFO 时明确返回未完成，不替换已有输入、不发布初始化候选，也不错误
建议初始化。证据见 `config::tests::configuration_file_size_budget_is_inclusive_and_precedes_parsing`、
`tests/init.rs::fifo_configuration_is_rejected_without_initialization_or_replacement` 与
`fifo_ignore_file_blocks_discovery_before_candidate_publication`。

RULE-ASSET-01：内置规则资产跨包共享含边界值的 256 文件、1 MiB 预算；按实际读取字节累计，
每次读入不超过剩余预算加一个探测字节，元数据低报和读取增长不能绕过预算。打开前及句柄上检查
普通文件类型与大小，保留 Bazel 规则资产符号链接支持。超限在解析前保持未完成，修复后可重检恢复。
证据见 `rule_catalog::catalog_assets::tests` 与 `tests/selfcheck.rs::underestimated_asset_lengths_are_incomplete_before_parsing_and_recover_after_repair`（Linux procfs 反例）；边界见[资源限制](../../docs/zh/02-reference/05-exit-codes-and-resource-limits.md)。

Issue 99 要求每条打包内置规则携带开发规范，支持按类别渐进加载，按有效检查计划向 agent 投递，并使用相同规则 ID 生成交付检查证据。

### 3.3 流程门禁

| 功能 | 说明 |
|---|---|
| 提交前验证清单 | 按配置依赖关系执行验证命令并聚合结果；前置步骤失败时明确列出后续未执行项 |
| 分阶段检查 | `quick` 提供修改后的快速反馈，`full` 执行交付所需检查；快速检查报告只证明自身覆盖范围 |
| 任务验收契约 | 声明本次任务的验收项、验证方式和必需检查，与仓库策略合并，不能降低仓库要求 |
| agent 修复反馈 | 输出稳定诊断标识、证据位置和复验命令，供外层 harness 驱动修复与重跑 |
| MR 预检报告 | 对 MR 输出规范检查报告，作为检视前置/检视意见素材 |
| CI 门禁 | 验证报告对象与待验收代码一致，必需检查完整，且受信策略未被绕过 |

### 3.4 任务验收契约与修复闭环

任务契约与仓库规则分开维护，至少包含任务标识、验收项标识、可观察的预期行为、验证方式和关联检查。以下为配置草案示例：

```yaml
schema_version: 1
task_id: order-idempotency
acceptance:
  - id: duplicate-request
    description: 同一业务请求重复提交时只创建一笔订单
    verification:
      kind: command
      check_id: order-idempotency-test
      argv: ["./mvnw", "-s", "settings.xml", "-Dtest=OrderIdempotencyTest", "test"]
      cwd: .
      timeout_seconds: 300
    required: true
    severity: error
```

运行过程必须满足：

1. 合并受信仓库策略和任务契约，生成检查计划，列出适用范围、必需项、执行顺序及验收条件。验收条件包括预期退出码和必要的报告要求；测试检查应确认目标测试实际执行，不能把“零测试执行”当作测试通过。
2. 对确定的代码快照执行检查，采集结构化诊断和执行证据。代码在执行期间变化时，受影响结果失效。
3. 外层 harness 根据诊断修复代码，再运行相应检查；交付前对最终快照完成全部必需检查。修复建议不能默认要求关闭强制规则或降低严重级别。
4. 必需项完成且无阻塞违规后，输出通过结论；结果只证明契约中已验证的内容。未提供任务契约时，报告标明仅覆盖仓库策略，不能据此宣称任务完成。
5. 人工验收项必须关联外部可信验收记录；没有记录时保持未完成。M1 支持命令式验收，人工记录接入在后续阶段实现。

任务契约的建立和变更也需要由外层流程确认；agent 自行删除验收项不能使原有交付要求消失。重试次数、费用预算、连续无进展后的处理由外层 harness 管理。
总耗时预算在初始检查或代理启动前耗尽时，外层 harness 必须记录 `time_budget` 和已采集的日志，不得把没有 JSON 输出的超时误记为普通执行错误；代理已启动后的超时仍保留该次尝试的证据。

### 3.5 增量检查语义

**检查范围可以大于 diff；报告过滤与门禁阻塞依据必须分别声明。** 每条检查记录所用模式、基准快照和过滤统计。

| 模式 | 定义 | 使用边界 |
|---|---|---|
| `new_diagnostics` | 对比基准与当前诊断，按规则和稳定指纹匹配，报告新出现的问题 | 用于支持基准对比的静态工具；位置移动不应自动算新增 |
| `changed_lines` | 将诊断位置映射到变更行，仅保留匹配问题 | 适用于局部规则；报告注明无法覆盖变更行外的影响 |
| `affected_scope` | 分析变更影响的符号、模块或测试范围，检查范围可包含未修改文件 | 由生态工具提供影响信息；是否阻塞依据规则与基准策略 |
| `project` | 保留分析器报告的未改动调用方和历史行诊断。显式路径过滤按任一位置匹配，无位置诊断保留 | 仅诊断，先核验全部位置。禁止基线、测试与覆盖率。选择范围仍受输入、命令和构建目标约束。见 HAR-26 |
| `full` | 完整执行指定检查并使用其验收结果 | 适用于构建、必需测试等；不承诺排除历史失败 |
| `project` | 使用配置的工具分析范围中的诊断，交付过滤不要求诊断位置发生变更 | 仅适用于无基线的诊断报告；位置仍须绑定快照源码，路径反馈仍按路径筛选 |

- 修改文件内的历史告警不能仅因该文件进入 diff 而被认定为新增问题。方法重命名、移动与删除需要基准映射，不能只用行号或 `is_added` 判定。
- 基准缺失、不可解析或不可比较时，必须报告限制；必需的增量检查保持未完成，或使用受信策略事先允许的完整检查回退并明确披露，不能直接视为通过。
- `--diff <base>..<head>` 比较两个提交快照；MR 模式使用目标分支与源分支的 merge-base 作为基准，并记录实际提交标识。
- `--staged` 读取暂存区内容；`--worktree` 读取当前工作区及范围内的未跟踪文件。不得用工作区源码解析结果冒充暂存区结果。
- 选择 `--path` 或 `quick` 后被省略的交付检查需列为未执行；局部通过不能替代 `full` 门禁。

## 4. 通用化架构：三层解耦

```
┌─────────────────────────────────────────────────┐
│  L0 核心引擎（语言无关）                          │
│  快照 / 检查计划 / 执行调度 / 报告 / CI 门禁      │
├─────────────────────────────────────────────────┤
│  L1 事实与工具适配器                             │
│  源码语法 / Git 与文件事实 / 项目语义 / 工具结果  │
│  tree-sitter / 构建与依赖工具 / 测试与静态工具    │
├─────────────────────────────────────────────────┤
│  L2 规则与验收层（配置 + 生态包）                 │
│  结构规则 / 语义规则 / 仓库策略 / 任务契约        │
│  core（通用）/ lang-java / lang-python / ...     │
└─────────────────────────────────────────────────┘
```

核心引擎通过统一协议消费事实与检查结果，语言细节封装在适配器中。语法结构、Git 元数据、原始文件属性和项目语义分别提供，不强行塞入单一源码结构视图。

YAML 声明规则选择、参数和策略；复杂判定允许使用生态工具与适配器代码。新增生态优先复用协议，确需扩展时进行版本化演进，不承诺引擎永远零改动。

## 5. 多语言支持

PYTHON-METADATA-01：安装元数据采集在打开前验证普通文件类型和 2 MiB 上限，并复核打开的
句柄；保留有界读取和累计预算。已有 FIFO、socket、目录和超限元数据不能使采集无期限停在
打开阶段或产生完整事实。错误保留命令与安装报告证据并阻断依赖检查，普通元数据修复后恢复。
证据见 `gate_execution::python_install::tests` 和 `tests/execution/python_metadata.rs`；
真实 pip 验收仍由 `tests/python.rs` 单独提供。

### 5.1 统一结构视图（Canonical Structure View）

结构视图统一可共享的概念，同时保留语言、框架、模块和能力信息。相似语法概念不意味着语义和检测成本相同：

| 概念 | Java | Python | TypeScript | Go | Shell |
|---|---|---|---|---|---|
| 测试方法 | `@Test void x()` | `def test_x()` | `it()/test()` | `TestXxx` | — |
| 注解/标记 | `@AIGenerated` | `@pytest.mark...` | 注释或框架约定 | 注释 | 注释 |
| 依赖声明 | pom.xml | pyproject/requirements | package.json | go.mod | — |
| 导入/加载语法 | `import` | `import` | `import` | `import` | `source`，不等同于包依赖 |
| 注释 | `//` `/* */` | `#` | `//` `/* */` | `//` `/* */` | `#` |

语法适配器输出示例；`change` 由基准与当前结构比较补充，依赖是否已声明由项目语义适配器另行提供：

```json
{
  "language": "java",
  "framework": "junit5",
  "module": "orders",
  "capabilities": ["test_methods", "annotations", "comments"],
  "tests": [
    {
      "symbol": "OrderTest#should_create_when_valid",
      "name": "should_create_when_valid",
      "range": {"start_line": 42, "end_line": 49},
      "annotations": ["AIGenerated"],
      "change": "added"
    }
  ],
  "imports": [],
  "comments": []
}
```

### 5.2 适配器职责与接口草案

```rust
trait LangAdapter {
    fn detect(&self, file: &SnapshotFile) -> Option<LanguageMatch>;
    fn capabilities(&self) -> Vec<Capability>;
    fn parse(&self, file: &SnapshotFile) -> Result<FileStructure, AdapterError>;
}

trait ProjectAdapter {
    fn detect(&self, snapshot: &Snapshot) -> Vec<ProjectContext>;
    fn analyze(&self, project: &ProjectContext, snapshot: &Snapshot)
        -> Result<ProjectFacts, AdapterError>;
}
```

接口展示职责划分，具体类型在实现阶段确定。`SnapshotFile` 必须包含指定快照的内容，不能只传路径后隐式读取当前工作区。

- **语法适配器**：优先用 tree-sitter 和语言 query 提取测试、注解、注释等结构，报告解析错误与不支持的语法。
- **项目语义适配器**：结合构建配置、模块关系和生态工具解析依赖归属、符号关系与框架语义。不能仅从单文件 import 推导 `used_undeclared`。
- **工具结果适配器**：将已有构建、测试、覆盖率和静态检查结果转为统一诊断与证据，声明报告格式及版本支持范围。

tree-sitter 提供语法树能力，不自动提供类型解析、包坐标映射或跨模块依赖分析。缺少必需能力时使用 §6.3 的未完成语义。

### 5.3 多语言仓库

混合语言仓库（如 Java + Shell + Python）先按文件语言路由语法检查，再按项目 / 模块路由语义检查与验证命令。跨模块影响不能仅按变更文件语言隔离。

对未知语言或缺少适配器的项目，报告检测结果与能力缺口；已配置的必需检查不能因此自动跳过。第二种语言通过真实仓库验证后，再扩展支持矩阵。

## 6. 规则系统设计

### 6.1 规则分层

| 层 | 定义 | 例子 | 复用性 |
|---|---|---|---|
| **L0 通用规则** | 与语言完全无关 | 提交信息格式、换行符保持、diff 规模告警 | 所有仓库直接用 |
| **L1 结构规则** | 消费适配器提供的源码结构 | 测试命名、标记完整性、注释语言 | 在支持相应能力的语言中复用 |
| **L2 生态规则** | 依赖项目或生态事实与工具结果 | 依赖声明、模块边界、Java aitool 配套、pytest marker 配置 | 按生态打包，允许适配器代码 |

生态包文件布局：

```
skills/qualitygate-cli/references/rules/
  core/          commit-message.yaml, diff-size.yaml, line-ending.yaml
  shared/        test-naming.yaml, comment-language.yaml, ai-code-traceability.yaml,
                 parameterized-tests.yaml, security-sensitive-api.yaml, todo-marker.yaml, import-boundary.yaml, dependency-graph.yaml
  lang-java/     junit-naming.yaml, module-boundary.yaml, used-undeclared.yaml
  lang-python/   pytest-naming.yaml
```

### 6.2 规则配置与 DSL 演进

M1 使用有限的内置规则与命令检查配置；通过第二种语言验证公共概念后再开放自定义 DSL。以下为目标配置草案，不代表已经稳定的接口。示例中团队明确要求所有新增测试携带来源声明；若只要求 AI 参与的改动，需要额外的可信范围信息，见 §6.4。

```yaml
# lang-java/ai-code-traceability.yaml
id: ai-code-traceability
version: 1
source:
  document: AGENTS.md
  section: 测试代码来源声明
  content_hash: "sha256:<关联规范章节摘要>"
language: [java]
required: true
severity: error
applies_to:
  paths: ["**/src/test/**/*.java"]
  provenance_scope: all_added_tests
requires_capabilities: [test_methods, annotations, dependency_resolution]
binding:
  marker:
    type: annotation
    name: AIGenerated
    fields: [author, date, description]
when:
  entity: test_method
  change: added
then:
  require_marker: true
  require_dependency:
    group: com.huawei.dfv.s3.common
    artifact: aitool
fix: "按实际来源补齐约定字段，并声明配套依赖，然后重新检查"
```

`requires_capabilities` 描述运行检查所需的能力；`then` 描述被检查对象必须满足的条件。被要求存在的依赖属于验收条件，不能作为缺失后自动跳过规则的先决条件。必需规则的绑定方式由受信策略确定，执行时不得自动降级为更宽松的替代绑定。

**RULE-LANGUAGE-78** 要求 V1–V4 项目规则及 V3/V4 的每个语法命名来源都用适配器登记表校验显式语言。每种语言都须支持声明的 `test_methods`、`annotations`、`comments` 和 `imports` 中的全部要求。未知语言报告 `no syntax adapter` 和支持名称。无效声明在规则验证、生成和项目规则目录查看中退出 1。检查加载策略遇到无效声明时退出 2。必需规则绕过加载校验进入求值时，必须在选择实体前阻塞，门禁退出 2。验收见[需求到测试证据](../../docs/zh/04-contributor-guide/03-requirements-to-test-evidence.md)。

### 6.3 适用性、执行状态与门禁语义

每个检查分别记录以下维度，避免把规则违规、工具故障和不适用混为一谈：

| 维度 | 值 | 语义 |
|---|---|---|
| `applicability` | `applicable` / `not_applicable` / `unknown` | 依据受信策略和当前检查对象判定；无法识别不等于不适用 |
| `execution.status` | `completed` / `not_run` / `blocked` / `timed_out` / `tool_error` | 是否运行并取得有效结果；测试断言失败通常仍是 completed |
| `verdict` | `pass` / `fail` / `skipped` / `null` | 已完成检查给出 pass/fail；明确不适用给出 skipped；无法完成判定为 null |

明确不适用时，组合为 `not_applicable + not_run + skipped`，必须给出原因及判断依据。能力缺失、解析失败、前置命令失败、超时、报告缺失和未知适用性都不能用 skipped 隐藏。已正确解析且没有匹配实体时，可报告 `completed + pass`，同时记录匹配数量为零。

`required` 控制检查完整性要求，`severity` 控制违规是否阻塞：必需检查未完成会阻塞，即使其违规级别是 warning；已完成检查的 warning / info 不阻塞，error 阻塞。非必需检查无法执行时仍完整披露，但不阻塞其他已满足的门禁条件。

| 门禁字段 / 结论 | 语义 |
|---|---|
| `complete` | 所选验收范围内的必需检查已完成或有明确的不适用依据，且证据与策略有效；不表示没有违规 |
| `decision: pass` | 门禁完整，且没有 error 违规及其他阻塞条件 |
| `decision: fail` | 门禁完整，但存在阻塞违规 |
| `decision: incomplete` | 必需项未完成或其适用性未知、门禁所需证据失效、策略 / 配置无效，无法完成门禁判定 |

空检查计划或没有任何检查取得可判定结果时（例如全部不适用，或全部可选检查均无法执行），返回 `incomplete` 并说明未覆盖有效检查；不得展示为已验证通过。没有配置来源声明规范的仓库，其相关规则可以 skipped，但仓库整体结论仍由实际检查覆盖情况决定。

退出码固定为：`0=pass`，`1=fail`，`2=incomplete`。同时存在阻塞违规和导致门禁未完成的条件时，返回 2，保留全部违规。输出格式和严重级别显示过滤不得改变门禁计算；无需额外传 `--exit-on-error` 才能阻塞 CI。

### 6.4 AI 来源声明与执行溯源

该能力按团队需求启用，规则标识保留 `ai-code-traceability`。需区分“存在来源声明”和“有执行证据支持该来源”，不能将二者混称为已证明 AI 生成。

| 方案 | 可验证内容 | 限制 |
|---|---|---|
| 代码内注解 | 标记与字段是否满足约定，配套依赖是否存在 | 不能仅凭注解证明真实来源 |
| 注释标记 | 目标代码范围内是否存在约定声明 | 需明确关联范围，不能用无关注释代替 |
| git trailer | 提交是否包含约定声明 | 属于提交级信息；未提交变更不能借用旧提交的 trailer |
| git author / blame / 分支 | 提交者与代码变更线索 | 作为辅助信息，不能可靠区分人写与 AI 生成 |
| 外部 agent 运行记录 | 可信记录中的 run ID、输入 / 输出快照与改动范围是否匹配 | 依赖外层 harness 提供可校验的记录，后续阶段接入 |
| 无标记规范 | 明确说明团队未要求该检查 | 相关规则 skipped |

团队必须明确标记适用范围：所有新增测试，或由外部可信运行记录确定的 AI 参与变更。后一种范围不能靠“是否已有标记”反推，否则漏标代码永远不会被检查；范围证据缺失时，必需检查未完成。

标记形式由团队策略绑定。`init` 可以建议注解、注释或 trailer 方案，运行检查时不能因缺少注解包而静默替换绑定，更不能自动关闭必需检查。

### 6.5 配置自动发现（init）

```
qualitygate init 扫描仓库:
  ├─ 语言/生态识别（pom.xml / package.json / pyproject.toml / go.mod / *.sh）
  ├─ 输出可用生态包、检查能力及缺口
  ├─ 结合仓库现状建议标记绑定和现有验证命令
  └─ 生成 qualitygate.yaml 草案（团队维护并纳入策略管理）
```

```yaml
# qualitygate.yaml（试点配置草案）
schema_version: 1
languages: [java]
rulesets:
  - core
  - lang-java
rules:
  ai-code-traceability:
    enabled: true
    required: true
    severity: error
  test-naming:
    enabled: true
    required: true
    severity: warning
checks:
  - id: repository-verify
    kind: command
    argv: ["./mvnw", "-s", "settings.xml", "verify"]
    cwd: .
    timeout_seconds: 600
    required: true
    severity: error
profiles:
  quick:
    include: [ai-code-traceability, test-naming]
  full:
    include: [ai-code-traceability, test-naming, repository-verify]
# 项目规则可通过 custom_rules 指向 qualitygate/rules/ 或其他项目内目录。
```

生态探测结果不能自行决定团队必须采用某种规范。已有配置不应在重复 `init` 时被静默覆盖。

### 6.6 规范映射与策略变更

- 每条规则记录稳定 ID、规则版本、规范来源文档 / 章节及内容摘要。团队维护可执行条件与正反例；自然语言中的模糊要求先澄清，再决定是否进入强制门禁。
- 关联规范章节变化后标记规则待复核，记录规则是否同步更新；必需规则未完成同步复核时，门禁保持未完成。不能仅修改摘要就声称完成复核，需在受信策略版本中保留复核记录。
- CI 从受保护基准或外部配置取得受信策略，记录实际来源与摘要。新增、删除、禁用规则，降低严重级别，修改适用范围、绑定、必需检查或任务契约，都作为策略差异单独呈现。
- 当前变更不能仅通过修改 `qualitygate.yaml`、验收契约或测试脚本就取消既有要求；策略和验证资产的变更按团队既有评审流程确认。工具负责发现差异并校验受信来源，审批由外层流程执行。
- `rules enable` 等命令修改本地候选配置；其变化须进入上述策略流程。初次接入仓库先建立受信配置，再启用强制门禁。
- 规则或契约摘要改变后，旧报告不能用于新策略。报告摘要用于版本关联，不能替代 CI 对报告来源与实际执行的验证。

## 7. 命令面设计

```bash
qualitygate init                                  # 探测能力，生成配置草案
qualitygate check --diff <base>..<head>             # 比较提交快照
qualitygate check --worktree --base <base>         # 检查工作区相对基准的变更
qualitygate check --path <file>                    # 工作区指定文件的局部检查
qualitygate check --staged                         # 检查暂存区相对 HEAD 的变更
qualitygate check --mr <url>                       # MR 模式，后续阶段接入
qualitygate check --worktree --profile quick       # agent 修改后的快速反馈
qualitygate check --worktree --profile full --task qualitygate-task.yaml
qualitygate verify-feedback --feedback saved.json --report report.json --format json
qualitygate rules list                            # 列出规则、来源、能力与启用状态
qualitygate rules enable <rule-id>                 # 修改本地候选配置
qualitygate config --show                         # 展示生效配置与来源
# 通用: --format json|table|markdown  --severity error
# CI: --policy-ref <trusted-ref>，由 CI 提供并校验受信策略引用
```

`--diff`、`--worktree`、`--staged`、`--mr` 是互斥快照选择器；未指定对象时默认工作区。`--path` 是可组合的文件或目录反馈过滤器，单独使用时选择工作区；过滤不能删除策略、基线或构建依赖。`--base` 用于工作区，未指定基准时默认为 HEAD，无有效基准时明确报错。默认 profile 为 `full`；`quick` 报告标识自身范围，并列出尚未完成的交付检查。

Issue #2：18,000 个文件、总内容超过 32 MiB、变更小于 10 KiB 的仓库必须支持上述本地选择器，不能因为把整个树放进一次 `cat-file` 输出而触发 16 MiB 限制。获取内容前验证对象大小，每批最多 4 MiB 内容和 1,024 个对象；工作区每批最多 64 个文件。基础树和目标树共享 1–16 个内容读取任务（默认 4），结果顺序及摘要不依赖调度。每树默认 256 MiB、上限可配置至 1 GiB，文件数量上限 100,000，单文件仍为 2 MiB；每次获取默认 120 秒并有显式超时。测试必须验证串行/并行结果一致、预算超限及不完整执行；18,000 文件的本地快照获取回归阈值为 60 秒，CLI quick 单次为 120 秒。性能测试是受控夹具证据，不代替用户硬件上的测量。

`full` 计划必须包含受信仓库策略和 §3.4 任务契约的全部必需项，配置遗漏时按无效配置处理。`quick` 或 `--path` 的退出码只描述当前检查范围；CI 交付门禁必须校验完整范围、`full` profile 及预期任务契约，不能只看退出码 0。

`--severity` 仅过滤诊断展示，JSON 始终保留完整计划、门禁结论和过滤数量。`--policy-ref` 的可信性由 CI 验证，不能因为本地传入一个引用就宣称受信。

## 8. 输出格式

### 8.1 报告协议

报告区分运行、检查和诊断，避免将“一条规则”与“多个问题”混计。JSON 包含协议版本；字段语义变更需版本化。以下为只有一个检查的简化示例，摘要占位符不表示真实运行证据：

```json
{
  "schema_version": 1,
  "run_id": "qg-example-001",
  "scope": "repository",
  "profile": "full",
  "snapshot": {
    "mode": "worktree",
    "base": "<base-commit>",
    "head": "<head-commit>",
    "content_digest": "sha256:<checked-content>"
  },
  "policy": {
    "ref": "<policy-source>",
    "config_digest": "sha256:<effective-config>",
    "rules_digest": "sha256:<rules-and-versions>",
    "task_contract_digest": null
  },
  "plan": {
    "required_checks": ["ai-code-traceability"],
    "pending_delivery_checks": []
  },
  "gate": {
    "complete": true,
    "decision": "fail",
    "blockers": ["diag-001"]
  },
  "checks": [
    {
      "id": "ai-code-traceability",
      "rule_version": 1,
      "required": true,
      "severity": "error",
      "applicability": "applicable",
      "execution": {"status": "completed"},
      "verdict": "fail",
      "matched_entities": 1,
      "diagnostics": [
        {
          "id": "diag-001",
          "fingerprint": "<rule-symbol-violation-fingerprint>",
          "file": "src/test/java/OrderTest.java",
          "range": {"start_line": 42, "end_line": 49},
          "message": "新增测试缺少团队要求的来源声明",
          "evidence": {"symbol": "OrderTest#should_create_when_valid", "annotations": []},
          "fix": "按实际来源补齐约定字段，并声明配套依赖后复验",
          "recheck": {
            "argv": ["qualitygate", "check", "--worktree", "--base", "<base-commit>", "--profile", "full", "--format", "json"]
          }
        }
      ]
    }
  ],
  "summary": {"checks_total": 1, "pass": 0, "fail": 1, "skipped": 0, "incomplete": 0, "diagnostics_total": 1}
}
```

### 8.2 执行证据与复验

- 快照覆盖检查所需的源码、配置、测试和构建输入，标明提交、暂存区或工作区来源。环境记录包含影响结果的工具版本、依赖锁定信息与必要配置；不采集凭据。
- 命令检查记录实际 `argv`、工作目录、开始 / 结束时间、退出码、执行状态以及日志 / 报告路径与摘要。内部规则记录使用的适配器版本、事实来源和匹配数量。
- 诊断标识与稳定指纹支持跨次运行匹配；指纹优先使用规则、符号和违规类型，避免仅因行号变化就成为“新问题”。执行证据仍须绑定每次实际快照。
- `recheck` 保留原检查范围、基准、profile 与任务契约等必要上下文。局部复验可以指导修复，最终交付仍需完整验证。
- 缓存仅在相关输入、规则、工具和环境条件可校验一致时复用；无法证明一致时重新执行。M1 默认重新执行，后续再引入缓存。
- CI 重新执行或校验可信执行服务提供的证据；本地 JSON 的 `pass` 字段或摘要本身不构成可信验收凭证。

报告同时支持 table 和 Markdown（MR 检视用），与 JSON 使用同一门禁计算结果，展示跳过原因、未完成项、过滤统计及修复建议。工具生成报告；向外部 MR 发布由接入方按现有授权流程执行。

## 9. 验收标准

验收采用证伪式原则：**仿真环境跑不通可以证伪，仿真环境跑通不能证明真实环境一定正确。**
内置 `fixtures/minimal`、`typical`、`stress` 与独立 `golden` 构成回归全谱系；
每条规则必须在合规样例上 pass、违规样例上 fail。`qualitygate selfcheck` 执行全量，
`--fixture minimal` 用作快速 CI 门禁，`--rule <rule-id>` 用于定位单条规则。
人为放宽规则（例如允许空提交信息）必须使独立 golden 比对失败。
每次工具改进后，全谱系结果须与 golden 一致；失败必须指出 fixture、断言和输入。
所有检查报告明确列出“已验证形态”“已知边界”“未验证假设”，无问题结论限定为
“在已验证形态下未发现问题”；违规与未完成不得使用该结论。真机结果作为已知边界
和试点收益证据记录，不以“在真实仓库验证通过”代替可重复的 fixture 验收。

### 9.1 功能验收

1. **适用性与错误处理**：受支持仓库可完成 `init` + `check`；未知生态、错误配置和缺失工具不崩溃，输出能力缺口与明确状态。空计划或全部跳过不能报告已验证通过。
2. **门禁完整性**：覆盖违规、必需工具缺失、解析失败、超时、前置失败及报告缺失场景；分别验证判定维度和 0 / 1 / 2 退出码，显示过滤不改变门禁。
3. **闭环有效**：在可控 fixture 仓库中，agent 收到诊断后修复并复验，结果与 golden 一致；必需测试未执行或断言失败时不能满足交付条件，零测试执行不能算测试通过。真实试点中的修复结果另列为已知边界和收益证据。
4. **任务验收覆盖**：规范通过但任务测试失败时，任务门禁仍阻塞；未提供任务契约时不宣称任务完成；快速 / 局部检查明确显示剩余交付项。
5. **增量准确性**：用只改一行但存在历史告警、符号移动 / 重命名、变更影响未修改文件、基准缺失等样例验证各模式；检查范围与阻塞依据可解释。
6. **快照一致性**：暂存区与工作区内容不同、执行期间文件被修改、报告属于旧提交或旧配置时，不得错误复用结果。
7. **规则与策略维护**：来源章节变化可追踪；删除标记及其依赖、禁用强制规则、降低级别、删除任务验收项或更改验证脚本，不能未经策略流程就使原有门禁通过。
8. **来源声明边界**：无来源声明规范的仓库不误报；配置为仅检查 AI 参与变更但范围证据缺失时，必需检查未完成，不从 author 或标记反推来源。
9. **结果可复验**：JSON 可解析、带协议版本和稳定诊断标识；记录实际执行命令与证据，table / Markdown / JSON 的门禁结论一致。
10. **生态扩展**：第二种语言验证文件与项目路由、语法与语义适配边界；自定义规则仅在已声明能力与稳定协议内复用，不要求复杂语义纯 YAML 实现。

以上为目标版本验收项，各阶段按 §10 承诺范围验收；后续能力不得在前期被标记为已支持。

### 9.2 试点收益验收

试点开始前选定真实仓库、历史问题样本和可比较的任务类型，记录既有工具的基线。在接入前后或可比任务组中观察以下指标，避免将已有检查的收益重复归因于 qualitygate：

| 指标 | 口径 | 用途 |
|---|---|---|
| 真实违规拦截 | 在提交 / MR 前发现且人工确认的独立违规数，区分已有工具结果与新增规则 | 判断是否覆盖了真实问题 |
| 误报率 | 人工判定为误报的诊断数 / 已复核诊断数，同时记录未复核数量 | 决定规则能否升级为强制门禁 |
| agent 修复成功率 | 收到有效诊断后在约定预算内完成修复并复验通过的案例数 / 可自动修复的有效案例数 | 判断反馈是否可行动 |
| 人工检视返工 | 可比任务中与已覆盖规则相关的检视意见数、返工轮次及人工耗时 | 判断是否减少验收负担 |
| 检查成本与覆盖 | quick / full 的耗时分布、必需检查完成率、能力缺失与跳过原因 | 防止以漏检换取速度 |

试点启动时由团队确定样本量、观察周期和接受阈值，并纳入验收记录；文档不预设未经测量的收益数字。只有在准确性、修复反馈和检查成本达到试点标准后，再扩大规则与语言范围。

## 10. 里程碑

| 阶段 | 内容 | 完成依据 |
|---|---|---|
| M1：单仓库闭环 | 内置 fixture 全谱系与 selfcheck；代码快照、diff、有限内置规则与配置、命令式任务契约、一个现有验证命令、JSON / 门禁状态、受信策略差异检测与 CI 接入；实现必要的单生态解析能力 | 全谱系与 golden 一致，规则正反例和变异证伪生效；检查 → 修复 → 复验；验证必需检查缺失和策略变化不能静默放行；真机试点基线另列为已知边界 |
| M2：验证工具聚合 | 扩展首个生态（优先 Java）的编译 / 测试 / 静态 / 覆盖率报告适配；落实增量诊断与执行证据；按历史问题增加依赖边界、接口兼容性等高价值检查 | 工具结果绑定正确快照，误报和修复成功率达到试点预定标准 |
| M3：第二种语言验证 | 按试点需求选择 Python / TypeScript / Go 中一种，验证文件与项目适配接口及混合仓库；按需求接入人工验收和外部来源记录 | 在第二个生态复现验收闭环，记录抽象差异和能力缺口后再扩展支持矩阵 |
| M4：稳定扩展接口 | 在前期验证基础上版本化自定义规则 DSL 和适配协议，提供 MR 接入、Markdown 预检报告及规则迁移说明 | 团队可在公开能力范围内添加私有规则，协议与策略升级有兼容性验证 |

M1 优先交付 fixture 全谱系证伪门禁和实际验证命令；真实仓库收益按 §9.2 单独收集并说明边界，不能替代 golden 回归。通用解析框架、语言数量和规则数量不单独作为产品价值的验收依据。

## 11. 设计参考

- [Anthropic：Effective harnesses for long-running agents](https://www.anthropic.com/engineering/effective-harnesses-for-long-running-agents)：任务清单、进度记录与实际测试支持持续工作；本项目聚焦其中的验证反馈与交付门禁。
- [Tree-sitter 官方说明](https://tree-sitter.github.io/tree-sitter/)：提供语法树生成与增量解析能力；项目语义分析需由本项目的生态适配层另行提供。

## 11. 规则契约与测试有效性增量

- 有限 DSL 支持必需文本 `require_pattern`；`min_count` 适用于所有合法实体/变更组合，只计触发实体。空扫描违规与能力/解析不完整必须分离。
- 命令及任务可配置 `test_effectiveness`，要求每个新增或内容修改的独立测试文件至少有一个用例在新代码通过、旧代码出现结构化断言失败。还可用 `required_counterexamples` 指定文件、类名和用例名，同文件其他失败不能替代。见 [HAR-21](agent-acceptance-evolution.md)。
- 基线采用本次比较的已解析 base；组合快照只移植声明的测试/辅助文件，保留删除和模式，拒绝生产路径重叠及受保护策略/构建输入替换。
- 两次执行共用截止时间并保留各自输入、工具、日志和逐用例证据。缺失报告、未知失败类型、编译错误、跳过、超时及快照不一致不能成为有效反例。
- 不自动推断规则、测试命令或豁免；首版不抽取内嵌测试。沿用原有架构、规则驱动、策略审查与 0/1/2 结果语义。
- TEST-INVENTORY-01：在快照内解析跨文件组合注解。可选 `reports.test-inventory.v1` 将新生成的 Jupiter、Node 或 GoogleTest 清单绑定到实测工具版本、源码位置、快照与唯一实例，区分列出、执行、跳过、违规和证据不足。Node 核对无转义字面量标题和本套件失败子项，GoogleTest 核对同一类型化套件的参数类型。版本不符、声明或必需实例缺少、重复或统计矛盾必须未完成。参见[运行器清单](../../docs/zh/02-reference/03-projects-and-tool-reports.md#运行器清单)和 [CLI 回归](../../tests/execution/test_inventory.rs)。

配置和需求到测试映射见 [测试有效性](../../docs/zh/02-reference/03-projects-and-tool-reports.md)、[规则 DSL](../../docs/zh/02-reference/02-rules.md) 与 [测试证据](../../docs/zh/04-contributor-guide/03-requirements-to-test-evidence.md)。

## 12. 跨 Agent 验收能力演进

依据 2026-09-15 的模型能力与 Agent 工程研究，后续演进聚焦跨模型、跨 Agent 的任务验收。Agent 负责生成规则、测试与修复提案。
CLI 保持无需模型调用的验收核心，沿用快照、受信策略、任务契约及 0/1/2 门禁语义。模型版本和公开评测不作为兼容性要求或真实收益证据。
完整需求、研究来源、适用边界、阶段与测试映射见[跨 Agent 验收能力演进需求 SPEC](agent-acceptance-evolution.md)。

| 编号 | 演进方向 | 目标验收 |
|---|---|---|
| EVO-01 | 按任务类型组织验收 | 提供有明确前提的任务模板；缺陷修复可验证旧代码反例，合法重构不默认要求旧版本失败 |
| EVO-02 | 面向 Agent 的修复反馈 | 有界精简反馈保留诊断、证据、复验参数与剩余交付项，和完整报告的门禁一致 |
| FEEDBACK-WORK-01 | 反馈构建成本 | 用借用预览计量诊断，仅为可容纳成员构建 JSON；当前检查的最小成员也无法放入时停止该清单，但保留较小后续成员、后续检查和独立执行缺口；计数、来源指针、截断及门禁结论不变。证据：`repair_feedback::feedback_projection::tests`，尤其 `smaller_later_members_and_checks_survive_an_exhausted_inventory`；性能比较须绑定实际源码，单独记录测量范围 |
| EVO-03 | 跨 Agent 验收闭环 | 至少两种 Agent 使用相同 CLI 契约完成修复与复验，最终完整报告绑定实际组合后的代码快照 |
| EVO-04 | 从失败案例演进规则 | 区分生成、人工确认与独立验证案例，复用候选验证、独立批准、推广和回退机制 |
| EVO-05 | 真实收益与交付成本评估 | 保留既有工具基线、独立收益归因、全部尝试与人工复核，缺失数据和零分母保持未知 |

上述需求分阶段实施，工程交付与真实收益分别验收。优先建立真实试点、任务模板和修复反馈，
再按独立证据扩展规则、生态与结果交换。试点项目、Agent、样本量、周期、预算和数字阈值必须在
观察结果前确定，按 §9.2 和 [试点协议](../../docs/en/01-user-guide/05-real-repository-pilot.md)独立验收；不改变现有 M1–M4 的完成状态。

阶段 A 按用户确认的本地限制，以同一 Codex 的中、低能力模型配置组模拟两种 Agent，
固定其余运行条件；这不替代后续跨产品验证。已提供版本化 Rust 任务模板、受控基线回归与
显式启用的模型连接探测，细化需求及当前证据见[阶段 A 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)。

阶段 B 已实现 `check --feedback`、可复用报告上下文和外层 Rust 修复循环，补充组合分支回归
及 Codex 双模型实际源文件提案与完整复验。实现、质量门禁与试点边界见
[阶段 B 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)；8 个任务 / 7 天的收益验收仍独立执行。

阶段 C 已实现案例来源谱系、受保护 suite v2、只读 `pilot summarize`、失败不丢失的
试点分母和其余 Rust 任务模板，并离线复查阶段 B 的全部成功与失败调用。实现与证据见
[阶段 C 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)；真实独立案例、七天观察和授权推广仍单独验收。

阶段 D 已实现观察前 `pilot seal`：完整治理字段、real 任务真值、Codex 中/低模型与
existing-tools/qualitygate 的平衡 cohort 矩阵必须在无 observation 时封存。后续可补充实际
模型身份和观察；其它计划变化使汇总保持未完成。摘要不认证身份或时间，具体 8 个生产任务、
复核人、金额上限和持久归档仍需团队在真实七天试点启动前填写。设计与证据见
[阶段 D 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)。

阶段 E 已实现 `pilot authorization-subject` 和汇总时的外部 DSSE/Ed25519 owner 授权复验。
签名绑定 repository、试点、plan seal、owner/reviewer、样本矩阵和七天窗口；trust store 与记录
必须位于被测仓库外，并检查 key scope、有效期、最大年龄及撤销。缺失授权保持描述性输出和
`protocol_ready=false`。签名不提供独立可信时间，也不替代七天观察和 reviewer 最终接受；
设计与证据见[阶段 E 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)。

阶段 F 已实现 `pilot acceptance-subject` 和独立 reviewer 最终签名。纯领域逻辑聚合所有
Qualitygate 组与匹配对照的 9 项必需阈值，manifest、report 引用、启动授权或指标变化都会使
旧验收主题失效。只有全部检查为 met 才能签 accepted；认证 rejected 返回阻塞状态。该能力不补造
真实七天数据，也不从非结构化金额上限推导结论；设计与证据见[阶段 F 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)。

阶段 G 为新试点提供 manifest schema v2 结构化预算：封存币种、价格时间、定价来源、
人工时薪和 32 个运行单元共享的总上限；纯领域计算累加全部尝试及人工审查时间，并将第十项
总预算检查加入独立 reviewer 主题。缺费用保持未知，已知超限拒绝接受；旧 v1 封存记录保持
原九项语义。设计与证据见[阶段 G 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)。

阶段 H 为新试点提供 manifest schema v3 独立任务分层：预先固定缺陷修复/重构各 4 个，
按不同输入核对类型配额，并拒绝跨输入复用任务 ID 或契约摘要。汇总输出可复核任务清单；
v1/v2 已封存计划保持原摘要和验收语义，v3 沿用 v2 十项阈值。真实任务独立性仍需外部
来源和人工复核。设计与证据见[阶段 H 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)。

阶段 I 为新试点提供 manifest schema v4 来源工件绑定：每个独立任务预先声明 issue/commit
来源 ID、受限相对文件、长度、摘要和选入时间；封存及后续每次验收输出都复核归档字节。
缺文件、越界、符号链接或字节漂移保持未完成。旧 v1/v2/v3 记录维持原摘要和阈值语义；
摘要不能证明来源内容与时间真实。设计与证据见[阶段 I 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)。

阶段 J 为新试点提供 manifest schema v5 交替顺序契约：封存完整运行单元排列，
按任务类型和请求模型平衡两种流程的先后；观察记录声明实际启动位置，缺失或偏离
阻止最终接受。序号真实性须对照外部启动日志。旧 v1–v4 封存摘要保持不变。
设计与证据见[阶段 J 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)。

阶段 K 为新试点提供 manifest schema v6 初始报告与修复停止审计：每运行单元在封存前
绑定一份完整初始报告，封存连续无进展上限；汇总从完整复验报告重算错误债务真子集、
尝试次数与累计耗时。超预算或连续两次无进展后继续执行为协议偏离；旧 v1–v5
摘要和阈值语义保持不变。真实耗时与 Agent 日志仍须外部复核。设计与证据见
[阶段 K 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)。

阶段 L 为新试点提供 manifest schema v7 逐运行模型采集：观察记录绑定外部归档 JSON 的
路径、摘要、长度、采集时间、请求模型、Agent/harness 身份，以及报告的实际模型或明确
未知原因。缺记录和不匹配保持未完成；明确未知不再仅因此阻断请求配置层面的试点协议。
归档摘要不能认证服务商路由与本地采集时钟，须由 reviewer 对照外部日志。旧 v1–v6
封存与验收语义保持不变。设计与证据见[阶段 L 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)。

阶段 M 为新试点提供 manifest schema v8 逐尝试模型采集，包括失败、超时和
放弃的尝试；缺失保持未完成，已报告的单元内路由漂移阻止最终接受。
旧 v1–v7 语义保持不变，设计与证据见[阶段 M 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)。

阶段 N 为新试点提供 manifest schema v9 逐尝试执行记录，核对开始/结束时间、
耗时、状态、快照、报告及封存的 harness 身份，并审计归档启动时间与声明
顺序。缺失保持未完成，时间逆序为协议偏离；旧 v1–v8 语义保持不变。
设计与证据见[阶段 N 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)。

阶段 O 为新试点提供 manifest schema v10 非财务验收：不要求人工时薪、
计价来源/时间、币种或金额上限，仍封存 8 项任务/7 天、执行资源预算、
任务来源和逐尝试证据。最终主题要求八项非财务阈值已知且达标；
金额缺失保持未知，不阻断该验收。旧 v1–v9 封存与验收语义保持不变。
设计与证据见[阶段 O 记录](../../docs/en/01-user-guide/05-real-repository-pilot.md)。A–O 工程契约已实现，
后续是[真实试点准备度与独立验收](../../docs/en/01-user-guide/05-real-repository-pilot.md)，不能由本地
fixture、同一 Codex 的两模型或摘要复查替代。

## 13. Skill 发布与文档站点

| 编号 | 发布要求 | 验收证据 |
|---|---|---|
| DIST-01 | Skill 与 CLI、Bazel 的版本一致；版本标签触发 GitHub Actions 先验证 Rust 质量门禁、再构建并核查各平台资产、发布可下载归档及 SHA-256；无标签的手动试运行不发布 | `tests/quality/skill_package.rs`、`tests/bazel.rs`、[发布工作流](../../.github/workflows/release.yml)的实际运行记录和 Release 资产 |
| DIST-02 | `main` 的静态 Pages 站点提供当前版本的下载、安装和文档入口；站点内链接及版本在仓库质量门禁中校验，部署结果由 GitHub Pages 实际地址复核 | `tests/quality/site.rs`、[Pages 工作流](../../.github/workflows/pages.yml)的实际运行记录和在线页面 |
| DIST-03 | Skill 描述优先匹配代码实现、缺陷修复和重构任务；Agent 只在最终快照的无路径过滤 `full` 检查完整通过、必需交付检查无待执行项，并已完成仓库要求的其他验证后，才能报告代码任务已通过质量验证。违规或证据缺失需修复并复验，不能改弱策略或伪造验收 | [Skill 入口](../../skills/qualitygate-cli/SKILL.md)、[操作边界](../../skills/qualitygate-cli/references/operations.md)、`tests/quality/skill_package.rs` 的元数据、引用与版本契约，以及 `tests/cli.rs` 的完整范围 / 快速范围门禁断言 |
| DIST-04 | Skill 独立检查所需配置；本地配置缺失时自动执行普通 `init`，保留自定义路径，不自动启用检查或采用策略。初始化失败或配置仍不可用时停止，成功后复查配置及所选快照；已有有效配置不重复初始化，不覆盖损坏配置，不静默 stage/commit 或切换选择器 | `tests/quality/skill_package.rs::skill_initialization_contract_requires_auto_init_stop_and_recheck`；[验收映射](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md) |
| DIST-05 | Skill 明确安装根目录与仓库根目录、配置及资产覆盖路径；按 OS 和架构选择随包运行时，轻量安装可回退到已验证 PATH 运行时；启动示例保留自定义配置与显式资产覆盖，只读查询成功后才进入初始化/预检分支；跨工具调用重新绑定路径 | `tests/quality/skill_startup.rs` 直接执行打包的 Bash/PowerShell 示例，验证真实 CLI、空格路径、PATH 回退、覆盖路径、缺失/损坏配置及非 Linux 平台选择；`tests/quality/skill_package.rs` 保留初始化和发布契约 |

发布工作流成功与正式试点收益验收相互独立；站点只陈述已实现能力，
不能把受控 fixture 或未启动的 8 任务/7 天试点称为真实收益。

## 14. 类型化决策与可选判断

| 编号 | 要求 | 验收证据 |
|---|---|---|
| DEC-01 | 可导出版本化 decision、feedback 和 project-rule Schema；`check`、feedback、rule validation、selfcheck 及策略/试点摘要可选择带判别类型的 envelope，保留原始 payload、证据摘要、warning、gap、pending 与 omission；未完成不得表示为通过 | `tests/decision_envelope.rs`、[协议](../../docs/en/02-reference/04-policy-task-and-signed-evidence.md)、[证据矩阵](../../docs/en/04-contributor-guide/03-requirements-to-test-evidence.md) |
| DEC-02 | 外置 provider 仅用固定命令、版本与输入摘要对 warning 做 shadow/advisory 评估；deterministic、probabilistic、abstained、execution-gap 类型闭合，非法输出或失效校准不改变原门禁并留下原始证据 | `tests/judgment_provider.rs`、`judgment_review::assessment_contracts::tests`、[协议](../../docs/en/02-reference/04-policy-task-and-signed-evidence.md) |
| DEC-03 | warning 试点隔离校准与验证时间，使用独立标签计算校准与风险指标，对高优先级建议抽样审计；缺证据保持未完成，策略变更仍走外部批准流程 | `tests/judgment_provider.rs`、[协议](../../docs/en/02-reference/04-policy-task-and-signed-evidence.md)、[策略演进](../../docs/en/02-reference/04-policy-task-and-signed-evidence.md) |

| SNAP-33-DELIVERY | Selector-derived delivery-line checks without a separate CLI scope option, policy-bound pre-acquisition exclusions, preserved command failures and packaged Skill trimming/bootstrap workflows | `tests/delivery_scope.rs`, `tests/quality.rs`, `report_evidence::report_gate::tests` |
| SNAP-RENAME-01 | 精确字节重命名按路径字典序一一配对，每个已删除路径最多使用一次；相同内容的多余副本仍为新增文件并参与新增行和新文件检查，未配对旧路径仍为删除；保留原文件、二进制、空文件和权限语义不变；大量重复内容不反复扫描已消耗候选，采集截止时间继续生效 | `snapshot::tests::rename_sources_are_consumed_once_in_path_order`；`tests/delivery_scope.rs::surplus_rename_copies_remain_added_and_subject_to_delivery_rules`；`tests/benchmarks.rs::duplicate_content_rename_storm_consumes_each_old_path_once` |

## 15. 能力契约与统一环境预检（issue #39）

| 编号 | 要求 | 验收证据 |
| --- | --- | --- |
| ENV-39-01 | capabilities 无仓库、配置或网络依赖；可执行摘要区分同版本构建；输出协议、版本化能力 ID 和限制，打包 Schema | `tests/doctor.rs::offline_capabilities_and_schemas_ignore_repository_and_invalid_policy`；`tests/quality/skill_package.rs` |
| ENV-39-02 | YAML 结构、运行时要求、严格字段/类型分阶段验证，保留位置；旧序列化不增加空字段；不将拼写错误泛化为旧版本 | `tests/doctor.rs::explicit_requirements_precede_strict_fields_but_do_not_mask_bad_yaml`；`check_planning::runtime_validation::tests` |
| ENV-39-03 | doctor 与 check 对 selected profile、依赖、活动策略、任务和 policy-ref 使用相同计划；required_env 仅检查存在非空且不泄露值 | `tests/doctor.rs`；`tests/policy_promotion.rs` |
| ENV-39-04 | 默认静态；显式工具探针只运行 tools argv，顺序共享 120 秒；失败、超时、输出超限、空版本、输入与工具替换保留未完成 | `tests/doctor/probes.rs`；`check_preflight::doctor_context::tests` |
| ENV-39-05 | 分别检查实际 base/target/policy 元数据；工作区、index、diff 相互隔离；保护输入、总量、2/8 MiB、最大容量与明细截断明确 | `tests/doctor/budgets.rs`；`snapshot::selected_preflight::tests` |
| ENV-39-06 | scope 固定 preflight，0 只代表请求范围通过，2 表示受阻或未完成；保留未执行项、修复 argv，不能替代正式交付门禁 | `tests/doctor.rs`；[协议说明](../../docs/en/02-reference/06-runtime-and-preflight.md) |
| ENV-39-07 | Skill 依次解析运行时、能力/版本、配置、doctor、check；保留初始化约束，提供历史兼容表、大仓库、PowerShell/Git Bash/Linux/WSL 指引 | `tests/quality/skill_package.rs`；[Windows 验证流程](../../.github/workflows/pr-checks.yml) 的实际运行证据 |
| DOCTOR-56 | doctor 默认人类输出/显式 JSON summary 有界；完整报告保存在独立私有临时目录并返回路径/摘要/字节数；保留 0/2 语义，写入失败明确未完成，原 JSON 协议兼容 | `tests/doctor/output.rs`；`check_preflight::doctor_output::tests`；`check_preflight::doctor_summary::tests` |

本变更不安装工具、不修改项目外的 RelayAgent，也不发布新版本。Windows 原生实测、Miri、
ASan 与稳定本地验证分开记录；Linux 测试不能替代 Windows 实际运行。

## 16. 自然语言条款覆盖

OPERATOR-SET-01：v3 的去重与子集比较使用有界标量索引，在既有预算内完成 1,000 组文件对应检查；
不同值较少的重复集合保持线性处理，少量查询直接扫描。V3/V4 按实际投影值核实索引顺序，复用有序区段，在既有预算内核对 4,096 个等宽编号文件及其测试。首次二分查询后最多探测原位置及后续四项，探测和二分查询都计入共享预算，长字符串重复匹配无须预扫左侧。乱序和重复输入仍须保留原成员关系、缺项计数和首次来源。
索引按精确标量值比较，去重保留首次出现顺序及来源。OPERATOR-SET-02 要求 V3/V4 扩展操作具备显式能力标识和严格 Schema。前缀和后缀仅替换一次，原 replace 保持全文语义。差集保留首次顺序和来源，遵守精确类型与量纲。空集合也须核对求值期限。缺项样本上限为 16，只有路径及直接替换结果提供值预览。验收见双语证据索引。
全部操作数完整求值，空左集合不构造无用索引。索引比较、扫描、移动和缓冲区计入共享预算，
耗尽仍为未完成。证据见 `rule_engine::operators_v3::tests` 及 `tests/operators/v3.rs::v3_file_correspondence_scales_without_relaxing_shared_budgets`。

| 编号 | 要求 | 验收证据 |
| --- | --- | --- |
| ARCH-GRAPH-01 | 显式规则使用绑定快照和 uses 边检查每个简单有向环、反向及未声明依赖；超过图预算不输出部分诊断，解析不足保留缺口，可重放定位与指纹 | `tests/dependency_graph.rs`、`builtin_rules::dependency_graph`、`source_analysis::graph_imports` |
| ARCH-MAP-01 | 可选架构清单绑定所选策略快照，未配置时保留预检 v1，配置清单后以 v2 汇总独立字段错误；检查变更路径的唯一归属；缺少必需映射返回 1，歧义或非法模型返回 2 | `tests/architecture_coverage.rs`、`architecture_model::inventory::tests` |
| CONSTRAINT-01 | 有界严格条款清单绑定规范章节、解释、例子、有效检查定义及采用记录；来源保护、策略冻结、快照范围保持一致；未采用、过期、不支持、未运行和超时保留缺口；必需条款违规阻断，可选缺口可见，不能宣称自然语言提取已穷尽或标签提供了宿主强制能力 | `tests/constraint_coverage.rs`；`constraint_coverage::constraint::tests`；[条款覆盖](../../docs/zh/02-reference/07-constraint-coverage.md) |
| OPERATOR-01 | 通过独立 v2 契约提供类型化有限算子，v1 拒绝新字段；所有声明事实完整且绑定后求值；空集合语义、错误类型、深度/节点/集合/字节/运算/时间共享预算明确；失败条件与执行缺口分开，保留已有违规和有界表达式/实体来源观察记录。V2 至 V4 延迟生成诊断路径时仍求值所有分支，保持计数、观测顺序和来源位置。借用字段与字面量须保留原字节计量和路径预览限制 | `tests/operators.rs`；`rule_catalog::operator::tests`；`rule_engine::operators_v2::tests`；[有界算子](../../docs/zh/02-reference/02-rules.md) |
| OPERATOR-02 | 独立 v3 契约提供命名事实来源、词法变量与外层引用、标量投影/去重/集合比较及有界字符串变换；全部来源绑定同一快照，未改动对应文件可显式参与；打包示例的文档源摘要在 Windows 风格检出后仍按精确字节校验；主集合与命名来源共享采集截止时间，复制事实前预留实体/字节额度，语法解析和匹配继承剩余时间；类型、完整性、操作/扫描/物化/时间预算失败不静默降级；v1/v2 保持兼容，无额外语言运行时 | `tests/operators/v3.rs`（通过 `tests/operators.rs`）；`rule_catalog::operator_v3::tests`；`rule_engine::operators_v3::tests`；`rule_engine::custom_rules::selection::tests`；[有界算子](../../docs/zh/02-reference/02-rules.md) |
| OPERATOR-PORTABLE-01 | 预编译 CLI 的 v3 Lambda 校验与执行不依赖 Rust、Node.js 或 Python 运行时；同一 DSL 支持 Python/TypeScript 文件对应约定；Git 快照依赖保留，外部命令仍需其声明工具；无语言工具的 Unix 子进程中，存在未修改对应文件时通过、缺失时违规、来源摘要变化时未完成 | `tests/operators/portable.rs::python_and_typescript_lambdas_need_only_the_cli_and_git`（通过 `tests/operators.rs`，Unix）；[有界算子](../../docs/zh/02-reference/02-rules.md) |
| AGENT-01 | Project adopted behavior obligations for the consuming agent with source/policy/task/snapshot bindings; readiness never implies compliance or host enforcement. Required gaps and conflicts remain incomplete. |
| AGENT-HOST-01 | The Rust host injects current obligations before agent launches and guards delivery with host-owned current full evidence, fixed policy/task identity and content-addressed checked bytes. Unsupported required controls remain incomplete; resume/handoff cannot reuse completion. Canonical repository/output paths keep delivery outside checked inputs on every platform. | `tests/agent_host.rs`; `tests/delivery.rs`, including `equivalent_repository_paths_cannot_bypass_delivery_confinement`; `tests/agent_loop.rs`; pure `domain/agent_host_tests.rs` |

## 17. 测试执行隔离

| 编号 | 要求 | 验收证据 |
| --- | --- | --- |
| TEST-ISOLATION-01 | CLI 集成测试的 Cargo 夹具独立使用物化快照内的构建目录，不继承父测试进程的 `CARGO_TARGET_DIR`，避免并行同名项目产物互串；父构建缓存保持不变，真实缺陷、修复、重构断言不得减弱；生产 CLI 的环境契约不变 | `tests/pilot_baseline.rs::cargo_fixture_builds_ignore_parent_target_directory`；[自检与 fixtures](../../docs/zh/04-contributor-guide/02-selfcheck-and-fixtures.md) |
| CI-NODE-01 | ESLint 验收与 ClawHub 发布使用原生 Node 24 action 运行时，并为工具选择 Node 24；显式关闭 npm 自动缓存，保持临时夹具及全局 CLI 安装的缓存边界 | `.github/workflows/pr-checks.yml` 的 `eslint-project` 实际执行证据；`.github/workflows/release.yml`；`tests/quality/skill_package.rs` 仅验证打包，不替代发布执行 |
| CI-WINDOWS-01 | Windows 原生测试将核心目标与互补集成目标分组执行，保留完整目标与测试清单、所有功能、锁文件、调试断言、溢出检查及每作业 30 分钟预算；不得通过漏测或延长时限消除超时；三组与原生 Shell 预检均须通过，中断保持未完成 | `.github/workflows/pr-checks.yml` 实际三组运行及 PowerShell/Git Bash 证据；逐目标比较各组与 `--all-targets` 的 `cargo test ... -- --list` 清单，含空目标和忽略测试；[开发门禁](../../docs/zh/04-contributor-guide/01-development-and-quality-gates.md) |
| CI-ARTIFACT-01 | 架构、覆盖率、selfcheck 及 Pages 使用 Node 24 action 运行时；检查失败仍上传证据，缺失产物不静默成功；Pages 保留静态站点路径、隐藏文件排除及既有 main 触发与权限边界 | `tests/quality/site.rs::pages_workflow_deploys_only_the_static_site_from_main`、`tests/quality/skill_package.rs`；PR Checks 与三平台 selfcheck 的实际上传记录；Pages 实际部署记录 |
| CI-INVENTORY-01 | 仓库 full 策略与 CI 的集成测试由 Cargo 自动发现全部集成目标；单元目标保持独立，禁止通过测试名过滤漏掉回归；保留原有时限、功能选择及忽略测试的独立执行边界；仓库策略须与 Cargo 实际目标清单一致 | `tests/quality/gates.rs::documentation_repository_integration_gate_covers_cargo_targets`，在旧手工清单上失败、修复后通过；策略与 CI 的 `--list` 清单及实际执行结果；[开发门禁](../../docs/zh/04-contributor-guide/01-development-and-quality-gates.md) |

SARIF-EXPANSION-01：SARIF 所有 run 共享 200,000 次引用步骤和 16 MiB 访问文本预算，
重复逻辑名、原始/解析 URI 及 URI 基础标识在去重前累计；借用逻辑名，保留位置前计量
紧凑 JSON，归一化结果通过有界序列化计数器维持既有 16 MiB 上限，避免先分配完整输出再拒绝。
引用深度 32、每结果主位置 256 及报告输入限制继续有效。超限报告未完成，保留原始报告和
策略/源输入，修复后可以恢复。证据见 `report_evidence::tool_reports::sarif::tests`、
`report_evidence::tool_reports::json_budget::tests` 和
`tests/sarif.rs::excessive_location_expansion_is_incomplete_preserves_inputs_and_recovers`。

REPORT-EXPANSION-01：普通静态检查与 JUnit 报告在追加归一化诊断前计量紧凑 JSON，包含转义；
同一报告所有文件共享 16 MiB 额度，避免文件级路径在大量诊断中无界复制。复用 SARIF 的有界计数器，
不分配用于测量的 JSON 副本，不绕过生产者错误校验。超限保持未完成，保留原始报告字节/摘要与输入，
修复后正常违规和通过均可恢复。证据见 `report_evidence::tool_reports::diagnostic_budget_tests`、
`report_evidence::tool_reports::json_budget::tests::rejected_values_are_not_appended_to_retained_evidence` 和
`tests/diagnostic_expansion.rs::excessive_diagnostics_are_incomplete_preserve_raw_evidence_and_recover`。

REPORT-SOURCE-01：诊断、受影响范围和覆盖率共用捕获路径解析器。完整路径优先；简写路径以目录
边界匹配，必须唯一，保留路径限制与大小写语义。当前/基线分别按需构建借用字符串的反向字节索引，
避免对每条诊断穷举整个快照；不复制快照内容或路径文本，基线重命名和行范围校验继续有效。
证据见 `report_evidence::report_sources::tests`、既有 `report_evidence::report_gate::tests`，以及
`tests/report_sources.rs::diagnostics_and_coverage_share_unique_source_resolution_and_recover_from_ambiguity`。

REPORT-RENAME-01：基线位置先校验原始源文件及行范围，再映射到当前重命名目标。每次报告判定按需
建立借用路径的重命名索引；仅纳入带旧路径的 `renamed` 变更，空索引也复用，避免逐条扫描全部变更。
重复旧路径保持快照顺序首个目标，不递归追踪重命名链；未重命名路径保持原值。
证据见 `report_evidence::report_sources::tests::baseline_rename_*`、
`report_evidence::report_gate::tests::baseline_line_validation_precedes_rename_mapping_to_a_longer_current_source` 和
`tests/report_sources.rs::renamed_baselines_validate_original_lines_preserve_evidence_and_recover`。

## 18. 规则诊断输出预算

| 编号 | 要求 | 验收证据 |
| --- | --- | --- |
| RULE-OUTPUT-01 | 每项检查保留诊断最多 10,000 条及 UTF-8 紧凑 JSON 8 MiB，包含转义和复验参数；项目规则各版本的文件清单、固定断言、依赖和表达式共享预算，追加前计量；复验绑定在阻塞线程中复核；超限保留既有违规并保持未完成，不覆盖早先的执行缺口原因，不伪造省略总数；条款覆盖基于施加输出限制后的最终状态 | `report_evidence::diagnostic_budget::tests`；`tests/custom_rules/output_budget.rs`；[退出码与资源限制](../../docs/zh/02-reference/05-exit-codes-and-resource-limits.md) |

## RELEASE-1.0：规则文档与发布一致性

Cargo、Bazel 模块、Skill 元数据和 Pages 下载入口必须采用同一发布版本。1.0.0 的中英文规则参考统一说明 v1/v2/V3、运行时能力和 lambda 边界，移除重复旧章节并修复目录与链接；仍受支持的规则协议和规范来源保留。验收由 `tests/quality/site.rs`、`tests/quality/skill_package.rs`、`tests/quality/documentation.rs` 及 release workflow 的版本、打包和跨平台二进制检查提供。发布记录需包含 tag 对应提交、资产校验和和 Pages 部署结果。

## 19. 资源、并发与工作量约束

以下约束不改变检查选择、依赖关系或证据结论；超限必须保持未完成，不能截断后宣称通过。
完整测试清单与平台边界见 [CodeSpec 验证记录](../test/README.md) 及
[双语证据索引](../../docs/zh/04-contributor-guide/03-requirements-to-test-evidence.md)。

| 编号 | 要求 | 验收证据 |
| --- | --- | --- |
| GRAPH-WORK-01 | 每次依赖图操作构建标识/邻接索引，迭代计算闭包和拓扑顺序；同一时刻优先策略声明中最早的就绪节点；未知、重复、禁用和有环依赖仍报错；长链不得消耗递归栈或逐节点全图重扫 | `check_planning::dependencies::tests`；`check_planning::trigger_selection::tests`；`tests/command_applicability.rs` |
| SCOPE-INDEX-01 | 多路径操作只建立一次借用旧路径索引，当前键优先，重复旧路径保持快照顺序首项；保留交付/仓库和反馈过滤语义；公开可变快照不得缓存过期索引 | `snapshot::scope_index::tests`；既有 delivery/report/coverage 集成测试 |
| BUILTIN-WORK-01 | 所有内置规则在保留诊断前共享 10,000 条和紧凑 JSON 8 MiB 预算，包含并行批次。按源文件大小分批时保持快照次序与线程上限。共享 30 秒分析截止时间覆盖语法、标记和末次完成检查；耗尽仍未完成，保留已提交诊断和较早错误，不伪造遗漏数量 | `builtin_rules::dispatch::builtin_limits_tests`；`report_evidence::diagnostic_budget::tests`；`rule_engine::markers::tests` |
| FACT-WORK-01 | Schema 1/2/3 事实采集统一限制 50,000 实体、32 MiB 与 30 秒，包括未传入外部预算的选择器；名称/文本/路径及每个保留标记声明副本均计量；Schema 3 命名来源继续共享预算 | `rule_engine::custom_rules::selection::tests::every_rule_version_bounds_repeated_marker_declaration_bytes`、`selectors_without_an_external_budget_still_reject_excess_subjects` |
| HISTORY-WORK-01 | 交付消息一次批量获取，最多 1,000 提交及 UTF-8 消息累计 8 MiB（含保留换行）；声明历史共享 60 秒总截止时间，向 Git/树读取传入剩余时间并最终复核；64 MiB 内容/消息/trailer 计量在解码扩张前执行，禁止静默遗漏必需历史 | `snapshot::messages::tests`；`snapshot::history::tests`；`snapshot::git::tests` |
| ASYNC-WORK-01 | CLI 调度 future 位于堆上，检查执行使用独立 poll 栈帧；有界 HTTP JSON 解码/原始字节摘要、Cargo 测试摘要、最终报告工件序列化和 CLI 渲染在阻塞 worker 运行；报告在渲染/反馈/host 紧凑投影间转移所有权，保持证据摘要、序列化和展示过滤语义；摘要解析失败仍保留原始捕获缓冲区及元数据，保存证据/输入复核/超时/捕获错误优先级不变 | `net::tests::maximum_provider_body_preserves_decoded_values_and_exact_wire_identity`；`report_evidence::render::tests`；`repair_feedback::feedback_rendering::tests`；`report_evidence::test_counts::tests::counting_keeps_captured_buffers_and_metadata_when_parsing_fails`；[有界栈调度回归](../../tests/init/stack.rs) `rust_check_dispatch_preserves_outcomes_on_a_bounded_stack` |

进程取消边界是 Unix 进程组及 Windows Job；Unix 后代可通过新会话/进程组脱离，不承诺任意进程树沙箱。
阻塞 worker 使用协作截止时间并保留并发许可直到退出，已进入的操作系统文件调用不保证可被强制中断。
平台原生 CI、完整稳定检查、覆盖率、Miri 和 ASan 需独立记录；Linux 单元证据不能代替 Windows 结果。

## LANGUAGE-SYNTAX-01：新增语言规则的结构证据

58 条语言规则须使用选定快照的有界语法树、YAML 事件及文件内绑定证据，区分注释、文本、属性、局部遮蔽与实际表达式或命令。Go 变更导入需复核保留调用。包引用及休眠检查筛选语法节点时须保留声明、点导入与遮蔽证据，筛选前后的调用和导入位置应一致。Java 检查显式 GC、线程让步、Thread 实例停止和无参大小写转换。接收者和异常均支持显式泛型类上界。仅同一 finally 内可证明覆盖抛出点及所有分支类型的处理器可排除显式抛出。Issue #121 A1–A5、#122 A1–A17 覆盖 Go 断言与 switch、TypeScript 导出、Shell 展开与 trap、Python tar 解压、C/C++ 文件内上下文、共享布局与 YAML 数值。按需启用后均为 warning，#121 A1、A2、A3、A5 默认为必选，A4 经真实脚本抽查后与 #122 一同默认为非必选。名称列表和判定边界见[规则参考](../../docs/zh/02-reference/02-rules.md)，证据含 `tests/language_review_rules.rs` 及三组正反例。Issue #117 增加可选的 `py-no-global-in-function`，启用后默认以 error 阻断函数作用域内有变更标记的每条 `global` 声明，包括异步函数、嵌套函数和类方法。模块与类体、`nonlocal`、注释和字符串文本不触发。Python 按外层作用域核对默认值构造器，按调用作用域检查内置 eval/exec、tempfile.mktemp 及简单别名。等长的单层元组与列表解包保留赋值前的目标，动态解包不推定来源。仅类型注解按所在作用域处理。修改文件中的 Python 调用检查可在完整解析后跳过无关后续语句，须保留延迟执行所需的后置绑定，局部结果不得跨差异复用。TypeScript 检查未被遮蔽的全局弹窗、eval 及静态成员调用，排除普通对象方法和仅修改后续行提示文字的情况。检查有无 new 的全局 Function 构造和首个参数为已知字符串的 setTimeout、setInterval 调用，追踪简单别名和第一层对象解构。稀疏检查须保留后置绑定，并行批次共享诊断上限且按文件顺序合并。异常处理区分裸异常头、空捕获体和 finally 中的控制转移，保留循环、标签、方法和 Lambda 的局部作用域。触发范围与诊断范围见[规则实现](../../docs/zh/03-architecture/06-rule-engine-implementation.md#language-syntax)。拒绝正则覆盖。冻结的 v1 文本定义保留原语义。解析错误、无效编码、超时或工作预算耗尽必须未完成。不可宣称跨文件语义或动态执行完备性。验收见 `builtin_rules::language_syntax::tests`、`tests/internal_language_rules.rs`、`tests/call_targets.rs`、`tests/issue16_rules.rs` 及双语需求证据索引。

## UT-SCENARIO-01：面向场景的独立单元覆盖率

仅使用 `cargo llvm-cov --lib --bins --all-features --fail-under-lines 97.01` 验证严格高于 97% 的
Rust 单元行覆盖率；不得混入集成 profile 或排除未覆盖生产模块。场景须断言通过、违规、未完成、超时、
策略变化、快照不匹配时的决策、证据和输入完整性；协议替身不替代真实工具验收。
CI 保留独立 UT LCOV 与原有 all-target 90% 门禁，Miri/ASan 和集成门禁继续独立。
可重复证据见[场景单元证据索引](../../docs/zh/04-contributor-guide/03-requirements-to-test-evidence.md)。

慢 UT 的预算组合使用同一解析路径和显式小预算；各格式公开入口保留真实 16 MiB 接受/拒绝边界。
测量须区分编译、并行争用与单用例执行，不得为提速删除场景或降低生产限制。
子进程组 SIGTERM 只造成检查未完成、CLI 退出 2，不能传播到 runner 或调用者；后续正常检查退出 0。
通过结论同时要求完整报告和 CLI 退出 0，外层 143 必须独立调查，不能由报告覆盖。
证据见 `report_evidence::tool_reports::diagnostic_budget_tests`、`runner::tests` 和 `tests/execution.rs`。

## REVIEW-PACK-01：公共评审知识包

三条 opt-in、非必需 warning 规则仅报告新增源码行的禁用测试、显式丢弃 C11 CAS 返回值和临时方案信号；
不得声称证明语义缺陷，补充说明不自动消除标记。五类审查卡及流程卡以现有 Agent 义务承载，
来源绑定、独立采用、角色范围及失效机制必须保持，未采用或失效指令不进入 Prompt。
六条示例默认可选且无采用记录；跨仓库复制后重新绑定来源，不新增语义门禁或自动路由。
验收由 `tests/issue64_rules.rs`、`tests/review_pack.rs`、三套 issue64 fixture/golden、
`tests/selfcheck.rs` 和文档/Skill 打包检查提供；双语证据索引记录边界。

## Java 废弃用法与禁用注解

`JAVA-DEPRECATION-01` 要求从所选编译的 javac 诊断识别 deprecation 和 removal，并能在仅依赖变更时
报告未改动的使用位置。诊断必须与快照来源相符，编译失败或不完整报告须返回未完成。
`JAVA-DEPRECATION-02` 要求依据项目配置的全限定类型检查实际注解应用，放行同短名的其他符号。
PMD 抑制记录在严格注解策略下仍属违规。两项检查独立配置与裁决，验证范围由实际编译输入及符号解析能力决定。
见[需求到测试证据](../../docs/zh/04-contributor-guide/03-requirements-to-test-evidence.md#java-废弃用法与禁用注解)。

`PROJECT-DEPRECATION-01` 要求语言策略保留所选工具的范围和完整性证据。Rust、C/C++、Go、TypeScript/JavaScript、Python 和 Bash 必须有真实工具验收。
Java 验收覆盖 JDK 8、17 和 21，并保留 JDK 8 的普通废弃与新版本 removal 的区别。
