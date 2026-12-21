# 内置与自定义规则

[English](../../en/02-reference/02-rules.md) · [本卷目录](README.md)

升级 Skill 后，已有项目可以继续使用受支持的规则格式和原规则修订。规则定义、来源和生效配置相同，原来源评审即可跨 CLI 版本沿用。已签名的活动策略仍按其授权的执行器身份验证。

## 规则来源与类别

规则来自版本匹配的 Skill 资产、`qualitygate/rules` 下的仓库规则包，或配置的旧版自定义规则目录。
类别只组织发现；规则包和具体规则仍需显式选择。配置分别保存来源身份、参数、严重级别、语言、
所需能力和审核元数据。

内置目录包含语言无关的提交与文件规则，以及按需启用的 Java、Python、TypeScript/JavaScript、Go、
Rust、Shell、C、C++ 和 YAML 包。适用时结构规则使用 tree-sitter。许多安全、日志、风格和 API 检查是逐行
模式审查信号；命中并不能证明漏洞可利用、数据流、运行时行为或标准符合性。

旧策略若使用了原属 `shared` 的 Rust 或 Shell 专属规则，请在现有 `rulesets`
中追加对应的 `lang-rust` 或 `lang-shell`，保留原来的规则 ID 和参数。混合项目可同时选用两个包。

```yaml
schema_version: 1
rulesets: [lang-rust, lang-shell]
rules:
  rust-extern-without-abi: {}
  shell-eval: {}
```

`security-sensitive-api` 和 `todo-marker` 默认是 warning。启用语言规则前应阅读其精确定义和能力限制。

内部 C/C++ 规则引用 C V5.5 与 C++ V5.4 语言编程规范。较早的《C&C++ 语言安全编程规范 V3.0》
已被上述语言规范替代，不应作为当前来源。逐行规则仍然只是复核信号；需要类型、所有权或控制流语义的条款记录为能力
缺口，不用正则近似。

本次十条内部规范规则使用 `native-syntax` C/C++ 语法解析：三条 `c-no-*` 规则，以及从
`cpp-no-reinterpret-cast` 到 `cpp-no-using-namespace-in-header` 的七条 C++ 规则。
它们跳过注释和字面量，识别跨行语法，并检查与新增行相交的节点；已有头文件的修改也在范围内，
C++ 规则将 `.h` 按 C++ 解析。只支持 `paths` 与固定的 `languages` 参数。
API 规则可识别 `(atoi)(s)` 和 `(std::system)(cmd)` 等带括号的调用，排除成员调用和其他命名空间。
非限定名称的遮蔽和有歧义的 C++ 类型转换仍需复核。对 `std::unique_ptr` 和 `std::shared_ptr`，
只检查首个实参中的直接 `new`，允许用括号包裹分配表达式。同一声明有多个变量时，修改共享类型会检查
各个变量，修改单个初始化式只检查对应的变量。宏展开、条件编译和
类型/符号解析仍需外部分析器。语法错误和资源超限报告未完成。原有正则规则继续保留明确的文本局限。

内部 Python V3.4、Go V3.4、Shell V2.2 与 JavaScript/TypeScript V3.2 规则分别引用
`internal-python-coding`、`internal-go-coding`、`internal-shell-coding` 和
`internal-typescript-coding` 来源。含六条 Java 规则在内，58 条结构化规则采用有界
`language-syntax` 语法树或 YAML 事件分析，结合 Go 导入绑定、
TypeScript 局部作用域和 Shell 命令操作数。注释与字面文本不触发诊断，插值中的执行表达式仍受检查。
解析失败或预算耗尽报告未完成；跨文件类型、运行时展开和数据流仍需外部分析器或人工复核。
具体边界见[内置规则指南](../../../skills/qualitygate-cli/references/builtin-rules.md#structured-language-reviews)。

**已有策略升级。** 自 v1.9.0 以来，以下 19 条变更代码规则已迁移到 v2 语法检查。
`go-dot-import`、`go-relative-import-path`、`java-empty-catch`、
`java-finally-exit`、`java-manual-gc`、`java-thread-yield`、`java-thread-stop`、`java-implicit-locale`、
`py-eval-exec`、`py-tempfile-mktemp`、`py-bare-except`、`py-mutable-default-argument`、
`py-assert-in-production`、`ts-eqeqeq`、`ts-no-alert`、`ts-no-eval`、
`ts-no-new-function`、`ts-no-implied-eval` 和 `ts-no-debugger` 按命中变更 token 的语法结构计数，
一行可以有多个命中。支持 `paths` 和固定 `languages`。升级前应复核并移除 `prohibited_patterns`
覆盖参数。冻结的 v1 定义仍按原正则检查并统计新增行。本次变更不会自动启用规则。

Java 检查显式调用的 `System.gc()`、`Runtime.getRuntime().gc()` 和 `Thread.yield()`，
支持 `java.lang` 限定名并排除文件内同名声明的遮蔽。区域设置规则检查显式接收者上的
`toLowerCase()` 和 `toUpperCase()` 无参调用。线程停止规则检查 `Thread` 类型的变量与字段、文件内子类、
显式泛型类上界、类型转换、新建线程和 `Thread.currentThread()` 的 `stop()` 调用，也保留独立片段
`thread.stop();` 的识别。静态导入和外部工厂的返回类型需要其他证据。

JavaScript 与 TypeScript 检查未被遮蔽的全局 `alert`、`confirm`、`prompt`、`eval` 调用，
以及 `window`、`globalThis` 上的静态成员调用。也识别 `(0, eval)(code)` 和
`const {prompt: ask} = window; ask(message)` 等间接调用。调用目标或左括号有改动才触发。
标签模板和以 `new` 调用对话框函数或 `eval` 的形式不在这两条规则的范围内。
`ts-no-new-function` 检查全局
`Function` 的直接调用和带 `new` 的构造，含省略括号的 `new Function`。触发范围从
表达式起始位置到左括号，没有括号时到构造目标末尾。`ts-no-implied-eval` 还会复核
`setTimeout` 和 `setInterval` 首个参数的改动，识别字符串、模板、简单字符串别名和
含已知字符串的拼接。只改延迟时间不会触发。四条规则均支持简单赋值、局部别名、全局对象的静态成员和
第一层对象解构。改写已知全局函数或删除对应的静态属性，会影响通过 `window`、`globalThis` 及其别名读取的值。
例如执行 `const saved = eval; window.eval = parse;` 后，`saved(code)` 仍调用原函数。
局部声明只遮蔽直接使用的名称。仅类型导入不会遮蔽运行时的值。
动态键、任意对象的属性改写、包装函数与实际执行路径仍需另证。

**Python 函数中的全局状态。** 在 `lang-python` 包中显式启用
[`py-no-global-in-function`](../../../skills/qualitygate-cli/references/rules/lang-python/py-no-global-in-function.yaml)，
即可阻止在 `.py` 文件的函数内新增或修改 `global` 声明。该规则归入 `style`，
启用后默认为 `required: true` 和 `severity: error`。

```yaml
schema_version: 1
rulesets: [lang-python]
rules:
  py-no-global-in-function: {}
```

普通函数、嵌套函数、`async def` 和类方法均在检查范围内。每条声明只报一次，
例如 `global x, y` 即使后面没有赋值也会命中。规则按变更行筛选，改动续行时报告整条声明，
只修改另起一行的赋值时不重报原声明。同一变更行里的两条声明分别报告。
模块顶层、类体、`nonlocal`、注释和字符串文本均被排除。
通过 `globals()` 等方式间接修改状态不在本规则的检测范围内。

例如，可让调用方持有注册表并将它显式传入函数。

```python
def set_agent_instance_invalidator(invalidator, registry):
    registry.agent_instance_invalidator = invalidator
```

Python 检查内置 `eval`、`exec` 和 `tempfile.mktemp` 的调用，支持显式导入和简单别名。
例如 `run, create = eval, tmp.mktemp` 按位置绑定两个名称，`run, create = create, run`
读取交换前的两个值。解包限于一层名称和等长的元组或列表，不推断星号展开和动态可迭代对象。
独立片段可直接写 `tempfile.mktemp()`，单独的 `mktemp()` 需要有明确的来源绑定。
跨行调用也要求调用目标或左括号有变更。只改后续行参数不会重新报告已有调用。
函数内的别名按外层函数和模块中最后可见的绑定解析。同一函数中后续的赋值仍会占用局部名称。
这种静态近似不能确定函数实际调用与外层重新赋值的先后顺序。

Python 可变默认值按外层作用域解析。例如 `def f(list, x=list()): ...` 中的形参
`list` 不会遮蔽求默认值时使用的外部构造器。仅有类型注解、没有赋值的名称在函数中占用局部名称，
在模块或类中保留原值。调用本地无参函数或其别名时，若唯一语句直接返回列表、字典、
集合或对应的推导式，也会提示共享可变默认值。带装饰器、参数、协程、生成器及间接返回均不作此推断。

三条异常处理规则要求完整的源文件。Python 只有未指定异常类型的 `except` 头发生变化才触发。
Java 的空捕获块即使含注释或空语句也会报告。`finally` 关键字或退出语句发生变化都可以触发
检查。嵌套函数的返回、目标仍在块内的跳转会被排除。如果同一个 `finally` 块内有匹配的处理器
覆盖抛出点和所有推断类型，该处不会报退出。条件抛出的所有分支都要受处理器覆盖。
同类内直接调用名称唯一的无参私有、静态或 `final` 方法时，若唯一语句直接返回无参构造的对象，
可按实际构造类型判断。重抛、捕获类型不匹配或类型未知仍需复核。
检查依据包括同文件继承关系、显式类型参数上界和部分 JDK 父类，运行时异常传播仍需独立验证。

内部 Java V5.4 与 Rust V1.2 规则分别引用 `internal-java-coding` 和 `internal-rust-coding` 来源。
Java 其余六条规则与 Rust 的三条规则采用有界同行 `source-pattern` 匹配。注释和字符串可能命中，
别名、跨行形式、接收者类型、所有权、生命周期和数据流不被解析。开发者测试（DT）规范族
（Java/Go/Python V1.0、C++/JavaScript&TypeScript V1.1）的命名条款映射到既有 `test-naming` 审查，
结构、隔离、断言与行为条款仍需测试执行证据；两份 DT 指导书为 advisory 来源，不定义可执行规则。

## 变更代码和 YAML 数值复核

[讨论 #121](https://github.com/coolplayagent/qualitygate-cli/issues/121)
和[讨论 #122](https://github.com/coolplayagent/qualitygate-cli/issues/122)新增 22 条按需启用的
warning 规则。每条诊断都以“需确认”提示人工复核。两条 Go 规则、TypeScript 导出检查、
Python 归档解压检查默认 `required: true`，其余 18 条默认 `required: false`。
已完成的 warning 检查即使单项判为 fail，整体门禁仍可能通过。交付时需说明处置结果。
#122 的 A13 至 A17 样本较少，建议分别试用并统计本项目的误报。

| 问题 | 规则 | 复核边界 |
| --- | --- | --- |
| 121 A1 | [`go-unchecked-type-assertion`](../../../skills/qualitygate-cli/references/rules/lang-go/go-unchecked-type-assertion.yaml) | 单结果断言可能触发 panic。双结果绑定和类型 switch 不提示。 |
| 121 A2 | [`go-switch-missing-default`](../../../skills/qualitygate-cli/references/rules/lang-go/go-switch-missing-default.yaml) | 表达式或类型 switch 缺少自己的 default。内层分支无法覆盖外层。 |
| 121 A3 | [`ts-exported-function-return-type`](../../../skills/qualitygate-cli/references/rules/lang-typescript/ts-exported-function-return-type.yaml) | `.ts` 或 `.tsx` 的导出函数或函数签名缺少返回类型。包括本地转导出，排除仅导出类型、构造函数、回调和推断返回类型的箭头函数。 |
| 121 A4 | [`shell-unquoted-variable`](../../../skills/qualitygate-cli/references/rules/lang-shell/shell-unquoted-variable.yaml) | 参数或重定向目标含未加引号的展开。排除已加双引号、长度展开、赋值右侧、case 选择项和 for 列表。 |
| 121 A5 | [`py-unsafe-tar-extractall`](../../../skills/qualitygate-cli/references/rules/lang-python/py-unsafe-tar-extractall.yaml) | 归档调用 `extractall` 前未发现数据过滤器或针对实际解压成员的校验。支持简单别名和上下文管理器。 |
| 122 A1 | [`shell-trap-local-variable`](../../../skills/qualitygate-cli/references/rules/lang-shell/shell-trap-local-variable.yaml) | 延迟执行的 trap 动作引用同一函数中已声明的 local 变量。排除设置时即展开的值和无关变量。 |
| 122 A2 | [`c-buffer-missing-terminator`](../../../skills/qualitygate-cli/references/rules/lang-c/c-buffer-missing-terminator.yaml) | 定长写入或已填满的数组被当作字符串使用。显式写入终止符或使用 `%.*s` 等长度限制时不提示。 |
| 122 A3 | [`c-format-type-mismatch`](../../../skills/qualitygate-cli/references/rules/lang-c/c-format-type-mismatch.yaml) | 转换类型和可见的声明、字面量或强转不匹配。`argument_index` 从首个变参的 1 开始计数，另见 `expected_type` 和 `observed_type`。 |
| 122 A4 | [`c-format-argument-count`](../../../skills/qualitygate-cli/references/rules/lang-c/c-format-argument-count.yaml) | 字面格式所需参数数目与实参数目不同。支持 `%%`、`%V`、位置参数、动态宽度和精度。 |
| 122 A5 | [`c-unchecked-allocation`](../../../skills/qualitygate-cli/references/rules/lang-c/c-unchecked-allocation.yaml) | 分配后解引用指针时未见判空。检查分支、提前退出和短路表达式的保护范围。 |
| 122 A6 | [`c-shared-struct-layout`](../../../skills/qualitygate-cli/references/rules/lang-c/c-shared-struct-layout.yaml) | 选定结构体标签或 typedef 的已有字段序列发生变化。末尾追加字段和仅修改注释不提示。 |
| 122 A7 | [`c-atomic-read-then-write`](../../../skills/qualitygate-cli/references/rules/lang-c/c-atomic-read-then-write.yaml) | 读取和更新同一个原子对象之间未见比较交换操作。单次原子读改写不提示。 |
| 122 A8 | [`c-partial-initialization`](../../../skills/qualitygate-cli/references/rules/lang-c/c-partial-initialization.yaml) | 未清零分配后仅写入部分已知字段，或未知类型的 `array_push` 槽只写入一个字段。清零及已写入所有已知字段时不提示。 |
| 122 A9 | [`c-protocol-case-sensitive`](../../../skills/qualitygate-cli/references/rules/lang-c/c-protocol-case-sensitive.yaml) | 配置内的协议字段与字面量进行区分大小写的比较。排除两个字面量之间的比较和未列出的字段。 |
| 122 A10 | [`c-unsigned-subtraction`](../../../skills/qualitygate-cli/references/rules/lang-c/c-unsigned-subtraction.yaml) | 无符号长度相减或容器大小减一时未见下界保护。核查比较操作数和判空对象是否一致。 |
| 122 A11 | [`cpp-shared-test-state`](../../../skills/qualitygate-cli/references/rules/lang-cpp/cpp-shared-test-state.yaml) | GoogleTest 用例使用了前一用例修改的全局变量或静态成员。识别首次使用前的显式重置及可见的初始化和清理操作。 |
| 122 A12 | [`shell-single-quoted-variable`](../../../skills/qualitygate-cli/references/rules/lang-shell/shell-single-quoted-variable.yaml) | 单引号词中出现命名变量引用。排除不含引用的普通文本和已知的嵌入式程序。 |
| 122 A13 | [`c-tristate-negative-only`](../../../skills/qualitygate-cli/references/rules/lang-c/c-tristate-negative-only.yaml) | 只检查正则执行结果是否为负数。核对零值与成功分支。 |
| 122 A14 | [`c-macro-loop-variable`](../../../skills/qualitygate-cli/references/rules/lang-c/c-macro-loop-variable.yaml) | 语句型宏改写外部循环变量。排除宏内声明的变量和显式宏参数。 |
| 122 A15 | [`c-inconsistent-byte-order`](../../../skills/qualitygate-cli/references/rules/lang-c/c-inconsistent-byte-order.yaml) | 同一函数内混用某一字段的原始值和字节序转换值。 |
| 122 A16 | [`c-timer-missing-data`](../../../skills/qualitygate-cli/references/rules/lang-c/c-timer-missing-data.yaml) | 事件设置 handler 后注册定时器，未见该事件的 data 赋值。 |
| 122 A17 | [`yaml-numeric-semicolon`](../../../skills/qualitygate-cli/references/rules/lang-yaml/yaml-numeric-semicolon.yaml) | `.yaml` 或 `.yml` 中未加引号的数值末尾带分号。排除键、注释、块标量和带引号的字符串。 |

[试用策略](../../../skills/qualitygate-cli/references/examples/syntax-reviews.yaml)包含这 22 条规则。
请先替换共享结构体和协议字段名称，再将需要的条目合并到现有策略。
C 系列规则在 `lang-c` 包内，也覆盖 C++ 文件。
GoogleTest 检查属于 `lang-cpp`，YAML 检查属于 `lang-yaml`。显式指定交付 profile 时需选入对应 ID。

```yaml
schema_version: 1
rulesets: [lang-c, lang-cpp, lang-go, lang-yaml]
rules:
  go-unchecked-type-assertion: {}
  c-shared-struct-layout:
    parameters:
      shared_structs: [SharedEntry, QueueHeader]
      paths: ["include/**"]
  c-protocol-case-sensitive:
    parameters:
      protocol_fields: [expect, connection]
  cpp-shared-test-state: {}
  yaml-numeric-semicolon: {}
```

`rules describe <id> --format json` 展示可配置项。
`rules schema --builtin language-syntax --format json` 导出
[内置规则定义 Schema](../../../skills/qualitygate-cli/references/schemas/language-syntax.schema.json)。
无参数的 `rules schema` 仍导出项目规则 V1。名称列表限 1 至 128 个互不重复的 ASCII C 标识符，
每个最长 128 字节。协议字段列表默认 `[value]`，应按实际协议限定忽略大小写的字段。
共享布局检查需先执行
`rules configure c-shared-struct-layout --param 'shared_structs=["QueueHeader"]'`，
再执行 `rules enable c-shared-struct-layout`。规则比较选定基线和当前声明的字段标记。
`change_kind` 区分插入、移除、重排、位域等变化。类型名拼写变化可能不影响 ABI，需核对目标平台布局。

两处语法共同触发时，任一处变更均可选中该提示。`related_line` 指向同文件另一端，
布局规则则指向 `baseline_path` 的对应位置。复核时要考虑有意分词、共享事件记录器及未知结构体类型。
归档校验还取决于实际校验器和 Python 版本。支持时可显式传入 `filter="data"`，并在解压前核实成员路径。
内置检查不推断动态格式、完整别名关系、宏展开、跨过程数据流或运行时取值。

## 从规则 Spec 到交付验证

**开发前注入规约**。以上面的混合语言策略为例，`shell-eval` 的 Spec 建议直接调用命令并引用参数。
先查看这条规则，再把 `agent-contract` 生成的提示交给编程 LLM。提示中包含完整检查计划选中的
内置规则及其生效参数。

```bash
qualitygate rules describe shell-eval --format json
qualitygate agent-contract --worktree --role implementer --format json
```

**生成后运行确定性检查**。沿用相同策略和任务，执行
`qualitygate check --worktree --profile full --format json`。如果改动的 Shell 命令调用了
`eval`，报告会在 `shell-eval` 下列出诊断。默认级别为警告。策略若将这条必需规则设为
`severity: error`，同一处违规就会阻断交付。

**把仓库经验沉淀成规则和工具**。可将项目规则绑定到 `AGENTS.md` 的具体条款，把校验过的候选规则
放入 `qualitygate/rules/`。如果已有事实不足以检测该约束，Agent 可以在 `tools/` 中编写检查器，
用通过、违规和证据不完整三种输入测试它，再通过 `checks[].argv` 接入。ASan 模板中的仓库自有驱动
就是一例，它将原生测试结果转换为门禁可验证的诊断。策略采纳后，后续变更即可复用该检查。
[项目规则编写教程](../01-user-guide/06-schema-guided-repository-rules.md) · [ASan 驱动与策略示例](../../../templates/asan/README.md)

## 导入边界

`import-boundary` 默认禁用。启用时至少提供一张经审核的非空 `declared_imports` 或
`forbidden_imports` 映射。两张表都合并 `all` 和具体语言的模式。在 `paths` 和 `languages`
选定的范围内，规则检查 Java、Python、Rust、TypeScript/JavaScript 和 Go 中与新增行相交的解析导入节点。
禁止表的命中优先于允许表。

如果语言已有边界但导入未命中两张表，`undeclared` 可选 `report`（违规）、`incomplete`（阻塞）或
`off`（仅计数）。省略时，有允许表的语言默认 `report`，只有禁止表的语言默认 `off`。只要作用域内的
变更导入所在语言缺少边界，任何模式都会阻塞检查。此时必需检查使门禁退出码为 2，缺失的语言会显示在
`gate.blockers` 和该检查的执行原因中。JSON 检查元数据包含 `boundary_languages` 和
`undeclared_count`，诊断证据包含 `classification`、`language` 和 `pattern`，未声明导入的
`pattern` 为 `null`。

Rust 的 `declared_imports` 匹配 `use` 参数，因此 `^crate::allowed` 可以匹配
`pub use crate::allowed::item;`。禁止表和其他语言的允许表继续匹配现有语法文本。Rust 组合导入
（如 `use crate::{allowed, other};`）与 Python 的 import 语句均按单个节点匹配。Go 按每个 import
spec 匹配。直接调用 `crate::application::work()` 可以引入依赖而没有导入节点。策略需要解析引用时，
应接入能识别相应引用形式的项目架构检查器。

升级到 `import-boundary` 规则版本 2 后，只配置部分语言的策略遇到其他语言的新增导入时，可能返回退出码 2。
为缺失语言补充边界，或用 `languages` 声明实际适用的语言。可通过 `rules describe import-boundary`
查看参数，也可通过 `rules schema --builtin import-boundary` 导出参数 Schema。

## 架构依赖图

在 `shared` 规则集中显式启用 `dependency-graph`，并提供[架构清单](01-cli-commands.md#变更文件的架构归属)。
下面的策略适用于含 `ledger` 和 `billing` 两个元素的仓库。

```yaml
schema_version: 1
rulesets: [shared]
architecture:
  path: architecture.yaml
  source_paths: ["src/**"]
rules:
  dependency-graph:
    enabled: true
    parameters:
      layers: [[ledger], [billing]]
      undeclared: report
      max_unresolved_percent: 0
```

billing 导入 ledger 时，观察到的边是 `billing → ledger`。要允许该方向，在清单中添加
`{from: billing, to: ledger, kind: uses}`。其他边类型及接口声明均不授予导入许可。
`layers` 按从低到高的顺序列出元素 ID，同组同层。显式许可优先；缺少许可时，高层导入低层归为
`reverse_dependency`，其余跨元素导入归为 `undeclared`。默认 required/error 设置下，
反向依赖和有向环返回 1。未声明边在 `report` 模式返回 1，在 `incomplete` 模式返回 2，
两种模式都保留导入证据。

规则读取所选目标快照及绑定的策略。相同元素间的多次导入合并成一条图边，元素内部导入参与解析计数。
每个不同的简单有向环单独报告，`evidence.cycle` 是闭合的元素 ID 路径，例如
`["billing","ledger","billing"]`，`evidence.hops` 给出每一跳的导入证据。双向均有许可仍会报告实际形成的环。
交付检查使用未修改文件补全图，诊断定位于本次范围内变更的导入或生效的本地架构策略变更。
例如 `qualitygate check --staged --path src/billing --format json` 可以报告 billing 新增的一行导入，
即便闭环的另一条边位于未改动的 ledger 中。`--path` 限定反馈位置。
只修改目标模块或其清单也可能改变已有导入的解析结果。交付检查仅在该导入所在行或适用的本地架构策略有变更时，将发现归因于这条导入。

| 语言 | 解析依据 |
| --- | --- |
| TypeScript / JavaScript | 相对路径的 ES 导入与重导出、字符串字面量动态导入、未被遮蔽的 CommonJS `require`。JavaScript 的 ES 导入要求精确文件路径。TypeScript 可将省略后缀的路径或目录 index 解析到唯一候选。CommonJS 尝试 Node 默认后缀 `.js`、`.json`、`.node`，路径末尾带斜杠时只查目录。裸别名、有歧义的 TypeScript 源文件替代路径，以及需要读取 package.json 才能决定的包入口均计入未解析。 |
| Go | 就近的 `go.mod` 模块路径和目标包目录。包内生产源码应归属同一元素。 |
| Java | 快照中的 package 和类型声明。单个静态成员导入通过其声明类型定位；包通配符和类型歧义计入未解析。 |
| Python | 含 `__init__.py` 的包目录、显式模块及可唯一定位的子模块。动态名称及有歧义的重导出计入未解析。 |
| Rust | Cargo 库或二进制入口、可达的 `mod` 声明、字面量 `#[path]` 文件、显式 `crate`、`self` 和 `super` 路径。裸别名、生成代码的引入和无法确认的目标计入未解析。 |

`max_unresolved_percent` 为 0–100 的整数。分子是未解析导入数，分母是解析到仓内的导入数加上未解析数，
均按目标计数、在边去重前统计，已确认的外部导入单独计数。严格超过阈值返回 2，等于阈值可继续，
分母为零时未解析数为零。检查结果给出 `metadata.unresolved_imports` 和
`metadata.unresolved_denominator`。范围内遇到不支持的源码语言、归属歧义或解析失败也会标记未完成；
可用 `source_paths` 明确实际源码范围。

最多扫描 10,000 个源文件和 100,000 条导入观察，建立的图最多包含 10,000 个元素节点、100,000 条不同的有向边。
采集和分析共用 30 秒期限，诊断最多 10,000 条、合计 8 MiB。
任一预算耗尽时返回 2，原因包含 `graph budget exceeded`，诊断列表为空。可通过
`qualitygate rules describe dependency-graph` 查看参数，或执行 `qualitygate rules schema --builtin dependency-graph`
导出 Schema。运行时能力 ID 是 `architecture.dependency-graph.v1`。

## 新增源码检查

`no-print`、`no-os-path`、`no-bare-except` 和 `no-test-sleep` v2 只检查命中路径的新增文件。
默认按语法筛选，Python 支持显式导入、函数别名、局部绑定和续行异常头，排除注释及字符串中的示例。
`no-test-sleep` 还覆盖 Java、Go、Rust、JS/TS、C、C++ 和 Shell。JS/TS 能识别从 `node:timers/promises` 或
`timers/promises` 静态导入或通过字面量 CommonJS 绑定的 `setTimeout`。其他文本格式沿用休眠正则。
显式配置 `pattern` 会对全部选中文件按行应用这个正则，包括注释。冻结 v1 规则沿用原文本语义。
`matched_entities` 计文件数，单行多个调用分别定位。语法错误、文件缺失、编码错误、预算耗尽会报告未完成。

以下策略用默认语法检查测试文件，另用自定义文本约束 Python 输出。两条规则的路径互相独立。

```yaml
schema_version: 1
rules:
  no-test-sleep:
    parameters: {paths: ['tests/**']}
  no-print:
    parameters:
      paths: ['src/**/*.py']
      pattern: '^\s*print\s*\('
```

## 新增文件产物检查

`no-committed-binaries` 和 `oversized-added-file` 是语言无关的共享规则，声明 `files`
能力。两条规则都默认 `enabled: false` 和 `required: false`。启用后将其纳入交付 profile。

| 规则 | 默认级别 | 默认判定 |
| --- | --- | --- |
| `no-committed-binaries` | error | 文件名最后一个后缀为 `.class`、`.jar`、`.war`、`.ear`、`.so`、`.dll`、`.dylib`、`.exe`、`.o`、`.a`、`.lib`、`.pyc`、`.pyo` 或 `.wasm`，或前 4 KiB 含 NUL 或非法 UTF-8。 |
| `oversized-added-file` | warning | 捕获的文件字节数严格大于 1 MiB（1,048,576 字节）。刚好达到阈值的文件通过该检查。 |

规则选择所选快照中标记为 `added` 的文件。内容相同的纯重命名、已有文件的修改均不在选择范围内。
`allow_paths` 接受仓库相对路径的 glob，命中后豁免当前规则。媒体等默认排除项由
[快照策略](04-policy-task-and-signed-evidence.md#默认排除文档与媒体资源)决定。
需检查的默认排除资源可通过 `unstructured_documents.retain` 显式保留。

`binary_extensions` 覆盖整张后缀名单，应提供完整的所需后缀。匹配仅使用文件名的最后一个
后缀，ASCII 大小写等价。例如 `lib/X.SO` 命中 `.so`，`lib/x.so.1` 的末尾后缀为 `.1`。
设置 `scan_content: false` 可仅检查后缀。仅需内容检测时，将 `binary_extensions` 设为
`[]` 并启用 `scan_content`。合法 UTF-8 字符在 4 KiB 采样边界被切断不会产生内容诊断。
UTF-16 和其他非 UTF-8 文本可能被内容启发式命中。

名单直接覆盖 Java 字节码和 Python 字节码。Rust 的 `.rlib`、`.rmeta`，Python 的 `.pyd`、
`.whl`，Node 的 `.node`，以及 MSVC 的 `.obj` 可按项目补充后缀。无后缀的 Go 和原生
可执行文件可能由前缀扫描命中。生成的 JavaScript、源码映射等合法 UTF-8 文本仍需由项目
声明哪些输出路径禁止新增。

诊断绑定文件路径，无行范围。证据包括 `kind`、`extension` 和整个快照文件的字节数 `bytes`。
后缀命中优先于内容命中。大小判定独立执行。若要对已捕获文件产生大小诊断，应将
`max_added_bytes` 配置为低于有效单文件采集上限。超过采集上限时，预检报 `snapshot.file_limit`。

每次检查上限为 10,000 个所选且未豁免的新增文件、32 MiB 实际扫描的前缀字节，并受规则
截止时间约束。耗尽预算会使检查未完成。需要在证据不完整时阻断交付的项目可设置
`required: true`。已完成的 error 违规会令门禁失败。已完成的 warning 仍可能让整体通过。

```yaml
rules:
  no-committed-binaries:
    enabled: true
    required: true
    parameters:
      allow_paths: ["fixtures/packaged-test-tool.jar"]
  oversized-added-file:
    enabled: true
    parameters:
      max_added_bytes: 524288
```

可通过 `rules describe no-committed-binaries` 和 `rules describe oversized-added-file`
查看参数和有效默认值。

## 历史评审信号

`cpp-disabled-test`、`c-ignored-atomic-cas` 和 `workaround-marker` 均按需启用，
默认非必需 warning，复用新增源码行匹配，分别提示禁用测试标记、显式丢弃 C11 CAS 返回值、
临时方案标记。命中要求复核，不证明数据竞争、缺少覆盖或跟踪记录。
补充原因或跟踪单不会消除仍存在的标记诊断。CAS 规则覆盖 C/C++；禁用测试规则覆盖 C++ 扩展名，
不含被分类为 C 的 `.h`。临时方案规则覆盖受支持源码语言，不扫描 Markdown。
注释和字符串可能命中，多行或间接调用可能漏报。
具体定义与覆盖参数见[随包规则指南](../../../skills/qualitygate-cli/references/builtin-rules.md#historical-review-signals)，
配套使用见[知识包流程](../01-user-guide/06-schema-guided-repository-rules.md#公共审查知识包)。

C++ gtest 命名本批延期：缺少可靠的测试实体提取。正则本身可以表达 `_when_`；缺口在实体提取，
不是正则语法。`test-naming-strict` 保持现有 Java 范围。

### 测试方法识别

内置命名、参数化检查与项目规则的 `test_method` 选择器共用快照证据。以下约定用于筛选候选测试，
实际执行情况由测试运行器报告确认。

| 语言 | 识别条件 |
| --- | --- |
| Java | 已识别的 JUnit 或 TestNG 注解，以及由同文件或快照中其他 Java 文件定义的组合注解。局部注解声明和显式导入优先于短名推断。组合注解不会给方法补造标记。 |
| Python | 函数名或方法名以 `test` 开头，且未嵌套在另一函数内。装饰器归入声明范围。用策略限定收集路径。 |
| Rust | 函数带 `test`、`rstest` 或 `test_case` 属性，支持带路径的属性和属性之间的注释。 |
| Go | `_test.go` 中的顶层 `Test` 函数，后缀首字符不能为小写。只接收一个通过普通、别名或点导入绑定的 `*testing.T`，无类型参数和返回值。 |
| TypeScript 与 JavaScript | 已识别的 `test`、`it` 调用使用字符串或模板标题。支持从 `vitest`、`@jest/globals`、`node:test`、`bun:test` 静态导入或使用字面量 CommonJS 绑定。可识别导入别名、`suite['test']` 这类字符串键和带默认值的解构。动态键和仅类型导入不作为框架绑定证据。`.test.`、`.spec.` 文件和 `__tests__/` 目录中也识别未被遮蔽的全局调用。 |

只改 TypeScript 标题会保留方法体身份，原测试仍在时新增的副本仍算新增。缺少当前文件或应有的
基线内容会让选择结果标为未完成。Java 为每侧快照分别建立顶层注解索引，查找范围包含测试路径之外的定义。
支持局部声明、显式导入、同包、通配导入和全限定名。实际引用有歧义时检查未完成。
方法的检查范围仍受变更选择器限制。外部依赖和其他文件的嵌套类型不在索引范围内。

使用可选的[运行器清单](03-projects-and-tool-reports.md#运行器清单)核对动态注册点、参数化实例及生产者提供的执行结果。

## 项目规则协议

版本 1 YAML 规则包声明身份、适用范围、来源审核、实体、断言、消息与资源边界。断言可要求或禁止
有界文本，也可要求匹配实体集合非空，但不能执行任意代码或静默扩张能力。

下表说明 v1 契约字段。抽取、验证、生成与独立采用步骤统一见
[编写教程](../01-user-guide/06-schema-guided-repository-rules.md)。

| 契约字段 | 含义 |
| --- | --- |
| `schema_version`、`id`、`version` | 协议版本与稳定规则身份。 |
| `source` | 仓库相对文档、精确章节及 `rules source` 返回的 digest。 |
| `language`、`applies_to` | 显式语言和路径/provenance scope。 |
| `requires_capabilities` | evaluator 必须具备的事实；缺失时结果为 incomplete。 |
| `when` | commit、file、test、comment 或 import 的封闭 subject/change selector。 |
| `then` | 支持的名称、文本、marker、dependency、count、required-path、line 或 word assertion。 |
| `binding` | 需要追溯时使用的 annotation、comment 或 Git trailer 类型化关联。 |
| `fix` | 从同一来源条款推导的可执行修复说明。 |

### 语言适配器能力

V1–V4 项目规则使用下表中的小写语言名。显式列出的每种语言都必须具备声明的每项语法能力。
V3/V4 的 `sources` 中，每个命名来源按自身声明校验。

| `language` | 项目规则识别的扩展名 | `test_methods` | `annotations` | `comments` | `imports` |
| --- | --- | --- | --- | --- | --- |
| `java` | `.java` | 支持 | 支持 | 支持 | 支持 |
| `python` | `.py` | 支持 | 支持 | 支持 | 支持 |
| `typescript` | `.ts`、`.tsx`、`.js`、`.jsx`、`.mjs`、`.cjs` | 支持 | — | 支持 | 支持 |
| `go` | `.go` | 支持 | — | 支持 | 支持 |
| `rust` | `.rs` | 支持 | 支持 | 支持 | 支持 |
| `shell` | `.sh`、`.bash` | — | — | 支持 | — |

例如，需要 `imports` 的规则可以同时选择 Java 和 Go，需要 `annotations` 的规则可以同时选择
Java 和 Rust。在任一声明中加入 Shell 都会导致校验失败。省略 `language` 或使用空列表时不按语言
过滤，求值器仍会检查每个选中语法文件的能力。

`files`、`commits`、`dependency_resolution` 和 `external_provenance` 遵循各自的证据契约。
C 和 C++ 有独立的内置检查与外部报告支持。Shell 专项内置规则可通过受支持的 shebang 识别无扩展名脚本。
项目规则按扩展名选择语言。

### 结构化 Schema 契约

project-rule JSON Schema 是 CLI、Skill、生成、校验及不可变策略加载共享的可执行序列化契约。对象通过
`additionalProperties: false` 闭合；条件分支把每种 entity 与必需 capability 关联，并限制完整文件
清单、marker binding 和 dependency evidence 等字段组合。

`rules schema` 导出运行时副本，匹配版本的 Skill 在
`references/schemas/project-rule.schema.json` 携带同一份 Schema。两份 JSON 解析后相等只证明协议兼容，
不代表来源获批。CLI 还会执行 Rust regex/glob、受限路径、唯一身份、精确来源章节 hash、capability
组合和有限预算等语义校验。

### 从校验报告定位错误

运行 `qualitygate rules validate candidate.yaml --format json`，查看
`files[].issues[]`。校验完整且声明非法时，命令返回 `decision: fail`。
`stage: semantic` 表示规则含义有误，`schema_path` 为 `null`。
`instance_path` 使用 JSON Pointer 指向候选中的字段，数组从 0 开始编号。
例如，`/sources/imports/language/1` 指向具名来源的第二种语言，
`/assertion/predicate/pattern` 指向 V4 谓词的正则。文档级错误可以使用空路径。
修正后再次校验，校验本身不会把规则加入策略。

`then.min_count` 不能大于 `then.max_count`。`then.required_paths` 最多列出 256 个
互不重复、已规范化的仓库相对路径。这里要求字面文件名，通配筛选写在 `applies_to.paths`。
直接构造 Rust 规则时也会检查这些约束，非法输入会阻塞求值。

## 选择规则协议

Qualitygate 1.0.0 保留 v1/v2 兼容性，并正式发布 V3 命名集合与词法 lambda。
CLI 版本和规则的 `schema_version` 是独立概念。已发布的 0.5.9 二进制没有声明
`rules.operators.v3`；使用 V3 时安装 1.0.0，并在编写前查询实际运行时能力。

| 规则格式 | 由匹配 CLI 导出 | 使用场景 |
| --- | --- | --- |
| v1 | `rules schema --format json` | 固定的文件、文本、命名、标记与依赖断言。 |
| v2 | `schema operator-rule` | 对选中实体集合求值的类型化有界表达式。 |
| v3 | `schema operator-rule-v3` | 命名事实集合、词法 lambda 变量与标量转换。 |
| v4 | `schema operator-rule-v4` | 有类型的生产者事实、精确十进制和源码集合。 |
| 混合包 | `schema project-rule-family` | 校验包含 v1 至 v4 的规则包。 |

```bash
qualitygate --version
qualitygate capabilities --format json
qualitygate schema operator-rule-v3
qualitygate schema project-rule-family
```

实际能力、导出的 Schema 和来源绑定必须匹配所选协议。仍适用的 v1/v2 规则可以保留原格式；
只有新要求需要 V3 能力时才迁移，CLI 升级本身不要求改写规则。

## V2：有界表达式

能力 `rules.operators.v2` 引入带必需类型化 `expression` 的 project-rule `schema_version: 2`。
现有 v1 Schema 与语义保持不变。通过 `schema operator-rule` 导出新契约；默认 `rules schema`
仍描述 v1。[打包算子参考](../../../skills/qualitygate-cli/references/operators.md)提供完整操作集、示例、预算及编写流程。

### 表达式语义

表达式通过布尔组合、`all/any/filter/count`、类型化比较、成员判断及正则，组合已有文本/AST 实体事实。
字段只能是谓词当前实体的 `name`、`text`、`path`；不运行任意代码或动态字段。
原有固定断言继续叠加生效，包括声明保留和依赖检查。表达式集合仅包含规则选中的触发实体，
不增加 adapter 本身不具备的语义知识。

V2 至 V4 在校验时检查全部分支以及变量所绑定来源的字段。提交记录可读 `name` 和 `text`，
没有 `path`。即使当前没有提交，读取 `commit` 的 `path` 也会被拒绝。
事实采集必须先完整完成，声明的依赖/来源事实需保持绑定。
完整空集合有明确语义：all 为 true、any 为 false、count 为零；要求至少一个实体时显式增加计数。
解析失败、事实缺失和预算耗尽保持未完成。即使算子未完成，之前固定断言发现的违规仍保留。

### 求值预算与报告

每次求值的嵌套操作共享预算：256 个节点、深度 16、50,000 个实体、32 MiB 事实、100,000 次操作、
32 MiB 字符串扫描及 30 秒截止时间。字面量与正则编译还有独立严格上限。
布尔短路不能隐藏声明来源的不完整事实或绕过类型校验。原有采集预算仍生效，不引入通用代码执行环境。

主集合与所有命名来源共享同一采集截止时间、实体数量和字节额度。选择器在复制规则事实前
预留额度；语法解析与实体匹配继承剩余时间。预算耗尽时检查保持不完整，并保留已经确认的
固定断言违规。

Schema 1、2、3 的事实采集均限制为 50,000 个实体、32 MiB 和 30 秒，包括未传入外部预算的选择器。
字节包含归一化名称、文本、路径和保留的标记声明；同一声明绑定到多个主体时，每个保留副本分别计量。
Schema 3 命名来源继续与主集合共享额度。

报告保留原有快照、策略和来源审查绑定。完成求值时输出操作/扫描统计；条件为假产生集合级违规。
混合编写包标识可导出的 Schema 家族及每个规则文件的实际契约。
Schema 合法、本地来源审查、独立策略批准及解释是否充分仍是不同的保证。


### 编写并验证表达式

先确认 `capabilities` 包含 `rules.operators.v2`，再导出 `schema operator-rule` 获取完整 v2 形状。
以下片段要求至少选中一个实体，且每个名称都符合模式。需要配合 `when.entity: test_method`、
`test_methods` 能力、身份、来源绑定及其他必需字段：

```yaml
expression:
  op: and
  args:
    - op: compare
      left: {op: count, input: {op: entities}}
      relation: ge
      right: {op: number, value: 1}
    - op: all
      input: {op: entities}
      predicate:
        op: matches
        value: {op: field, name: name}
        pattern: '^test_'
```

将完整规则保存为 `candidate.yaml`，执行 `rules validate candidate.yaml`，再在获准编写流程中运行
`rules generate --input candidate.yaml`。V1 拒绝 `expression`；生成不会启用规则。

## V3：命名来源与词法 lambda

`rules.operators.v3` 提供独立的 `schema_version: 3` 契约，通过
`schema operator-rule-v3` 导出。V1/V2 语义及 `schema operator-rule` 保持不变；
family Schema 包含受支持版本。使用匹配的预编译 qualitygate 即可，不需要安装 Rust、Node.js 或 Python。
使用前通过 `qualitygate capabilities --format json` 确认包含 `rules.operators.v3`；
版本号相同本身不能证明支持 V3。

Python 与 Node.js 项目使用相同的 YAML/JSON 表达式，通过 `applies_to.paths`、来源选择器
和字符串操作配置文件扩展名及对应约定。仓库快照仍需要 Git。Lambda 函数体是声明式表达式，
不执行 JavaScript/Python 回调；配置的命令检查仍需要对应工具与运行时。
Unix 集成测试在 `PATH` 仅保留 Git 时验证规则校验和 full 执行，覆盖缺失对应文件与规则来源过期。

规则可以声明多个独立选择的事实集合、绑定变量、引用外层实体，并组合标量 `map`、`distinct`、
`contains`、`subset`、`difference`、`concat` 和字面量替换。全部声明来源必须完整且绑定同一快照；
缺失事实不能当成空集合。顶层触发与固定断言语义不变。命名文件来源可显式包含未修改的上下文，
但不扩大已采集快照或绕过排除策略；AST 全量选择仍不支持。

[完整 V3 参考与源文件／测试对应示例](../../../skills/qualitygate-cli/references/operators-v3.md)
定义类型、来源、变量作用域、物化预算和诊断。文件对应检查只证明文件关系；行为证据仍由配置的测试
及适用时的 `test_effectiveness` 提供。qualitygate 的职责仍是规则化与规则执行。

V3 与 V4 新增三个操作。使用前请在运行时能力中确认
`rules.operators.anchored-replace.v1` 与 `rules.operators.difference.v1`。
两版 Schema 的摘要均已变化，校验候选规则前应重新导出对应 Schema。

- `replace_prefix` 只替换一次开头，`replace_suffix` 只替换一次结尾。未匹配时返回原串。
  两者和原有 `replace` 都要求字面量 `from` 非空，允许 `to` 为空。只有 `replace` 替换全部匹配。
- `difference(left, right)` 返回左侧独有的标量，去重并保留首次出现顺序与来源。
  可以检查其数量是否为零，也可用 `subset` 要求右侧覆盖全部左值。
- 两种集合运算遇到缺项时，V3 的 `metadata.expression` 或 V4 的 `metadata.assertion`
  会包含 `missing_items`，给出总数、省略数以及整次求值的前 16 个样本。
  `subset` 按缺失的左值出现次数统计。只有路径及直接替换所得的路径显示值预览，
  最长 1,024 个 Unicode 标量。根表达式为假时仍汇总为一条诊断。内部样本本身不会触发违规。

`distinct`、`subset`、`difference` 使用有界标量索引减少重复的逐对比较。不同值较少时保持线性处理，
一般集合使用稳定排序和精确比较；索引存储、比较、字符串扫描与索引移动都消耗既有共享预算。
`distinct` 保留首次出现顺序及原始来源。少量子集查询直接扫描，避免为大右集合额外排序。
后缀替换可能改变顺序，因此 V3 和 V4 按映射后的值建立索引，较大的索引可复用已确认有序的开头。
两边大小相近且右边有序时，首次做二分查找。后续先尝试上次位置及其后最多四项，再对剩余区间做二分查找。
若需回到更早的位置，就停用相邻探测。
这样可以避免为了核对左侧顺序而额外扫描重复的长字符串。所有比较与扫描均计入原有预算。
集合操作数仍完整求值。空左集合可跳过建索引，仍需核对超时。
更大的输入仍可能耗尽预算，此时结果保持未完成。

例如，逐个检查文件路径是否出现在文档路径中，可用 `all` 的谓词 `contains`，
用 `map` 从文档来源直接读取 `path`，查找值取当前文件的 `path`。V3 与 V4 都能在一次循环中
只读取一次这列值。条件是 `contains` 直接作为 `all`、`any`、`filter` 的谓词或 `map` 的主体，
列来自未过滤的 `entities` 或命名来源，字段取自映射的当前行或该行的显式变量。
若列依赖外层变量、筛选或计算，就逐行重新求值。每次查询仍计算查找值，保留各行的绑定和假值观测。
操作数和扫描字节数反映实际工作量。缺少必需字段或超出预算仍会阻止裁决。

## V4：类型化工具事实断言

开发版 runtime 提供 `rules.operators.v4` 能力及 `schema operator-rule-v4` 导出。
V4 使用 `assertion` 和 `fact_sources`，保留 V1–V3 既有操作语义。
工具来源显式绑定 producer 依赖、事实 schema、project/target/configuration 和测量定义。
字段类型封闭；整数与有界规范十进制精确比较，不将字符串转数字，不隐式换算单位。

Producer pass 表示完整采集；消费规则可依据同一集合判定阈值 fail，多条规则可在一次运行内复用。
缺失、过期和未完成事实阻断消费者。克隆采集筛选必须覆盖 source 声明的集合范围；
完整空集合保持正常的 all/any/count 语义。工具支持与执行完成均不证明所有设计原则已满足。

只有在对应的 `fact_sources` 声明中给出 `target` 或 `configuration`，才能读取相应字段。
声明 `configuration` 时还必须给出 `target`。表达式和筛选条件都不能跳过证据核对。

工具事实 v1 的两类报告都要求 `minimum_lines` 至少为 1，`similarity_floor` 必须是
0 到 1 之间的规范十进制值，含两个端点。省略时分别取 1 和 0。传入空指标报告也要满足这两个条件。
在 Rust 范围内，声明文件中的每个受支持函数都必须出现在清单中。
指标记录须对每个函数、每个已声明指标恰好给出一次观测。克隆采集的相似度下限和最小节点数
都为零时，满足最小行数的函数之间必须包含全部无序对。Dryer 只报告文件和行号，
若某个端点同时匹配两个函数，结果为证据不完整。以上核对发生在消费规则筛选记录之前。
因此，缺失函数、重复指标或越界位置都不能形成通过或违规裁决。

[V4 参考与示例](../../../skills/qualitygate-cli/references/operators-v4.md)说明字段、
精确十进制、筛选边界和工作预算。须使用匹配的 runtime；文档不会升级已安装的旧包。

## 报告、文件契约与规则评估

分析器棘轮属于 command check，会在基线与当前两个不可变快照上归一化报告。file contract 可覆盖
声明的完整文件清单，包括配置要求的未改动 owner/test 文件。二者都不应伪装成新内置规则。

规则评估区分可由有界文本/结构证据表达的提案，与依赖类型、数据流、控制流、生命周期、依赖解析或
人工判断的提案。不支持的语义规则应保留为能力缺口，不能用误导性的正则近似。规范来源审核应把
外部文档的准确章节映射到可执行行为，并保存来源摘要、审核人、日期和已知差异。

实现分派、lint 复用、diff/实体匹配及各算法的技术原理见
[规则引擎实现](../03-architecture/06-rule-engine-implementation.md)。

---

[上一章：CLI 命令](01-cli-commands.md) · [全书目录](../README.md) · [下一章：项目与工具报告](03-projects-and-tool-reports.md)
