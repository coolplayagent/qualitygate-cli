# 项目与工具报告

[English](../../en/02-reference/03-projects-and-tool-reports.md) · [本卷目录](README.md)

项目适配器提供不能从单个源码文件安全推断的事实。Maven 分析解析模块、声明依赖、producer 关系和
编译使用证据；Python 分析比较已安装 distribution 与声明 requirement，并保留解释器和环境身份。
清单缺失、模块归属不明确、工件无法解析或 requirement 语法不支持时保持未完成。

已安装的 Python `METADATA` 必须是最多 2 MiB 的普通文件。采集前先检查类型和大小，打开后
复核句柄，并通过有界读取检测文件增长。已有 FIFO、socket、目录或超大文件会使 producer
保持未完成，即使安装命令成功退出；已采集的命令日志与安装报告保留，下游检查阻断。
该预检不提供操作系统文件读取的硬性截止时间，也不保证抵御所有并发路径替换。
真实 pip 验收与合成异常产物回归分别验证。

## Agents as Tool Builders

按条款所需的证据选择工具输出。单项检查可用项目自建的 Python、Node.js 或 Rust 程序发布受支持的诊断报告；多条规则共用同一观测时，可发布受支持的版本化工具事实。用 `checks[].argv` 登记执行入口，用 `checks[].tools` 绑定版本探针及源码输入，再由项目策略声明是否必需。更换实现时，用独立夹具核对测量含义、适用范围和裁决。[ASan 检查器与策略示例](../../../templates/asan/README.md)

## 统一报告契约

外部检查声明固定命令、工作目录、超时、认可状态、工具/版本证据、报告路径、解析 profile 和模式。
报告只能从快照物化执行中读取，并受文件大小、数量、诊断数和解析时间限制。缺失、过期、格式错误、
截断或快照不匹配的报告不能静默通过。

所有 XML 适配器入口共享最多 32 层元素深度（根元素计入）和 100,000 节点上限（文档根节点计入）。
范围包括 JUnit、Checkstyle、PMD、SpotBugs、Cobertura、JaCoCo、配对 JUnit、Maven 快照清单、
effective model、依赖使用分析，以及 japicmp 比较和 API 清单。递归树解析前先迭代检查 token 深度；
注释、CDATA、处理指令与转义属性值不增加深度。各调用方保留原有字节预算：生成的报告/模型最多
2 MiB，快照清单使用选定的快照获取预算。超深或节点过多返回未完成证据（退出码 2），保留已采集
原始报告并阻断依赖检查；各报告格式的 DOCTYPE 处理仍归对应 profile 所有。

归一化结果保留工具与规则 ID、严重级别、消息、URI、位置、指纹、计数、原报告摘要、命令证据和
完整性。退出码与报告内容一起判定；认可的 producer 退出码不能覆盖 fatal 或 incomplete 报告。

声明的报告与项目输出文件不能覆盖已选快照输入。规范化路径冲突（包括 `./` 别名和基线输出）在
报告准备修改文件前拒绝，`doctor` 分别报告当前或基线冲突。stdout 报告路径仅是证据标签，不占用
可写文件。工具探测与报告准备完成后、生产命令启动前验证输入完整性。前序命令生成的输出仍会被
清除，每个生产者都必须重新生成报告。生成报告应放在已选输入之外，例如 Git 忽略的构建目录。

每项检查的报告路径（含 stdout 标签）与项目输出路径按仓库相对路径规范化后必须唯一；例如
`target/report.json` 与 `./target//report.json` 表示同一输出。重复声明在配置加载时拒绝，
不会启动探测或生产命令。需要执行基线时，其文件输出（含回退到当前路径的输出）独立检查唯一性；
当前与基线在各自工作区中可以使用相同路径。单个合法别名继续接受，声明路径不被改写。

测试计数与选中的覆盖行数会累加到检查的 `matched_entities`。每次累加都必须能够用运行时的
无符号计数表示；溢出使检查保持未完成，不发生计数回绕或 panic。先前的违规与原始报告工件继续
保留，依赖检查保持阻塞，直到生产者提供可表示的证据。debug 与 release 构建采用相同判定。

JUnit 会逐层核对每个套件声明的 `tests`、`failures`、`errors` 和 `skipped` 与用例明细，
包括嵌套套件。按用例统计时这些属性可省略。用例必须直接属于 testsuite，结果类型必须唯一。同一
用例的多个 failure 记录只计为一个失败用例。计数或结果矛盾、重复 error/skipped、游离结果
记录均使验证未完成（退出码 2），保留原始报告并阻塞依赖检查。明细一致的失败用例仍属于
违规（全部必需检查完成时退出码 1；必需依赖被阻塞时仍为 2）。普通 JUnit 仍允许缺少
file、classname、name 和 failure type 元数据；
配对测试有效性证据继续保留额外的用例身份与源码要求。
失败消息为空时，反馈优先使用断言正文，其次使用可用的类名与用例名。只有失败标记仍算失败。

### 运行器清单

可选能力 `reports.test-inventory.v1` 将选定快照的声明与本次命令新生成的报告逐项关联。
命令成功退出码须为零，报告使用完整模式。固定已声明工具探针去除首尾空白后的完整输出。
应保护生成报告的命令，确认探针测量的是构建实际使用的运行器。下面的 Node.js 示例将事件逐行输出为 JSON。

```yaml
schema_version: 1
requires:
  capabilities: [reports.test-inventory.v1]
checks:
  - id: node-orders
    argv:
      - node
      - --test
      - "--test-reporter=data:text/javascript,export default async function*(events){for await (const event of events)yield JSON.stringify(event)+'%5Cn'}"
      - orders.test.cjs
    tools:
      - id: node
        argv: [node, --version]
    reports:
      - path: orders.events
        from_stdout: true
        format: test_inventory
        minimum_tests: 5
        inventory:
          runner: node_test
          tool_id: node
          tool_version: v22.22.1
          paths: [orders.test.cjs]
          minimum_instances: 5
```

| `inventory.runner` | 输入与身份 | 统计口径 |
| --- | --- | --- |
| `node_test` | 使用上例的原生事件流。根据 `node:test` 静态导入、require 或回调上下文找到注册点。ID 为 `文件:行:列#序号 标题`，UTF-16 列从 1 开始，嵌套序号用点分隔。 | 核对成对的开始和结束事件、计划、各文件统计与最终汇总。无转义的字面量标题须与源码一致。套件失败须由本套件的失败子项证明。skip 和 todo 归入跳过。 |
| `junit_jupiter` | Console Launcher 的传统 `TEST-junit-jupiter.xml`，每例含唯一 ID 和显示名。核对类、嵌套类型、方法签名、调用类型与序号。沿用引擎完整 ID。 | 支持普通测试、重复或参数化调用、工厂子项与动态容器。简化参数名有歧义、不支持的签名和重试会判未完成。 |
| `google_test` | `--gtest_list_tests --gtest_output=json:listed.json`。用文件、行、套件、方法和参数后缀关联 `TEST`、`GTEST_TEST`、`TEST_F`、`TEST_P`、`TYPED_TEST`、`TYPED_TEST_P`。完整 ID 如 `Sizes/Checks.Renders/2`。 | 同一类型化套件必须报告同一参数类型。清单只证明实例发现，执行结果另取报告，列举清单拒绝 `minimum_tests`。 |

- `paths` 从快照选择该运行器的全部测试源码，1 到 128 个仓库相对路径通配式都必须命中。
  运行器路径按命令工作目录解析，或使用执行工作区内的绝对路径。拒绝越界和无法关联的实例。
  Java 组合注解定义必须在快照中，可以位于测试路径外。转译位置必须能精确对应快照源码。
- 每个支持的注册点均应出现。需要检测循环内某个实例缺失时，可用 `required_instances` 指定最多
  4,096 个互异的完整 ID，单项最多 4,096 字节。顺序变化可能改变 ID。跳过的实例也算出现。
  要求指定 JUnit 用例实际执行时，另用[指定用例](#指定用例与重试)。单看计数无法证明所有可能取值均已覆盖。
- `minimum_instances` 默认 1，包含跳过项。执行报告还检查 `minimum_tests`，默认 1。
  可选 `name_pattern` 分别匹配 Node 标题、Jupiter 显示名或 GoogleTest 完整 ID，沿用既有诊断范围。
  测试失败、计数低于门槛或名称不符产生违规。证据缺失、相互矛盾或工具版本不符时不能完整通过。
- `metadata["orders.events:inventory"]` 记录版本、快照与报告摘要、计数、缺项及每组最多 16 个样例。
  首份报告的 `report-0-inventory.json` 保存完整标准化实例。单独保留的原始报告可能含日志或 Java 系统属性，应限制访问。
- 每份原始报告最多 2 MiB，源码 32 MiB，索引键 8 MiB，注册点和实例各 50,000 个，标准化 JSON 16 MiB，
  核对时间 30 秒。Node 最多 200,000 个事件、64 层。无法据此验证不支持的框架形式、语法覆盖范围外被省略的注册，
  或证明报告生成程序真实可信。

### 指定用例与重试

仓库命令或任务可在普通 full 模式的 JUnit 报告中指定必跑用例。照抄 XML 解码后的两个属性，
包含参数化后缀。参见[完整任务示例](../../../skills/qualitygate-cli/references/junit-evidence.md)
和 [pytest 退出码](https://docs.pytest.org/en/stable/reference/exit-codes.html)。

```yaml
reports:
  - path: target/orders.xml
    format: junit
    mode: full
    minimum_tests: 1
    expected_cases:
      - {classname: tests.test_orders, name: test_duplicate_request}
    maximum_flaky_tests: 0
```

`expected_cases` 依赖 `reports.junit.expected-cases.v1`。可省略该字段继续按计数验收，
或列出 1 至 256 个互不重复的组合。每个字段区分大小写，非空，最多 1024 个 UTF-8 字节，
不允许控制字符及首尾空白。每个组合在该报告全部套件中必须恰好出现一次，结果按声明顺序写入
`metadata["target/orders.xml:expected_cases"]`。重复、缺失、跳过或禁用目标都会使必需检查
未完成，即使执行总数达标。已执行的断言失败属于违规，同一份有效报告中的独立失败仍然保留。

具备 `reports.junit.execution-outcomes.v1` 的运行时按以下口径处理记录。

- [GoogleTest](https://github.com/google/googletest/blob/main/googletest/src/gtest.cc)
  可用 `status="notrun" result="suppressed"` 或 `result="skipped"` 表达未执行或跳过。
  两者均不计入执行数。套件的可选 `disabled` 计数允许包含显式启用运行的禁用用例。
  无法识别或互相矛盾的状态、结果、计数会使证据未完成。
- [Surefire](https://maven.apache.org/surefire/maven-surefire-plugin/examples/rerun-failing-tests.html)
  与 [Gradle](https://docs.gradle.org/current/userguide/java_testing.html#sec:java_test_reporting)
  可合并失败尝试。最终通过且含 `flakyFailure` 或 `flakyError` 的用例只计一次执行和一次
  重试后通过。`maximum_flaky_tests` 是逐份报告的非负整数上限，省略时只记录。
  最终 failure 或 error 仍为失败。游离记录、只有重跑失败且无最终结果时证据未完成。
- 有 `reports.junit.retry-counters.v1` 时，每层套件可独立按**尝试次数**报告。
  此时 `tests`、`failures`、`errors` 三项须同时与用例统计加上对应的 `flakyFailure`、
  `flakyError`、`rerunFailure` 和 `rerunError` 明细相符。本项目的 Surefire 3.5.4
  夹具里，一个通过、一个跳过、一个失败两次后通过，头部 `tests="5"`，实际执行两个用例。
  若最低要求为三个，仍属违规。有合并的重试时，`metadata["target/orders.xml:junit_retries"]`
  给出额外失败数 `extra_failures`、额外错误数 `extra_errors` 和按尝试统计的套件头数
  `attempt_counter_sets`。这三项均不增加执行数。
- `metadata["target/orders.xml:tests"]` 保留单份统计。`metadata.tests` 汇总已采纳报告，
  不跨报告去重。`disabled` 已含在 `skipped` 中，`flaky` 已含在执行成功数中。
  两个子项为零时省略。文件和标准输出各自独立执行门槛。

表格和 Markdown 行会列出观测到的执行数与失败数。`disabled` 已包含在 `skipped` 内，
`flaky` 表示重试后通过的用例。阻塞行可能保留此前有效报告的计数，解释之前先核对执行状态。
单元格内诊断的控制字符会转义或转为空格，JSON 保留原始字符串。

### 要求指定断言能发现旧缺陷

[配对检查](../../../skills/qualitygate-cli/references/test-effectiveness.md)要求两侧均为可比的单次执行，
用例能映射到采集的测试文件，断言失败类型明确。不允许同时使用 `expected_cases` 或
`maximum_flaky_tests`。运行器的通用失败、编译失败和缺失类型都无法证明回归。

具备 `reports.junit.required-counterexamples.v1` 时，可在命令或任务验证的
`test_effectiveness` 下增加以下字段。

```yaml
required_counterexamples:
  - {file: tests/orders.case, classname: Orders, name: duplicate}
```

列出 1 至 256 个互不重复的三元组。各字段沿用 `expected_cases` 的长度和字符约束。
`file` 使用符合 `test_paths` 的规范仓库相对路径。每个新增或内容修改的测试文件仍需
各自提供反例。省略该字段时沿用逐文件检查，生产代码未改变时跳过。

选择输入后，在 `metadata.test_effectiveness.required_counterexamples` 核对目标。
显式要求反例时若没有生产代码变更、目标测试文件未新增或未改动内容，运行前就会阻塞。
当前侧缺少用例身份时不会启动基线。选中的用例跳过、合并重试或两侧清单不符也会让
必需检查未完成（2）。当前侧确认的断言失败属于违规（1）。只有可比的两侧结果齐备后，
才会在 `metadata.test_effectiveness_files` 之外按声明顺序给出 `metadata.required_counterexamples`。
若指定用例在旧代码也通过，`counterexample: false` 使默认必需检查失败（1），
即使同文件的另一个用例发现了旧缺陷。归因前仍需复核具体断言和两份原始报告。

### 从 Python 模块执行测试

具备 `reports.pytest.module.v1` 的运行时，对 `pytest` 和 `python -m pytest` 都要求配置
JUnit 或带 `minimum_tests` 的报告。自动发现建议的 `python -E -P -m pytest`
及 `python3.12` 等带版本的解释器也在范围内。识别止于
[解释器入口](https://docs.python.org/3/using/cmdline.html#interface-options)。
脚本、Shell 或其他模块的测试须显式配置报告。即使命令写出了 XML，缺少报告配置时
必需检查仍为未完成。有效报告确认执行数为零时，即使 pytest 退出成功也违反默认下限。

### 可识别的测试命令

具备 `reports.test-command-selection.v1` 时，下列命令须配置 JUnit 或带 `minimum_tests`
的报告。既有命令若仅检查退出码，请先映射本次新生成的结果，再用于验收。

| 命令 | 证据边界 |
| --- | --- |
| `node --test`、`npm test`、`npm t` 和 npm、pnpm、Yarn、Bun 的 `run test` | 明确映射测试报告。`npm run build -- test` 只向构建脚本传参。参见 [npm test](https://docs.npmjs.com/cli/v11/commands/npm-test/) 与 [npm run](https://docs.npmjs.com/cli/v11/commands/npm-run/)。 |
| `gradle test`、`./gradlew :orders:test` 和 `verify` 任务 | 识别带项目路径的 [Gradle 任务](https://docs.gradle.org/current/userguide/command_line_interface.html)。`build -x test` 显式排除该任务。 |
| `mvn test`、`mvn verify`、直接选取 `surefire:test`、`failsafe:integration-test` 与 `failsafe:verify` | 映射验收所需的全部套件。Maven 包装器遵循同一要求。`mvn -pl test compile` 中的 `test` 是模块名，这条命令只选择了编译目标。 |
| `go test`、`go -C app test` | `go run . test` 向程序传参。[go mod verify](https://go.dev/ref/mod#go-mod-verify) 校验依赖。 |

务必核对实际 XML。用 [Node 24 的 JUnit 报告器](https://nodejs.org/docs/latest-v24.x/api/test.html#test-reporters)
筛掉全部用例后，仍可能得到一条通过的文件级记录。本项目夹具使用 `suite('Orders', ...)`，
让用例直接归属 `testsuite`。`testsuites` 直属的 `testcase` 不受支持，包括普通未分组用例。
保留此缺口并使用符合约定结构和身份的报告器。命令识别不推断任意脚本、任务或包装器的执行内容，
需为它们显式配置报告。

### Cargo 测试摘要

具备 `reports.cargo-test.outcomes.v1` 的运行时，识别到 `cargo test` 且未配置 JUnit 或带
`minimum_tests` 的报告时，要求标准输出包含完整的 libtest 纯文本摘要。
同时具备 `reports.test-command-selection.v1` 时，内置的
[`cargo t` 别名](https://doc.rust-lang.org/cargo/reference/config.html#alias) 使用同一判据。
`cargo run -- test` 和 `cargo build --bin test` 按普通命令处理。
参见 [Cargo 的目标与过滤选项](https://doc.rust-lang.org/cargo/commands/cargo-test.html)
和 [libtest 输出](https://doc.rust-lang.org/rustc/tests/index.html)。每一行以
`test result:` 开头的摘要都须包含一致的状态、五项计数与耗时秒数。跨套件合计时，
只有通过和失败计入执行数。`metadata.tests` 记录执行数 `executed`、失败数 `failures`、
忽略数 `skipped`、测量数 `measured`、过滤数 `filtered_out` 和套件数 `suites`。
进程退出码为零时，明确失败或零执行仍属违规。无摘要、格式残缺、状态与计数矛盾或
计数溢出使检查未完成。原始输出保留供复核。
若附加诊断报告也提供了测试计数，`metadata.cargo_tests` 保留 libtest 摘要，
`metadata.tests` 记录结构化报告的计数。二者可能覆盖同一批测试，禁止相加。

这些计数只覆盖实际看到的摘要，不能证明缺席的套件或特定用例已执行。
自定义输出或要求精确匹配用例时，配置明确的结构化报告。

## 覆盖率与静态分析

覆盖率判定使用精确的已覆盖数与总数，按配置阈值的规范化十进制值比较；展示百分比的舍入不参与判定。
100% 要求每个测量项都被覆盖，99.9% 接受恰好 999/1000；大计数不能通过舍入抹去未覆盖项。
即使展示百分比舍入后恰好等于阈值，诊断仍包含精确计数。空测量集合继续保留 null 百分比。

覆盖率在声明 profile 内支持原生 coverage.py JSON、Cobertura XML、JaCoCo XML 与 LCOV。阈值基于
covered/total 行事实，并保留零计数。空报告、内部计数矛盾、源码映射缺失、重复冲突条目或解析超限
均为未完成。高覆盖率不能证明行为正确。

LCOV 汇总计数不一致时，错误会指出 `SF` 源文件、计数器（`LF`、`LH`、`BRF` 或 `BRH`）、
声明值及从明细计算出的值，并保留原始报告，检查仍为未完成。真实生产者也可能输出这种矛盾：
当前锁定的 Rust/LLVM 导出器在闭包与外层函数重叠时，可以为 4 条 `DA` 记录输出 `LF:5`。
应检查错误指出的源文件段并重新生成一致的生产者证据；调整覆盖率阈值不能消除报告矛盾。

SARIF 保留 run、工具版本、规则、result kind、消息、位置与 partial fingerprint。ratchet 会在两个
不可变快照上重新运行相同分析器，再按配置比较 `(tool, rule)` 计数或稳定身份。抑制、缺失和仅基线
存在的结果保持可区分。

基线执行、输入验证或报告解析失败时，仍按原有字节限制采集当前文件与 stdout 报告并保留原始工件。
不会把失败基线当作空基线进行比较：检查仍为未完成，依赖检查保持阻塞。若当前报告采集也失败，
会同时保留采集错误与基线失败原因；错误发生前已成功采集的报告仍可查看。
这一行为同时适用于 `ratchet` 与 `new_diagnostics` 检查。

参考棘轮覆盖 Clippy、ESLint、golangci-lint、Ruff、GCC/Clang analyzer SARIF、Checkstyle、PMD 与
SpotBugs。各 producer 的完成标志、文件清单、错误记录、路径映射和版本一致性属于完整性契约。

## 项目废弃检查

[随包语言策略](../../../skills/qualitygate-cli/references/deprecation-policies.md)覆盖 Java、
Rust、C、C++、Go、TypeScript、JavaScript、Python 和指定的 Bash 旧语法。策略使用对应工具
和项目选定的输入，以 project 模式保留诊断。实际覆盖取决于工具的符号解析、目标与依赖清单。

### Java 废弃用法与禁用注解

[JDK 17 和 21 示例](../../../skills/qualitygate-cli/references/java-deprecation.yaml)
阻断所选编译范围内的普通废弃和待移除用法。[JDK 8 示例](../../../skills/qualitygate-cli/references/java-deprecation-jdk8.yaml)
检查该版本支持的普通废弃。用 `-Xstdout` 每次生成新的 UTF-8 英文详细诊断文件，启用对应
lint 并提高警告上限。编译成功后由 Qualitygate 判定阻断级别。
源码路径须在命令工作目录下且无父目录段，使用项目实际的 classpath、module path、显式注解
处理器配置和目标 Java 版本。
Java 规范允许的警告豁免和实际编译输入决定覆盖范围。

[PMD 示例](../../../skills/qualitygate-cli/references/java-forbidden-annotations.yaml)
独立检查注解使用。复制[规则集](../../../skills/qualitygate-cli/references/java-forbidden-annotations.xml)，
写入要禁用的注解全限定名，并在编译成功后对同一源码清单运行。PMD 的辅助 classpath 须包含解析所需的
类型。`pmd_with_suppressed` 格式将 `--show-suppressed` 输出的抑制记录保留为文件级违规。
两份示例均使用 project 报告模式，未变更的用法位置也可阻断交付。

## 类型化工具观测

命令可声明单个 `tool_facts` 输出，与诊断报告和项目报告互斥。闭合契约包含 `adapter`、
`schema`、`path`、`from_stdout`、`tool_id`、`tool_version`、`scope` 以及精确的源码 `paths`。
工具事实协议 v1 将库存范围固定为有函数体的 Rust `function_item`，通过 `crate_root`、
`crate_name` 独立盘点。闭包、block 内局部函数以及名为 `tests` 的模块内函数不属于该范围。
身份歧义与不支持的泛型/限定路径 impl self 类型会拒绝采集，不是静默排除；非 Rust 输入不支持。
项目、可选 target 和 configuration 均显式声明，不扫描 Bazel 缓存或自动发现工作区。

`adapter: tool_facts` 接受 `schema tool-facts-v1` 导出的 JSON 协议。指标生产者声明完整的指标、
单位与测量定义清单，库存中每个函数必须提供每个指标。克隆关系声明测量定义与采集筛选条件。
报告须携带与独立盘点一致的库存。可选 `context_path` 在执行前接收包含 `producer`、
`snapshot_digest` 和 `spec` 的有界 JSON 输入；通过配置的 argv 让工具读取它。
该文件不能覆盖快照输入或输出，执行时修改它会使生产者未完成。工具自行填写的身份不能替代
实际命令、版本探测、快照与留存产物摘要的绑定。

原生适配版本固定为 crapper `c757ec79a6c15dc815238bbd9c2f4601eb54d3cc` 和
dryer `66ff6d21a42c04afcad89c78a80066176d1294b0`。安装由调用者显式完成；应声明上游源码、
解释器和依赖锁的版本探测与输入。源码 commit 不等于 Python 与解析依赖版本已固定。
原生命令要求仓库根目录 cwd，并逐一传入声明的源码文件；不支持的参数在执行前拒绝。

当前原生执行验证范围为 Linux x86_64 与 `tree-sitter-language-pack` 1.25.2。
`tools` 中声明 ID 为 `tree-sitter-language-pack` 的探测，使用与分析器相同的解释器，输出必须
恰为 `1.25.2`。`native_runtime` 声明 `pack_version`、选定快照中的 `parser_path` 与
`parser_digest`，仅接受官方 Rust 解析器摘要
`sha256:43b4551eedd58c54397f9571cacdefdac2ec077eaceb00a43977563c605d03f6`。
将该文件作为显式验证输入保留。门禁复制解析器到私有缓存，仅为子进程覆盖缓存、动态库和
manifest 三个路径，并提供无效的本地 manifest。解析器缺失时本地失败，不隐式下载。
缓存和留存证据均会复核；其他原生执行平台明确不支持。离线归一化与桥接程序仍可跨平台使用，
不要求配置原生运行环境。

crapper 必须使用 `--use-existing-coverage`，显式依赖已独立执行并成功验证完整 LCOV 的
`coverage_producer`。`target/coverage` 与 `coverage` 下只能发现已验证的 LCOV；会优先覆盖
LCOV 观测的 HTML 报告被拒绝。执行前后核对输入摘要，实际零覆盖率保留为 0，缺失函数观测
保持未完成。coverage 与 CRAP 的测量定义保留上游四位小数舍入限制。显式阈值对应的已声明
findings 退出码可以完成采集，超阈值由后续规则裁决。

dryer 显式提供与采集契约一致的 `--threshold`、`--min-lines`、`--min-nodes`；stdout 另需
`--edn`。事实保留双侧位置、节点数及上游十二位小数的分数定义。要求 0.80 相似度下限的
source 不能消费以 0.82 采集的事实，要求更小函数的 source 也不能消费已排除它们的结果。
dryer 先按未舍入分数筛选，再序列化为十二位小数。该固定测量定义下，消费下限 `t` 除须满足
通常的范围包含条件，还要求采集下限为零，或不高于
`ceil(t * 10^12) / 10^12 - 0.5 * 10^-12`。这是精确的舍入原像边界检查，防止遗漏向上舍入后
恰好达到消费边界的 pair；不改变数值比较，也不引入 epsilon。消费下限为 `0.82` 时，可声明并
实际按 `0.819999999999` 采集，或按零完整采集；按 `0.82` 采集不能支持相同的序列化消费下限。
通用 JSON 信封若声称相同测量定义，也须满足此条件。[原生验证记录](../../../codespec/test/tool-facts-native-validation.md)
保留了实际反例和独立的仅生产者 smoke 结果。
支持的实体范围不包括闭包与 tests 模块函数，不能据此声称这些实体中不存在问题。

完成采集后才向内部发布类型化事实；指标较高不直接让生产者失败。V4 规则声明 producer 依赖并
分别判断阈值，同次运行复用一次采集。最终输入、工具或留存工件失效时，在汇总门禁前阻塞依赖
断言。普通 lint 报告语义不变。工具策略先作为 warning/shadow 候选，经现有采用流程后才阻断
交付。严格 mutator 验收、模型检查和 GUI 不属于首期。

`qualitygate-tool-bridge --format dryer --input captured.edn --context context.json`
调用同一归一化库，不执行工具。context 使用 `NormalizeContext` 契约；离线转换无法验证执行，
因此输出始终为 `complete: false`。两个程序的构建、安装与发行包排除项见
[开发与质量门禁](../04-contributor-guide/01-development-and-quality-gates.md)。

## 兼容性、Bazel 与增量语义

Java 兼容性检查构建成对快照，并调用配置的二进制/源码兼容工具。任一侧构建失败、API 面无法解析或
工具未执行都属于未完成。

Bazel 是使用 Bzlmod 且与 Cargo 依赖对齐的额外可复现构建面，不替代 Cargo 必需门禁。缓存状态、
lockfile 行为、平台和选中 target 都属于证据。

覆盖率元数据 `<report>:mode` 记录实际测量模式：delivery 即使配置为 `full`，也记录
`changed_lines`；`<report>:configured_mode` 保留配置值。可复用核心的 repository 评估使用配置的模式，
计数和阈值判定均遵循实际测量模式。

`new_diagnostics` 先用当前保留的未改动诊断消耗基线同标识计数，再筛选交付诊断。
保留历史诊断并在变更行新增相同诊断时，新增实例仍会被报告；单纯移动已有诊断不会被当成新增。
没有工具名和额外位置的诊断按规则、路径、符号与消息生成指纹。即使 JSON 字段内含空字符，
也要保留各字段的边界。普通字段沿用既有指纹。

按证据需求选择 `new_diagnostics`、`changed_lines`、`affected_scope`、`ratchet`、`project` 或 `full`。文件发生变更
不代表其历史诊断全部变成新增问题。缺少可比基线时，必需 ratchet 保持未完成，除非受信策略事先
允许且明确披露 full 回退。

诊断报告可用 `mode: project`（`reports.project-diagnostics.v1`）保留未改动调用方和历史行上的诊断。
`mode: full` 仍按交付行筛选。`--profile full` 负责选择检查，不能扩大报告范围。
`project` 只接受诊断，不接收基线、测试计数和覆盖率。所有位置须先通过来源和行号校验。
显式 `--path` 限制有位置的诊断，任一位置匹配即可保留，未定位诊断仍可见。
核对 `<报告路径>:mode` 和 `<报告路径>:filtered`。
[Clippy 示例](../../../skills/qualitygate-cli/references/rust-deprecation.yaml)覆盖实际编译目标中的弃用调用。
示例使用 Rust 编译器的[强制警告级别](https://doc.rust-lang.org/rustc/lints/levels.html)。

---

[上一章：内置与自定义规则](02-rules.md) · [全书目录](../README.md) · [下一章：策略、任务与签名证据](04-policy-task-and-signed-evidence.md)

## 覆盖率下限与目标

在覆盖率报告中配置 `minimum_coverage: 80` 和 `target_coverage: 95` 后，低于 80% 会阻断，达到 80% 但低于 95% 时默认告警。显式设置检查的 `severity: error` 可将目标告警升级为错误。两个阈值须满足 0 ≤ 下限 ≤ 目标 ≤ 100。行覆盖率和必需的分支覆盖率分别按原始计数比较。报告记录实际选择范围内的两个百分比、下限、目标和状态。
