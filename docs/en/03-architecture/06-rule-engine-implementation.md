# Rule engine implementation

[简体中文](../../zh/03-architecture/06-rule-engine-implementation.md) · [Volume index](README.md) · [Logical view](01-logical-view.md)

A catalog rule has a public ID and an `implementation` ID. The public ID keeps
policy and diagnostics stable; the implementation ID selects one closed Rust
evaluator. Configuration validation rejects unknown parameters, wrong types,
unsupported languages, bad globs or regexes, and unsafe combinations before
execution. The adapter creates a pending result, validates required facts,
dispatches the evaluator, and marks it complete or blocked. An unknown
implementation or missing capability can never become an empty pass.

The catalog validates declarations and parameters. The built-in dispatcher
selects a concrete algorithm by implementation ID. The custom-rule engine
evaluates selectors and versioned assertions. Application dispatch prepares the
facts and calls either entry point. Both use the shared report constructor to
build rule diagnostics with the existing fingerprint format.

| Change | Source |
| --- | --- |
| Rule parameters or validation | [Parameter contracts](../../../src/qualitygate/rule_catalog/parameters.rs) · [Built-in validation](../../../src/qualitygate/rule_catalog/builtin_validation.rs) |
| Concrete built-in implementation | [Built-in dispatcher](../../../src/qualitygate/builtin_rules/dispatch.rs) |
| Custom selectors and assertion evaluation | [Custom-rule entry point](../../../src/qualitygate/rule_engine/custom_rules/mod.rs) |
| Fact binding and evaluator dispatch | [Rule dispatch](../../../src/qualitygate/gate_execution/rule_dispatch.rs) |
| Diagnostic construction | [Shared report model](../../../src/qualitygate/report_evidence/report.rs) |

Operator composition and consuming-agent contracts extend this evidence model.
See [rule capabilities and Agent behavior contracts](07-rule-capabilities-and-agent-contracts.md)
for their implemented boundaries and host responsibilities.

## Progressive precision

Qualitygate uses the least expensive evidence level that can honestly support a
rule, while exposing the level and its limits:

```text
L0  snapshot and text signals
    line endings, commit metadata, added-file/added-line patterns
                         ↓ stronger evidence when required
L1  tree-sitter AST and canonical entities
    tests, annotations, imports, comments, ranges, base/head identity
                         ↓ ecosystem facts when syntax is insufficient
L2  project, compiler, and native-tool semantics
    modules, resolved dependencies, bytecode usage, lint/report evidence
```

There is no silent fallback from L2 to L1 or from L1 to L0. If an AST cannot be
parsed or a required project/lint producer is absent, the check is incomplete.
This is the main accuracy contract: fast text checks remain clearly labelled
review signals, while rules that claim structure use parsed nodes and rules that
claim dependency semantics require ecosystem evidence.

Tree-sitter currently provides a common structural base for Java, Python,
TypeScript, Go, Rust, and Bash/Shell. Adapters turn language-specific trees into
canonical tests, annotations, comments, imports, symbols, and exact ranges.
Base/head entity matching then distinguishes additions, modifications, moves,
and ambiguous copies. This foundation allows more text rules to migrate toward
AST predicates without changing the gate/report protocol. Future accuracy work
should add reviewed queries and typed capabilities, not disguise regexes as AST
or promise type/data-flow facts that tree-sitter alone cannot provide.

## Implementation families

| Family | Implementations | Input and purpose |
| --- | --- | --- |
| Snapshot metadata | `line-ending`, `commit-message`, `diff-size` | Captured bytes, selected commit subjects, and added-line totals. |
| Added-file bytes | `artifact-hygiene` | Final filename suffix, bounded content prefix, and full captured size. |
| Added-file text | `file-pattern`, `shell-shebang`, `shell-commented-code` | Whole newly added files or Shell-specific line groups. `file-pattern` uses bounded parallel batches. |
| Added-line text | `source-pattern` | Reviewed regex signals only on diff-added source lines. |
| Changed syntax | `language-syntax`, `native-syntax` | Java, Python, Go, Shell, TypeScript/JavaScript and C/C++ syntax with changed-token evidence. |
| Parsed entities | `test-naming`, `test-naming-strict`, `parameterized-tests`, `comment-language`, `ai-code-traceability`, `import-boundary` | Tree-sitter entities and their base/head identities. |
| Project semantics | `test-annotation-dependency`, `used-undeclared`, `module-boundary` | Snapshot-bound Maven/project facts and compiled usage. |
| Project DSL | custom-rule protocol v1 | A finite, schema-validated set of entity, text, marker, file-inventory, and dependency assertions. |
| Native tools | command checks and report adapters | Coverage, SARIF, tests, compatibility, and lint evidence from existing tools. |

Every family emits the same domain diagnostic: public rule ID, stable
fingerprint, optional file/range, message, structured evidence, repair guidance,
and recheck context. The fingerprint hashes the rule, file, and a
family-specific identity, so wording changes do not make one issue unrelated.

## Snapshot-metadata implementations

### `line-ending`

The evaluator visits every included changed file in the captured head. Binary
files containing NUL bytes are outside its text contract. Existing and renamed
files derive their expected style from the corresponding base bytes; new files
default to LF. Bytes are classified as LF, CRLF, mixed, or no newline, and only
a transition between nonempty styles is reported. The rule does not rewrite
files or consult mutable Git settings.

For a selected non-deletion, missing current bytes block line-ending,
source-pattern and project file checks. Missing baseline bytes or an absent
previous path also block comparisons that require a baseline. Deleted files
leave the current inventory. A project `file` selector applies its path and
language filters before relying on the changed-file lookup. A complete
inventory that lacks a required path still reports a policy violation.

### `commit-message`

One validated regex is applied to the first line of every commit selected by the
snapshot comparison. Diagnostics are identified by commit OID and retain the
observed subject and pattern. A comparison with no new commits is explicitly
skipped, rather than presented as a checked empty inventory. The rule validates
subject shape, not authorship or signature.

### `diff-size`

The evaluator sums `Change.added_lines` across included paths and compares that
single total with a positive `max_added_lines` threshold. It produces one
aggregate finding. Renames without additions do not inflate the count, while
deleted lines do not offset additions. The metric bounds review size; it does
not measure semantic complexity.

## Added-file and Shell implementations

### `artifact-hygiene`

The evaluator selects included `added` paths, applies `allow_paths`, and reads
the captured bytes. A final suffix match yields `binary_extension`. Otherwise,
when content scanning is enabled, up to 4,096 bytes are inspected for NUL or
invalid UTF-8. The detector distinguishes an incomplete character in a partial
sample from malformed bytes at the end of the complete file. Captured length
independently yields `oversized_added_file` if greater than the configured
limit. Diagnostics carry a file path without a line range, so binary additions
remain visible even when change mapping has no line evidence.

Each invocation counts up to 10,000 selected non-exempt files and 32 MiB of
actually inspected prefix bytes. The rule deadline and diagnostic output
budget also apply. Resource exhaustion leaves the result incomplete. Snapshot
resource selection and size limits apply before evaluation.

### `file-pattern`

This implementation selects only files whose change kind is `added`, applies
language routing and path globs, then scans every line in each selected file.
Explicit extension maps cover C/C++ in addition to registered languages. Work is
distributed through bounded parallel batches; a missing file or invalid UTF-8
blocks the result, and diagnostics are capped at 10,000. It is suitable for
“do not introduce this text in a new file,” not modified-line policy.

### `file-syntax`

Version 2 of `no-print`, `no-os-path`, `no-bare-except` and `no-test-sleep` keeps the
`added` file boundary, fixed languages and path filters. Checks share immutable
parses and enforce separate budgets. Python resolves defaults in the enclosing
scope and uses lexical bindings inside the function body. Sleep detection covers
Python, Go, Java, JS/TS, Rust, C, C++ and Shell. Other formats retain the sleep
line pattern. Explicit `pattern` selects text matching for all selected files.
`metadata.analysis` reports both file counts. Syntax or budget failures block evaluation.

### `shell-shebang`

Changed files are routed as Shell by extension or recognized interpreter
directive. A missing `#!` is reported only when the file is new or line 1 is
added. That incremental condition avoids blaming an untouched historical first
line when another part of a script changes. Presence is checked; interpreter
availability and security are not.

### `shell-commented-code`

The evaluator groups consecutive comments that lexically resemble assignments
or Shell control/command keywords. A block of at least three lines is reported
when at least one line in the block is newly added. Block state is why this is a
separate implementation instead of a single-line pattern. It remains a lexical
heuristic: examples can match and other dead code shapes can evade it.

## Added-line implementation

### `native-syntax`

The ten internal C/C++ rules use `adapters::native_syntax`. Each selected
immutable file is parsed with Tree-sitter C or C++ under a 4 MiB, two-second
budget and at most 200,000 visited nodes. The shared rule deadline (30 seconds)
and diagnostic output limits still apply. Traversal is iterative and skips
comments and literals. Findings carry language, node kind and the full syntax
range; only nodes intersecting diff-added lines are reported. Header directives
are checked in both added and modified headers. Invalid UTF-8, parse errors,
missing files and budget exhaustion propagate as incomplete execution.

The rules inspect goto statements, direct calls, cast call nodes, delete/this,
NULL expressions, explicit smart-pointer construction and using-directives.
Numeric object macros are parsed as single literal expressions, including
optional signs, parentheses and trailing comments. Member calls and unrelated
qualified APIs are excluded; symbol resolution, aliases, preprocessing and
conditional branch evaluation are unavailable. Fixed language scopes and path
globs are the only parameters; regex overrides are rejected.

### `language-syntax`

`builtin_rules::language_syntax` evaluates 32 Java/Python/Go/Shell/TypeScript
reviews against immutable snapshot bytes. `syntax::review` owns bounded parsing
and changed-token traversal; `language_bindings` owns file-local Go imports, Java receivers and
TypeScript scopes; `language_shell` decodes static command operands without
executing expansions. Literals and comments do not trigger findings; nested
executable interpolations do. Evidence records language, node kind and lexical
resolution limits. Fixed-language validation rejects regex overrides.
Each selected file is limited to 4 MiB, 200,000 work steps and two seconds;
shared built-in time/output limits still apply. Parse errors, invalid UTF-8 and
budget exhaustion remain incomplete, never successful empty results.

The 142 built-in definitions use 21 implementation IDs. Of those definitions,
70 use `source-pattern`, 32 use `language-syntax`, 10 use `native-syntax`,
four use `file-pattern` and four use `file-syntax`. Sixteen changed-code and
four added-file rules moved to syntax in this revision.
The catalog still requires explicit policy selection.

The expression range in a diagnostic can exceed the trigger. For Python
comparison chains, only a changed adjacent equality pair involving `None`
counts. For SQL formatting, review edits to the callee or first argument.
Changing only later bound parameters cannot revive an old finding. A TypeScript
loose comparison needs a changed operator. Python mutable defaults need a
changed value. Java checks zero-argument method invocations. Case conversion
uses only the name and arguments as its trigger. Browser dialogs and direct evaluation calls require
a change from the callee through the opening parenthesis. The file-local Python
index evaluates defaults in the enclosing scope, resolves simple aliases and
excludes shadowed constructors. It reserves local names first, then resolves
assignments in source order within each scope, outer groups before deferred
bodies. Class suites run before the new class name binds. A generator evaluates
its first iterable immediately and defers the body.
The Java type index checks declared fields,
parameters, local classes, casts and simple initializers for Thread receivers.
See [rule boundaries](../02-reference/02-rules.md).

The Python bare handler checks tokens through the header colon. Java catches
need an empty block without executable statements. For `finally`, the evaluator
walks ancestors from each return, throw, break or continue to the nearest
enclosing `finally`, local jump target or executable boundary. A changed
`finally` keyword also selects retained exits. Each finding points at the
exit. For each intervening protected body, subtract the types covered by its
handlers. A handler must be inside the same finally. Local superclass cycles
terminate conservatively. Unresolved throws still trigger unless the handler
covers all throwables. For `throw make()` and `throw this.make()`, only a
non-overridable method in the nearest class with a unique name and the single
statement `return new T();` supplies a constructor type. Both calls must have
no arguments. Other method results and external type hierarchies remain unknown.

Only the Python default-value rule classifies local literal factories. It
propagates that classification through the lexical alias index, checks the
argument list at the call site and rejects a nested yield. The general call
cache retains no default-specific targets.

### Per-check parse reuse

`source_analysis::syntax::Cache` retains complete review trees by path,
content digest and language. Path distinguishes TSX from TypeScript.
Structural facts, call sites and trees share 4,096 slots and a 32 MiB estimated retention
budget. Tree charges account for source length and descendant count. This
estimate does not bound process RSS. Oversized entries are evaluated without
retention. A failed parse or a recovered shell tree never satisfies another
check. Each rule rebuilds its changed-token view and independently enforces
scope, traversal, deadline and diagnostic limits. Sorted leaf positions allow
one search per new changed row instead of a tree-set search for every token.
For a rule with fixed node kinds, the matcher keeps only those nodes and
changed leaves within their subtrees, including nested interpolations. It
charges discarded matching steps to the same work limit. Shell checks and
binding lookups keep the context required by their scopes.

For an added file, `no-print`, `no-os-path`, `no-test-sleep` and `py-eval-exec`
share one completed Python call resolution per path and content digest. The retained array contains
targets, source ranges and the end of any multiline callee through its opening
parenthesis. All four use the same traversal and binding work limits.
The changed-line rule checks the current diff's row for a single-line callee.
For a multiline callee it checks the actual changed tokens, excluding comments.
Each added-file rule applies its own scope. Incomplete resolutions, selected
rows and diagnostics never enter the array. Mutable defaults use a separate
index built on demand for changed calls. Literals need no name lookup.

For an edited Python file, `py-eval-exec` parses and validates the entire
module. It can stop building the binding index after the complete top-level
statement containing the last edited line. An edit inside a function, lambda
or generator expression needs bindings through the end of the file.

For up to 64 edited lines in a tree with over 100,000 nodes, start from
whole top-level statements touching the edits. Find statements containing
the exact spelling of a target name, then follow alias sources until no
new names remain. A text hit can include extra context such as a comment.
Only the parser and lexical bindings decide matches. Read the resulting
statements in source order. Each name search charges one step per 128 bytes
rounded up, plus work for hits and syntax. The edit-specific view never
enters the shared call cache. Dense references or too much work still give
an incomplete check under the original time, byte and work limits.

C and C++ checks retain the preorder positions and kinds of the nodes
visited outside comments and literal contents. Their array size counts
against the same retention budget. A rule seeks its candidate kinds in the
immutable tree and verifies each position before matching. It charges the
full traversal count plus its own changed-token and macro work.

### `source-pattern`

Declared builtin languages and optional `language_scope` metadata supply the
shared discovery/validation contract. Fixed scope preserves language ordering
and exact pattern keys; `subset` is explicit for `security-sensitive-api`.
Subset selection must contain at least one declared language after defaults are
merged. An empty list cannot turn an `all` pattern into an unrestricted scan.
Renaming a source-pattern rule no longer removes its declared language scope.
Builtin-only `diagnostic: {message, fix}` supplies literal text, each nonblank
and at most 4,096 UTF-8 bytes. Unknown fields and use outside source-pattern are
rejected. Policy parameters cannot replace this metadata; missing metadata uses
generic presentation. Configuration compatibility accessors retain the previous
two exceptional scopes and three review messages for frozen definitions without
rewriting their serialized bytes. Check and selfcheck consume the same effective
metadata. Text changes do not change the finding fingerprint.

`source-pattern` is for inexpensive, auditable signals such as a direct API
call, suspicious option, or forbidden marker. It intentionally does not claim
AST, type, control-flow, or taint semantics.

1. `prohibited_patterns` is required and keyed by `all` or a supported
   language. It allows 1–32 language entries and 1–32 distinct regexes per
   entry; each regex is 1–512 bytes and is compiled during validation. Optional
   `paths` are repository-relative globs and `languages` narrows routing.
   Builtin declared definitions determine fixed scopes; C-family rules explicitly use
   text-only C/C++ routing.
2. Runtime walks the snapshot's ordered change map, applies snapshot and rule
   path filters, ignores deletions, and requires every other selected changed
   file to exist in the captured snapshot.
3. It detects text-source language from the path and supported shebangs. Bytes
   must be UTF-8. Unsupported files are ignored; invalid selected text blocks
   the check instead of producing an empty scan.
4. It combines `all` and language-specific regexes once per language per rule
   and removes duplicates in declaration order. A forward cursor visits
   `Change.added_lines` in order and stops at the last addition. Missing line
   coordinates block evaluation. Snapshot comparison splits exact bytes at LF,
   preserving terminators. A bare CR stays on its line. Different invalid byte
   sequences remain distinct.
5. A match records language, exact pattern, and a one-line range. Its identity
   derives from path, line, and pattern. Multiple patterns can intentionally
   produce separate findings on one line.
6. One evaluation has a 30-second deadline, a one-million-added-line scope cap,
   and a 10,000-diagnostic/8 MiB compact JSON cap, shared across workers and
   reserved before retaining findings. Exceeding a bound blocks the result as
   incomplete; output is never truncated into a pass.

Comments, literals, declarations, and unreachable code may match, while
multi-line or indirect behavior may not. Therefore `source-pattern` findings
are review signals, not proof of a defect or vulnerability. When false-positive
cost matters, move the rule to an AST entity/query or reuse a semantic lint.

## AST entity implementations

Entity collection parses both base and head for the complete change before path
filtering. It matches same-path symbols, then named moved bodies, then body
digests. The multiset algorithm prevents a rename from looking new and marks
ambiguous duplicates. Parsing shares a deadline and caps the collection at
50,000 test entities. Import rules inspect parsed import ranges intersecting
added lines; comment and test rules operate on typed ranges rather than raw
file text.

`syntax::tests_in_source` collects candidates in source order before resolving
imports and declarations. The Java annotation index is built lazily once
per side of a discovery operation. The effective package-qualified map enters
the structure cache key. Only candidate annotation files need a full parse.
A worklist propagates test kinds across local and snapshot declarations, including
cycles. A Java marker split by same-line trivia can be retried when there is space
before `interface`. The parser must then accept the whole input and confirm each
annotation declaration without moving identifiers or comments. The annotation
map retains only declared markers. The index permits 32 MiB of candidate files,
8 MiB of keys, 50,000 declarations and 200,000 steps. TypeScript uses shared lexical
scope and pattern helpers for both implicit arguments and registration names.
The body digest excludes the registration title. Absent head or required base
files block matching. See [test method discovery](../02-reference/02-rules.md#test-method-discovery)
for supported shapes and limits.

For [runner inventory](../02-reference/03-projects-and-tool-reports.md#runner-inventory),
command execution pins the version and verifies input integrity. A blocking adapter
joins the fresh report to a declaration index over captured bytes. It writes bounded
instance evidence separately from test counts and raw output. Missing registrations
or required IDs remain incomplete even when the report also contains failures.

### `test-naming`

This implementation uses framework-aware parsed test entities and evaluates
only entities classified as added after base/head matching. It chooses a
configured per-language regex or a language default, then binds the diagnostic
to the entity's declaration range. It validates names, not test effectiveness
or discovery at runtime.

### `test-naming-strict`

The strict implementation shares the entity and matching pipeline with
`test-naming`, but configuration validation fixes its syntax scope to Java and
the catalog supplies the stricter naming contract. Keeping a distinct
implementation ID makes that fixed scope reviewable and prevents policy from
silently widening it through a language override.

### `parameterized-tests`

Added tests are grouped by enclosing symbol and normalized AST shape digest.
Entities carrying a recognized parameterization annotation are excluded. A
group reaching `minimum_similar` (default three, minimum two) creates one
heuristic finding listing its tests. Equal shape does not prove equal behavior,
so this rule suggests review rather than requiring an automatic rewrite.

### `comment-language`

Parsed comment nodes are selected when their ranges intersect added lines, then
reviewed exemption regexes are applied. English mode rejects CJK characters;
Chinese mode flags comments with no CJK character and at least three ASCII
alphabetic words; bilingual mode accepts both. This is a disclosed heuristic,
not a natural-language classifier.

### `ai-code-traceability`

Added tests, plus retained tests that previously carried an obligation, are
bound to an annotation, adjacent parsed comment, or verified Git trailer.
Required fields are parsed outside quoted prose so an example assignment cannot
satisfy a declaration. `ai_only` additionally requires verified external Agent
provenance; trailer mode requires commit-to-entity association. The result proves
the declaration binding, not the truth of the declaration or code correctness.

### `dependency-graph`

Policy loading supplies the compiled inventory to both architecture checks, including
frozen replay. The graph adapter indexes target source files, resolves imports against
the same snapshot, then projects them onto element IDs. It enumerates simple cycles in
strongly connected components and retains source/range evidence on each directed edge.
Output publication is atomic under graph budgets; delivery attribution is applied using
a changed import or the selected local policy declaration. See the [configuration and
language limits](../02-reference/02-rules.md#architecture-dependency-graph).

### `import-boundary`

The evaluator classifies parsed import nodes whose ranges intersect added lines.
It applies forbidden patterns before declared patterns. The Rust syntax adapter
provides a byte range into the existing import text for matching declared `use`
arguments. The syntax cache accounts for these ranges. The evaluator uses the
original import text for forbidden matching. Imports without configured
boundaries block execution. Imports with configured boundaries that match
neither map follow the `undeclared` policy. Metadata and completed findings
collected before an execution gap remain available in the report. The shared
deadline and diagnostic budget bound the evaluation.

## Project-semantics implementations

### `test-annotation-dependency`

The AST stage selects added Java test methods with one configured annotation.
Only when such a test exists does the rule require Maven facts. Each selected
file must have exactly one owning module tied to the snapshot, and that module
must declare and resolve the configured test dependency. Imports alone never
stand in for module evidence.

### `used-undeclared`

Every configured module requires one Maven producer and a completed bytecode
usage inventory for the same snapshot. Each compiled use absent from direct
declarations retains scope, artifact type, classifier, analyzer, and producer
evidence. The rule evaluates the full module, not only changed lines, and cannot
prove reflective or runtime-resource dependency use.

### `module-boundary`

The evaluator builds a complete module inventory, selects declared or resolved
edges, deduplicates repeated transitive paths, and tests each edge against
reviewed `from`, `to`, and optional scope globs. One relationship yields one
finding listing all matched forbidden directions. Duplicate identities, foreign
facts, unsupported schemas, or missing manifests block evaluation.

Project rules never infer dependency semantics from import spelling. Each
module needs exactly one explicit producer, a matching snapshot digest, and a
manifest inside the checked snapshot.

## Custom-rule implementation

Custom protocol v1 is interpreted data, not executable plugin code. It selects
commit, file, test-method, comment, or import subjects and applies a closed set
of name/text, count, marker, dependency, required-path, line, and word
assertions. Entity changes reuse built-in AST multiset matching. A file rule
with `change: all` includes unchanged files under a 30-second, 50,000-file, and
32-MiB selected-text budget. AI provenance, Git trailers, and dependency
assertions require their explicit producers; missing capability is incomplete,
not “no match.”

The structured path deliberately separates five identities:

```mermaid
flowchart LR
    P[Normative prose bytes] --> B[Source binding<br/>document + section + digest]
    S[Project-rule JSON Schema] --> C[Typed candidate]
    B --> C
    C --> V[Schema + semantic validation]
    V --> R[Versioned rule definition]
    R --> E[Snapshot evaluation evidence]
```

The LLM may propose `C`, but it cannot manufacture `B`, redefine `S`, declare
`V` successful, adopt `R`, or synthesize `E`. `rules source`, `rules schema`,
`rules validate`, `rules generate`, policy planning, and check execution keep
those responsibilities in the matching CLI. This is why repository prose such
as `AGENTS.md` can become maintainable structured rules without turning a prompt
interpretation into runtime authority.


V2 adds a typed expression evaluator over the selected complete facts, sharing
one budget across nested operations. Fixed assertions remain additive. See the
[operator reference](../02-reference/02-rules.md) for evaluation and
incomplete-evidence semantics.

## External lint/report implementation

External lint is not another catalog implementation string. It is a bounded
command check plus a typed report adapter. The runner fixes argv, cwd,
environment policy, deadline, output cap, accepted statuses, and artifact paths.
The adapter validates producer completion and normalizes native rule IDs,
locations, counts, versions, and raw-report digests. Ratchet mode reruns the
same producer on base and head before comparing counts or stable identities.

## Reusing lint instead of wrapping it

Qualitygate is not intended to reimplement Clippy, ESLint, golangci-lint, Ruff,
Checkstyle, PMD, SpotBugs, GCC/Clang analyzers, or compatibility tools. When a
mature tool owns the semantics, a command check runs that tool inside both
immutable snapshots and a report adapter preserves its native rule IDs,
locations, versions, completion markers, and raw-report digest. Ratchet mode
compares baseline/current counts or stable identities without an editable debt
file.

The added value is orchestration that an individual lint normally does not own:
Git snapshot identity, policy/task composition, bounded execution, report
completeness, cross-tool gate semantics, reproducible evidence, and Agent
recheck feedback. A wrapper would be excessive if it merely renamed a lint
message or approximated an available semantic rule with regex. A built-in is
justified when it supplies snapshot/diff semantics, a small portable convention,
cross-language consistency, or a capability absent from configured tools.

This split keeps the architecture extensible: add a parser/adapter for an
existing lint format, add AST queries for structural precision, and reserve
project/compiler adapters for facts neither text nor AST can prove. Policy can
combine all three without collapsing their evidence strength.

## Verification evidence

Focused tests in
[`builtin_rules/builtin_rules_tests.rs`](../../../src/qualitygate/builtin_rules/builtin_rules_tests.rs)
prove that `source-pattern` reports added lines only and blocks invalid
configuration. Issue integration targets cover routing, fixed package scope,
repair, invalid UTF-8, missing files, budgets, and deterministic ordering.
Structure, project, custom-rule, and report tests separately cover moves,
ambiguity, snapshot mismatch, missing facts, timeout, and malformed tool output.

---

[Previous: +1 Scenarios](05-scenarios.md) · [Contents](../README.md) · [Next: Rule capabilities and Agent behavior contracts](07-rule-capabilities-and-agent-contracts.md)
