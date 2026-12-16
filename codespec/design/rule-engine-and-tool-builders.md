# 规则引擎与 Agent 自建检查工具的技术评审

评审日期为 2026-11-18，代码基线为 `4d8537e24138c1fc4b2dcbfd3d21682fc0191fad`。行为约定沿用 [TFA-01 至 TFA-08](../requirements/tool-facts-and-assertions.md)。

**被检项目可以在 `tools/` 中用 Rust、Python 或 Node.js 编写检查器。** Agent 负责把检查方法写成可测试的程序，项目策略用 `checks[].argv` 显式调用。工具能直接报告违规，也能把已支持类型的事实交给多条规则独立裁决。当前扩展性最好的是增加同类检查、替换符合相同契约的生产者、调整规则阈值。新增实体类型或测量语义要先核对引擎能否验证其范围与完整性。

C/C++ 动态检查的项目接入实现见 [ASan 工具模板](../../templates/asan/README.md)。工具提供受影响测试的观测结果，引擎按测试计数和执行完整性裁决。

## 当前实际执行什么

本次用开发 CLI 1.3.0、仓库随附规则资产和本地策略运行 `capabilities --format json`、`rules list --format json` 和 `schema tool-facts-v1 --format json`。目录中有 138 条内置规则和 1 条项目规则，启用的规则为 `line-ending`。full profile 另选中 10 项命令，涵盖格式、编译、Clippy、单元与集成测试、selfcheck、仓库质量检查以及三个 Bazel 检查。运行时声明支持 V4 和工具事实 v1，仓库策略当前配置的事实生产者数量为零。[仓库策略](../../qualitygate.yaml) · [运行能力声明](../../src/qualitygate/check_planning/runtime_contracts.rs)

**部署时要核对实际二进制的能力。** 评审机已安装的 Linux x86_64 Skill CLI 同样显示 1.3.0，SHA-256 为 `c8e402349a10acf4eb0610912c921d51890e9dcbb6ecda88f161188888913da0`。它列出 V2、V3，查询 `schema tool-facts-v1` 返回未知子命令（退出 2）。用它执行下文项目自编的 diagnostics 检查器，仍能正确报告第二行违规（退出 1）。这两个构建都能接入普通命令，只有本次核实的仓库开发构建能执行下文 V4 事实链。[运行时兼容约定](../../skills/qualitygate-cli/references/runtime-compatibility.md)

仓库根目录目前没有 `tools/`。同名配置字段 `checks[].tools` 是版本探针列表，每个探针记录实际执行的 argv、可执行文件摘要、版本输出和声明的快照输入摘要。`doctor` 能预检已声明的工具与输入，`selfcheck` 运行内置夹具。`rules generate` 写入候选规则，`agent-run` 可以调用选定的外部 Agent。检查器源码由项目中的 Agent 编写，源码所在目录没有自动发现或自动启用语义。[探针实现](../../src/qualitygate/gate_execution/tool_evidence.rs) · [候选规则生成](../../src/qualitygate/rule_catalog/rule_authoring.rs) · [Agent 入口](../../src/qualitygate/agent_runtime/agent_run.rs) · [selfcheck 范围](../../skills/qualitygate-cli/references/selfcheck.md)

## 可扩展性取决于缺少哪一种证据

| 项目需求 | 最小接入面 | 增加工具或规则时的影响 |
| --- | --- | --- |
| 已有内置规则能表达，只有参数或适用范围变化 | 在策略中选择已注册的实现及其参数 | 目录中的多个规则可以复用同一 Rust 实现。新增内置算法涉及参数定义、执行分派和独立夹具。[参数校验](../../src/qualitygate/rule_catalog/builtin_validation.rs) · [执行分派](../../src/qualitygate/builtin_rules/dispatch.rs) |
| 所需事实已经存在，只缺组合规则 | 在项目规则目录编写有来源绑定的版本化 YAML。V1 用已有选择与检查，V2 用有界表达式，V3 增加命名源码集合和词法变量，V4 可引用工具事实 | 改阈值、计数或同类型集合关系可复用原生产者。Schema、类型检查和求值器共同限制可用字段与算子。新增算子应同时覆盖校验、运行时、能力声明与旧版本回归。[版本化 Schema](../../src/qualitygate/rule_catalog/rule_schema.rs) · [项目规则求值](../../src/qualitygate/rule_engine/custom_rules/mod.rs) |
| 需要项目专属算法，只关心这一项检查的结果 | 用命令调用既有系统工具或项目自编程序。按用途选择 diagnostics、SARIF、JUnit、覆盖率等已有报告格式 | 项目实现检测逻辑，已有 adapter 归一化并产生该 check 的结果。直接按退出码验收也可用，但裸命令的非预期退出会产生违规诊断，无法仅凭一个非零值区分工具故障与业务违规。[报告格式](../../src/qualitygate/check_planning/model.rs) · [命令结果判定](../../src/qualitygate/gate_execution/commands.rs) |
| 多条规则需要对相同观测值施加不同策略 | 在策略 `checks` 中声明 `tool_facts`，配置 ID 与 `tool_id` 相同的版本探针。该命令的 `reports` 和 `projects` 须为空。规则以 `depends_on` 和 `fact_sources` 引用它 | 可自编程序输出 `adapter: tool_facts` 的 JSON。规划时核对生产者、schema、project/target/configuration、单位和测量定义。执行时可用 `context_path` 取得当次身份。一次成功采集供本次运行多个消费者使用。仅在任务中声明的生产者不能满足项目规则的绑定。[生产者校验](../../src/qualitygate/check_planning/tool_facts.rs) · [绑定校验](../../src/qualitygate/rule_catalog/tool_source_validation.rs) · [V4 接口与示例](../../skills/qualitygate-cli/references/operators-v4.md) |
| 需要新的原始格式、实体或关系供规则组合 | 原始格式能在项目工具中无损转换且满足现有库存时，可沿用协议。新实体或事实形状需要版本化的 Rust 契约、独立库存核验、适配器、字段投影及对应测试 | 当前事实 schema 只有 `function_metric`、`clone_pair`。通用 JSON 路径也按显式 Rust 源文件独立枚举有函数体的函数项，排除闭包、直接声明在块内的函数和内联 `mod tests { … }` 中的函数。外置 `src/tests.rs` 的文件名本身不触发该排除。遇到不支持的 impl 形态报不完整。其他语言仍可走普通报告。[事实契约](../../src/qualitygate/tool_evidence/contracts.rs) · [库存实现](../../src/qualitygate/tool_evidence/inventory.rs) · [V4 字段类型](../../src/qualitygate/rule_catalog/operator_v4_types.rs) |

原生 crapper、dryer 复用同一条采集链，开发版原生执行验证限定在钉住的工具、解析器和 Linux x86_64。独立程序 `qualitygate-tool-bridge` 能离线归一化已捕获的报告，输出保留 `complete: false`。需要绑定当前运行的事实时，入口是受计划控制的 producer。项目规则表达式只读取有界数据。[固定版本实测](../test/tool-facts-native-validation.md) · [桥接程序回归](../../tests/tool_bridge.rs)

如果检查器只服务于某个仓库，代码、配置和样例可随该仓库维护。如果检查器要随 Qualitygate 产品发行，就要按本项目的 Rust 能力归属、Cargo/Bazel 入口清单和相应测试接入。`qualitygate-tool-bridge` 是后一种选择的现成实例。[架构归属](../../AGENTS.md) · [双入口设计](tool-facts-and-assertions.md)

## 可靠性从计划延伸到最终裁决

| 执行环节 | 引擎提供的保障 | 对自建工具的意义 |
| --- | --- | --- |
| 选定策略与依赖 | 在选定快照/策略上验证配置，检查重复 ID、缺失依赖、重复边及环，按依赖闭包生成稳定顺序。来源段落有内容摘要，项目规则的采用另有绑定 | 在候选工作树里可验证工具输出是否满足规则的输入要求。纳入既有正式策略时，应按该策略保护检查器、manifest、锁文件及独立预期。版本探针列出输入可以追溯字节，采纳仍取决于策略来源。[依赖图](../../src/qualitygate/check_planning/dependencies.rs) · [策略装载与验证资产](../../src/qualitygate/policy_lifecycle/policy_loading.rs) |
| 实际执行与资源 | 在物化工作区用固定 argv 执行，限制进程输出和超时，取消时清理受控进程组或 Job。清理旧报告，核对输入身份，首次输入校验失败会持续使该物化工作区失效 | 将输出指定到生成目录或 stdout。探针、分析或解析失败应有可辨别的状态。进程控制与快照校验提供执行证据，宿主操作系统的隔离能力仍取决于运行环境。[runner](../../src/qualitygate/runner/mod.rs) · [InputGuard](../../src/qualitygate/snapshot/input_guard.rs) · [产物处理](../../docs/en/02-reference/03-projects-and-tool-reports.md) |
| 传递与复核 | 只有完成且通过的前置节点可供依赖继续。事实通过类型化运行结果传递，完成时复核快照、相关工具身份和保留产物，沿显式依赖传播失效并清除 verdict | 同一次运行中共用的生产者只执行一次。普通命令按计划串行，共享工作区，每个命令还有输入复核开销。工具越多，执行与读取成本会累加。下一次运行会重新采集。[工作流](../../src/qualitygate/gate_execution/workflow.rs) · [最终失效传播](../../src/qualitygate/gate_execution/fact_revalidation.rs) · [产物变更回归](../../src/qualitygate/gate_execution/fact_execution_tests.rs) |
| 裁决 | 对照独立 required 清单。有理由且状态一致的不适用项可跳过。缺必需结果、状态矛盾或全部跳过时 Gate 为 incomplete（2），同时保留已知违规。证据完整时，error 级违规为 fail（1），warning 可随 pass（0）保留 | 消费报告时同时读取 `complete`、`decision`、check 的 execution/verdict 及范围。对 delivery，full 表示选定的完整计划，定位型诊断仍受交付变更范围限制。[Gate 判定与回归](../../src/qualitygate/gate_execution/gate_tests.rs) · [范围反例](../requirements/skill-rule-boundaries.md) |

在一条 V4 规则内，各来源共用记录、字节及运算预算。不同消费者分别计费。上限包括 16 个命名源、50,000 条输入/中间记录和 100,000 步。事实生产者自身也有 50,000 条记录上限。例如完整枚举所有符合长度条件的函数对时，316 个函数产生 49,770 对，317 个产生 50,086 对，单个生产者已经无法完整提交后一库存。字节或时间预算还可能先耗尽。缩小采集范围会改变结论覆盖的范围。这些可计算的边界有助于选工具，端到端延迟仍需按实际项目测量。[记录与完整性校验](../../src/qualitygate/tool_evidence/normalization.rs) · [表达式预算回归](../../src/qualitygate/rule_engine/operators_v4_regression_tests.rs)

## 准确性取决于识别范围和测量定义

| 要判断的问题 | 实现或反例 | 结论的适用范围 |
| --- | --- | --- |
| 是否选中了符合业务含义的实体 | 隔离 Java 仓库只启用 `junit-naming`，方法名同为 `wrong`。直接 JUnit `@Test` 命中 1 个实体，Gate 退出 1。改为由 `@Test` 修饰的组合注解 `@FastCase` 命中 0 个，Gate 退出 0。无关的本地同名 `@Test` 命中 1 个，Gate 退出 1。三次均 complete | 语法提取使用已知注解名，可能漏选框架组合注解或误选同名注解。三例检验提取器的边界。没有执行 JUnit，也没有测量生产误报率。[测试实体提取](../../src/qualitygate/source_analysis/syntax/tests_in_source.rs) |
| 空集、多算或少算如何影响判断 | `all([])` 为真，`any([])` 为假，缺生产者或错快照则中止。对于指标，逐一核对函数位置 × 已声明指标并拒绝重复。对于 clone pair，在节点下限和相似度下限均为零时，可按长度入选的 n 个函数核对 n(n−1)/2 对 | 要求至少一个实体时显式断言 `count >= 1`。启用采集过滤后，位置合法与记录唯一无法独立揭示漏报的合格 pair。通用生产者算出的指标数值同样需要独立预期核对。[记录校验](../../src/qualitygate/tool_evidence/normalization.rs) · [空集与缺失反例](../../src/qualitygate/rule_engine/operators_v4_regression_tests.rs) |
| 阈值边界能否重算 | 数值按单位和测量定义比较，使用有界精确十进制。固定版本 dryer 先筛原始相似度再舍入，小夹具的原值 0.5263157894736842 被输出为 0.526315789474，若按后一个数采集就会漏掉该对 | 比较的精度限于已序列化观测。规划和消费均核对采集窗口能覆盖舍入边界。相同展示阈值不一定允许复用同一份采集结果。[原生反例与原始摘要](../test/tool-facts-native-validation.md#rounded-acquisition-boundary-counterexample) · [范围比较](../../src/qualitygate/tool_evidence/contracts.rs) |
| 增量通过能说明多少 | `ratchet` 重跑基线和当前分析器，诊断按工具与规则分组计数。同一组旧问题消失、新位置出现，总数可持平。跨规则的增减分别判断 | 计数未增长只能支持该分组的计数结论。若业务关心新增的具体位置或记录，应核对相应身份与差异模式。已列条款的 constraint coverage 同样只覆盖已绑定的义务。[比较逻辑](../../src/qualitygate/report_evidence/report_gate.rs) · [基线回归](../../tests/ratchet.rs) · [约束覆盖](../../src/qualitygate/constraint_coverage/coverage_evaluation.rs) |

### 第一轮复查的基线与范围

以下测量固定在 main `30cc464` 与第一次迁移的 13 条变更代码规则。
后续迁移单独记录，便于复核两个阶段的输入与代价。

2026-12-15 用 CLI 1.9.0 重新检查目录。142 条内置规则共用 20 个实现 ID。本轮把 13 条
`source-pattern` 定义升级为 v2 `language-syntax`，保留规则 ID、适用语言、必选性与原严重级。
修改后有 73 条 `source-pattern`、29 条 `language-syntax`、10 条 `native-syntax` 以及
8 条 `file-pattern`。仓库的内置规则清单仍只启用 `line-ending`。

在同一隔离仓库中分别运行基线和修改版 release CLI，保留各自对应的规则资产。每对结果核对
快照内容摘要，以下七类检查均完整执行。按规则与源位置组合计数，人工标注来自回归样例，
只用于检验这些边界。样本未随机抽取，不能据此估计生产准确率。

| 输入及判据 | 基线 | 修改后 |
| --- | --- | --- |
| Java 直接 `@Test` 和同文件 `@Test @interface FastCase {}` 都应选中错误命名的方法 | 直接注解命中，组合注解漏选 | 两者各命中 1 个 |
| Java 本地无关注解 `@interface Test {}` 应排除 | 误选 1 个 | 命中 0 个 |
| Go、Python、TypeScript 的 6 个有效触发位置和 6 个文本干扰位置 | 真阳性 0、假阳性 5、假阴性 6、真阴性 1 | 真阳性 6、假阳性 0、假阴性 0、真阴性 6 |
| 空 `catch`、`finally` 中的条件返回、续行裸 `except`，另有 3 个字符串示例和 1 个 lambda 内的返回 | 漏掉 3 个实际位置，误选 4 个干扰位置 | 正确命中 3 个实际位置，排除 4 个干扰位置 |
| Java GC、线程让步、大小写转换及浏览器弹窗各 1 处，附 4 个字符串示例与 1 个普通对象方法 | 漏掉 4 个带注释或空白的调用，误选 5 个干扰位置 | 正确命中 4 处，排除 5 处 |
| 只改链式比较中的其他操作数或 SQL 调用的后续参数 | 误报 2 处 | 命中 0 处 |
| 对同一已保留测试改名或另加副本 | TypeScript 标题参与方法体摘要，改名可能被判为新增 | 仅改标题保持身份，保留原测试时副本仍算新增 |

十三条升级规则的三组样例合计 13 个触发位置和 15 个干扰位置，同一条裸异常规则的
重复对照单独记录。新增调用样例经 `javac` 和 `tsc --strict --noEmit` 校验，另有
[局部遮蔽和变更范围回归](../../src/qualitygate/builtin_rules/language_call_tests.rs)。
异常处理样例用 `javac` 和
`py_compile` 校验完整文件，回归覆盖[局部跳转、嵌套作用域和处理头变更](../../src/qualitygate/builtin_rules/language_exception_tests.rs)。
其他样例及 Python 增量编辑见 [CLI 语言回归](../../tests/internal_language_rules.rs)
和[实体选择与改名回归](../../tests/custom_rules.rs)。语法不完整的单独样本要求
`blocked` 且没有 verdict，不能计作真阴性。性能使用[相同规则资产的独立对照](../../docs/zh/04-contributor-guide/01-development-and-quality-gates.md)，
避免把改动判断标准所节省的工作计为提速。

### 用五种测试运行器核对声明

在[同一组可运行样例](../../tests/internal_language_rules.rs)中，`test_naming_agrees_with_five_runner_inventories`
将 `test-naming` 的命名模式设为没有样例使用的前缀，借此列出被选中的全部声明。基线与修改版
使用相同的快照和配置，均按预期返回命名违规。独立收集的名单按语言与唯一名称对齐。
JUnit 两个参数化实例对应一个声明。离线回归额外核对文件、完整符号及声明起始行。

| 运行器与取数方式 | 实际声明 | 基线正确选中 | 基线误选 | 修改后正确选中 | 修改后误选 |
| --- | ---: | ---: | ---: | ---: | ---: |
| JUnit Jupiter 5.14.2，Console 的 `MethodSource` | 5 | 3 | 1 | 5 | 0 |
| Go 1.26.8，`go test -list '^Test' .` | 3 | 2 | 1 | 3 | 0 |
| Rust 1.97.1，`rustc --test` 生成的测试程序加 `--list` | 2 | 1 | 0 | 2 | 0 |
| Node.js 22.22.1，`node --test --test-reporter=tap` | 4 | 0 | 1 | 4 | 0 |
| Python 3.14.4，`python3 -m unittest discover -v` | 2 | 2 | 1 | 2 | 0 |
| 合计 | 16 | 8 | 4 | 16 | 0 |

样例覆盖静态别名、组合注解、同名遮蔽、普通 Go 文件、属性间注释和嵌套辅助函数。
另一个变体中的 `Testhelper` 使 Go 在收集前报告命名错误，未纳入有效名单。
另用 Node.js 24.24.0 对三个文件执行 `node --test --test-reporter=tap`，独立收集 13 个名称。
对照同一快照，基线漏掉全部 13 个名称并误选一个局部辅助函数，修改版逐名匹配且没有多选。
这组补充样例覆盖导入中的注释、带引号的名称、字面量下标、解构默认值和长回调，
[绑定回归](../../src/qualitygate/source_analysis/syntax/tests.rs)另用动态键和局部同名声明作反例。
另将包含 `import runner = require("node:test")` 的 TypeScript 文件用 6.0.3 版 `tsc`
编译到 CommonJS，再由 Node.js 24.24.0 执行。基线只选中本地类的同名方法，修改版与
三个运行时名称完全一致，并排除了同名参数与本地类。
这些结果仅适用于所测运行器和样例。动态注册、跨文件绑定和其他框架仍需独立验证。

### 本次 CLI 耗时复测

同一 Linux 主机使用 Rust 1.97.1 和锁定依赖分别构建 release CLI。基线为 `30cc464`，
基线与修改版的可执行文件 SHA-256 前缀分别为 `0638a607f131` 和 `1b67fee73125`。
按[复测说明](../../docs/zh/04-contributor-guide/01-development-and-quality-gates.md)运行
[配对程序](../../examples/guardrail_cli_benchmark.rs)，限定 CPU 4–11，预热 3 对，交替采样 31 对。
下表的箭头从基线指向修改版，单位为毫秒。四个规则场景使用相同定义，逐轮核对诊断内容和输入摘要。

| 场景 | 中位数 | p95 | 修改版较快 |
| --- | ---: | ---: | ---: |
| C++，通过 | 1107.4 → 279.2 | 1188.5 → 304.8 | 31/31 |
| C++，80 条诊断 | 1131.0 → 287.1 | 1196.6 → 322.7 | 31/31 |
| Python 稀疏变更，通过 | 469.6 → 263.8 | 517.4 → 307.0 | 31/31 |
| Python 稀疏变更，6 条诊断 | 451.7 → 266.6 | 497.8 → 312.9 | 31/31 |
| JUnit，完整 JSON | 196.3 → 193.3 | 230.8 → 231.7 | 16/31 |
| JUnit，反馈信封 | 224.5 → 230.6 | 285.8 → 255.9 | 13/31 |

另外用各自配套的 v1 和 v2 资产测量[十三条规则](../../docs/zh/02-reference/02-rules.md)的迁移成本。每次新增四个文件，Java、Python、Go 和
TypeScript 各含 1,000 个简单函数或方法，含导入和待测代码共 4,022 行。核对同一快照、策略配置、
门禁结果和诊断位置，按版本分别校验检查行数或命中结构数。通过场景中位数为 196.9 → 287.2 毫秒，
十三处违规场景为 205.7 → 290.2 毫秒。完整语法解析增加了开销。合成负载无法预测实际项目的
耗时，完整仓库检查还包含编译、测试和外部命令。

为区分复用收益与迁移成本，再对照两个版本共同具有的 16 条 `language-syntax` 定义。
两端都加载基线资产。Go、Python、TypeScript、Shell 各一个新增文件，各含 800 行填充代码，
加上待测部分共 3,219 行。通过场景没有诊断，违规场景每条规则各产生一条指定位置的诊断。
两端的选中范围、快照、策略、检查数组和门禁均一致。按同样方法采样，中位耗时分别为
428.7 → 299.0 毫秒和 436.3 → 296.7 毫秒，两个场景各 31 对中修改版都更快。

### 剩余文本规则对注释的响应

从[最小样例](../../fixtures/minimal)中给现有 73 条 `source-pattern` 规则各取一个
`observed.verdict` 为 `fail` 的原始输入。在临时仓库只提交配置，选择全部规则包并显式启用这 73 条。
把各自的诊断文件写入 `examples/<规则 ID>/<原始相对路径>`。第一次按原文检查，第二次给每行
加上目标语言的行注释前缀，Python 和 Shell 用 `# `，其余样例用 `// `。两次都按相同基线
检查新增文件。只统计每条规则在自己样例路径上的命中，不执行片段。两个 CLI 都加载基线资产。

原文 73 条全部命中。注释处理后，`todo-marker`、`workaround-marker` 和
`ts-no-personal-info-in-comments` 仍命中，`ts-no-commented-code` 未命中。
这四条专门涉及注释或标记，分开统计。其余 69 条中有 65 条仍命中各自样例，
其中 25 条为必选的 `error`，40 条为 `warning`。两版在同一输入上的检查数组逐项相等。

这个试验只测给定样例对注释前缀的响应。凭据出现在注释中仍可能值得提示。
对于 `java-thread-stop`、`ts-no-eval` 这类关注实际调用的规则，下一步可先验证可执行调用、
注释、字符串、局部同名函数和多行调用五种输入。只有覆盖默认匹配意图和旧配置兼容性后才迁移。
例如 `thread.stop();` 与 `// thread.stop();` 目前都会命中相同的 Java 文本规则。

### 第一轮识别的待补方法

| 优先级 | 方法 | 验收边界 |
| --- | --- | --- |
| 1 | `no-test-sleep`、`no-print`、`no-os-path` 和 `no-bare-except` 的语法与作用域 | 分语言验证别名、同名局部函数、成员访问与字符串反例。保留新增文件范围和文本配置兼容性，显式区分语法模式能支持的语言和路径。 |
| 2 | Java 异常的捕获目标和 Python 默认值构造器的名称解析 | 用类型或静态分析证据区分 `finally` 内已捕获的抛出和实际向外传播的异常。用作用域反例区分内置 `list` 等构造器和同名绑定。 |
| 3 | 跨文件组合注解、动态注册和 GoogleTest 参数化实例的身份 | 接入构建系统或运行器的收集清单，绑定版本、快照、声明位置与实例 ID。缺少收集证据时单独报告未完成。 |

第一项已有可复现的边界。在新增的 `tests/test_orders.py` 中，模块文档字符串内单列
`print("docs")` 和 `sleep(1)`，从 `time` 导入 `sleep` 并取别名 `delay`，在函数内调用
`delay(0.01)`，并写入 `if True: print("recovered")`。启用两个默认的 `file-pattern`
定义时，基线和修改版都只命中文档的两行。仓库可配置的正则仍按约定匹配文本。
另一个新增文件的模块文档内写有 `except:` 和 `os.path.join(...)`，真实代码使用续行异常头
和 `from os import path as fs` 后的 `fs.join(...)`。文件规则仍只命中文档。针对变更代码的
`py-bare-except` v2 选中了实际异常头。两种规则的范围和默认严重级不同，升级应保留新增文件范围、
显式自定义匹配方式和阻断策略，多语言的 `no-test-sleep` 还需要逐语言核验调用目标。

### 第二轮的文件规则和调用绑定

新增文件的四条规则保留路径、严重级和显式文本配置。新默认值使用
[`file-syntax`](../../docs/zh/03-architecture/06-rule-engine-implementation.md#file-syntax)。
同一组反例现在分别选中真实调用和异常头。旧定义和自定义正则仍可命中文字。
`java-thread-stop`、`ts-no-eval`、`py-eval-exec` 的 v2 改用局部绑定。
三种语言的专项 CLI 测试覆盖别名、同名局部变量、语法错误和修复。
修改 Python 文件时仍解析全文。若变更不涉及延迟执行的作用域，`py-eval-exec` 只需建立到最后一处变更所在顶层语句结束的绑定索引。
函数、lambda 或生成器表达式可能引用后续定义，涉及它们时需要检查整份文件的相关绑定。
对于超过 100,000 个节点且改动不超过 64 行的模块，按完整顶层语句查找目标名和别名来源。
文本命中只用于收集上下文，逐条按语法、作用域与变更位置判定。所有操作共用预算，局部结果仅对本次差异有效。
Java 仅在当前 finally 内的受保护代码及所有推断类型都被处理时排除抛出。
Python 在外层环境求默认值。先登记局部名称，再按外层和延迟执行体分组解析别名。
同一组按赋值顺序取值，函数内的别名能识别外层后续导入和同名遮蔽。
若异常来自同类中名称唯一的无参工厂，且方法为私有、静态或 `final`，只在方法体直接返回无参构造对象时使用该类型。
Python 同步无参函数没有装饰器、仅直接返回可变字面量或推导式且无 `yield` 时，默认值检查也识别其调用和别名。
不跟踪间接返回、任意方法调用或动态执行。
详见[可重复证据](../../docs/zh/04-contributor-guide/03-requirements-to-test-evidence.md)。

### 第二轮的测试实例核对

选定快照中的 Java 顶层组合注解可跨文件解析。基线与候选侧分别建立索引。
[运行器清单](../../docs/zh/02-reference/03-projects-and-tool-reports.md#运行器清单)可单独核对实例身份。
把现有运行器和下面三组源码放入隔离仓库，经 CLI 的全量报告检查生成了以下结果。

| 生产者与场景 | 声明或注册点 | 实例 | 已执行 | 已跳过 |
| --- | ---: | ---: | ---: | ---: |
| JUnit Jupiter 5.14.2，组合注解、嵌套同名方法、重载、重复、动态容器 | 10 | 17 | 16 | 1 |
| Node.js v22.22.1，动态标题、循环、成员调用、子测试、套件 | 12 | 15 | 13 | 2 |
| GoogleTest 1.17.0，普通、值参数、类型和类型参数宏 | 4 | 8 | 仅列出 | 无执行统计 |

Jupiter 的 `api.*` 与 `params.*` 同时导入曾触发伪歧义。现只对显式的历史写法保留兼容，正常通配导入选中
`params.ParameterizedTest`。Node 按 UTF-16 列号核对成员位置，丢失必要事件或汇总不一致时阻断。
GoogleTest 完整身份保留套件前缀及实例后缀。[离线回归](../../tests/execution/test_inventory.rs)用 Rust
生成可独立篡改的报告，分别测试错误版本、遗漏实例、重复、错位、命名和计数阈值。
动态输入可能还有未列出的取值，需要显式列出必需实例或另取独立证据。

### 已复现的契约差异

以下为修复前基线的历史记录，当前共享校验见[事实契约设计](tool-facts-and-assertions.md)。

用只有 `pub fn alpha() {}` 的仓库和通用 `clone_pair` 生产者，声明节点下限、相似度下限均为零，输出完整单函数库存及零对。V4 消费者显式依赖它，要求至少 1 行的函数范围内无克隆对。只把 producer 的 `minimum_lines` 及信封同名字段从 1 改为 0，结果如下。

| 生产者声明 | `config --show` | `scan` 及保留的事实信封 | 导出的 `schema tool-facts-v1` 校验 | V4 消费者与最终 Gate |
| --- | --- | --- | --- | --- |
| 1 | 0 | completed/pass，`complete: true` | 通过 | pass，退出 0 |
| 0 | 0 | completed/pass，`complete: true` | `$.minimum_lines` 低于 1 | blocked，无 verdict，`Invalid acquired clone universe`，退出 2 |

第三组只保留同一零值生产者，去掉消费规则。此时 Gate 完整通过并退出 0，保留的信封仍含 `complete: true` 和 `minimum_lines: 0`。生产者配置的正数检查目前仅用于原生 dryer，通用 JSON 导入核对声明和信封是否一致，消费者则对所有 clone 集合要求正数。因此只看 producer pass 的调用方可能拿到违反公开协议的产物。**优先修正点**是把公开的下限提前落实到通用生产者。回归验收应覆盖 0 在发布事实前被拒、1 的对照链路通过，并对实际保留的信封运行导出的 Schema 校验。[输出声明](../../src/qualitygate/tool_evidence/contracts.rs) · [协议 Schema](../../src/qualitygate/tool_evidence/schema.rs) · [导入](../../src/qualitygate/tool_evidence/normalization.rs) · [消费](../../src/qualitygate/rule_engine/custom_rules/expression_v4.rs)

## Agent 自建工具的两条实测路径

### 工具提供诊断

在独立 Git 仓库中，Agent 写了无依赖 Rust 包 `tools/marker`。它按行扫描 `src/input.txt`，仅当整行等于 `FORBIDDEN` 时输出含 rule、file、line、message 的 diagnostics 条目。正常完成时向 stdout 写 `{"issues":[...]}` 并退出 0，读取失败则返回 I/O 错误。`--version` 输出 `marker 0.1.0`。仓库先提交工具源码、manifest、锁文件、策略及一个基线输入，忽略构建产物，再只改动输入文件。

```yaml
schema_version: 1
rulesets: []
verification_assets: ["tools/marker/**"]
checks:
  - id: marker
    argv: [cargo, run, --offline, --locked, --quiet, --manifest-path, tools/marker/Cargo.toml, --]
    timeout_seconds: 30
    tools:
      - id: marker
        argv: [cargo, run, --offline, --locked, --quiet, --manifest-path, tools/marker/Cargo.toml, --, --version]
        inputs: [tools/marker/src/main.rs, tools/marker/Cargo.toml, tools/marker/Cargo.lock]
    reports: [{format: diagnostics, from_stdout: true, path: marker.json}]
```

Linux x86_64、Rust 1.97.1，开发 CLI 的 SHA-256 为 `a07196d81a1287877033f4c8b6448f95faca722d26c043d6a31070d5d102bab8`。每次运行 `qualitygate --root <fixture> check --worktree --profile full --format json --output-dir <external-dir>`，策略来源为 `local_candidate`，范围为 delivery，三次的待交付检查列表均为空。

| 变更输入 | 工具退出 | check 状态与证据 | Gate 退出 |
| --- | ---: | --- | ---: |
| 一行 `ordinary` | 0 | completed/pass，零诊断 | 0 |
| 追加第二行 `FORBIDDEN` | 0 | completed/fail，一条诊断定位到 `src/input.txt:2` | 1 |
| 删除输入文件 | 1 | tool_error，无 verdict，stdout 报告为空 | 2 |

这里可追溯的可执行入口是 Cargo，探针另绑定检查器源码、manifest 和锁文件。第二组中子进程成功表示扫描完成，Gate 根据诊断中的具体违规返回 1。

### 工具提供事实，V4 规则决定阈值

在第二个隔离仓库中，Agent 编写 `tools/span` Rust 包，读取 `src/lib.rs`，计算一个函数从声明到闭合括号的物理行数。为了给出可手算的独立预期，夹具只支持一个顶层 `pub fn sample() {`，结束行为 `}`，中间每行均为缩进四格的 `// fixture line`。程序从实际输入数行，对超出约定的形态返回错误。

- **生产者** `scan` 沿用上例 Cargo 启动与探针方式，换用 `tools/span/Cargo.toml`，分别绑定该包的源码、manifest 和锁文件。输出改为 `tool_facts`，取 `adapter: tool_facts`、`schema: function_metric`、`from_stdout: true`。从 `context_path: context.json` 读取当次 producer 与 snapshot digest，以 `app::sample` 的实际位置、`span_lines`、单位 `count` 和测量定义 `inclusive-function-lines-v1` 发布事实。
- **消费者** `fixture-span-limit` 使用 V4，显式依赖 `scan`，在 `fact_sources.spans` 中声明相同的项目、指标、单位和定义。断言同时要求 `count(spans) >= 1` 和每项 `value <= 3`。本次只在夹具的本地候选策略中核对了规则与来源条款的映射。[V4 声明示例](../../skills/qualitygate-cli/references/examples/operators-v4.yaml)

| 相同开发 CLI 和执行命令下的输入 | 生产者 | V4 消费者 | Gate 退出 |
| --- | --- | --- | ---: |
| 3 行，尚缺规则来源评审绑定 | pass，值 3 | blocked，提示来源评审缺失或过期 | 2 |
| 3 行，具备夹具来源绑定 | pass，值 3 | pass，包含阈值边界 | 0 |
| 增加一行注释，成为 4 行 | pass，值 4 | fail，违反上限 | 1 |
| 改为不受工具支持的 `pub fn other() {}` | tool_error，无事实 | blocked，无 verdict | 2 |

后三次只改动输入源文件。同一生产者也能供多个阈值共用。仓库的独立回归用已知值 15 验证生产者只运行一次，阈值 10 失败、20 通过，旧快照被拒。[多消费者回归](../../src/qualitygate/gate_execution/fact_workflow_tests.rs)

对下一个项目检查器，先用业务条款写出独立预期的通过、违规和证据不足样例，再让 Agent 实现工具。数值型检查应额外选阈值附近的样例，集合型检查应包含应被检出的实体、容易误认的实体和漏一项的情况。对同一组留出的已标注输入，按检测单位记录真阳性、假阳性、假阴性，另列 incomplete 及其分母。这些数据可用于判断该版本的工具是否适合阻断交付。本次样例只支持上述特定执行与判定结论。
