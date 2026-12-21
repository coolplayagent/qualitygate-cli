# Built-in and custom rules

[简体中文](../../zh/02-reference/02-rules.md) · [Volume index](README.md)

Upgrading the Skill keeps existing supported rule schemas and revisions. Source reviews stay bound to unchanged rule definitions, sources and effective settings across CLI releases. Signed active policies retain their evaluator identity check.

## Rule sources and categories

Rules come from version-matched Skill assets, repository packages under
`qualitygate/rules`, or a legacy configured custom-rule directory. Categories
organize discovery; packages and individual rules still require explicit
selection. Configuration preserves source identity, parameters, severity,
language, required capabilities, and review metadata.

Built-ins include language-neutral commit and file checks plus opt-in Java,
Python, TypeScript/JavaScript, Go, Rust, Shell, C, C++ and YAML rule packages.
Structure-aware rules use tree-sitter where supported. Many security, logging,
style, and API checks are intentionally line-pattern review signals. Their
finding text states that a match does not prove exploitability, data flow,
runtime behavior, or standards conformance.

When upgrading a policy that used Rust or Shell rules from `shared`, append
`lang-rust` or `lang-shell` to its existing `rulesets`. Keep the existing rule
IDs and overrides. A mixed project can select both packages.

```yaml
schema_version: 1
rulesets: [lang-rust, lang-shell]
rules:
  rust-extern-without-abi: {}
  shell-eval: {}
```

`security-sensitive-api` and `todo-marker` are warnings by default.
Language-specific rules should be enabled only after reading their exact
definition and capability limits.

Internal C and C++ rules cite the C V5.5 and C++ V5.4 language specifications.
The older C&C++ secure coding V3.0 document is superseded by those language
specifications and is not the current source. Line rules remain review signals;
clauses that need type, ownership or control-flow semantics are recorded as
capability gaps instead of being approximated by regular expressions.

The ten internal-standard rules use `native-syntax` C/C++ parsing rather than
line regexes: three `c-no-*` rules and seven C++ rules from
`cpp-no-reinterpret-cast` through `cpp-no-using-namespace-in-header`.
They skip comments and literals, recognize multiline syntax and inspect nodes
intersecting changed lines. Existing headers are included; `.h` uses the C++
grammar for C++ rules. Only `paths` and fixed `languages` are configurable.
API checks recognize parenthesized names such as `(atoi)(s)` and
`(std::system)(cmd)`. They exclude member calls and unrelated namespaces.
Unqualified shadowing and ambiguous C++ casts still need review. For
`std::unique_ptr` and `std::shared_ptr`, only a direct `new` in the first
argument counts, including parentheses around the allocation. Changing a
shared type selects its declarators. Changing one initializer selects only
that declarator. Macro expansion, conditional compilation and type/symbol
resolution still require an external analyzer. Syntax errors and resource-limit
exhaustion produce incomplete execution. Older regex-based rules retain their
explicit textual limitations.

Internal Python V3.4, Go V3.4, Shell V2.2 and JavaScript/TypeScript V3.2 rules
cite the corresponding internal language specifications through the
`internal-python-coding`, `internal-go-coding`, `internal-shell-coding` and
`internal-typescript-coding` sources. Including six Java reviews,
58 structured rules use bounded `language-syntax` parsing, with Go import
bindings, TypeScript lexical scopes and Shell command operands. Comments and
literal text are excluded; executable interpolations remain in scope. Malformed
syntax and exhausted budgets remain incomplete. Cross-file types, runtime
expansion and data flow remain external-analyzer or human-review concerns.
See the [bundled rule guide](../../../skills/qualitygate-cli/references/builtin-rules.md#structured-language-reviews) for exact boundaries.

**Upgrading existing policies.** Since v1.9.0, nineteen changed-code rules have moved to syntax in v2.
They are `go-dot-import`, `go-relative-import-path`, `java-empty-catch`,
`java-finally-exit`, `java-manual-gc`, `java-thread-yield`, `java-thread-stop`, `java-implicit-locale`,
`py-eval-exec`, `py-tempfile-mktemp`, `py-bare-except`, `py-mutable-default-argument`,
`py-assert-in-production`, `ts-eqeqeq`, `ts-no-alert`, `ts-no-eval`,
`ts-no-new-function`, `ts-no-implied-eval` and `ts-no-debugger`. Each check counts matching
constructs with changed tokens. A file can contain several on one line.
`paths` and the fixed `languages` remain available. Review and remove
`prohibited_patterns` overrides before selecting v2. A frozen v1 definition
retains its text matching and added-line count. No rule is enabled by this change.

Java checks explicit `System.gc()`, `Runtime.getRuntime().gc()` and `Thread.yield()`,
including `java.lang` qualification. Local declarations can shadow these owners.
The locale check looks for calls to `toLowerCase()` and `toUpperCase()` on explicit receivers.
The stop rule checks `stop()` on Thread variables and fields, local subclasses,
explicit generic class bounds, casts, new threads and `Thread.currentThread()`. It also recognizes the standalone
`thread.stop();` fragment. Static imports and external factory types need separate evidence.

The JavaScript and TypeScript checks recognize direct `alert`, `confirm`, `prompt`
and `eval` calls and static members of unshadowed `window` and `globalThis`.
They also recognize indirect calls such as `(0, eval)(code)` and
`const {prompt: ask} = window; ask(message)`. The callee or opening parenthesis
must change. A tagged template or a constructor invocation of a browser
dialog or `eval` falls outside these checks.
`ts-no-new-function` checks the global constructor with or without `new`, including
`new Function` without parentheses. The trigger includes the callee and opening
parenthesis when present. `ts-no-implied-eval` also checks changes to the first
argument of `setTimeout` and `setInterval`. It recognizes strings, templates,
simple string aliases and concatenations with a known string. An edit to the
delay alone is ignored. All four checks follow simple assignments, aliases,
static global members and first-level object destructuring. Assignments to
known global functions and deletions of their static properties affect reads
through `window`, `globalThis` and their aliases. In
`const saved = eval; window.eval = parse;`, a later
`saved(code)` still calls the original function. A local declaration hides
only the bare name. Type-only imports leave runtime bindings visible.
Dynamic keys, writes to arbitrary objects, wrappers and runtime control flow
require separate evidence.

**Python function state.** Enable [`py-no-global-in-function`](../../../skills/qualitygate-cli/references/rules/lang-python/py-no-global-in-function.yaml)
to block new or edited `global` statements in `.py` files. It is opt-in,
listed under `style`, and defaults to `required: true` and `severity: error`.

```yaml
schema_version: 1
rulesets: [lang-python]
rules:
  py-no-global-in-function: {}
```

The rule covers ordinary and nested functions, `async def` and methods.
Each statement counts once, even `global x, y` without a subsequent write.
Selection works by changed line. An edit on a continuation line selects the
full declaration. Editing an assignment on a separate line leaves the
declaration out of scope. Two declarations on one changed line produce two
findings. The rule ignores module and class bodies, `nonlocal`, comments and
string contents.
It does not trace indirect writes such as updates through `globals()`.

For example, give the caller ownership of the registry and pass it explicitly.

```python
def set_agent_instance_invalidator(invalidator, registry):
    registry.agent_instance_invalidator = invalidator
```

Python checks built-in `eval` and `exec` calls and `tempfile.mktemp`, including
explicit imports and simple aliases. In `run, create = eval, tmp.mktemp`,
each name receives its corresponding value. A swap such as
`run, create = create, run` reads both old values. This requires flat names
and a tuple or list of equal length without starred elements. Dynamic
iterables leave the targets unknown. A standalone fragment may refer to
`tempfile.mktemp()` without an import. Bare `mktemp()` requires a known binding.
The callee or opening parenthesis must change, even across multiple lines.
A function's aliases use the final visible bindings in outer functions and the
module. An assignment later in the same function still makes the name local.
This approximation cannot determine when a function runs relative to a rebind.

Mutable default constructors use the enclosing Python scope. For example, in
`def f(list, x=list()): ...` the parameter cannot shadow the outer constructor.
A type annotation without a value reserves a function local. At module or
class scope it leaves existing values in place. The check also recognizes a
no-argument call to a local function or its alias when the only statement
returns a list, dict, set or corresponding comprehension. A decorator,
coroutine, generator, parameter or indirect return prevents that inference.

Use complete source files for the three exception rules. Python needs a change
to an untyped `except` header. Java reports an empty catch even if it contains
comments or empty statements. In a `finally` block, changes to the keyword
or an exit statement can trigger review. Returns in nested functions and
jumps that stay inside the block are excluded. A throw covered by a matching handler inside the same
block stays local. For a conditional throw, all branches must be covered.
A rethrow, a mismatched handler or an unresolved type can
still trigger review. File-local inheritance, explicit type parameter bounds and selected JDK supertypes
supply static evidence. A direct call to a unique zero-argument private,
static or final helper in the same class can reveal the thrown type if the
only statement returns a direct zero-argument construction. Runtime exception
routing needs separate verification.

Internal Java V5.4 and Rust V1.2 rules cite the `internal-java-coding` and
`internal-rust-coding` sources. The other six Java rules and three Rust rules use
bounded same-line `source-pattern` matching; comments and strings can match,
and aliases, multiline forms, receiver types, ownership, lifetime and data flow
are not resolved. The developer-testing (DT) specification family
(Java/Go/Python V1.0, C++/JavaScript&TypeScript V1.1) maps its naming clauses to
the existing `test-naming` review; structure, isolation, assertion and
behavioral clauses still need test execution evidence. The two DT guides are
advisory sources and do not define executable rules.

## Reviewing changed code and YAML values

The 22 rules in [#121](https://github.com/coolplayagent/qualitygate-cli/issues/121)
and [#122](https://github.com/coolplayagent/qualitygate-cli/issues/122) require
explicit selection. All emit warnings with “需确认” (review needed).
The two Go checks, the TypeScript export check and the Python tar check default
to `required: true`. The other 18 default to `required: false`. A completed
warning can fail an individual check while the overall gate passes. Inspect
the finding and record its disposition. Test the last five signals separately
on project code before broader use.

| Issue | Rule | Review boundary |
| --- | --- | --- |
| 121 A1 | [`go-unchecked-type-assertion`](../../../skills/qualitygate-cli/references/rules/lang-go/go-unchecked-type-assertion.yaml) | A single-result assertion can panic. A two-result binding or a type switch handles the alternate case. |
| 121 A2 | [`go-switch-missing-default`](../../../skills/qualitygate-cli/references/rules/lang-go/go-switch-missing-default.yaml) | An expression or type switch lacks its own default. A nested fallback belongs to its inner switch. |
| 121 A3 | [`ts-exported-function-return-type`](../../../skills/qualitygate-cli/references/rules/lang-typescript/ts-exported-function-return-type.yaml) | An exported `.ts` or `.tsx` function or signature lacks a return annotation. Local export lists count. Type-only exports, constructors, callbacks and inferred arrows are excluded. |
| 121 A4 | [`shell-unquoted-variable`](../../../skills/qualitygate-cli/references/rules/lang-shell/shell-unquoted-variable.yaml) | An argument or redirect contains an unquoted expansion. Quotes, length expansion, assignments, case selectors and for lists are exempt. |
| 121 A5 | [`py-unsafe-tar-extractall`](../../../skills/qualitygate-cli/references/rules/lang-python/py-unsafe-tar-extractall.yaml) | A tar archive reaches `extractall` without a visible data filter or a recognized member check. Checks must cover the extracted members. Simple aliases and context managers are followed. |
| 122 A1 | [`shell-trap-local-variable`](../../../skills/qualitygate-cli/references/rules/lang-shell/shell-trap-local-variable.yaml) | A deferred trap action references an enclosing function’s local variable. Eager expansion and unrelated names are excluded. |
| 122 A2 | [`c-buffer-missing-terminator`](../../../skills/qualitygate-cli/references/rules/lang-c/c-buffer-missing-terminator.yaml) | A bounded write or filled array reaches a string consumer. An explicit terminator or precision such as `%.*s` protects that use. |
| 122 A3 | [`c-format-type-mismatch`](../../../skills/qualitygate-cli/references/rules/lang-c/c-format-type-mismatch.yaml) | A conversion conflicts with a known declaration, literal or cast. Check the one-based `argument_index`, `expected_type` and `observed_type`. |
| 122 A4 | [`c-format-argument-count`](../../../skills/qualitygate-cli/references/rules/lang-c/c-format-argument-count.yaml) | The literal format consumes a different number of arguments. The count handles `%%`, `%V`, numbered slots and dynamic width or precision. |
| 122 A5 | [`c-unchecked-allocation`](../../../skills/qualitygate-cli/references/rules/lang-c/c-unchecked-allocation.yaml) | A pointer returned by a recognized allocator is dereferenced without a visible guard. Branch, early-exit and short-circuit guards apply in their own regions. |
| 122 A6 | [`c-shared-struct-layout`](../../../skills/qualitygate-cli/references/rules/lang-c/c-shared-struct-layout.yaml) | An existing field token sequence changes in a selected tag or typedef. Pure trailing additions and comment changes are allowed. |
| 122 A7 | [`c-atomic-read-then-write`](../../../skills/qualitygate-cli/references/rules/lang-c/c-atomic-read-then-write.yaml) | A separate read and update use the same atomic object without an intervening compare-exchange. A single read-modify-write operation is exempt. |
| 122 A8 | [`c-partial-initialization`](../../../skills/qualitygate-cli/references/rules/lang-c/c-partial-initialization.yaml) | A nonzeroing allocation has only some known fields written, or an opaque `array_push` slot has one visible field write. Zeroing and complete writes are excluded. |
| 122 A9 | [`c-protocol-case-sensitive`](../../../skills/qualitygate-cli/references/rules/lang-c/c-protocol-case-sensitive.yaml) | A configured protocol field is compared with a literal using a case-sensitive API. Literal pairs and unlisted fields are excluded. |
| 122 A10 | [`c-unsigned-subtraction`](../../../skills/qualitygate-cli/references/rules/lang-c/c-unsigned-subtraction.yaml) | An unsigned length difference or container size decrement lacks a visible lower bound. Check the matching operands or container in the guard. |
| 122 A11 | [`cpp-shared-test-state`](../../../skills/qualitygate-cli/references/rules/lang-cpp/cpp-shared-test-state.yaml) | A GoogleTest case uses a global or static fixture member left modified by another case. Visible resets, setup and cleanup can suppress the signal. |
| 122 A12 | [`shell-single-quoted-variable`](../../../skills/qualitygate-cli/references/rules/lang-shell/shell-single-quoted-variable.yaml) | A single-quoted word contains a named variable reference. Literal text without a reference and known embedded programs are excluded. |
| 122 A13 | [`c-tristate-negative-only`](../../../skills/qualitygate-cli/references/rules/lang-c/c-tristate-negative-only.yaml) | A regex result is checked only for a negative value. Confirm how zero and success are handled. |
| 122 A14 | [`c-macro-loop-variable`](../../../skills/qualitygate-cli/references/rules/lang-c/c-macro-loop-variable.yaml) | A statement-like macro modifies a free loop counter. Local declarations and explicit macro parameters are excluded. |
| 122 A15 | [`c-inconsistent-byte-order`](../../../skills/qualitygate-cli/references/rules/lang-c/c-inconsistent-byte-order.yaml) | The same field is read both raw and through a recognized byte-order conversion in one function. |
| 122 A16 | [`c-timer-missing-data`](../../../skills/qualitygate-cli/references/rules/lang-c/c-timer-missing-data.yaml) | Timer registration follows a handler assignment without a visible data assignment on that event. |
| 122 A17 | [`yaml-numeric-semicolon`](../../../skills/qualitygate-cli/references/rules/lang-yaml/yaml-numeric-semicolon.yaml) | An unquoted numeric value in `.yaml` or `.yml` ends with a semicolon. Keys, comments, block scalars and quoted strings are excluded. |

The [trial policy](../../../skills/qualitygate-cli/references/examples/syntax-reviews.yaml) selects all 22 checks.
Replace the shared record and protocol field names with the names used by your project.
Merge the relevant entries into your policy. The C rules in `lang-c` also cover
C++ files. The GoogleTest check belongs to `lang-cpp`. YAML uses `lang-yaml`.
Select individual rules in any explicit delivery profile.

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

`rules describe <id> --format json` shows valid overrides.
`rules schema --builtin language-syntax --format json` exports the
[definition schema](../../../skills/qualitygate-cli/references/schemas/language-syntax.schema.json).
Plain `rules schema` still describes V1 project rules. Identifier lists require
1–128 distinct ASCII C identifiers of at most 128 bytes each. The protocol list
defaults to `[value]`. Only include fields with a case-insensitive contract.
For the layout check, first run
`rules configure c-shared-struct-layout --param 'shared_structs=["QueueHeader"]'`,
then `rules enable c-shared-struct-layout`. The rule compares tokens across
the selected baseline and current header. `change_kind` distinguishes insertions,
removals, reordering and bit-field edits. A changed type spelling can leave
the ABI unchanged. Check the actual layouts for your target.

A pair can be selected by either changed endpoint. `related_line` locates
the other endpoint in the same file or the layout’s `baseline_path`. Check
intentional word splitting, shared event collectors and unknown record types
before editing. A tar guard depends on the actual validator and interpreter.
Use `filter="data"` where supported and inspect the members before extraction.
Dynamic formats, full alias analysis, macro expansion, interprocedural flow
and runtime values remain outside the built-in evidence.

## From a rule Spec to a verified change

**Before coding**, consider the `shell-eval` rule in the mixed policy above. Its Spec
recommends invoking commands directly with quoted arguments. Inspect that guidance,
then pass the prompt from `agent-contract` to the coding LLM. The prompt includes
the built-ins selected by the full plan and their effective parameters.

```bash
qualitygate rules describe shell-eval --format json
qualitygate agent-contract --worktree --role implementer --format json
```

**After generation**, run `qualitygate check --worktree --profile full --format json`
with the same policy and task. A changed Shell command that calls `eval` produces a
finding under `shell-eval`. Its default severity is a warning. A policy that sets
`severity: error` on this required rule makes the same finding block delivery.

**When a repository needs its own check**, bind a project rule to the relevant clause
in `AGENTS.md` and store the validated candidate in `qualitygate/rules/`. If existing
facts cannot measure the constraint, the Agent can write a checker under `tools/`,
test it on passing, failing and incomplete inputs, and register it through
`checks[].argv`. The ASan template demonstrates this with a project-owned driver
that converts native test results into diagnostics the gate can verify. Adopt the
rule or tool in the repository policy so future changes run the same check.
[Project-rule authoring](../01-user-guide/06-schema-guided-repository-rules.md) ·
[ASan driver and policy](../../../templates/asan/README.md)

## Import boundaries

`import-boundary` is disabled by default. Enable it with a reviewed nonempty
`declared_imports` or `forbidden_imports` map. Both maps combine `all` and
language-specific patterns. The rule checks parsed imports that intersect added
lines in Java, Python, Rust, TypeScript/JavaScript and Go, subject to `paths` and
`languages`. Forbidden matches take precedence over declared matches.

For imports with configured boundaries that match neither map, `undeclared`
accepts `report` (violation), `incomplete` (blocked execution) or `off` (count
only). Omission defaults to `report` for languages with declared patterns and
`off` for languages with only forbidden patterns. An in-scope changed import whose
language has no patterns blocks execution in every mode. A required check in
this state returns exit code 2, with the language in `gate.blockers` and the
check's execution reason. The JSON check metadata lists `boundary_languages`
and `undeclared_count`. Diagnostic evidence includes `classification`, `language`
and `pattern`, with `null` for an undeclared import.

Rust's `declared_imports` patterns see the `use` argument, so `^crate::allowed`
matches `pub use crate::allowed::item;`. Forbidden patterns and declared patterns
for other languages use the existing syntax text. A grouped Rust `use` such as
`use crate::{allowed, other};` is matched as one node. Python also uses one node
per import statement, and Go checks each import spec separately. A call written
as `crate::application::work()` introduces a dependency without an import node.
Use a project architecture checker when the policy requires resolved references.

When upgrading to import-boundary version 2, a policy covering only some languages
can now return exit code 2 for newly changed imports in the remaining languages.
Supply the missing boundary or use `languages` to express the intended scope.
Inspect parameters with `rules describe import-boundary` or export their schema
with `rules schema --builtin import-boundary`.

## Architecture dependency graph

`dependency-graph` is an opt-in rule in the `shared` ruleset. Enable it alongside
the [architecture inventory](01-cli-commands.md#changed-file-architecture-coverage).
For example, a repository with elements `ledger` and `billing` can use this policy.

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

A source import from billing to ledger establishes an observed `billing → ledger`
edge. Declare `{from: billing, to: ledger, kind: uses}` in the inventory to
permit that direction. Other edge kinds and interface declarations give no import
permission. Layers list element IDs from low to high. Explicit permission takes
precedence. An unpermitted import from a higher to a lower layer is a
`reverse_dependency`; every other unpermitted inter-element edge is `undeclared`.
With the default required/error settings, reverse dependencies and directed cycles
return exit 1. An undeclared edge returns 1 in `report` mode or 2 in
`incomplete` mode. Both retain the offending import.

The rule reads the selected target snapshot and its bound policy. Multiple imports
between two elements produce one graph edge. Intra-element imports contribute to
resolution counts. Every distinct simple directed cycle yields a closed
`evidence.cycle`, such as `["billing","ledger","billing"]`, and `evidence.hops`
identifies the supporting imports. Declaring both directions still allows an
observed cycle to be reported. In delivery checks, unchanged files supply graph
context. Findings point to a selected changed import, or to an applicable change
to the local architecture policy. A path filter restricts feedback locations.
For example, `qualitygate check --staged --path src/billing --format json`
can report an import in billing that closes a cycle through unchanged ledger code.
A change confined to a target module or its manifest can affect how an existing
import resolves. Delivery checks attribute a finding to that import only when its
line or the applicable local architecture policy changes.

| Language | Snapshot evidence used to resolve an import |
| --- | --- |
| TypeScript / JavaScript | Relative ES imports and re-exports, literal dynamic imports and unshadowed CommonJS `require`. JavaScript ES imports require an exact file. TypeScript may resolve an extensionless path or directory index to a unique candidate. CommonJS tries the Node file extensions `.js`, `.json` and `.node`; a trailing slash restricts lookup to the directory. Bare aliases, ambiguous TypeScript substitutions and package entry points requiring package.json evaluation are unresolved. |
| Go | The enclosing `go.mod` module path and the imported package directory. The production package files must have a consistent element owner. |
| Java | Package and declared type names. Single static imports use their declaring type. Ambiguous types and package wildcard imports are unresolved. |
| Python | Package directories with `__init__.py`, explicit modules and unambiguous submodule imports. Dynamic names and ambiguous re-exports are unresolved. |
| Rust | Cargo library or binary roots, reachable `mod` declarations, literal `#[path]` files and explicit `crate`, `self` and `super` use paths. Bare aliases, generated inclusions and unproven targets are unresolved. |

Only confirmed external dependencies are counted as external. The integer
`max_unresolved_percent` ranges from 0 to 100. The rule returns exit 2 when
`100 × unresolved_imports` exceeds `max_unresolved_percent ×
(resolved internal imports + unresolved_imports)`. It counts import targets
before edge deduplication and excludes confirmed external imports. Equality is
permitted; an empty denominator has no unresolved imports. See
`metadata.unresolved_imports` and `metadata.unresolved_denominator` in the check.
Unsupported in-scope source languages, ambiguous ownership and parse failures
produce incomplete results. Use source globs that describe the code to be checked.

Acquisition is bounded to 10,000 source files and 100,000 import observations.
The graph allows up to 10,000 element nodes and 100,000 distinct directed edges.
The 30-second deadline covers acquisition and analysis. Diagnostic output is
limited to 10,000 entries and 8 MiB.
Exhaustion returns exit 2 with `graph budget exceeded` and an empty diagnostic
list. Inspect the rule with `qualitygate rules describe dependency-graph` or
`qualitygate rules schema --builtin dependency-graph`. Runtimes advertise
`architecture.dependency-graph.v1`.

## Added source checks

Version 2 of `no-print`, `no-os-path`, `no-bare-except` and `no-test-sleep` selects
only newly added files within the path filter. Python checks recognize explicit imports,
simple aliases, lexical shadowing and continued exception headers. Documentation and
literal strings do not count. Sleep checks also support Java, Go, Rust, JS/TS, C, C++
and Shell. Recognized JS/TS timers include static imports and literal CommonJS
bindings of `setTimeout` from `node:timers/promises` and `timers/promises`.
Other text formats retain the sleep regex. An explicit `pattern` selects
line matching throughout the file, including comments. Frozen v1 assets keep their
text behavior. `matched_entities` counts files. Multiple calls on a line have
separate locations. Missing files, invalid UTF-8, failed parses and exhausted budgets
make the result incomplete.

This policy selects default syntax for tests and a local text convention for Python
output. Each path filter belongs to one rule.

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

## Added-file artifact checks

`no-committed-binaries` and `oversized-added-file` are language-neutral
shared rules with the `files` capability. Both ship with `enabled: false`
and `required: false`. Include the enabled rules in the profile used for delivery.

| Rule | Default severity | Default detection |
| --- | --- | --- |
| `no-committed-binaries` | error | The final filename suffix is one of `.class`, `.jar`, `.war`, `.ear`, `.so`, `.dll`, `.dylib`, `.exe`, `.o`, `.a`, `.lib`, `.pyc`, `.pyo` or `.wasm`, or the first 4 KiB contain NUL or invalid UTF-8. |
| `oversized-added-file` | warning | The captured file contains more than 1 MiB (1,048,576 bytes). A file exactly at the limit passes this check. |

The evaluator selects paths classified as `added` in the chosen snapshot.
Byte-identical renames and changes to existing files fall outside that
selection. `allow_paths` accepts repository-relative globs and exempts matching
files from the configured rule. Media and other default exclusions follow
the [snapshot policy](04-policy-task-and-signed-evidence.md#default-document-and-media-exclusions).
Use `unstructured_documents.retain` for selected excluded resources that need
to be checked.

Override `binary_extensions` with the complete desired suffix list. Suffix
matching uses ASCII case folding and the final filename suffix. For example,
`lib/X.SO` matches `.so` and `lib/x.so.1` has the suffix `.1`.
Set `scan_content: false` to use suffix checks only. For a content-only rule,
set `binary_extensions: []` and keep `scan_content: true`.
A valid UTF-8 character cut short at the 4 KiB boundary does not produce a
content finding. UTF-16 and other non-UTF-8 text can trigger this heuristic.

Java classes and Python bytecode are in the default suffix list. For direct
matching of Rust `.rlib` and `.rmeta`, Python `.pyd` and `.whl`, Node `.node`
or MSVC `.obj`, add the relevant suffixes explicitly. Extensionless Go and
native executables can be flagged by the prefix scan. Valid UTF-8 generated
JavaScript, source maps and other generated text need a project output-path
policy to distinguish them from hand-authored files.

Findings attach to the file without a line range. Diagnostic evidence contains
`kind`, `extension` and `bytes`, where `bytes` is the full captured size. A
suffix match takes precedence over a content match for the binary finding.
The size threshold applies independently. Choose `max_added_bytes` below the
effective snapshot file limit to report size findings on captured inputs.
A file above the acquisition limit fails preflight with `snapshot.file_limit`.

Each check is bounded to 10,000 selected, non-exempt additions, 32 MiB of
prefix bytes actually inspected, and a rule deadline. Exhaustion leaves the
check incomplete. Choose `required: true` when incomplete evidence must block
delivery. A completed error finding makes the gate fail. A completed warning
can leave the overall gate passing.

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

Inspect these parameters and effective defaults with
`rules describe no-committed-binaries` and `rules describe oversized-added-file`.

## Historical review signals

`cpp-disabled-test`, `c-ignored-atomic-cas` and `workaround-marker` are opt-in,
non-required warnings. They reuse added-source-line matching: disabled-test markers,
explicitly discarded C11 CAS results, and temporary-workaround markers respectively.
Findings request review and do not prove races, missing coverage or missing tracking.
Adding a rationale or tracking reference does not remove a marker finding. The C-family
CAS rule covers C and C++; the disabled-test rule covers C++ extensions, excluding `.h`
classified as C. Workaround scanning covers supported source languages, not Markdown.
Comments and strings may match; multiline and indirect calls may be missed.
See the [packaged definitions and override example](../../../skills/qualitygate-cli/references/builtin-rules.md#historical-review-signals)
and [knowledge-pack workflow](../01-user-guide/06-schema-guided-repository-rules.md#public-review-knowledge-pack).

C++ gtest naming is deferred: reliable test-entity extraction is not available here.
A regex can express `_when_`; the missing capability is entity extraction, not regex syntax.
`test-naming-strict` retains its existing Java scope.

### Test method discovery

Built-in naming and parameterization checks and project `test_method` selectors
share the same snapshot evidence. These conventions identify candidates.
Use test runner reports to confirm execution.

| Language | What counts as a test |
| --- | --- |
| Java | A recognized JUnit or TestNG annotation, or an annotation composed from one in the file or the selected Java snapshot. Local annotation declarations and explicit imports take precedence over short-name guesses. A composed annotation does not add a synthetic marker to the method. |
| Python | A `test`-prefixed function or method outside another function. Decorators belong to the declaration. Limit collection paths in policy. |
| Rust | A function with a `test`, `rstest` or `test_case` attribute, including qualified attributes and intervening comments. |
| Go | A top-level `Test` function in `_test.go` whose suffix does not start with a lowercase letter. It takes one pointer to `testing.T` through an ordinary, aliased or dot import and has no type parameters or results. |
| TypeScript and JavaScript | String or template titles on recognized `test` and `it` calls. Supported sources include `vitest`, `@jest/globals`, `node:test` and `bun:test` via static ES imports or literal CommonJS bindings. Named aliases, string keys such as `suite['test']`, and destructuring with defaults are supported. Computed variables and type-only imports do not establish a framework binding. Unshadowed globals are also recognized in `.test.`, `.spec.` and `__tests__/` paths. |

A title-only rename preserves TypeScript body identity. Copying a surviving
test still creates an addition. Missing source or baseline bytes leave the
selection incomplete. Java looks up top-level annotation definitions in each
snapshot independently, including declarations outside the selected test
paths. It follows local declarations, explicit imports, package names,
wildcard imports and qualified names. A referenced ambiguous declaration
blocks discovery. The change selector still limits the methods under review.
External dependencies and nested types in other files are outside this index.

Use the optional [runner inventory](03-projects-and-tool-reports.md#runner-inventory)
to check dynamic registration sites, parameterized instances and actual execution
outcomes when the producer supplies them.

## Project rule protocol

Version 1 YAML packages declare identity, applicability, source review,
entities, assertions, messages, and resource bounds. Assertions can require or
forbid bounded text and can require matching entity sets to be nonempty. They
cannot call arbitrary code or silently broaden their declared capabilities.

The following fields describe the v1 contract. For the extraction, validation,
generation and separate adoption steps, follow the
[authoring tutorial](../01-user-guide/06-schema-guided-repository-rules.md).

| Contract field | Meaning |
| --- | --- |
| `schema_version`, `id`, `version` | Protocol and stable rule identity. |
| `source` | Repository-relative document, exact section, and digest returned by `rules source`. |
| `language`, `applies_to` | Explicit language and path/provenance scope. |
| `requires_capabilities` | Facts the evaluator must possess; absence becomes incomplete. |
| `when` | A closed subject/change selector for commits, files, tests, comments, or imports. |
| `then` | Supported name, text, marker, dependency, count, required-path, line, or word assertions. |
| `binding` | Typed annotation, comment, or Git-trailer association when traceability is required. |
| `fix` | Actionable remediation derived from the same source clause. |

### Language adapter capabilities

V1–V4 project rules use the exact, lowercase names in the table below. Each
explicitly selected language must support every declared syntax capability.
Each V3/V4 named source under `sources` is checked against its own declaration.

| `language` | Project rule file extensions | `test_methods` | `annotations` | `comments` | `imports` |
| --- | --- | --- | --- | --- | --- |
| `java` | `.java` | Yes | Yes | Yes | Yes |
| `python` | `.py` | Yes | Yes | Yes | Yes |
| `typescript` | `.ts`, `.tsx`, `.js`, `.jsx`, `.mjs`, `.cjs` | Yes | — | Yes | Yes |
| `go` | `.go` | Yes | — | Yes | Yes |
| `rust` | `.rs` | Yes | Yes | Yes | Yes |
| `shell` | `.sh`, `.bash` | — | — | Yes | — |

For example, a rule that requires `imports` can select Java and Go. A rule that
requires `annotations` can select Java and Rust. Adding Shell to either
declaration fails validation. Omitting `language` or using an empty list leaves
selection unfiltered by language. The evaluator still checks the capabilities
of each selected syntax file.

`files`, `commits`, `dependency_resolution`, and `external_provenance` use
their own evidence contracts. C and C++ have separate built-in checks and
external report support. Shell-specific built-ins can recognize extensionless
scripts by a supported shebang. Project rule language selection uses extensions.

### Structured Schema contract

The project-rule JSON Schema is the executable serialization contract shared by
the CLI, Skill, generation, validation, and immutable policy loading. Objects
are closed with `additionalProperties: false`; conditional branches connect
each entity to its required capability and restrict combinations such as
full-inventory file assertions, marker binding, and dependency evidence.

`rules schema` exports the runtime copy. The matching Skill carries the same
bytes at `references/schemas/project-rule.schema.json`. Parsed equality between
those two documents establishes protocol compatibility; it does not establish
source approval. The CLI adds semantic validation for Rust regex/glob syntax,
confined paths, unique identities, exact source-section hashes, capability
combinations, and finite budgets.

### Locate errors in a validation report

Run `qualitygate rules validate candidate.yaml --format json` and inspect
`files[].issues[]`. A completed validation of an invalid declaration returns
`decision: fail`. Semantic issues use `stage: semantic` and a null `schema_path`.
The `instance_path` is a JSON Pointer into the candidate. Array indices start at
zero. For example, `/sources/imports/language/1` identifies the second language
of a named selector and `/assertion/predicate/pattern` identifies a V4 predicate's
regex. A document-level issue can have an empty path. Validate the corrected
candidate again. Validation leaves the active policy unchanged.

Keep `then.min_count` at or below `then.max_count`. Use up to 256 unique,
normalized repository-relative file names in `then.required_paths`. Put globs in
`applies_to.paths`. The direct Rust API also checks these constraints and blocks
evaluation on invalid input.

## Select the rule protocol

Qualitygate 1.0.0 keeps v1/v2 compatibility and publishes V3 named collections
and lexical lambdas. The CLI version and rule `schema_version` are independent.
The published 0.5.9 binary does not advertise `rules.operators.v3`; use 1.0.0
for V3 and inspect the executable's capabilities before authoring.

| Rule format | Export from the matching CLI | Intended use |
| --- | --- | --- |
| v1 | `rules schema --format json` | Fixed file, text, name, marker and dependency assertions. |
| v2 | `schema operator-rule` | Typed bounded expressions over the selected entity collection. |
| v3 | `schema operator-rule-v3` | Named fact collections, lexical lambda variables and scalar transformations. |
| v4 | `schema operator-rule-v4` | Typed producer facts, exact decimals and source collections. |
| Mixed package | `schema project-rule-family` | Validate packages containing v1 through v4 rules. |

```bash
qualitygate --version
qualitygate capabilities --format json
qualitygate schema operator-rule-v3
qualitygate schema project-rule-family
```

Runtime capabilities, exported schemas and source binding must all match the
selected protocol. Keep supported v1/v2 rules in their existing format unless a
new requirement needs V3; a version bump alone is not a rule migration.

## V2: bounded expressions

Capability `rules.operators.v2` introduces project-rule `schema_version: 2` with
a required typed `expression`. Existing v1 schema and semantics remain unchanged.
Export `schema operator-rule`; default `rules schema` still describes v1.
The [packaged operator reference](../../../skills/qualitygate-cli/references/operators.md)
contains the full operation set, example, limits and authoring workflow.

### Expression semantics

Expressions compose existing text/AST entity facts with boolean logic,
`all/any/filter/count`, typed comparison, membership and regex. Fields are
lexically bound `name`, `text` and `path`; no arbitrary code or dynamic fields
run. Existing fixed assertions remain additive, including marker retention and
dependency checks. Expression collections contain triggered entities selected
by the rule, and do not expand the adapter's semantic knowledge.

V2–V4 validate every branch and check fields against the source of each binding.
Commits supply `name` and `text`. Reading `path` from a commit is invalid even
when the current selection contains no commits. Fact collection must complete before
evaluation; declared dependency/provenance inputs must retain their binding.
Complete empty sets have defined semantics: all is true, any false and count
zero. Explicit counting prevents vacuous success when at least one entity is
required. Parse failures, missing facts and exhausted budgets stay incomplete.
Earlier fixed-assertion findings are retained even if the expression cannot finish.

### Evaluation bounds and reports

One evaluation budget covers nested operations: 256 nodes, depth 16, 50,000
entities, 32 MiB of facts, 100,000 operations, 32 MiB scanned strings and a
30-second deadline. Literal/regex compilation bounds are separate and strict.
Boolean shortcuts cannot hide an incomplete declared source or bypass type validation. Existing acquisition
budgets still apply; no additional general-purpose execution runtime is introduced.

The primary selection and all named sources share one acquisition deadline and
entity/byte allowance. Selectors reserve normalized facts before copying them;
syntax parsing and entity matching inherit the remaining time. Exhaustion leaves
the check incomplete and preserves fixed violations already established.

Fact acquisition for schema 1, 2 and 3 enforces 50,000 entities, 32 MiB and a
30-second deadline, including selectors without an externally supplied budget.
Bytes include normalized names, text, paths and retained marker declarations;
the same declaration bound to multiple subjects counts for each retained copy.
Schema 3 named sources continue to share one allowance with the primary selection.

The report preserves the original snapshot, policy and source-review binding.
Successful evaluation includes operation/scan metrics; false expressions produce
aggregate violations. Mixed authoring packages identify the exported family
schema and each rule file's actual contract. Schema validity and local source
reviews remain distinct from independent policy approval and logical adequacy.


### Author and validate an expression

Confirm `rules.operators.v2` in `capabilities`; export `schema operator-rule`
for the complete v2 shape. This fragment requires at least one selected entity
and checks every selected name. Combine it with `when.entity: test_method`, the
`test_methods` capability, identity, source binding and the other required fields:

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

Save the complete rule as `candidate.yaml`, run `rules validate candidate.yaml`,
then `rules generate --input candidate.yaml` within the authorized authoring
workflow. V1 rejects `expression`; generation does not enable the rule.

## V3: named sources and lexical lambdas

`rules.operators.v3` adds an independent `schema_version: 3` contract, exported
by `schema operator-rule-v3`. V1/V2 behavior and `schema operator-rule` stay
unchanged. The family schema includes the supported versions. Use the matching
precompiled qualitygate binary; no Rust, Node.js or Python runtime is needed.
Confirm `rules.operators.v3` in `qualitygate capabilities --format json` before
using V3 rules; a matching version number alone does not establish support.

Python and Node.js projects use the same YAML/JSON expressions. Select their
file extensions and correspondence conventions in `applies_to.paths`, source
selectors and string operations. Git remains required for repository snapshots.
Lambda bodies are declarative expressions, not JavaScript/Python callbacks;
configured command checks still need their declared tools and runtimes. The
Unix integration suite verifies validation and full rule execution with only
Git on `PATH`, including a missing counterpart and a stale rule-source binding.

Rules can declare multiple independently selected fact collections, bind
lexical variables, capture outer entities, and compose scalar `map`, `distinct`,
`contains`, `subset`, `difference`, `concat` and literal replacements. All declared sources must be
complete and snapshot-bound; absent facts cannot become empty collections.
Top-level triggering and fixed assertions retain their meaning. Named file
sources can explicitly include unchanged context without broadening the
snapshot or its exclusions. AST full-inventory selectors remain unsupported.

[The complete V3 reference and source/test example](../../../skills/qualitygate-cli/references/operators-v3.md)
define types, source selectors, scopes, allocation budgets and diagnostics.
Correspondence checks prove only file relationships; behavioral evidence still
requires configured tests and, when appropriate, `test_effectiveness`.

V3 and V4 share three additional operations. Confirm
`rules.operators.anchored-replace.v1` and `rules.operators.difference.v1`
in the runtime capabilities. The schema digests for V3 and V4 have changed.
Re-export the matching schema before validating a candidate.

- `replace_prefix` and `replace_suffix` each replace one matching end. An
  unmatched value stays unchanged. Like `replace`, both require a nonempty
  literal `from` and permit an empty `to`. Only `replace` changes every occurrence.
- `difference(left, right)` returns the distinct left scalars absent on the
  right, preserving first occurrence order and source locations. To forbid any
  missing values, use `subset` or compare the difference count with zero.
- If either operation finds missing items, `metadata.expression` (V3) or
  `metadata.assertion` (V4) includes `missing_items` with total, omitted and
  up to 16 samples across the evaluation. `subset` counts unmatched occurrences.
  Only paths and directly transformed paths get a value preview, limited to
  1,024 Unicode scalar values. A false root still creates a single aggregate
  diagnostic. A sample from a nested expression alone cannot fail the rule.

`distinct`, `subset` and `difference` use bounded scalar indexes to avoid repeated pairwise
comparisons. Collections with few distinct values retain a linear path; general
indexes use stable ordering and exact comparisons. Index storage, comparisons,
scanned strings and index moves consume the existing shared budgets. `distinct`
preserves first occurrence order and source origins. Few subset lookups scan
directly to avoid sorting a large right operand. Both set operands are fully
evaluated. An empty left side skips indexing and still checks the deadline.
V3 and V4 build indexes from the projected values because suffix replacement
can change their order. Large indexes reuse verified sorted prefixes. For
similarly sized inputs with a sorted right side, the first lookup uses binary
search. Later lookups try the previous position and up to four successors
before bisecting the remaining range. A backward jump disables these probes.
This avoids a separate pass over repeated long strings on the left. All
comparisons and scans use the same budgets. An exhausted budget still leaves
the result incomplete.

To check whether every file path occurs in a documentation source, use
`contains` as the predicate of `all`. Map the documentation rows to `path`
and look up the current file's `path`. V3 and V4 can read that column once per
loop when `contains` is the direct predicate of `all`, `any` or `filter`, or
the direct body of `map`. The column must map unfiltered `entities` or a
named source to a field on its own row, implicitly or by its bound variable.
Projections with outer references, filters or calculations run for each row.
Every lookup still evaluates its value and retains its own bindings and false
observations. Operation and scan counts reflect the work performed. A missing
required field or an exhausted budget still prevents a verdict.

## V4: typed tool-fact assertions

The development runtime advertises `rules.operators.v4` and exports
`schema operator-rule-v4`. V4 introduces `assertion` and `fact_sources`, while
preserving existing V1–V3 operator semantics. Tool sources explicitly bind a
producer dependency, fact schema, project/target/configuration and measurement.
Numeric and clone fields have closed types; counts and canonical bounded
decimals compare exactly without converting strings or changing units.

A producer pass establishes complete collection. A consumer rule can fail a
threshold against that same collection, and multiple rules can reuse it during
one run. Missing/stale evidence blocks consumers. Clone acquisition filters
must cover the explicitly requested source universe; verified empty collections
retain normal `all`/`any`/`count` semantics. Neither support nor complete tool
execution establishes that every design principle is satisfied.

Read `target` and `configuration` only when the corresponding `fact_sources`
declaration supplies them. A configuration requires a target. Every declared
collection must pass evidence checks before consumer filtering.

Both tool facts v1 report types require `minimum_lines` of at least 1 and a
canonical decimal `similarity_floor` in the inclusive range 0 to 1. Omitted
values default to 1 and 0 respectively. Empty metric reports must also meet
these bounds. For Rust, the inventory must cover every supported function in
the declared files. Each function needs exactly one observation for every
declared metric. With zero similarity floor and zero minimum nodes, clone
records must cover every unordered pair of functions meeting the minimum line
count. Dryer identifies an endpoint by file and line range. If that identifies
two functions, the evidence is incomplete. Missing functions, duplicate metrics
and out-of-range locations block the rule without a verdict.

See [the V4 reference and example](../../../skills/qualitygate-cli/references/operators-v4.md)
for fields, exact decimals, selection bounds and resource limits. Use the
matching runtime; this documentation does not upgrade an installed old package.

## Reports, file contracts, and triage

Analyzer ratchets are command checks whose reports are normalized on both
baseline and current immutable snapshots. File contracts apply to the complete
declared inventory, including unchanged owner/test files when configured.
Neither should be represented as a new built-in rule.

Rule triage separates proposals that can be represented by bounded textual or
structural evidence from those requiring types, data flow, control flow,
lifetime, dependency resolution, or human judgment. Unsupported semantic
proposals stay documented as gaps instead of being approximated by a misleading
regex. Normative source reviews map exact external sections to executable
behavior and retain the source digest, reviewer, date, and known divergence.

For the dispatch pipeline, lint reuse, diff/entity matching, and
implementation-specific algorithms, see
[Rule engine implementation](../03-architecture/06-rule-engine-implementation.md).

---

[Previous: CLI commands](01-cli-commands.md) · [Contents](../README.md) · [Next: Projects and tool reports](03-projects-and-tool-reports.md)
