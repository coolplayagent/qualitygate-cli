# Secure-coding strong rule capabilities

[简体中文](../../zh/02-reference/08-security-coding-strong-rules.md) · [Volume contents](README.md)

This chapter summarizes typical secure-coding problems and specification requirements from
clouddevops (the cdo CLI / CodeArts Check / CodeCheck) and company standards (Huawei internal
programming specifications, retrieved via TSL and archived in `registry.yaml`), organized as
actionable "strong rule capability items" with landing status and capability gaps. Rule
behavior is defined by the matching Qualitygate executable; this list is provenance and
adoption reference, not a substitute for the rule YAML or the runtime Schema.

## 1. Terms and sources

A "strong rule capability item" means a rule capability that qualitygate can evaluate
deterministically (`deterministic-static` / `semantic-static`), not an advisory review signal;
clauses that need type, data-flow, control-flow or external-report semantics are listed
separately as "capability gaps".

| Side | Content |
| --- | --- |
| clouddevops | `cdo cleancode` (CodeCheck configuration compliance, gate thresholds, MR process compliance, CodingRules/Cmetrics); CodeArts Check 7000+ rules and preset rule sets; CodeCheck incremental check modes |
| Company standards | `internal-c-coding` V5.5, `internal-cpp-coding` V5.4, `internal-java-coding` V5.4, `internal-python-coding` V3.4, `internal-go-coding` V3.4, `internal-shell-coding` V2.2, `internal-typescript-coding` V3.2, `internal-rust-coding` V1.2, the DT specification family, low-level software security design and coding specification, etc. |
| Industry/ecosystem | CERT (sei-cert-c/cpp), gosec, Ruff, ESLint, OWASP, meta-zoncolan/infer, NIST SSDF, SLSA, OpenSSF, etc. (see `knowledge/best-practices/engineering-standards/registry.yaml`) |

## 2. Typical secure-coding problems

| Problem domain | Examples | Rule coverage |
| --- | --- | --- |
| Injection | SQL concatenation/formatting, command execution, expression injection, Shell eval | covered (lexical/syntax signals) |
| Hardcoded credentials | plaintext passwords/keys/tokens in source | covered (lexical signals) |
| Weak crypto / insecure randomness | weak algorithms, `Random`/`Math.random`/`rand` for security use | covered (lexical signals) |
| Transport security | TLS verification disabled, SSH host-key check ignored | covered (lexical signals) |
| Deserialization / dynamic execution | pickle/jsonpickle/yaml.load, eval/Function, dynamic library loading | covered (lexical signals) |
| Files and permissions | mktemp/tmpnam, 0666/0777, chmod a-r | covered (lexical/syntax signals) |
| Memory/string safety | strcpy/sprintf/gets, array bounds, alloca/realloc, atoi | covered (native-syntax) |
| Logging and information disclosure | sensitive data in logs, comment leakage, environment dumps | covered (lexical signals) |
| Concurrency and resources | Thread.stop, ignored CAS, raw locks, exit in finally | covered (lexical/syntax signals) |
| Supply chain and dependencies | undeclared dependencies, boundary-crossing imports, committed binaries | covered (semantic-static/command checks) |
| Data validation | missing input validation, output encoding | partial (mostly capability gaps) |
| Authentication/session | weak passwords, session management | no direct rules (capability gaps) |

## 3. Strong rule capability items and landing status

### 3.1 Implemented capability items (enforced)

The following rules are packaged with the Skill and can be enabled by repository policy. The
full problem-to-requirement-to-rule mapping tables (rule ID, implementation/evidence, severity)
live in the 2026-11-30 inventory report (`.ai/reports/`); this section indexes the capability
items per language and for general rules:

- **C**: `c-array-safety`, `c-assertion-discipline`, `c-control-flow`, `c-expression-safety`,
  `c-file-security`, `c-function-safety`, `c-numeric-literal`, `c-no-atoi`, `c-no-goto`,
  `c-no-process-launch`, `c-ignored-atomic-cas`, `no-unsafe-string` (CERT + internal-c-coding)
- **C++**: `cpp-no-reinterpret-cast`, `cpp-no-const-cast`, `cpp-no-unsafe-memfunc`,
  `cpp-no-alloca`, `cpp-no-realloc`, `cpp-no-unsafe-rand`, `cpp-no-delete-this`,
  `cpp-prefer-make-smart-pointer`, `cpp-catch-by-reference`, `cpp-throw-by-value`,
  `cpp-no-throw-spec`, `cpp-no-direct-mutex`, `cpp-no-macro-constant`,
  `cpp-no-using-namespace-in-header` (internal-cpp-coding + CERT)
- **Java**: `java-insecure-random`, `java-runtime-exec`, `java-sql-concat`, `java-thread-stop`,
  `java-weak-crypto`, `java-empty-catch`, `java-finally-exit`, `java-finalizer`,
  `java-manual-gc`, `java-implicit-charset`, `java-implicit-locale`, `no-hardcoded-secrets`
  (internal-java-coding + huawei-codearts)
- **Python**: `py-eval-exec`, `py-shell-equals-true`, `py-insecure-randomness`,
  `py-tls-verify-disabled`, `py-yaml-unsafe-load`, `py-sql-string-format`,
  `py-hardcoded-credentials`, `py-tempfile-mktemp`, `py-sensitive-info-in-log`,
  `py-pickle-load`, `py-jsonpickle`, `py-assert-in-production`, etc. (ruff-rules +
  internal-python-coding)
- **Go**: `go-sql-injection`, `go-insecure-randomness`, `go-tls-insecure-skip-verify`,
  `go-hardcoded-credentials`, `go-ssh-insecure-ignore-host-key`, `go-file-permission-creation`,
  `go-sensitive-info-in-log`, `go-unsafe-package` (gosec-rules + internal-go-coding)
- **TypeScript**: `ts-no-eval`, `ts-no-new-function`, `ts-no-implied-eval`, `ts-no-debugger`,
  `ts-no-alert`, `ts-secure-randomness`, `ts-no-unsafe-postmessage`, `ts-no-extend-native`,
  `ts-no-prototype-builtins`, `ts-no-with`, `ts-no-var`, `ts-no-arguments`,
  `ts-no-personal-info-in-comments` (eslint-rules + internal-typescript-coding)
- **Rust**: `rust-untrusted-dynamic-library-loading`, `rust-unsafe-block-in-macro-definition`,
  `rust-extern-without-abi` (internal-rust-coding)
- **Shell**: `shell-eval`, `shell-chmod-read`, `shell-hardcoded-secret`, `shell-sql-injection`,
  `shell-weak-crypto`, `shell-env-dump`, `shell-password-echo`, `shell-debug-mode`,
  `shell-temp-file-hardcoded` (internal-shell-coding + owasp-*)
- **General**: `security-sensitive-api`, `no-hardcoded-secrets`, `no-unsafe-string`,
  `no-committed-binaries`, `import-boundary`, `module-boundary`, `used-undeclared`

### 3.2 Candidate capability items and landing status

| Candidate | Language | Typical problem | Specification clauses | Status |
| --- | --- | --- | --- | --- |
| Python serialization extension (jsonpickle) | Python | `jsonpickle.loads/load/decode` deserialization | internal-python-coding serialization | **Landed**: `py-jsonpickle` (source-pattern, error) |
| Python safe extraction | Python | `extractall` path traversal | internal-python-coding files | Capability gap: needs path facts and data flow; no regex approximation |
| Go type-assertion discipline | Go | unhandled type-assertion failures | internal-go-coding errors | Capability gap: needs an AST adapter |
| Go switch default | Go | switch without default | internal-go-coding control-flow | Capability gap: needs an AST adapter |
| TS explicit return types | TS | functions without explicit return types | internal-typescript-coding functions | Capability gap: needs an AST adapter |
| Shell variable quoting | Shell | unquoted variable expansions | internal-shell-coding expressions | Capability gap: single-line regex false positives; needs operand analysis |
| C/C++ resource release | C/C++ | missing memory/handle release | internal-c/cpp-coding memory/resources | Semantic capability gap; no regex approximation |
| Java input validation | Java | unvalidated external input | internal-java-coding security | Capability gap (needs data flow) |

### 3.3 Capability gaps (semantic/external evidence required)

| Gap | Description | Suggested handling |
| --- | --- | --- |
| Taint/data-flow analysis | injection reachability, sensitive data flows | rely on external static-analysis reports (evidence-contract) |
| Type/ownership/control-flow semantics | many specification clauses need type, ownership, control-flow evidence | keep as review guidance, do not enforce |
| Static-analysis tool reports | normalized CodeCheck/CodeArts, gosec, Ruff, ESLint reports | existing evidence-contract entries |
| Supply-chain posture | dependency/build/maintenance posture scores | evidence-contract (supply-chain-posture) |
| Release provenance | SBOM/signatures/build provenance | evidence-contract (release-supply-chain-provenance) |
| Authentication/session | weak passwords, session fixation | no reliable lexical signal; keep as gap |

## 4. Evaluation: clouddevops threshold compliance data as external evidence

`cdo cleancode gate threshold-summary` and `codecheck summary` expose gate/CodeCheck
configuration compliance rates, running values below configured thresholds, and filing
records; these can serve as team-level gate evidence. Integration into qualitygate must
satisfy the `external-report` evidence-contract requirements:

1. **Tool identity**: identify the data source (Archimedes CleanCode / CodeCheck version) and
   query parameters (CSBI node UUID or domain) so results are reproducible;
2. **Snapshot binding**: the report must bind to the selected snapshot (repository, branch,
   commit) so results cannot cover different bytes;
3. **Normalized schema**: normalize page-level Chinese fields or platform raw fields into a
   supported report schema, retaining configured thresholds, running values and filing records;
4. **Scope and filing**: cover only configured check tools; filing must be retained as a
   suppression record, never silently hidden.

This is a P1 evaluation item; no code is implemented yet. Landing requires the repository
policy to explicitly select and configure the evidence producer.

## 5. Landing log and next steps

- **2026-11-30 (this branch)**: added the `py-jsonpickle` rule and synced the matrix, built-in
  documentation, Skill inventory and all three fixture/golden suites; Java/Rust provenance
  backfill and version refresh live in `feat/internal-standards-coverage-v2` commit `7f02dbe`.
- **Candidates**: evaluate the items marked "capability gap" in 3.2 through the
  `rule-authoring.md` workflow; every new rule must sync rules YAML, lifecycle-rule-matrix,
  registry, sources, builtin-rules.md, requirement-to-test evidence and fixtures, and keep the
  1000-line-per-file and 90% coverage gates.
- **Continuous updates**: this list tracks built-in rules and standard versions; rule behavior
  is defined by the matching Qualitygate executable, and `rules list --language python
  --source builtin --format json` shows the actual built-in inventory.

---

[Previous: Constraint coverage](07-constraint-coverage.md) · [Volume contents](README.md) · [Next: Consuming-agent contracts](09-agent-contracts.md)
