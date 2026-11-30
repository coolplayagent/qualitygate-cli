# 安全编码强规则能力项

[English](../../en/02-reference/08-security-coding-strong-rules.md) · [本卷目录](README.md)

本章从 clouddevops（cdo CLI / CodeArts Check / CodeCheck）与公司标准（华为内部编程规范，经 TSL
检索与 `registry.yaml` 评审收录）总结安全编码典型问题与规范要求，整理为可落地的"强规则能力项"
清单，并记录落地状态与能力缺口。规则行为以匹配版本的 Qualitygate 可执行文件为准，本清单是
溯源与采纳参考，不替代规则 YAML 或运行时 Schema。

## 1. 术语与来源

"强规则能力项"指可被 qualitygate 确定性执行的规则能力（`deterministic-static` /
`semantic-static`），而非 advisory 评审信号；需要类型、数据流、控制流或外部报告语义的条款
单独列为"能力缺口"。

| 来源侧 | 内容 |
| --- | --- |
| clouddevops | `cdo cleancode`（CodeCheck 配置合规、门禁阈值、MR 过程合规、CodingRules/Cmetrics）；CodeArts Check 7000+ 规则与预设规则集；CodeCheck 增量检查模式 |
| 公司标准 | `internal-c-coding` V5.5、`internal-cpp-coding` V5.4、`internal-java-coding` V5.4、`internal-python-coding` V3.4、`internal-go-coding` V3.4、`internal-shell-coding` V2.2、`internal-typescript-coding` V3.2、`internal-rust-coding` V1.2、DT 规范族、底层软件安全设计与编码规范等 |
| 行业/生态 | CERT（sei-cert-c/cpp）、gosec、Ruff、ESLint、OWASP、meta-zoncolan/infer、NIST SSDF、SLSA、OpenSSF 等（见 `knowledge/best-practices/engineering-standards/registry.yaml`） |

## 2. 安全编码典型问题总览

| 问题域 | 典型问题示例 | 项目规则覆盖 |
| --- | --- | --- |
| 注入 | SQL 拼接/格式化、命令执行、表达式注入、Shell eval | 有（词法/语法信号） |
| 硬编码凭据 | 源码明文口令/密钥/Token | 有（词法信号） |
| 弱加密/不安全随机数 | 弱算法、`Random`/`Math.random`/`rand` 安全场景 | 有（词法信号） |
| 传输安全 | TLS 校验关闭、SSH 忽略主机密钥 | 有（词法信号） |
| 反序列化/动态执行 | pickle/jsonpickle/yaml.load、eval/Function、动态库加载 | 有（词法信号） |
| 文件与权限 | mktemp/tmpnam、0666/0777、chmod a-r | 有（词法/语法信号） |
| 内存/字符串安全 | strcpy/sprintf/gets、数组越界、alloca/realloc、atoi | 有（native-syntax） |
| 日志与信息泄露 | 敏感信息进日志、注释泄露、环境变量 dump | 有（词法信号） |
| 并发与资源 | Thread.stop、忽略 CAS、裸锁、finally 中 exit | 有（词法/语法信号） |
| 供应链与依赖 | 未声明依赖、导入越界、二进制入库 | 有（semantic-static/命令检查） |
| 数据校验 | 输入验证缺失、输出编码 | 部分（能力缺口为主） |
| 认证/会话 | 弱口令、会话管理 | 无直接规则（能力缺口） |

## 3. 强规则能力项清单与落地状态

### 3.1 已实现能力项（enforced）

以下规则已随 Skill 打包并可被仓库策略启用。逐条映射"典型问题 → 规范要求 → 规则 ID →
实现/证据 → 严重级"的完整表格见 2026-11-30 版本盘点报告（`.ai/reports/`），此处列出
各语言与通用能力项索引：

- **C**：`c-array-safety`、`c-assertion-discipline`、`c-control-flow`、`c-expression-safety`、
  `c-file-security`、`c-function-safety`、`c-numeric-literal`、`c-no-atoi`、`c-no-goto`、
  `c-no-process-launch`、`c-ignored-atomic-cas`、`no-unsafe-string`（CERT + internal-c-coding）
- **C++**：`cpp-no-reinterpret-cast`、`cpp-no-const-cast`、`cpp-no-unsafe-memfunc`、
  `cpp-no-alloca`、`cpp-no-realloc`、`cpp-no-unsafe-rand`、`cpp-no-delete-this`、
  `cpp-prefer-make-smart-pointer`、`cpp-catch-by-reference`、`cpp-throw-by-value`、
  `cpp-no-throw-spec`、`cpp-no-direct-mutex`、`cpp-no-macro-constant`、
  `cpp-no-using-namespace-in-header`（internal-cpp-coding + CERT）
- **Java**：`java-insecure-random`、`java-runtime-exec`、`java-sql-concat`、`java-thread-stop`、
  `java-weak-crypto`、`java-empty-catch`、`java-finally-exit`、`java-finalizer`、
  `java-manual-gc`、`java-implicit-charset`、`java-implicit-locale`、`no-hardcoded-secrets`
  （internal-java-coding + huawei-codearts）
- **Python**：`py-eval-exec`、`py-shell-equals-true`、`py-insecure-randomness`、
  `py-tls-verify-disabled`、`py-yaml-unsafe-load`、`py-sql-string-format`、
  `py-hardcoded-credentials`、`py-tempfile-mktemp`、`py-sensitive-info-in-log`、
  `py-pickle-load`、`py-jsonpickle`、`py-assert-in-production` 等（ruff-rules +
  internal-python-coding）
- **Go**：`go-sql-injection`、`go-insecure-randomness`、`go-tls-insecure-skip-verify`、
  `go-hardcoded-credentials`、`go-ssh-insecure-ignore-host-key`、`go-file-permission-creation`、
  `go-sensitive-info-in-log`、`go-unsafe-package`（gosec-rules + internal-go-coding）
- **TypeScript**：`ts-no-eval`、`ts-no-new-function`、`ts-no-implied-eval`、`ts-no-debugger`、
  `ts-no-alert`、`ts-secure-randomness`、`ts-no-unsafe-postmessage`、`ts-no-extend-native`、
  `ts-no-prototype-builtins`、`ts-no-with`、`ts-no-var`、`ts-no-arguments`、
  `ts-no-personal-info-in-comments`（eslint-rules + internal-typescript-coding）
- **Rust**：`rust-untrusted-dynamic-library-loading`、`rust-unsafe-block-in-macro-definition`、
  `rust-extern-without-abi`（internal-rust-coding）
- **Shell**：`shell-eval`、`shell-chmod-read`、`shell-hardcoded-secret`、`shell-sql-injection`、
  `shell-weak-crypto`、`shell-env-dump`、`shell-password-echo`、`shell-debug-mode`、
  `shell-temp-file-hardcoded`（internal-shell-coding + owasp-*）
- **通用**：`security-sensitive-api`、`no-hardcoded-secrets`、`no-unsafe-string`、
  `no-committed-binaries`、`import-boundary`、`module-boundary`、`used-undeclared`

### 3.2 候选能力项评估与落地状态

| 候选能力项 | 语言 | 典型问题 | 规范条款域 | 状态 |
| --- | --- | --- | --- | --- |
| Python 序列化安全扩展（jsonpickle） | Python | `jsonpickle.loads/load/decode` 反序列化 | internal-python-coding serialization | **已落地**：`py-jsonpickle`（source-pattern，error） |
| Python 解压安全 | Python | `extractall` 路径穿越 | internal-python-coding files | 能力缺口：需路径事实与数据流，不强行正则 |
| Go 类型断言纪律 | Go | 类型断言失败未处理 | internal-go-coding errors | 能力缺口：需 AST 适配器 |
| Go switch default | Go | switch 无 default | internal-go-coding control-flow | 能力缺口：需 AST 适配器 |
| TS 显式返回类型 | TS | 函数缺显式返回类型 | internal-typescript-coding functions | 能力缺口：需 AST 适配器 |
| Shell 变量引号 | Shell | 变量未加双引号 | internal-shell-coding expressions | 能力缺口：单行正则误报高，需语法操作数分析 |
| C/C++ 资源释放 | C/C++ | 内存/句柄释放遗漏 | internal-c/cpp-coding memory/resources | 语义能力缺口，不强行正则 |
| Java 输入校验 | Java | 外部输入未校验 | internal-java-coding security | 能力缺口（需数据流） |

### 3.3 能力缺口（需语义/外部证据）

| 缺口 | 说明 | 建议处理 |
| --- | --- | --- |
| 污点/数据流分析 | 注入可达性、敏感数据流 | 依赖外部静态分析报告（evidence-contract） |
| 类型/所有权/控制流语义 | 规范大量条款需类型、所有权、控制流证据 | 保留为 review guidance，不强制 |
| 静态分析工具报告 | CodeCheck/CodeArts、gosec、Ruff、ESLint 归一化报告 | 已有 evidence-contract 条目 |
| 供应链姿态 | 依赖/构建/维护姿态评分 | evidence-contract（supply-chain-posture） |
| 发布来源证明 | SBOM/签名/构建溯源 | evidence-contract（release-supply-chain-provenance） |
| 认证/会话管理 | 弱口令、会话固定 | 无可靠词法信号，保持缺口 |

## 4. clouddevops 阈值合规数据证据接入评估

`cdo cleancode gate threshold-summary` 与 `codecheck summary` 提供门禁/CodeCheck 配置合规率、
运行值未达配置阈值与备案数据，可作为团队级门禁的外部证据来源。接入 qualitygate 需满足
`external-report` evidence-contract 要求：

1. **工具身份**：明确数据源（Archimedes CleanCode / CodeCheck 版本）与查询参数（CSBI 节点 UUID
   或域），使结果可复现；
2. **快照绑定**：报告必须绑定选定快照（仓库、分支、commit），防止结果覆盖不同字节；
3. **归一化 schema**：将页面中文字段或平台原始字段归一化为受支持的报告 schema，并保留
   配置阈值、运行值与备案记录；
4. **范围与备案**：只覆盖配置的检查工具；备案必须作为 suppression 记录保留，不得静默隐藏。

该接入属于 P1 评估项，当前不实现代码；落地前需在仓库策略中显式选择并配置证据 producer。

## 5. 落地记录与后续动作

- **2026-11-30（本分支）**：新增 `py-jsonpickle` 规则并同步矩阵、内置文档、Skill 清单与三套
  fixtures/goldens；Java/Rust 溯源补录与版本刷新见 `feat/internal-standards-coverage-v2`
  提交 `7f02dbe`。
- **后续候选**：3.2 中标记"能力缺口"的候选按 `rule-authoring.md` 流程评估；每条新规则需同步
  rules YAML、lifecycle-rule-matrix、registry、sources、builtin-rules.md、需求-测试证据与
  fixtures，并遵守 1000 行/文件与 90% 覆盖率门禁。
- **持续更新**：本清单随内置规则与标准版本变化更新；规则行为以匹配版本的 Qualitygate
  可执行文件为准，`rules list --language python --source builtin --format json` 可查询实际
  内置清单。

---

[上一章：条款覆盖](07-constraint-coverage.md) · [本卷目录](README.md) · [下一章：面向使用者 Agent 的行为契约](09-agent-contracts.md)
