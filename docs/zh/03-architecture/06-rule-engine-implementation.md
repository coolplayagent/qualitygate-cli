# 规则引擎实现

[English](../../en/03-architecture/06-rule-engine-implementation.md) · [本卷目录](README.md) · [逻辑视图](01-logical-view.md)

目录规则同时具有公开 ID 和 `implementation` ID。公开 ID 保持策略与诊断稳定；implementation ID
从封闭集合中选择一个 Rust evaluator。配置层在执行前拒绝未知参数、错误类型、不支持的语言、非法
glob/正则及不安全组合。适配器创建 pending 结果、验证所需事实、分派 evaluator，再标记 complete
或 blocked。未知实现或能力缺失绝不会变成空通过。

规则目录校验声明与参数。内置规则根据 implementation ID 分派到具体算法。
自定义规则引擎执行选择器和版本化断言。应用层准备事实后调用相应入口。
两个入口共用报告构造函数，沿用既有诊断指纹格式。

| 修改内容 | 源码位置 |
| --- | --- |
| 规则参数或校验 | [参数契约](../../../src/qualitygate/rule_catalog/parameters.rs) · [内置规则校验](../../../src/qualitygate/rule_catalog/builtin_validation.rs) |
| 具体内置实现 | [内置规则分派](../../../src/qualitygate/builtin_rules/dispatch.rs) |
| 自定义选择器和断言求值 | [自定义规则入口](../../../src/qualitygate/rule_engine/custom_rules/mod.rs) |
| 事实绑定与求值分派 | [应用层规则分派](../../../src/qualitygate/gate_execution/rule_dispatch.rs) |
| 诊断构造 | [共享报告模型](../../../src/qualitygate/report_evidence/report.rs) |

算子组合与面向使用者 Agent 的契约扩展了这一证据模型，其已实现边界和宿主职责见
[规则能力与 Agent 行为契约](07-rule-capabilities-and-agent-contracts.md)。

## 渐进精度架构

Qualitygate 使用足以诚实支撑规则的最低成本证据层，同时显式披露层级和边界：

```text
L0  快照与文本信号
    换行、提交元数据、新增文件/新增行模式
                         ↓ 需要更强证据时升级
L1  tree-sitter AST 与规范实体
    测试、注解、import、注释、范围和 base/head 身份
                         ↓ 语法不足时引入生态事实
L2  项目、编译器与原生工具语义
    模块、已解析依赖、bytecode usage、lint/report 证据
```

系统禁止从 L2 静默回退到 L1，或从 L1 回退到 L0。AST 无法解析、必需项目事实或 lint producer
缺失时，检查保持 incomplete。快速文本检查只声明审查信号；声称结构的规则必须消费解析节点，声称
依赖语义的规则必须消费生态证据。这是准确性的核心契约。

当前 tree-sitter 为 Java、Python、TypeScript、Go、Rust 与 Bash/Shell 提供共同结构基础。适配器把
语言树转换成规范测试、注解、注释、import、symbol 和精确 range；base/head 实体匹配再区分新增、
修改、移动与歧义复制。未来可以把更多文本规则迁移为 AST predicate，而不改变 gate/report 协议。
增强准确性应增加经审核 query 与类型化 capability，不能把正则包装成 AST，也不能把 tree-sitter
本身无法提供的类型/数据流事实写进结论。

## 实现类别

| 类别 | Implementation | 技术输入与功能 |
| --- | --- | --- |
| 快照元数据 | `line-ending`、`commit-message`、`diff-size` | 捕获字节、选中提交主题和新增行总数。 |
| 新增文件字节 | `artifact-hygiene` | 文件名最终后缀、有界内容前缀和捕获的完整文件大小。 |
| 新增文件文本 | `file-pattern`、`shell-shebang`、`shell-commented-code` | 整个新增文件或 Shell 特定行组；`file-pattern` 使用有界并行。 |
| 新增行文本 | `source-pattern` | 只在 diff 新增源码行匹配经审核的正则信号。 |
| 变更语法 | `language-syntax`、`native-syntax` | 按变更 token 检查 Java、Python、Go、Shell、TypeScript/JavaScript 及 C/C++ 语法。 |
| 语法实体 | `test-naming`、`test-naming-strict`、`parameterized-tests`、`comment-language`、`ai-code-traceability`、`import-boundary` | tree-sitter 实体及其 base/head 身份。 |
| 项目语义 | `test-annotation-dependency`、`used-undeclared`、`module-boundary` | 绑定快照的 Maven/项目事实与编译使用证据。 |
| 项目 DSL | 自定义规则协议 v1 | 有限且经 Schema 校验的实体、文本、marker、文件清单与依赖断言。 |
| 原生工具 | command check 与报告适配器 | 来自现有工具的覆盖率、SARIF、测试、兼容性和 lint 证据。 |

所有类别输出相同 domain diagnostic：公开规则 ID、稳定 fingerprint、可选文件/范围、消息、结构化证据、
修复建议和复验上下文。fingerprint 对规则、文件和实现特定 identity 做摘要，避免文案变化切断同一问题。

## 快照元数据实现

### `line-ending`

evaluator 遍历 head 快照中每个被选中的变更文件；含 NUL 字节的二进制文件不进入文本契约。已有文件
及重命名文件从对应 base 字节推导预期风格，新文件默认使用 LF。实现按字节区分 LF、CRLF、mixed 和
无换行，只报告两种非空风格之间的变化；它既不改写文件，也不读取可变的 Git 用户配置。

已选中的非删除变更缺少当前字节，会阻塞行尾、`source-pattern` 和项目文件检查。需要基线的
比较缺少旧路径或基线字节时也会阻塞。真实删除的文件退出当前清单。项目 `file` 选择器先应用
路径和语言范围，再使用变更文件的查找结果。完整清单中缺少策略要求的路径仍然属于违规。

### `commit-message`

一个经验证的正则应用于快照比较选中的每个 commit 的首行。诊断以 commit OID 作为身份，并保留实际
subject 与模式。若比较范围没有新 commit，结果明确标为 skipped，而不是把空清单伪装成已完成检查。
该实现只验证 subject 形状，不证明作者身份或签名。

### `diff-size`

实现对所有选中路径的 `Change.added_lines` 求和，再与正数 `max_added_lines` 阈值比较，只产生一条
汇总诊断。没有新增行的重命名不会放大计数，删除行也不会抵消新增行。这个指标约束评审体量，不度量
语义复杂度。

## 新增文件与 Shell 实现

### `artifact-hygiene`

实现从已捕获的快照选择范围内标记为 `added` 的路径，并应用 `allow_paths`。最终后缀命中时
产生 `binary_extension`。开启内容扫描且后缀未命中时，最多读取前 4,096 字节，判断是否
含 NUL 或非法 UTF-8。截断的采样末尾与完整文件末尾的残缺字符分别判定。文件大小严格大于
配置阈值时独立产生 `oversized_added_file`。诊断只绑定路径，无行范围，因此二进制文件没有
新增行证据时仍会保留诊断。

每次执行最多处理 10,000 个所选且未豁免的新增文件，并扫描 32 MiB 实际前缀字节。同时遵守
规则截止时间和诊断输出预算。任何预算耗尽都会令结果未完成。快照资源选择和采集限额先于
规则求值。

### `file-pattern`

该实现只选择 change kind 为 `added` 的文件，依次应用语言路由和路径 glob，再扫描每个选中文件的
全部行。显式扩展名映射还覆盖 C/C++。工作通过有界并行 batch 分发；文件缺失或 UTF-8 非法会阻塞
结果，诊断最多 10,000 条。它适用于“新文件不得引入这段文本”，不适用于修改行策略。

### `file-syntax`

`no-print`、`no-os-path`、`no-bare-except`、`no-test-sleep` v2 继续按 `added` 文件、
固定语言和路径筛选。复用单次运行的解析缓存，每条规则仍独立计费。Python 在定义函数的外层
解析参数默认值，在函数体内使用词法绑定。休眠检查覆盖 Python、Go、Java、JS/TS、Rust、
C、C++ 和 Shell。其他文件保留原休眠正则。显式 `pattern` 选择逐行文本匹配。
`metadata.analysis` 给出两种模式各自检查的文件数。语法错误和预算超限阻断判定。

### `shell-shebang`

变更文件依据扩展名或可识别的解释器指令路由为 Shell。只有文件为新增，或第 1 行本身属于新增行时，
缺少 `#!` 才产生诊断。这个增量条件避免脚本其他位置变化时追责未触及的历史首行。实现只验证指令
存在，不证明解释器可用或安全。

### `shell-commented-code`

evaluator 把词法上类似赋值、Shell 控制关键字或命令关键字的连续注释分组。连续至少三行且其中至少
一行是新增行时才报告。跨行 block 状态使它不能等价为单行 pattern。它仍是词法启发式：示例代码
可能命中，其他形态的死代码也可能漏掉。

## 新增行实现

### `native-syntax`

十条内部 C/C++ 规则由 `adapters::native_syntax` 执行。对选中的不可变文件使用 Tree-sitter C/C++
解析，每文件限制 4 MiB、2 秒、最多访问 200,000 个节点；共享规则期限（30 秒）与诊断输出预算仍然生效。
迭代遍历跳过注释及字面量。诊断携带语言、节点类型与完整语法范围，只报告与新增行相交的节点。
头文件 using 指令覆盖新增及修改文件。无效 UTF-8、语法错误、文件缺失与预算耗尽均传播为未完成。

规则识别 goto、直接调用、转换调用节点、delete/this、NULL 表达式、显式智能指针构造及 using 指令。
解析器可能将带括号的 C++ 调用目标识别为类型转换。此时只接受不带指针或类型修饰的已知限定 API 名，
并要求操作数带括号。智能指针只匹配首个实参的直接分配，变更范围按当前变量的声明符和共享类型确定。
数值对象宏的替换内容按单一字面量表达式解析，支持符号、括号和尾随注释。成员调用及其他命名空间的
同名 API 被排除；符号解析、别名、预处理与条件分支求值不在能力范围内。只接受固定语言范围与路径
glob 参数，不允许正则覆盖。

### `language-syntax`

[语法规则入口](../../../src/qualitygate/builtin_rules/language_syntax.rs)在扫描前解析一次公开 ID，
确定语言，并选定调用目标或一组语法节点及其匹配算法。匹配算法决定需要哪些绑定证据。
即使没有选中文件，未知 ID 和错误的语言配置也会阻塞执行。诊断和指纹仍使用公开 ID。

`builtin_rules::language_syntax` 基于不可变快照检查 36 条 Java/Python/Go/Shell/TypeScript 规则。
`syntax::review` 负责有界解析和变更 token 遍历；`language_bindings` 负责文件内 Go 导入、Java 接收者及
TypeScript 作用域；`language_shell` 解码静态命令操作数，不执行展开。
注释和字面文本不触发诊断，插值中的执行表达式仍受检查。证据记录语言、节点种类和局部绑定边界。
固定语言校验拒绝正则覆盖。每个选定文件最多 4 MiB、200,000 工作步骤和两秒，
同时受共享内置规则时间及输出预算约束。解析错误、无效 UTF-8 和超限均报告未完成。

143 条内置定义共用 21 个实现 ID，其中 67 条使用 `source-pattern`，36 条使用
`language-syntax`，10 条使用 `native-syntax`，各 4 条使用 `file-pattern` 和 `file-syntax`。
自 v1.9.0 以来迁移了 19 条变更代码规则和 4 条新增文件规则，仍由项目策略选择启用。

`py-no-global-in-function` 只选择有语法标记落在变更行的 `global_statement`，
复用 `python_calls::scope` 定位最近的词法作用域，无需构建调用索引。
`def` 与 `async def` 的函数体都属于 `function_definition`。控制流块沿用所在的作用域。
类体即使嵌在函数内也有独立作用域，类方法则重新进入函数作用域。
诊断以整条声明的字节范围标识位置，同一行的两条声明各有独立指纹，跨行的单条声明只报一次。
是否发生赋值不影响判断。

诊断展示完整结构，触发范围可以更小。Python 链式比较只检查涉及 `None` 的相邻等值比较，
SQL 格式化只复核调用目标或首个参数的变化，仅修改后续绑定参数不会重新报告旧问题。
TypeScript 宽松相等比较要求运算符有变更，Python 可变默认参数要求默认值有变更。
Java 无参调用以调用节点为依据，大小写转换仅在方法名或参数列表有变更时触发。
弹窗与动态求值规则只检查从调用目标到左括号的变更。Python 索引按定义时的外层作用域
解析默认值、简单别名与同名遮蔽。先登记局部名称，再按外层到延迟执行体的顺序解析别名，
同一组内保留源码赋值顺序。对一层名称与等长元组或列表的解包，按右侧各项的源码位置解析值，
到赋值结束时才写入全部新绑定。稀疏和完整遍历使用相同的配对逻辑。来源不明或有星号展开时
只登记名称。类体执行后才绑定新类名，生成器表达式的首个可迭代对象立即求值。
Python 索引区分 `tempfile` 模块与其中的 `mktemp` 函数。

`language_bindings` 按名称和作用域记录 Go、Java 及 JavaScript 隐式 `arguments` 最早可见的声明。
查找只遍历引用位置的祖先节点，`arguments` 在所属函数处停止。同级函数中的声明不增加查找步骤。
Go 包引用与休眠检查在完整解析和首次遍历后保留导入、绑定声明、调用与候选引用，包括点导入带来的裸名称。
未导入 `unsafe` 时，跳过为识别其引用而重复查询选择器的步骤。`go-os-exit` 优先定位到变更的导入，
保留原导入时则定位到变更的调用。

`typescript_calls` 一次解析弹窗、`eval`、`Function` 和定时器。先登记局部名称，
再解析赋值和第一层对象解构。分开记录局部名称和已知全局函数的赋值历史。
通过全局对象别名改写静态成员与改写未被遮蔽的全局函数名相互可见。已保存的别名保留赋值当时的值。
赋值目标外的括号不影响识别。删除全局对象的静态属性后，该属性失效。对逗号表达式求值的
`delete (0, window.eval)` 会保留该属性。
条件写入使外层旧值失效，延迟执行的函数采用外层最后可见的绑定。
构造调用从 `new` 开始判断，包括关键字与目标被换行或注释分开的情况。
例如在 `Build(raw).bind(null)` 的上一行新增 `new`，诊断范围从关键字到 `Build(raw)` 结束，
后续的 `.bind(null)` 不属于构造调用。定时器要求首个参数为已知字符串，触发范围到该参数末尾。
Java 索引用字段、形参、文件内类、显式转换和简单
初始化表达式判断线程接收者。浏览器全局名也要核对文件内同名绑定。
详见[规则边界](../02-reference/02-rules.md)。

Python 裸异常处理只核对直到冒号的头部 token。Java 空捕获块内没有可执行语句。
遇到 `return`、`throw`、`break` 或 `continue`，检查器沿祖先向上查找到最近的 `finally`、
内部跳转目标或方法等执行边界。变更 `finally` 关键字会复核已有退出语句，诊断指向该退出语句。
对沿途每个受保护块，逐项排除同一 `finally` 内已由处理器覆盖的异常类型。文件内继承环会
终止推断。未知抛出仍然报告，除非处理器能捕获全部异常。对 `throw make()` 和
`throw this.make()`，只追踪最近类中名称唯一、不可动态重写且仅含 `return new T();` 的方法。
两次调用都必须无参。其他方法返回值和外部类型层次仍需另证。

只有 Python 可变默认值规则会标记直接返回可变字面量的本地工厂函数，沿词法索引传播别名，
核对调用参数，排除返回表达式中含 `yield` 的情况。通用调用缓存不保留此规则专用的标记。

### 单次检查内复用解析结果

`source_analysis::syntax::Cache` 按路径、内容摘要和语言保存完整的审查语法树，路径区分
TSX 与 TypeScript。结构事实、调用点、原生语法位置和语法树共用 4,096 个条目与 32 MiB 的估算保留预算。
语法树按源文件字节数和后代节点数估算，进程实际内存还包括其他开销。过大的条目仍然检查，
但不保留。解析失败或经 Shell 特例恢复的语法树不能用于其他规则。只有完全相同的变更范围才可复用
已完成的变更调用分析。每条规则独立核对范围、截止时间和诊断预算。叶子位置按源码有序，同一变更行上的多个
token 共用一次行号查找。目标节点类型固定时，匹配器只保留候选节点及其子树中变更的叶子，
包括嵌套插值中的代码。被筛掉的匹配步骤仍计入原工作量上限。词法绑定和 Shell 检查保留各自作用域所需的上下文。

对于新增文件，`no-print`、`no-os-path`、`no-test-sleep`、`py-eval-exec` 和 `py-tempfile-mktemp` 按路径与内容摘要共享已完整解析的
Python 调用。保存目标类型、源码范围和跨行调用目标的左括号结束位置，五者采用相同的遍历与绑定工作量上限。
绑定历史先按名称查找，再按作用域和源码位置查找。索引中没有该名称时，直接应用未绑定名称的规则。
函数内仅带注解的局部变量仍占用名称。存在绑定时，继续按作用域查找并处理 `global` 和 `nonlocal`。
若调用目标的起始行有变更，可直接使用已缓存的调用位置，语法树被逐出后也无需重新解析。
调用目标跨行且首行未改时，仍按实际变更的 token 复核，排除注释。
新增文件规则各自检查范围。未完成的解析、选中行和诊断均不进入该数组。
可变默认值规则仅在遇到变更的调用时单独建立名称索引，字面量无需查找名称。

对于修改过的 Python 文件，`py-eval-exec` 与 `py-tempfile-mktemp` 仍在解析全文后校验语法。建立绑定索引时可在最后一处变更
所在的顶层语句结束后停止。若变更涉及函数、lambda 或生成器表达式，后置定义可能影响调用，需查到文件末尾。

变更不超过 64 行时，这两条规则与四条 TypeScript 调用检查可从涉及这些行的完整顶层语句出发。
语法树超过 100,000 个节点时启用。达到 25,000 个节点且根节点至少有 64 个具名子节点、
平均每行变更至少对应 16 个具名子节点时也启用。TypeScript 还查看相邻语句以识别跨行构造，
并查到文件末尾以确认后置声明。若没有候选调用，跳过名称搜索。其余情况按调用目标名称查找，
跳过调用目标、实参和赋值右侧的简单读取，继续检查同一语句内的写入，包括实参内的赋值。
只追踪所需名称的赋值来源，每条赋值关系最多展开一次，循环引用也能终止。
TypeScript 先确定调用目标，只有定时器需要继续追踪首个参数，两个阶段共用同一份预算。
排除嵌在更长 ASCII 标识符中的子串。注释和无法确认的 Unicode 边界可能使收集范围扩大。
按源码顺序处理收集到的语句，最终由语法和作用域判断调用。每个名称的搜索按每 128 字节一步向上取整，
另外计算命中和语法分析的工作量。
时间、字节和工作量上限保持不变，名称密集或工作量过大时仍可能未完成。

对于修改过的 Python 文件和四条 TypeScript 检查，单独的表只保留变更调用的操作类型、原始字节及行范围。
键包括路径、语法、文件内容摘要与排序后的完整变更行集合摘要。超过 65,536 个变更行时照常计算，跳过结果保留。
完整分析得到的空集合也可复用。失败的遍历、借用的语法节点、规则配置和结论均不会进入该表。
该表计入现有保留预算，语法树过大时后续规则仍能复用调用点。

这六条调用检查与十条原生语法检查每条最多使用 4 个工作线程。选中至少 16 个文件，或至少 2 个文件合计达到 128 KiB 时，可并行检查。
根据最大文件大小进一步限制并发，同时处理的源文件内容最多 4 MiB。
总量达到 128 KiB 且文件大小不同时，在快照次序上划分连续批次，二分查找单批字节量上限的最小可行值。
每次试探按顺序装满批次，计算需要的线程数。仍有空余线程时，拆分文件数最多的批次，保持错误选择次序。
各线程在暂存诊断前扣减同一份输出预算。
批次全部成功后按快照文件次序合并，任一文件失败都会使检查未完成。

C 和 C++ 检查跳过注释和字面量内部，记录完整遍历总数。候选节点的前序位置分七组保留，
其中调用与类型转换共用一组。逐组核对不可变语法树中的位置，按十种语法目标分别保留诊断定位所需的
节点类型、字节与行区间，以及变更 token 的检查步数。只有路径、语法、内容和变更行集合均相同
才可复用这些记录。空结果也以完整解析为前提。即使语法树被逐出，位置记录仍可独立复用。
前序位置和目标记录两类数组都按分配容量计入保留预算。每条规则承担完整遍历和本组的变更 token 工作量。
若某一组超出上限，其消费者报告未完成，其他组仍独立判断。核对变更时先计入当前节点，
若范围不含变更行就跳过子树。对象宏仅保留替换文本的位置和选择开销。宏规则独立解析表达式，
只有数值宏才计入对应的变更 token 工作量。

### `source-pattern`

builtin 声明的语言与可选 `language_scope` 元数据共同提供发现/校验契约。固定 scope 保留语言顺序
及精确模式 key；`security-sensitive-api` 显式使用 `subset`，合并默认值后须至少选择一个声明语言。
空列表不能将 `all` 模式变为无限定扫描，更改 source-pattern 规则名也不会移除声明的语言约束。
仅 `source-pattern` 和 `language-syntax` 内置定义可声明 `diagnostic: {message, fix}` 字面文案。
加载目录与执行规则时共用校验逻辑，要求两个字段均非空白且各不超过 4,096 UTF-8 字节，
拒绝未知字段和其他实现。策略参数不能替换该元数据，缺省使用通用文案。
配置兼容访问器为旧冻结定义保留原有两种特殊范围及三条审查文案，不改写其序列化字节；check 和
selfcheck 使用相同的有效元数据。文案变化不会改变诊断 fingerprint。

每次评估 `language-syntax` 时，引擎只计算一次配置中消息和修复建议经 JSON 转义后的内容字节数。
两个字段都与配置一致时，各工作线程逐条计入这部分字节，并按实际序列化结果计量其余字段。
任一字段变化时，线程重新计量整条诊断。所有线程在保留诊断前都从同一份预算中预留空间，
字节数包含字符串引号和数组分隔符。

`source-pattern` 面向成本低、可审核的信号，例如直接 API 调用、可疑选项或禁用 marker。它明确不声称
具备 AST、类型、控制流或污点语义。

1. 必须配置 `prohibited_patterns`，key 为 `all` 或支持语言。允许 1–32 个语言项，每项 1–32 个
   互不重复的正则，每个 1–512 字节，并在配置验证时编译。可选 `paths` 是仓库相对 glob，
   `languages` 限制路由。内置规则的声明定义固定 scope；C-family 显式使用文本 C/C++ 路由。
2. 运行时按顺序遍历快照 change map，应用快照与规则路径过滤，忽略删除文件；其他选中变更文件必须
   存在于捕获快照。
3. 根据路径和支持的 shebang 识别文本源码语言。选中字节必须是 UTF-8；不支持文件被忽略，非法文本
   会阻塞检查，而不是产生空扫描。
4. 每条规则按语言合并一次 `all` 和当前语言正则，按声明顺序去重。用单向游标按序访问
   `Change.added_lines`，读到最后一个新增行即停止。缺失行号会阻塞检查。快照比较按 LF
   切分原始字节并保留行尾，独立 CR 不会增加行号，不同的非法字节也不会被替换为同一字符。
5. 命中记录语言、精确正则和单行 range；identity 来自路径、行号与正则。同一行命中多个模式时可
   有意产生多条独立诊断。
6. 单次评估最多 30 秒、1,000,000 个新增行，以及 10,000 条/8 MiB 紧凑 JSON 诊断；
   worker 共享预算且保留发现前先占用额度。任何限制超出都阻塞为 incomplete，
   不会截断后伪装成通过。

注释、字符串、声明和不可达代码可能命中，多行或间接行为也可能漏报。因此它是审查信号，不是漏洞或
缺陷证明。误报成本较高时，应迁移为 AST entity/query，或复用语义 lint。

## AST 实体实现

实体收集会在路径过滤前解析完整变更的 base/head，依次匹配同路径 symbol、带名称的移动 body、再到
body digest。multiset 算法避免重命名被误判为新增，并标记重复实体歧义。解析共享 deadline，最多
50,000 个测试实体。import 规则只检查与新增行相交的解析范围；注释和测试规则操作类型化 range，
而不是任意文件文本。

`syntax::tests_in_source` 按源码顺序收集候选，再解析导入和声明。每次发现为两侧 Java 快照分别按需建立一次顶层注解索引。
缓存键包含全限定名与推导类型映射的摘要。仅对候选注解文件完整解析，队列在局部和跨文件声明间传播测试类型，
循环引用也会终止。若 `@` 和 `interface` 在同一行被空白或注释分隔，且关键字前有水平空白，可保持注释、
标识符位置不变重试。仅在整棵树通过解析且对应位置都是注解声明时接受。推导结果与实际声明的标记分开保存。
索引最多核对 32 MiB 候选文件、8 MiB 键、50,000 个声明和 200,000 步。
TypeScript 注册名和隐式 arguments 复用作用域与解构规则，方法体摘要排除注册标题。
缺少当前文件或必需的基线文件会阻塞匹配。具体条件见[测试方法识别](../02-reference/02-rules.md#测试方法识别)。

[运行器清单](../02-reference/03-projects-and-tool-reports.md#运行器清单)由执行层核对工具版本和输入完整性，
在阻塞工作线程中按快照源码的声明索引关联新生成的报告。实例证据与原始报告、执行统计分别保留。
注册点或必需实例缺失时仍判未完成，已观测的失败单独保留。

### `test-naming`

该实现使用感知测试框架的解析实体，并只评估 base/head 匹配后被归类为新增的实体。它选择配置的
逐语言正则或语言默认值，并把诊断绑定到声明 range。它验证名称，不验证测试有效性或运行时发现。

### `test-naming-strict`

严格实现复用 `test-naming` 的实体抽取与匹配管线，但配置验证把语法 scope 固定为 Java，catalog
提供更严格的命名契约。独立 implementation ID 使固定 scope 可审核，也防止策略通过 language
override 静默扩大范围。

### `parameterized-tests`

新增测试按 enclosing symbol 和归一化 AST shape digest 分组；带已识别参数化注解的实体先排除。
组大小达到 `minimum_similar`（默认 3，最小 2）时产生一条启发式诊断并列出相关测试。形状相等不
证明行为相同，所以该规则提示评审，而不要求自动重写。

### `comment-language`

实现选择 range 与新增行相交的解析 comment node，再应用经审核的豁免正则。English 模式拒绝 CJK
字符；Chinese 模式在没有 CJK 且存在至少三个 ASCII 单词时报告；bilingual 接受两者。这是显式披露
的启发式，不是自然语言分类器。

### `ai-code-traceability`

新增测试以及过去已经承担 trace obligation 的保留测试，会绑定到 annotation、相邻的解析注释或
已验证 Git trailer。必需字段只在引号外解析，示例文字中的赋值不能满足声明。`ai_only` 还要求已
验证的外部 Agent provenance；trailer 模式要求 commit-to-entity 关联。结果证明声明已经绑定，不
证明声明内容真实或代码正确。

### `dependency-graph`

策略加载器把已编译的清单提供给两项架构检查，冻结重放也沿用同一绑定。适配器索引目标源码文件，
在同一快照中解析导入并投影为元素边，然后在强连通分量内枚举简单环。每条有向边保留导入文件和行范围。
预算内完成后一次发布诊断，交付定位采用变更导入或本次选中的本地策略声明。
[配置与语言能力](../02-reference/02-rules.md#架构依赖图)

### `import-boundary`

求值器对范围与新增行相交的解析导入节点分类，先应用禁止表，再应用允许表。Rust 语法适配器提供原导入文本中
`use` 参数的字节范围，供允许表匹配。语法缓存将这些范围计入预算。禁止表继续匹配原导入文本。缺少配置边界的
导入会阻塞执行，有边界但未命中两张表的导入按 `undeclared` 处理。出现证据缺口时，报告保留已收集的元数据及
诊断。求值受共享截止时间与诊断预算约束。

## 项目语义实现

### `test-annotation-dependency`

AST 阶段先选择带指定 annotation 的新增 Java 测试方法；只有确实存在此类测试时，规则才要求 Maven
事实。每个选中文件必须恰好归属于一个与快照绑定的 module，且该 module 必须声明并解析到指定 test
dependency。import 本身永远不能代替 module 证据。

### `used-undeclared`

每个配置 module 必须有且只有一个 Maven producer，并提供同一快照的完整 bytecode usage 清单。每个
已编译使用若缺少直接声明，诊断会保留 scope、artifact type、classifier、analyzer 与 producer 证据。
规则评估完整 module，而不局限于变更行；它不能证明反射或运行时资源形式的依赖使用。

### `module-boundary`

evaluator 建立完整 module inventory，选择 declared 或 resolved edge，去重重复的传递路径，再以经
审核的 `from`、`to` 和可选 scope glob 检查每条 edge。一条关系只产生一条诊断，并列出所有命中的
禁止方向。重复身份、外来快照事实、不支持的 Schema 或缺失 manifest 都会阻塞评估。

项目规则不会从 import 拼写推断依赖语义。每个 module 都要求唯一显式 producer、匹配的 snapshot
digest，以及位于被检查快照内的 manifest。

## 自定义规则实现

[Schema 发布](../../../src/qualitygate/rule_catalog/rule_schema.rs)使用同一份版本表生成文档、
校验器、原始字节摘要和组合 Schema 引用。[规则校验](../../../src/qualitygate/rule_catalog/custom_validation.rs)
与求值共用断言版本判断。V1 要求固定断言，V2 和 V3 要求 `expression`，V4 要求 `assertion`。
缺少断言、版本字段冲突、缺少必要的标记绑定、来源重名或占用保留名 `entities` 都会阻塞直接求值，
不产生裁决。完整求值后断言为假才形成相应的违规。表达式中途停止时，报告保留此前的固定断言诊断。

对同一规则多次求值时，用 `config::rule_schema::parse_validated` 从规则字节获取只读的
`ValidatedRule`，然后把它和每次的快照、设置、事实传给
`rule_evaluation::custom_rules::evaluate_validated`。需要编辑时，`parse` 仍执行完整声明校验并
返回可修改的 `CustomRule`。`into_definition` 也能取得可编辑声明，修改后需重新加载才能用于校验后的入口。
直接调用的 V1 文件选择器兼容空能力列表，仍可读取传入的快照。目录规则和具名来源
必须显式声明能力。声明 `dependency_resolution` 后，即使没有命中实体也需要与当前快照绑定的项目事实。

批量执行时用 `config::ExecutionCatalog::load` 加载快照中的规则文件，调用 `entry(id)` 取得条目和
可选的已校验项目规则。内置规则只有条目。[执行目录](../../../src/qualitygate/rule_catalog/execution_catalog.rs)
把同一份声明用于求值和报告。查询或编辑规则时可用 `config::catalog::Catalog::load`，
它在每条声明校验完成后释放临时编译结果。
每个目录键必须对应唯一且同名的定义。工作区按选定策略快照构建目录，签名策略和成对回放从冻结声明
重新校验 Schema 和语义。归档、规则摘要和报告保留原目录格式。恢复冻结声明时，先限制表达式深度和
节点数，再向 JSON Schema 投影。这样，调用方直接构造的超深模型也会在递归序列化前被拒绝。

目录按本次加载保存四个版本的固定正则、主选择器与具名选择器的路径匹配器。V2 通过
[有界类型转换](../../../src/qualitygate/rule_catalog/operator_v3.rs)生成自己的树，逐个检查长度和宽度，
无需将表达式转成 JSON 再解析。V3 和 V4 直接借用原树，保存编译好的正则和所需字段。
同 ID、同版本的新目录独立编译。每次执行重新绑定事实，核对快照，创建新的预算、诊断和裁决。

`max_lines`、`max_total_words` 和 `required_paths` 必须声明在 `change: all` 的文件清单上。
直接求值时，对已选中的增量文件设置行数上限会阻塞。V1 文件增量若因删除或路径排除没有留下文件，
则没有逐文件行数需要校验。总字数和必需路径始终要求完整清单。

具名来源只借用自身的筛选条件。同一规则的所有来源共享采集预算。父规则的反馈路径、标记绑定和
聚合断言只作用于主选择。测试跨文件移动后，内置规则和自定义规则沿匹配到的原测试查找声明，
复用已经解析的旧文件。V4 在配置和运行两个阶段核对生产者范围、指标定义和克隆阈值，
运行时还要检查完整性及快照身份。被过滤的记录也消耗输入预算。

[库存与记录校验](../../../src/qualitygate/tool_evidence/collection_validation.rs)由报告归一化和
V4 消费共用。生产者声明与两类信封共用[采集下限检查](../../../src/qualitygate/tool_evidence/contracts.rs)，
在区分指标和克隆对之前验证最小行数和相似度下限。即使记录为空也执行。
同一条规则重复引用某个生产者时，只复核一次该次调用中的只读清单。每个来源
仍分别计入输入和投影开销，核对范围与阈值。指标按函数和测量定义核对唯一性与覆盖，克隆对
按两个端点核对顺序、相似度、行数与节点数。Dryer 的某个端点匹配同一行的多个函数时无法确定符号，
必须报告证据不完整。

采集和消费共用 [Rust 函数提取](../../../src/qualitygate/source_analysis/rust_functions.rs)。
它保留函数、内联模块和简单方法所属类型，排除闭包、块内局部函数和 `tests` 模块中的函数。
[快照复核](../../../src/qualitygate/tool_evidence/inventory.rs)按文件比较函数数量、名称、限定名及首尾行，
清单为空时也要检查源码。单次调用的语法缓存按路径和内容摘要复用提取结果。命中仍扣除原文件字节、
访问节点和函数数量。超过 4 MiB 的单个文件跳过缓存，仍受每份库存 32 MiB、500,000 个具名节点、
50,000 个函数和采集截止时间限制。

直接传入 `RuleFacts` 时，库可以核对已列文件、文件内一致的模块前缀以及摘要格式。
完整的文件范围、crate 根与名称、原始报告字节和执行凭据由生产者采集流程核实。
独立调用低层算子只拿到字段和集合，无法核实快照或生产者。

自定义协议 v1 是解释执行的数据，不是可执行插件代码。它从 commit、file、test-method、comment 或
import subject 中选择对象，再应用封闭集合内的 name/text、count、marker、dependency、required-path、
line 与 word assertion。实体变化复用内置 AST multiset matching。配置 `change: all` 的 file 规则
会纳入未变文件，但受 30 秒、50,000 文件与 32 MiB 选中文本预算约束。AI provenance、Git trailer
及依赖断言都要求显式 producer；能力缺失是 incomplete，不是“没有匹配”。

结构化路径刻意分离五种身份：

```mermaid
flowchart LR
    P[规范 prose 字节] --> B[来源绑定<br/>document + section + digest]
    S[Project-rule JSON Schema] --> C[类型化候选]
    B --> C
    C --> V[Schema + 语义校验]
    V --> R[带版本的规则定义]
    R --> E[快照执行证据]
```

LLM 可以提出 `C`，但不能制造 `B`、重定义 `S`、自行宣布 `V` 成功、采用 `R` 或合成 `E`。
`rules source`、`rules schema`、`rules validate`、`rules generate`、策略规划与 check 执行都由匹配版本
的 CLI 负责。因此 `AGENTS.md` 等仓库 prose 可以转化为可维护的结构化规则，而 prompt 解释不会成为
运行时 authority。


V2 在选中的完整事实之上增加类型化表达式求值，嵌套操作共享预算，固定断言继续叠加生效。
求值及未完成证据语义见[算子参考](../02-reference/02-rules.md)。

V2 至 V4 仅在保留假值观测或缺失项样本时生成表达式路径字符串。布尔结果确定后仍求值其余分支。
V3 与 V4 用连续的事实索引范围表示各个来源集合，词法变量栈由表达式深度限制。
字符串字面量和字段值借用输入，拼接和替换结果由多个引用共享。比较时只看文本内容。
只有路径字段及其直接替换结果可进入路径预览。诊断保留来源及该来源内的实体序号。
借用输入仍按原规则计入扫描与物化字节预算。

V3 和 V4 从各自的公开表达式枚举借用[同一组节点和子项](../../../src/qualitygate/rule_catalog/expression_node.rs)。
[静态检查](../../../src/qualitygate/rule_catalog/expression_types.rs)跟踪词法绑定的原始来源，即使没有匹配实体
也会检查字段和量纲。出错时才按子项构造 `instance_path`。
[求值遍历](../../../src/qualitygate/rule_engine/expression_walk.rs)按相同子项顺序执行，管理绑定和预算。
V3 保留有符号整数和语法实体，V4 保留精确小数、量纲检查及克隆双方的位置。
适配器扣除准备耗时，把判断是否到期的函数交给遍历器。每次比较前检查期限和操作预算。
文本比较按两个操作数的字节数分别计费，两者相同时也不例外。

V4 的单次比较、排序和成员查询使用同一套[十进制排序](../../../src/qualitygate/tool_evidence/decimal.rs)。
先比较符号，再按统一小数位数后的长度和有效数字比较绝对值。省略的末尾只能是零，
因此无需分配补零字符串，仍能保留原有精度。

当循环至少有两行且直接用 `contains` 做查询时，`independent_column` 只识别从原始来源
直接读取自身字段的 `map`。这类字段是文本或数字，读取它们不会产生布尔观测。
`LoopBody` 仅在本次循环中持有投影。空循环不读取投影。逐行求值仍走相同的变量绑定和观测逻辑。
设查询次数为 q，列长为 n。若 2 × q × n 不超过剩余操作预算，就直接扫描这列，避免为少量查询
排序长文本。否则由 `Membership` 按集合运算相同的策略选择扫描或索引。
投影占用的空间、建索引和查找的实际开销均计入原预算。

两个版本共用[表达式证据的留存逻辑](../../../src/qualitygate/rule_engine/scalar_collections.rs)。
每层递归只保存父路径和本层的操作数名称或参数下标。保留样本时才生成完整路径。
按求值顺序保留前 64 条假值观测，其余只累加到 `omitted_observations`。例如，`all` 的
64 个谓词都为假时，根表达式是第 65 条，最终裁决仍为假。V3 路径从 `/expression` 开始，
V4 从 `/assertion` 开始，V4 位置还能带有关联位置。生成结果前会再次检查截止时间。

## 外部 lint 与报告实现

外部 lint 不是另一个 catalog implementation 字符串，而是有界 command check 加类型化 report
adapter。runner 固定 argv、cwd、环境策略、deadline、输出上限、允许的 status 和工件路径。adapter
验证 producer 完成状态，并归一化原生 rule ID、location、count、version 与原始报告 digest。ratchet
模式会在 base/head 上运行同一个 producer，再比较计数或稳定身份。

## 复用 lint，而不是过度包装

Qualitygate 不应重新实现 Clippy、ESLint、golangci-lint、Ruff、Checkstyle、PMD、SpotBugs、GCC/Clang
分析器或兼容性工具。成熟工具拥有语义时，command check 在两个不可变快照内运行原工具，报告适配器
保留其原生 rule ID、位置、版本、完成标志和原报告摘要。ratchet 模式比较基线/当前计数或稳定身份，
不维护可编辑的“债务文件”。

Qualitygate 增加的是单个 lint 通常不负责的编排：Git 快照身份、策略/任务组合、有界执行、报告完整性、
跨工具 gate 语义、可复验证据和 Agent 复验反馈。如果只改名 lint 消息，或用正则近似现成语义规则，
就是过度包装。只有需要快照/diff 语义、小型可移植约定、跨语言一致性，或配置工具确实缺少能力时，
内置实现才合理。

因此扩展路径保持清晰：已有 lint 格式新增 parser/adapter；结构准确性新增 AST query；文本与 AST 都
无法证明的事实才进入项目/编译器适配器。策略可组合三层能力，但不会混淆其证据强度。

## 验证证据

[`builtin_rules/builtin_rules_tests.rs`](../../../src/qualitygate/builtin_rules/builtin_rules_tests.rs) 的聚焦测试证明
`source-pattern` 只报告新增行并阻塞非法配置。各 Issue 集成目标覆盖路由、固定规则包 scope、修复、
非法 UTF-8、文件缺失、预算和确定性顺序。结构、项目、自定义规则与报告测试分别覆盖移动、歧义、
快照不匹配、事实缺失、超时和工具输出错误。

---

[上一章：+1 场景视图](05-scenarios.md) · [全书目录](../README.md) · [下一章：规则能力与 Agent 行为契约](07-rule-capabilities-and-agent-contracts.md)
