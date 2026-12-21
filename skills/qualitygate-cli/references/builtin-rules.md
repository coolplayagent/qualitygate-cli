# Bundled built-in rule guide

The YAML files in `references/rules/` are the versioned built-in rule assets read by the
matching Qualitygate CLI at runtime. Start with a filtered `rules list` to
locate candidates, then use `rules describe <id> --format json` for the runtime
contract. Read the matching section here and the rule YAML when you need its
rationale or evidence limits. For the effective policy's development guidance,
use the [progressive rule context](rule-management.md). Do not edit the Skill assets
to change a repository policy; a repository policy selects and configures
rules, while the executable owns evaluation.

## Selection boundary

Use `rules list --language java --source builtin --format json` for built-ins,
`--source project` for `qualitygate/rules` (or an explicit legacy policy path),
and `--source all` for both. An empty definition language scope adds no language
filter; each implementation still determines supported files and capabilities.
Built-in inventory queries need no initialized policy and include all shipped
packages, even unselected ones; listing does not enable enforcement. When IDs
overlap, both origins remain visible and only the selected one can be enabled.

Listing a rule is read-only. Adding or enabling rules changes candidate policy
and must be covered by the task's authorization; do not ask again when it is
already provided. Ordinary initialization follows the automatic missing-config
prerequisite in [repository verification](verification.md); it does not authorize
`--with-checks`, rule enabling, or policy adoption. A rule's archived
`standard_refs` and `lifecycle_inputs` are provenance for the packaged
definition, not an implicit mandate for every repository.

Prefer the smallest rule set that matches the user's request. A warning can
produce diagnostics while leaving the overall gate non-blocking; it still
needs a reported disposition. Missing syntax, policy, snapshot, or required
execution evidence is incomplete validation, never a clean result.

## General language rules

| Rule | Languages | Default | Use it for |
| --- | --- | --- | --- |
| `test-naming` | Java, Python, Rust, TypeScript, Go | error | added test discovery names |
| `test-naming-strict` | Java | error | added test names matching a team pattern |
| `test-annotation-dependency` | Java | error | annotated added tests and resolved Maven dependency facts |
| `no-hardcoded-secrets` | Java | error | literal credential patterns in added files |
| `no-printf-log` | C, C++ | error | `printf` or `fprintf` call patterns in added native files |
| `no-unsafe-string` | C, C++ | error | `strcpy`, `sprintf`, `strcat`, or `gets` call patterns in added native files |
| `no-test-sleep` | all languages | error | sleep calls in newly added test files, including supported aliases |
| `no-bare-except` | Python | error | untyped exception handlers in added files |
| `no-os-path` | Python | error | selected `os.path` calls in added files |
| `no-print` | Python | warning | `print` calls in added files |
| `no-emoji` | all languages | error | configured emoji Unicode ranges in added UTF-8 files |
| `python-test-naming` | Python | error | lower snake case added pytest test names |
| `parameterized-tests` | Java, Python, Rust, TypeScript, Go | warning | repeated added test shapes |
| `comment-language` | supported parsed comments | warning | an explicitly selected comment-language convention |
| `security-sensitive-api` | Java, Python, Rust, TypeScript, Go | warning | changed uses of configured high-risk API patterns |
| `todo-marker` | supported source files | warning | changed `TODO`, `FIXME`, or `XXX` work markers |

`security-sensitive-api` uses bounded, single-line regex patterns on changed
source lines: Java process launch APIs, Python `eval`/`exec` and pickle loads,
Rust `unsafe` blocks, TypeScript dynamic evaluation/process execution, and Go
process execution. A match is a review signal, not proof of an exploitable
path. Override `parameters.prohibited_patterns` only with reviewed,
language-keyed regex arrays. `paths` can narrow files; `languages` must remain a
nonempty subset of the declared languages. An omitted override inherits the
scope; `languages: []` is rejected. Consult `rules describe security-sensitive-api`
for the runtime parameter contract before editing.

`todo-marker` uses the same bounded changed-line engine. It asks for an
explicit decision about deferred work rather than assuming that every marker is
a defect or should be deleted.

`commit-message-convention` is a core rule with a ticket-prefixed default
subject pattern. Configure `parameters.pattern` for the team's convention.
`test-naming-strict` defaults to `^should_.+_when_.+` on added Java tests.
`test-annotation-dependency` defaults to `@Test` and
`org.junit.jupiter:junit-jupiter-api`; set `annotation`, `group`, and
`artifact` to the actual project contract, and provide a snapshot-bound Maven
facts producer through `depends_on`. Missing facts are incomplete validation
when an annotated added test is selected; an empty selection passes without a
configured producer prerequisite. Configured prerequisites still run.
`no-hardcoded-secrets` checks added Java files with a configurable single-line
regex and does not prove that every secret or live credential was found.
These Java rules are opt-in and keep a fixed Java scope.

The three Issue 10 rules are also opt-in. `no-printf-log` and
`no-unsafe-string` inspect added C/C++ files with a fixed `languages: [c, cpp]`
scope, including `.h` headers. `no-test-sleep` uses an empty language scope
and defaults to common test directory and filename globs; configure `paths`
for a repository's test layout. The two native rules scan UTF-8 file lines
with bounded regular expressions. They can match comments and declarations.
The v2 sleep rule uses syntax for Python, Java, Go, JavaScript/TypeScript,
Rust, C, C++ and Shell. Java checks `Thread.sleep` and `TimeUnit` constants
including explicit static imports. Local values can shadow their names.
For JavaScript and TypeScript this includes imports
and literal CommonJS bindings for `setTimeout` from `node:timers/promises`
or `timers/promises` and `sleep` or `sleepSync` from `bun`. A locally
declared `require` cannot establish one of those imports.
Other text formats retain the original line pattern.
Only added files within scope count. Unreadable selected bytes, incomplete
syntax or exhausted analysis budgets make the check incomplete.

The six Issue 11 rules are opt-in: the four added-file rules above, the
`python-test-naming` syntax rule, and core `commit-message-format`.
The latter checks added commit subjects against a configurable subset of
Conventional Commits. `python-test-naming` sees `test`-prefixed Python
functions, including names like `test1`, then applies
the stricter default `test_` lower snake case pattern. Configure `paths` to
select pytest test files; syntax parsing alone cannot prove file collection.
`no-print` defaults to warning. A finding leaves an otherwise complete
gate eligible. In v2, it shares local Python binding resolution with
`no-os-path` and `no-test-sleep`. The rules follow explicit imports and
simple aliases. `no-bare-except` requires an untyped handler node.
These four v2 file checks count added files and locate individual occurrences.
Supplying `pattern` explicitly selects UTF-8 line matching, including in
strings and comments. Frozen v1 assets always use their text patterns.
`metadata.analysis` separates syntax and text file counts. No syntax failure
can trigger an implicit switch to text.

`no-emoji` covers only the configured ranges in files, not commit
messages or every emoji sequence. PEP 8 allows narrow bare exception
handlers, and PEP 428 does not require every project to replace `os.path`.

## TypeScript and JavaScript review signals

Select `rulesets: [lang-typescript]` and the desired rule IDs. All sixteen
rules are opt-in and fixed to `languages: [typescript]`, which includes
`.ts`, `.tsx`, `.js`, `.jsx`, `.mjs` and `.cjs`. Six inspect changed UTF-8
lines with bounded `source-pattern` matching and accept `paths` and
`prohibited_patterns.typescript` overrides. A pattern can match a comment or
string and cannot establish data flow, receiver type or production reachability.
The two comment rules cover only same-line syntax; the contact marker rule
does not classify personal data. Use the [ESLint reference](eslint-ratchet.yaml)
for semantic lint results.

| Rule | Default | Review signal |
| --- | --- | --- |
| `ts-no-eval` | error | call to global `eval` or its file-local alias |
| `ts-no-debugger` | error | debugger statement, including inline statements |
| `ts-no-alert` | warning | call to a global browser dialog or its file-local alias |
| `ts-no-implied-eval` | error | known string as the first argument to a global timer or its alias |
| `ts-no-new-function` | error | global Function constructor or its alias, with or without new |
| `ts-eqeqeq` | warning | loose equality operator |
| `ts-no-extend-native` | error | direct native prototype assignment |
| `ts-no-prototype-builtins` | warning | direct prototype method call |
| `ts-secure-randomness` | warning | Math.random call for review |
| `ts-no-unsafe-postmessage` | warning | postMessage call for origin review |
| `ts-no-commented-code` | warning | code-like line comment |
| `ts-no-personal-info-in-comments` | warning | contact marker in same-line comment |
| `ts-no-with` | warning | with statement |
| `ts-no-var` | warning | var declaration |
| `ts-no-arguments` | warning | arguments object reference |
| `ts-exported-function-return-type` | warning | Exported `.ts` or `.tsx` function lacks an explicit return type. Constructors, callbacks and inferred arrows are excluded. |

## Go review signals

Select `rulesets: [lang-go]` and the desired rule IDs. All seventeen rules are
opt-in and fixed to `languages: [go]`. Ten inspect changed UTF-8 `.go` lines with
bounded `source-pattern` matching. Those rules accept `paths` and
`prohibited_patterns.go` overrides. Comments and strings can match. SQL
formatting does not establish taint, `math/rand` may serve nonsecurity uses,
the panic rule does not determine function visibility, and the cgo rule does
not prove a missing free. Use the [golangci-lint reference](golangci-lint-ratchet.yaml)
for semantic lint results.

| Rule | Default | Review signal |
| --- | --- | --- |
| `go-sql-injection` | error | SQL keyword in same-line fmt.Sprintf or string concatenation |
| `go-insecure-randomness` | warning | math/rand import or common call |
| `go-tls-insecure-skip-verify` | error | literal InsecureSkipVerify true |
| `go-hardcoded-credentials` | error | literal credential assignment |
| `go-ssh-insecure-ignore-host-key` | error | InsecureIgnoreHostKey call |
| `go-file-permission-creation` | warning | literal 0666 or 0777 mode in file write call |
| `go-panic-in-exported-function` | warning | panic call for visibility review |
| `go-cgo-cstring-without-defer-free` | warning | C.CString or C.CBytes allocation call |
| `go-relative-import-path` | warning | relative import path |
| `go-dot-import` | warning | dot import in an individual or grouped import specification |
| `go-sensitive-info-in-log` | warning | sensitive variable name in log call |
| `go-float-loop-counter` | warning | floating literal for-loop initializer |
| `go-unsafe-package` | warning | unsafe package usage |
| `go-os-exit` | warning | os.Exit or runtime.Goexit call |
| `go-import-alias` | warning | aliased import |
| `go-unchecked-type-assertion` | warning | Single-result type assertion outside a comma-ok binding or type switch |
| `go-switch-missing-default` | warning | Expression or type switch lacks its own default branch |

## C and C++ review signals

Select `rulesets: [lang-c]` and individual rule IDs. The seven original rules
use changed-line `source-pattern` matching with `paths` and
`prohibited_patterns.c` / `.cpp` overrides. These regex signals may match
comments or strings. Three rules (`c-no-atoi`, `c-no-goto`,
`c-no-process-launch`) instead use bounded `native-syntax` parsing and accept
only `paths` and their fixed `languages: [c, cpp]` scope. `.c` uses the C grammar; `.h`, `.cc`, `.cpp`, `.cxx`, `.hh`, `.hpp`, `.hxx`
use the C++ grammar (which also recognizes C header syntax). This avoids
rejecting C++ declarations in ambiguously named `.h` files.
They ignore comments and literals, and inspect syntax intersecting changed
lines. Direct API calls accept unqualified, global and `std::` names, including
`(atoi)(s)` and `(::std::atoi)(s)`. The C++ grammar can parse the latter
as a cast. The check excludes pointer types, type qualifiers, member calls
and other namespaces. Unqualified shadowing cannot be
resolved. None of these rules establishes type safety, data flow or CERT
compliance. Use the [GCC SARIF ratchet reference](gcc-analyzer-ratchet.yaml)
for semantic analyzer evidence.
The thirteen additional C/C++ reviews from `c-buffer-missing-terminator`
through `c-timer-missing-data` use `language-syntax` and the same file
extensions. See [configuration and limits](#configuring-the-additional-syntax-checks)
for the two rule-specific lists and the baseline needed for layout review.
The internal clauses come from the C V5.5 and C++ V5.4 language specifications;
the older C&C++ secure coding V3.0 document is explicitly superseded
and is not the current source.

| Rule | Default | Review signal |
| --- | --- | --- |
| `c-array-safety` | error | variable-bound array declaration |
| `c-assertion-discipline` | warning | increment or decrement inside `assert` |
| `c-control-flow` | warning | empty `for` condition or floating loop declaration |
| `c-expression-safety` | warning | increment or decrement inside `sizeof` |
| `c-file-security` | error | `mktemp` or `tmpnam` call |
| `c-function-safety` | warning | `abort`, `exit`, `realloc`, `alloca`, `pthread_exit` or `ExitThread` call |
| `c-numeric-literal` | error | lowercase `l` integer suffix |
| `c-no-atoi` | warning | `atoi`, `atol`, `atoll` or `atof` call |
| `c-no-goto` | warning | `goto` statement |
| `c-no-process-launch` | warning | `system`, `popen`, `exec*`, `WinExec`, `CreateProcess` or `ShellExecute` call |
| `c-buffer-missing-terminator` | warning | Bounded write or full character array followed by a string consumer without visible termination |
| `c-format-type-mismatch` | warning | A literal printf conversion disagrees with a locally known argument type |
| `c-format-argument-count` | warning | A literal format and the supplied argument count disagree, including `%V` log slots |
| `c-unchecked-allocation` | warning | A first visible pointer use after allocation lacks a local null guard |
| `c-shared-struct-layout` | warning | A configured shared record loses or changes existing field tokens or bit widths |
| `c-atomic-read-then-write` | warning | An atomic read and a separate update refer to the same object without an intervening CAS |
| `c-partial-initialization` | warning | Some known fields remain unwritten or an opaque array slot has only one visible field write |
| `c-protocol-case-sensitive` | warning | A configured protocol field and literal meet in a case-sensitive comparison |
| `c-unsigned-subtraction` | warning | An unsigned length difference or container decrement lacks a visible lower bound |
| `c-tristate-negative-only` | warning | A recognized regex result is checked for a negative return only |
| `c-macro-loop-variable` | warning | A statement-like macro writes a free loop counter |
| `c-inconsistent-byte-order` | warning | Converted and raw reads of one network field occur in a function |
| `c-timer-missing-data` | warning | A timer registration follows handler setup without a visible data assignment |

## C++ review signals

Select `rulesets: [lang-cpp]` and individual rule IDs. These rules
are opt-in with fixed `languages: [cpp]`; `cpp-disabled-test` is described under
[historical review signals](#historical-review-signals). The original nine use
same-line `source-pattern` checks and accept `paths` / `prohibited_patterns.cpp`.
Seven rules from `cpp-no-reinterpret-cast` through
`cpp-no-using-namespace-in-header` use `native-syntax`, accept only `paths`
and the fixed language scope, and also parse `.h` as C++.

The separate `cpp-shared-test-state` check uses `language-syntax` to compare
visible mutations across GoogleTest cases.

The seven `native-syntax` rules skip comments, ordinary/raw strings and character literals.
They handle multiline syntax and report nodes intersecting diff-added lines;
unchanged syntax is not reported. The header rule covers changed `.h`, `.hh`,
`.hpp`, `.hxx` files, including existing headers. Smart-pointer checks recognize
explicit `std::unique_ptr` / `std::shared_ptr` construction with a direct `new`
argument, using parentheses or braces. Numeric macros require an object-like
macro whose replacement is a single numeric literal (optionally signed or
parenthesized), including trailing comments; expression/function macros are
outside that rule's scope.

Parsing is limited to 4 MiB, 200,000 syntax nodes and two seconds per file,
within the shared 30-second rule budget and diagnostic output budget.
Invalid UTF-8, syntax errors, missing snapshot files or exhausted budgets
produce incomplete execution, never a successful empty result. Macro expansion,
conditional-compilation evaluation, typedefs, namespace aliases, shadowing and
symbol/type resolution are not performed; syntax in conditional branches can
be reported regardless of build configuration. Warning findings require review,
not automatic replacement. Use the [Clang SARIF reference](clang-static-analyzer-ratchet.yaml)
or [GCC reference](gcc-analyzer-ratchet.yaml) for semantic analyzer evidence.

| Rule | Default | Review signal |
| --- | --- | --- |
| `cpp-no-realloc` | warning | direct `realloc` call |
| `cpp-no-alloca` | warning | direct `alloca` call |
| `cpp-no-unsafe-memfunc` | error | unbounded C string call |
| `cpp-throw-by-value` | warning | `throw new` expression |
| `cpp-catch-by-reference` | warning | simple class-like value catch |
| `cpp-no-direct-mutex` | warning | direct `.lock()` or `.unlock()` call |
| `cpp-no-std-move-local-return` | warning | `return std::move(...)` expression |
| `cpp-no-unsafe-rand` | warning | `rand()` call |
| `cpp-no-throw-spec` | warning | simple empty `throw()` specification |
| `cpp-no-reinterpret-cast` | warning | `reinterpret_cast` expression |
| `cpp-no-const-cast` | warning | `const_cast` expression |
| `cpp-no-delete-this` | warning | `delete this` expression |
| `cpp-prefer-make-smart-pointer` | warning | direct `new` in the first argument of `std::unique_ptr` or `std::shared_ptr`, including a parenthesized allocation |
| `cpp-use-nullptr` | warning | `NULL` token in C++ code |
| `cpp-no-macro-constant` | warning | numeric `#define` constant |
| `cpp-no-using-namespace-in-header` | warning | `using namespace` in a changed header |
| `cpp-shared-test-state` | warning | A GoogleTest case uses a shared mutable symbol left modified by an earlier case |

## Python review signals

Select `rulesets: [lang-python]` and the desired rule IDs. All nineteen rules
are opt-in and fixed to `languages: [python]`. Eight inspect changed UTF-8 `.py`
lines with bounded `source-pattern` matching. Those rules accept `paths` and
`prohibited_patterns.python` overrides. Calls and names are review signals:
they do not prove tainted input, credential validity, production use, safe YAML
Loader selection or sensitive log content. Use the [Ruff reference](ruff-ratchet.yaml)
for semantic lint results.

| Rule | Default | Review signal |
| --- | --- | --- |
| `py-eval-exec` | error | direct eval or exec call |
| `py-shell-equals-true` | error | same-line subprocess call with shell=True |
| `py-insecure-randomness` | warning | common random module call |
| `py-tls-verify-disabled` | error | literal verify=False assignment |
| `py-yaml-unsafe-load` | error | yaml.load call for Loader review |
| `py-sql-string-format` | error | formatted first argument of an execute/executemany call |
| `py-hardcoded-credentials` | error | credential-like name assigned a literal |
| `py-tempfile-mktemp` | error | tempfile.mktemp call, including imported and assigned aliases |
| `py-bare-except` | warning | bare except clause |
| `py-no-global-in-function` | error | a changed `global` statement in a function or method |
| `py-mutable-default-argument` | warning | list, dict or set expression in a parameter default |
| `py-assert-in-production` | warning | assert statement for context review |
| `py-sensitive-info-in-log` | warning | credential-like name in logging call |
| `py-pickle-load` | error | pickle, shelve or marshal load call |
| `py-jsonpickle` | error | jsonpickle load, loads or decode call |
| `py-none-comparison` | warning | equality comparison against None |
| `py-walrus-operator` | warning | assignment expression |
| `py-lambda-assignment` | warning | lambda assigned to a name |
| `py-unsafe-tar-extractall` | warning | Tar archive extraction lacks a recognized data filter or visible member check |

## Structured language reviews

The following 58 rules use `language-syntax`.

| Language | Rules |
| --- | --- |
| Java | `java-empty-catch`, `java-finally-exit`, `java-manual-gc`, `java-thread-yield`, `java-thread-stop`, `java-implicit-locale` |
| Python | `py-eval-exec`, `py-tempfile-mktemp`, `py-bare-except`, `py-no-global-in-function`, `py-none-comparison`, `py-walrus-operator`, `py-lambda-assignment`, `py-sql-string-format`, `py-mutable-default-argument`, `py-assert-in-production`, `py-unsafe-tar-extractall` |
| Go | `go-unsafe-package`, `go-os-exit`, `go-import-alias`, `go-dot-import`, `go-relative-import-path`, `go-unchecked-type-assertion`, `go-switch-missing-default` |
| TypeScript and JavaScript | `ts-no-with`, `ts-no-var`, `ts-no-arguments`, `ts-eqeqeq`, `ts-no-alert`, `ts-no-eval`, `ts-no-new-function`, `ts-no-implied-eval`, `ts-no-debugger`, `ts-exported-function-return-type` (TypeScript only) |
| Shell | `shell-eval`, `shell-alias`, `shell-chmod-read`, `shell-comparison-spaces`, `shell-trap-uncapturable`, `shell-assignment-spaces`, `shell-unquoted-variable`, `shell-trap-local-variable`, `shell-single-quoted-variable` |
| C and C++ | `c-buffer-missing-terminator`, `c-format-type-mismatch`, `c-format-argument-count`, `c-unchecked-allocation`, `c-shared-struct-layout`, `c-atomic-read-then-write`, `c-partial-initialization`, `c-protocol-case-sensitive`, `c-unsigned-subtraction`, `c-tristate-negative-only`, `c-macro-loop-variable`, `c-inconsistent-byte-order`, `c-timer-missing-data` |
| C++ | `cpp-shared-test-state` |
| YAML | `yaml-numeric-semicolon` |

All accept `paths` and fixed `languages`. Only the layout and protocol checks
also accept identifier lists. Tree-sitter parses programming languages and a
YAML parser supplies scalar events. Comments and example text are excluded.
Formats, deferred trap programs and single-quoted Shell operands are examined
in their specific syntactic roles. Executable interpolations remain in scope.

### Configuring the additional syntax checks

The 22 reviews added for issues #121 and #122 are opt-in warnings. The two
Go checks, the TypeScript return check and the Python tar check default to
`required: true` once enabled. The other 18 default to `required: false`.
A completed warning can have a failing check verdict and still allow a
passing gate. Review each “需确认” message against its source context.
Use `rules describe <id> --format json` for the effective parameters.
`rules schema --builtin language-syntax --format json` exports the
[definition schema](schemas/language-syntax.schema.json). The plain
`rules schema` command continues to describe project rule V1.

Use the [trial policy](examples/syntax-reviews.yaml) to try all 22 rules together.
Replace its record and field names with project identifiers. Merge selected
entries into the existing policy. Include the IDs in any explicit profile that
should run them.

```yaml
schema_version: 1
rulesets: [lang-c, lang-cpp, lang-yaml]
rules:
  c-shared-struct-layout:
    parameters:
      shared_structs: [QueueHeader, SharedEntry]
      paths: ["include/**"]
  c-protocol-case-sensitive:
    parameters:
      protocol_fields: [expect, connection]
  cpp-shared-test-state: {}
  yaml-numeric-semicolon: {}
```

For CLI editing, configure `shared_structs` before enabling the layout rule.

```sh
qualitygate rules configure c-shared-struct-layout --param 'shared_structs=["QueueHeader","SharedEntry"]'
qualitygate rules enable c-shared-struct-layout
```

- Both name lists take 1–128 distinct ASCII identifiers of at most 128 bytes.
  The protocol list defaults to `[value]`. Restrict it to fields with a
  case-insensitive contract. The layout rule has no default names. It compares
  existing ordered field tokens, including bit widths, between baseline and
  current declarations. A trailing field is allowed. A typedef spelling change
  can warrant a review even when the ABI stays the same. Missing baseline
  evidence on a modification or conditional field layouts block evaluation.
- A native finding can involve two source locations. `related_line` points to
  the other location, in `baseline_path` for a layout comparison. Review the
  exact revision. These checks use local spellings, visible declarations and
  branch guards. External aliases, build flags, macro expansion and paths
  through callees remain unresolved. A single field write to an unknown
  `array_push` slot can be intentional. Compare `assigned_fields` with
  `declared_fields`, which is null when a declaration is unavailable.
  Layout evidence includes the record `symbol` and the first `change_kind`.
  The protocol check excludes command options such as `argv[i].value`.
- A bounded write is reviewed when a visible string consumer follows. An
  explicit terminator or precision such as `%.*s` suppresses that use.
  Known format APIs recognize literal conversions, `%%`, width, precision,
  numbered arguments and `%V`. Dynamic formats, unsupported dialects and
  unknown argument types require separate review. Check `expected_arguments`
  against `supplied_arguments` for arity and inspect the one-based
  `argument_index`, `expected_type` and `observed_type` for type conflicts.
- The GoogleTest check tracks visible globals and static fixture members.
  A fresh instance field, reset before first use, or visible per-case cleanup
  can remove the signal. A conditional reset can be skipped. Check intentional
  shared event collectors manually. The first C/C++ parser error reports a
  one-based line and byte column. Inspect the surrounding macro or declaration
  when the parser points just past the cause.
- Restrict `shell-unquoted-variable` to appropriate scripts. Intentional
  splitting of optional command flags occurs in real scripts. Double quotes,
  length expansions, assignments, case selectors and for lists are excluded.
  Trap actions referencing a local after return are checked separately from
  ordinary single-quoted operands. A literal saved for immediate use as an
  entire `eval` or `trap` command in the same scope is excluded from the
  single-quote check. Shell code is never executed.
- For tar extraction, inspect the receiver and visible archive member checks.
  The literal `filter="data"`, a resolved data filter or a recognized preceding
  member check can suppress the finding. Verify that the guard rejects suspect
  paths and that a comprehension yields the member it checked. A reversed
  or bypassed predicate still prompts review. Confirm the deployed Python version
  and actual validator behavior. The CLI does not open archives.
- Pilot `c-tristate-negative-only`, `c-macro-loop-variable`, `c-inconsistent-byte-order`, `c-timer-missing-data`, `yaml-numeric-semicolon`
  individually. Evidence for their prevalence is limited. The YAML check
  only inspects unquoted scalar values in `.yml` and `.yaml` files. Quoted
  values, block strings, mapping keys and comments are excluded.

### Python function state

[`py-no-global-in-function`](rules/lang-python/py-no-global-in-function.yaml)
reports one finding per changed `global` statement in a `def` or `async def`,
including methods and nested functions. A declaration such as `global x, y`
counts once even without an assignment. A change on a continuation line
selects the entire declaration. Editing only an assignment on another line
leaves it out of scope. Module and class bodies, `nonlocal`, comments and string
contents are excluded. For writes, pass a state object to the function or
return the updated value. This rule does not track indirect state changes.

```yaml
schema_version: 1
rulesets: [lang-python]
rules:
  py-no-global-in-function: {}
```

Version 2 of `ts-eqeqeq` requires a changed `==` or `!=` operator. The
diagnostic spans its binary expression. `ts-no-debugger` recognizes inline
statements. `go-dot-import` checks the dot binding and `go-relative-import-path`
checks decoded paths equal to `.` or `..` or starting with `./` or `../`,
including raw strings and aliased imports. `py-mutable-default-argument`
requires a changed default value and recognizes list, dict and set literals,
comprehensions and calls to the corresponding built-ins, including annotated and lambda
parameters. Defaults use the enclosing scope. A parameter on the function being
defined cannot shadow that default's constructor. `py-eval-exec` checks calls to
the built-in functions of the same names. Both checks resolve explicit builtins
imports, simple aliases and local bindings. An annotation without a value
reserves a function local but does not assign a module or class attribute.
Dynamic factories and runtime
rebinding remain outside this analysis. `py-assert-in-production`
checks actual assert statements. Set `paths` to select production files.

Version 2 of `py-tempfile-mktemp` follows `import tempfile as tmp`,
`from tempfile import mktemp as reserve` and simple assignments such as
`name = tmp.mktemp`. The Python call index pairs flat names with an
equal-length tuple or list, including swaps. Starred elements and dynamic
iterables leave the new values unknown. A fragment may use an unbound `tempfile.mktemp()`.
Bare `mktemp()` needs a binding to that function. Only a changed callee or
opening parenthesis triggers review. A later edit to a suffix alone is ignored.

Version 2 of `ts-no-alert` checks `alert`, `confirm` and `prompt`.
`ts-no-eval` checks `eval`. Both checks accept parenthesized calls,
`(0, eval)(code)` and aliases such as `const {prompt: ask} = window; ask(msg)`.
They require a changed callee or opening parenthesis. Local declarations and
replacement assignments can hide these targets. Tagged templates and
constructor calls to these functions fall outside the checks.

Version 2 of `ts-no-new-function` checks `Function(body)`, `new Function(body)`
and `new Function`. The trigger extends from the start of the expression
through the opening parenthesis or the end of a constructor without arguments.
`ts-no-implied-eval` checks `setTimeout` and `setInterval` through their first
argument. Strings, templates, their simple aliases and concatenation with a
known string count. A function callback or an edit confined to the delay does
not trigger a finding. All four rules follow unshadowed globals, static members
of `window` and `globalThis`, simple assignments and first-level object
destructuring. Static writes and deletions of known global functions through
those objects or their aliases affect subsequent reads. Previously saved aliases retain their
values. A local declaration hides only the bare name. Type-only imports leave
runtime globals visible. Dynamic keys, writes to arbitrary objects, wrappers,
conditional execution and cross-file values require review.

The Java call checks recognize zero-argument `System.gc()`, `Runtime.getRuntime().gc()`
and `Thread.yield()`, including `java.lang` qualification. They exclude visible
local owners with the same name. `java-implicit-locale` checks edits to the method
name or empty arguments of `toLowerCase()` and `toUpperCase()` on explicit receivers.
The `java-thread-stop` rule checks zero-argument calls on explicitly typed
Thread instances, local subclasses, generic class bounds, casts, `new Thread()`, simple `var`
initializers and `Thread.currentThread()`. It keeps the standalone
`thread.stop();` fragment outside class bodies. Unresolved factory results,
cross-file receiver types, static import aliases and runtime values need separate review.

Use complete source files for exception checks. In version 2, `py-bare-except`
requires a change in an untyped exception header through its colon.
`java-empty-catch` treats comments and empty statements as an empty body.
`java-finally-exit` reviews returns, explicit throws and jumps out of the
nearest `finally` block. A change to the `finally` keyword also checks retained
exits. Local jump targets, nested methods and lambda returns are excluded.
A handler inside this same block suppresses a throw only if its protected
body contains the throw and its catch types cover all inferred types. The
check follows both branches of a conditional throw, local subclasses, type parameter bounds,
selected JDK supertypes, multi-catch and rethrows. Unknown throws still need review unless a handler catches Throwable.
Frozen version 1 definitions keep their text matching behavior.

Python checks adjacent equality operands against `None`, assignment expressions,
and named lambda assignments. Go resolves actual standard-library import paths,
including grouped, named and dot imports, with file-local lexical shadowing.
Changed imports also review retained calls; changed unsafe imports are reported
once. Named import aliases exclude blank and dot imports. TypeScript checks
`with`, `var` and implicit function `arguments`, including inherited arrow use;
properties, explicit bindings and type-only parameters are excluded.
Shell checks actual commands with static quoted names and `command`/`builtin`
wrappers. Alias queries are excluded. `chmod` examines its symbolic mode operand
for removal of read permission from all classes, not filenames or final effective
permissions; recursion is not required. Dynamic command names/modes, runtime
aliases, cross-file type resolution and ambiguous Go keyed-field names are outside
this analysis. Their packaged severities apply; findings do not establish safety.

`py-sql-string-format` inspects the first positional argument of calls named
`execute` or `executemany`, including attribute calls. It recognizes f-string
interpolation, a direct `.format(...)` call, or a Python `%` operation, including
multiline syntax. Only changes through the first argument trigger review.
Later bound parameters alone do not. A chained `py-none-comparison` finding
requires a changed adjacent equality pair containing `None`.
Literal DB-API placeholders such as `%s` and `%(name)s` with
separately bound parameters do not match. It does not resolve database receiver
types, query variables, keyword query arguments or taint; an f-string without
interpolation does not produce a finding.

`shell-comparison-spaces` checks the delimiter boundaries of Bash-parsed test
commands. Array subscripts, glob arguments, comments and quoted examples do not
match. Only this rule permits a specific parser recovery: a missing `]]` node
whose two closing characters already exist as unquoted words attached to the
preceding operand. Every other parser error or missing node, including errors
elsewhere in the same file, remains incomplete. This recovery reports the
missing spaces in `[[$a == $b]]` without treating arbitrary broken syntax as a
complete analysis.

`shell-trap-uncapturable` checks static signal operands after a static trap
action. `KILL` and `STOP` are case-insensitive and permit the `SIG` prefix;
numeric `9` is also recognized. Signal numbers such as `19` are platform-specific
and are not assumed to mean STOP. Action text, query forms (`-p`, `-P`, `-l`) and
reset forms do not match. Dynamic actions/signals are unresolved, and the rule
does not resolve shell functions shadowing builtins. The same static quoted
command names and `command`/`builtin` wrappers apply.

Parsing is bounded to 4 MiB per file, 200,000 traversal/binding work steps and a
2-second per-file deadline, within shared rule time and diagnostic budgets.
Invalid UTF-8, malformed syntax outside the specific comparison recovery, and
exhausted budgets produce incomplete execution. Version 1 frozen definitions of
the 23 migrated language rules retain their original `source-pattern` implementation
and regex parameters. Version 2 definitions reject `prohibited_patterns`.
Review local overrides before migrating. A distinct project text rule can
preserve a custom expression when it remains appropriate.
Selfcheck observations report the selected definition's version, including failed
and incomplete evaluations.

## Rust review signals

Select `rulesets: [lang-rust]` and the desired rule IDs, including when
upgrading a policy that loaded these rules from `shared`.
All three Rust rules are opt-in source patterns with fixed `languages: [rust]`.
They inspect changed UTF-8 lines and allow `paths` and
`prohibited_patterns.rust` overrides. They do not establish FFI safety,
attacker-controlled paths or macro expansion safety. The macro rule covers
same-line definitions only; comments and strings may match. Use the
[Clippy ratchet reference](clippy-ratchet.yaml) for semantic lint analysis.
The internal clauses come from the Rust V1.2 language specification through the
`internal-rust-coding` source, alongside the public Rust reference and
libloading API sources; ownership, lifetime and data-flow clauses remain
capability gaps rather than regex enforcement.

| Rule | Default | Review signal |
| --- | --- | --- |
| `rust-extern-without-abi` | warning | extern block opening without an ABI string |
| `rust-untrusted-dynamic-library-loading` | error | nonliteral dynamic library path argument |
| `rust-unsafe-block-in-macro-definition` | warning | unsafe block in a same-line macro definition |

## Shell conventions

Select `rulesets: [lang-shell]` and the desired rule IDs, including when
upgrading a policy that loaded these rules from `shared`.
All twenty-four Shell rules are opt-in and use a fixed `shell` scope. Source
patterns inspect changed lines in `.sh`, `.bash`, and extensionless scripts
with a recognized `sh` or `bash` shebang. Each accepts `paths`; the thirteen
source-pattern rules accept `prohibited_patterns.shell` overrides. They are
lexical review signals, not proof of an exploit or broken execution. Comments,
strings, valid uses of `exec`, checksums, signal numbers, and continued pipelines
can match. The password-read pattern covers simple forms, not every flag
combination. The stream-merge pattern targets a following conflicting
redirection. `shell-missing-shebang` checks added scripts and changed first
lines; a file with no extension or shebang cannot be identified as Shell.
`shell-commented-dead-code` requires three consecutive code-like comments
with at least one added line. Selected invalid UTF-8 and exceeded budgets
remain incomplete.

`shell-assignment-spaces` version 2 reviews actual commands whose bare identifier
name is followed by an unquoted argument beginning with `=` or `+=`. It also
covers inline commands and static `command`/`builtin` wrappers. Empty assignments
and command prefixes such as `IFS= read -r line` are valid. `VALUE= command`
cannot be proven wrong from whitespace alone and does not match. Neither do
test operands, comments, heredoc text or quoted examples, including multiline
text. Declaration commands such as `local VALUE = bad` remain outside this rule.
This is an assignment-like command heuristic: commands such as `echo = bad`
can match legitimately because runtime command intent is unresolved. Review the
context before changing code. Frozen version 1 definitions retain their old
line pattern.

| Rule | Default | Review signal |
| --- | --- | --- |
| `shell-hardcoded-secret` | error | Flag quoted credential assignments |
| `shell-debug-mode` | warning | Review xtrace and verbose shell execution |
| `shell-env-dump` | warning | Review environment dump commands |
| `shell-weak-crypto` | warning | Review legacy algorithm tokens in shell scripts |
| `shell-password-echo` | warning | Review password reads without silent mode |
| `shell-sql-injection` | error | Flag database client commands with interpolated variables |
| `shell-exec-terminates` | warning | Review exec replacing the current shell |
| `shell-assignment-spaces` | error | Review assignment-like command names followed by =/+= arguments |
| `shell-comparison-spaces` | error | Flag comparison delimiters missing inner spaces |
| `shell-line-start-operator` | warning | Review leading pipe or logical operators |
| `shell-stream-merge-position` | warning | Review stream merges followed by conflicting redirections |
| `shell-trap-uncapturable` | error | Flag static trap signal operands naming KILL/STOP or 9 |
| `shell-trap-numeric-signal` | warning | Review numeric trap signal identifiers |
| `shell-trap-double-quotes` | warning | Review double-quoted trap handlers |
| `shell-tilde-path` | warning | Review tilde path components |
| `shell-temp-file-hardcoded` | warning | Review predictable temporary paths |
| `shell-missing-shebang` | error | first-line interpreter directive on added Shell scripts |
| `shell-commented-dead-code` | warning | three or more consecutive code-like comment lines |
| `shell-eval` | warning | eval usage in a script |
| `shell-alias` | warning | alias definition in a script |
| `shell-chmod-read` | warning | chmod removing read permission |
| `shell-unquoted-variable` | warning | Expansion in a shell word subject to splitting or globbing |
| `shell-trap-local-variable` | warning | Deferred trap action references a local from its defining function |
| `shell-single-quoted-variable` | warning | Single-quoted operand contains a named variable reference |

## YAML values

Select `rulesets: [lang-yaml]` and enable individual checks.

| Rule | Default | Review signal |
| --- | --- | --- |
| `yaml-numeric-semicolon` | warning | A plain numeric value ends with a semicolon, for example `threshold: 2097152;` |

## Added-file artifact checks

The shared `no-committed-binaries` and `oversized-added-file` rules use the
`files` capability. Both have `enabled: false` and `required: false` by default.
Enable the rules the repository adopts and include them in the delivery profile.

`no-committed-binaries` defaults to error. It matches these case-insensitive
final filename suffixes and scans up to the first 4 KiB of unmatched files for
NUL or invalid UTF-8. A UTF-8 character that continues beyond the sample is
handled as a partial sample.

`.class`, `.jar`, `.war`, `.ear`, `.so`, `.dll`, `.dylib`, `.exe`, `.o`, `.a`,
`.lib`, `.pyc`, `.pyo`, `.wasm`.

Set `binary_extensions` to the full desired suffix list. Set `scan_content`
to `false` for suffix-only checking. Size checking is independent.
`oversized-added-file` defaults to warning above 1 MiB (1,048,576 bytes).
Configure `max_added_bytes` to the byte ceiling for captured added files.

Both rules select snapshot change kind `added`. `allow_paths` exempts
repository-relative globs from the configured rule. Selection and acquisition
precede evaluation. Use `unstructured_documents.retain` for resources excluded
by default that need inspection, and inspect `doctor` when a file exceeds the
snapshot acquisition limit. [Snapshot resource policy](operations.md#default-document-and-media-acquisition-exclusions)

Each invocation examines up to 10,000 selected, non-exempt additions and
32 MiB of prefix bytes, subject to the rule deadline. Findings include file-level
evidence for `kind`, `extension`, and full captured `bytes`. Exhaustion leaves
the check incomplete. Set `required: true` when the repository requires
complete evidence for delivery. Inspect defaults and parameters with
`rules describe no-committed-binaries` and `rules describe oversized-added-file`.

## Architecture dependency graph

Enable `shared/dependency-graph` by selecting the `shared` ruleset, declaring
`architecture.path` and `source_paths`, and setting `rules.dependency-graph.enabled: true`.
Use `rules describe dependency-graph` for `layers` (low to high), `undeclared`
(`report` or `incomplete`) and `max_unresolved_percent` (0–100, default 0).
Only inventory edges of kind `uses` authorize directed imports. Inspect
`evidence.cycle` and its `hops` for actionable source locations; even permitted
edges can form cycles. The unresolved ratio excludes proven external dependencies.
A budget gap returns incomplete with no partial graph diagnostics. The runtime
advertises `architecture.dependency-graph.v1`.

## Architecture rules

`import-boundary` is packaged for Java, Python, Rust, TypeScript/JavaScript and
Go. It is disabled by default and requires at least one nonempty
`declared_imports` or `forbidden_imports` map when enabled. Both maps accept `all`
and language keys, each with a bounded list of regular expressions. Within the
`paths` and `languages` scope, the rule classifies parsed imports intersecting
added lines. A forbidden match takes precedence over a declared match.

For a changed import with a configured boundary and no match, set `undeclared`
to `report` for a violation, `incomplete` for blocked execution, or `off` to
count it without a finding. Omission uses `report` for languages with declared
patterns and `off` for languages with only forbidden patterns. A changed import
in a language with neither type of pattern blocks the check in all three modes.
For a required check, the missing language is named in `gate.blockers` and the
CLI returns exit code 2. JSON metadata exposes `boundary_languages` and
`undeclared_count`, and diagnostic evidence exposes `classification`,
`language` and `pattern`.

Rust's declared patterns use the `use` argument, excluding any visibility
specifier or final semicolon. Rust forbidden patterns and all patterns for the
other languages use the existing import text. One Rust grouped `use` or Python
multi-name `import` is one matching node. Go uses one fact per import spec,
formatted as `import ` followed by the optional alias and quoted package path.
The diagnostic range covers the parsed node. The rule checks source syntax.
For Java Maven dependency facts, use `module-boundary` and `used-undeclared`
with their documented prerequisites.

For a policy scoped to Rust, configure the allowed prefix and a forbidden
subtree as follows.

```yaml
rules:
  import-boundary:
    enabled: true
    required: true
    severity: error
    parameters:
      languages: [rust]
      declared_imports:
        rust: ['^crate::interfaces(::|$)']
      forbidden_imports:
        rust: ['^use crate::interfaces::internal(::|;)']
```

`rules describe import-boundary` displays the parameters. To export the JSON
Schema for an enabled rule's parameter object, run
`rules schema --builtin import-boundary`.

## Agent workflow

1. Read the relevant file under `references/rules/` and this guide.
2. Run `rules list --format json` using the selected bundled executable.
3. Explain the rule's snapshot evidence, default severity, and limits.
4. Confirm that the task covers the candidate-policy change; use existing
   authorization and ask only for a missing material choice or required approval.
   Do not invent a severity or architecture boundary.
5. Follow [repository verification](verification.md) and report warnings,
   violations, and incomplete evidence separately.

The optional `lang-java` package adds six fixed-Java `source-pattern` reviews
and six `language-syntax` reviews of calls and exception handling. See the repository Java rule triage
guide for exact scope. Comments, strings, aliases and multiline forms limit
lexical findings. The internal clauses come from the Java V5.4 language
specification through the `internal-java-coding` source, alongside the public
CodeArts Check rule-set source. Type, ownership and data-flow clauses still
require additional evidence.

The internal developer-testing (DT) specification family (Java/Go/Python V1.0, C++/JavaScript&TypeScript V1.1) is archived through the `internal-*-dt-coding` sources. Its naming clauses map to the existing `test-naming` review; structure, isolation, assertion and behavioral clauses need test execution evidence and remain review guidance. The `internal-dt-clean-code` and `internal-dt-guide` sources are advisory guides and do not define executable rules.

## Historical review signals

These three rules require explicit selection and default to `required: false`,
`severity: warning`. Each inspects added lines of supported source files only.

| Rule | Scope | Default signal |
| --- | --- | --- |
| `cpp-disabled-test` | C++ | `DISABLED_` marker; review reason, tracking issue and replacement coverage |
| `c-ignored-atomic-cas` | C and C++ | `(void)` discard of `atomic_compare_exchange_weak/strong`, including `_explicit`; review failure handling |
| `workaround-marker` | Supported source languages | `workaround`, `temporary fix`, `暂时规避`, `临时方案`, `临时绕过`; review root-cause issue, owner/expiry and removal plan |

Matches are review signals, not proof of semantic defects or missing metadata.
Adding a reason, issue or replacement-test reference does not suppress a marker.
Restoring the test, handling the result or removing the temporary implementation
can remove its signal; deleting explanatory comments alone does not prove repair.
Comments/literals can match, multiline/indirect calls can escape detection, and
`.h` is classified as C (outside `cpp-disabled-test`). Markdown is not scanned.

Use the [review cards](review-pack.md) for contextual review and
[design review](design-review.md) for Clean Code, Clean Architecture, DRY and SOLID
tradeoffs. Literal diagnostic message/fix metadata belongs to the built-in YAML;
it provides guidance without proving the concern or changing the verdict.
Existing parameter configuration can select an ecosystem-specific CAS API; this override replaces
the default patterns, so retain standard patterns explicitly if both are needed:

```yaml
schema_version: 1
rulesets: [lang-c]
rules:
  c-ignored-atomic-cas:
    enabled: true
    required: false
    severity: warning
    parameters:
      prohibited_patterns:
        c: ['\(\s*void\s*\)\s*ngx_atomic_cmp_set\s*\(']
        cpp: ['\(\s*void\s*\)\s*ngx_atomic_cmp_set\s*\(']
```

This configured symbol does not imply cross-language or general CAS coverage.
C++ gtest test-entity extraction and naming remain deferred; a name regex can
express `_when_`, but cannot supply the missing entity producer.
