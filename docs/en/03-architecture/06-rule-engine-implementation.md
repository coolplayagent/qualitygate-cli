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

For a built-in rule, `rules describe` reads each parameter's type from its
schema. The `import-boundary` and `dependency-graph` exports use the same
descriptions and constraints. A missing default and an explicit `null` both
display as `null`. Check `has_default` to distinguish them.

When several settings are invalid, the catalog reports the first error. For
example, `source-pattern` requires a pattern map before comparing its keys
with the language scope. For `file-pattern`, a mismatched language list
takes precedence over a missing pattern.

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
| Changed syntax | `language-syntax`, `native-syntax` | Java, Python, Go, Shell, TypeScript/JavaScript, C/C++ syntax and YAML scalar events with changed-token evidence. |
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

The native index maps Tree-sitter symbol IDs to traversal actions once per
grammar. C and C++ use separate tables because the same ID can mean different
things in the two grammars. The walk counts each visited node, including the
outer node of a skipped literal or comment. Only the grammar tables are global.
Positions, selected lines and findings stay bound to the current inputs.

For a long run of standalone `//` comments, the native selector can avoid
allocating a syntax node per line. It considers the longest run of at least
128 unescaped lines starting in column one. The parser sees spaces in place
of the interior text, preserving byte offsets and line breaks. Both retained
comments must be adjacent extra nodes at the translation-unit root with the
exact expected spans. Otherwise the selector parses the original bytes within
the same deadline. Each omitted comment still counts toward the 200,000-node
limit before any rule selects tokens. Tree keys identify the exact parser
input. Selected facts remain bound to the original input and changed lines.

The rules inspect goto statements, direct calls, cast call nodes, delete/this,
NULL expressions, explicit smart-pointer construction and using-directives.
For a parenthesized C++ callee, the parser can emit a cast. The matcher
accepts that form only for a bare qualified API name with a parenthesized
operand. Pointer declarators and type qualifiers disqualify it. Smart-pointer
matches require a direct allocation in the first argument. A declarator and
its shared type provide the changed tokens for that allocation.
Numeric object macros are parsed as single literal expressions, including
optional signs, parentheses and trailing comments. Member calls and unrelated
qualified APIs are excluded; symbol resolution, aliases, preprocessing and
conditional branch evaluation are unavailable. Fixed language scopes and path
globs are the only parameters; regex overrides are rejected.

### `language-syntax`

[Syntax dispatch](../../../src/qualitygate/builtin_rules/language_syntax.rs) resolves the
public rule ID once, before reading changed files. Each entry selects a language
and a call target, a typed syntax matcher or a YAML scalar event filter. The
matcher determines the binding evidence it needs. Unknown IDs and mismatched
languages block even when there are no selected files. The public ID still
identifies the diagnostic and its fingerprint.

`builtin_rules::language_syntax` evaluates 58 Java, Python, Go, Shell, TypeScript,
C, C++ and YAML reviews against immutable snapshot bytes. `syntax::review` owns bounded parsing
and changed-token traversal. `go_bindings` resolves package imports, `java_bindings`
resolves JDK receivers and `typescript_bindings` handles lexical scopes and
destructuring. They share the declaration index in `language_bindings`.
`language_shell` decodes static command
operands without executing expansions. Comments and literal examples are skipped.
Executable interpolations, format operands, single-quoted Shell arguments
and trap actions retain their own syntax. Evidence records language, node
kind and lexical resolution limits. Fixed-language validation rejects regex overrides.
Each selected file is limited to 4 MiB, 200,000 work steps and two seconds;
shared built-in time/output limits still apply. Parse errors, invalid UTF-8 and
budget exhaustion remain incomplete, never successful empty results.

The 165 built-in definitions use 21 implementation IDs. Of those definitions,
67 use `source-pattern`, 58 use `language-syntax`, 10 use `native-syntax`,
four use `file-pattern` and four use `file-syntax`. Since v1.9.0, nineteen
changed-code and four added-file rules have moved to syntax.
The catalog still requires explicit policy selection.

The TypeScript export index pairs declarations and export names within the same
module. Syntax tokens distinguish type-only exports across comments. For tar
extraction, the [member check](../../../src/qualitygate/source_analysis/archive_review.rs)
indexes preceding statements per block. It follows a named `getmembers()` result
until reassignment. An exit branch must reject the suspect path. A comprehension
must retain the checked member. A bypass or reversed test still prompts review.

The [C/C++ context selector](../../../src/qualitygate/builtin_rules/native_context.rs)
groups 11 review signals in one lexical pass per changed file. It keeps the
source spelling of receivers, visible declarations, simple branch guards
and paired call sites. At most four workers process disjoint file ranges.
Each invocation can retain complete observations under the shared 32 MiB,
4,096-entry cache limit. Path, grammar, exact content and changed lines form
the cache key. Field filters, severity, wording and verdicts are reapplied
for every check. An incomplete scan cannot populate the observation cache.

The layout comparison separately reads the bound previous and current
declarations and tests the ordered field prefix. A changed typedef, bit width
or field order is evidence for review. ABI equivalence requires target build
information. Macro replacements use a bounded statement parse without expansion.
The GoogleTest pass tracks explicit globals and static fixture members.
The reader’s `SetUp` and the writer’s `TearDown` apply to their own suites.
Local shadowing expires with its block. A conditional reset can be skipped.
The length check invalidates guards on operand writes and on container
operations such as clearing or erasing elements. The right side of an
assignment sees the old bounds. Expired branches for the same key are
discarded once to avoid repeated scans on subsequent subtractions.
The [format reader](../../../src/qualitygate/source_analysis/native_format.rs)
handles at most 16,384 percent signs per literal format. A larger one makes
the shared review incomplete. Unsupported dialects, dynamic formats and
unknown argument types provide no conversion evidence.

For failed C/C++ parses, the first erroneous subtree supplies a path,
one-based line and one-based byte column. This parser location may follow
the actual mistake. Error messages omit source excerpts and execution stays
incomplete.

Python archive checks lazily index visible assignments and validations by
block and name. A stored single-quoted command is exempt if the first use
in the same function is an entire command operand of `eval` or `trap`
before reassignment. Shell trap actions use a second syntax tree only for
static action strings. YAML uses a stream of parser events, a depth limit of 64 and
the same byte and time limits. It never resolves aliases. `lang-yaml` is a
review package and leaves the project source-language allowlist unchanged.
Bundled rule definitions are parsed and checked against the standards registry
by at most eight workers. Discovery order determines the first reported error.
Selfcheck indexes the independent golden verdicts once for all rules and suites.

`py-no-global-in-function` selects `global_statement` nodes with a token
on a changed line. It uses `python_calls::scope` to find the nearest lexical
owner without building a call index. Both `def` and `async def` have a
`function_definition` body. Control-flow blocks leave that scope intact.
A class body starts its own scope, including inside a function. Methods
start a new function scope. The statement's byte range identifies the
finding, so two declarations on one line have distinct fingerprints and
one multiline declaration has a single diagnostic. No write is required.

The expression range in a diagnostic can exceed the trigger. For Python
comparison chains, only a changed adjacent equality pair involving `None`
counts. For SQL formatting, review edits to the callee or first argument.
Changing only later bound parameters cannot revive an old finding. A TypeScript
loose comparison needs a changed operator. Python mutable defaults need a
changed value. Java checks zero-argument method invocations. Case conversion
uses only the name and arguments as its trigger. Browser dialogs and evaluation calls require
a change from the callee through the opening parenthesis. The file-local Python
index evaluates defaults in the enclosing scope, resolves simple aliases and
excludes shadowed constructors. It reserves local names first, then resolves
assignments in source order within each scope, outer groups before deferred
bodies. For flat unpacking from an equal-length tuple or list, resolve each
source at its own position and publish all bindings at the assignment end.
Sparse and full selection use the same pairing. Unknown or starred sources
reserve the names without claiming a value. Class suites run before the new
class name binds. A generator evaluates
its first iterable immediately and defers the body.
The Python index distinguishes the `tempfile` module from its `mktemp` callable.

`language_bindings` indexes the earliest visible declaration per name and
scope for Go, Java and implicit JavaScript `arguments`. Each lookup walks
the use's ancestors, stopping at the owning function for `arguments`.
Declarations in sibling functions add no lookup steps.
Go package and sleep checks retain imports, binding declarations, calls and
potential references, including bare names from dot imports. Parsing and the
first traversal still cover the entire file. Without an `unsafe` import,
the resolver skips the second lookup of selectors for `unsafe` references.
`go-os-exit` anchors a finding to the changed import when available and to
the call when the import is retained.

`typescript_calls` resolves browser dialogs, `eval`, `Function` and timers
together. It reserves lexical names before resolving assignments
and first-level destructuring. Separate histories for local names and known
global functions keep static writes through browser aliases visible from the
unshadowed bare name and vice versa. Parentheses preserve an assignment
target. Deleting a static browser property invalidates it. A sequence such
as `delete (0, window.eval)` leaves the property intact. Saved aliases retain
the value at the time of assignment. A conditional write invalidates the outer value.
The resolver uses the final visible outer binding for deferred functions.
The constructor trigger starts at `new` when present, including a keyword
split from the operand by comments or line breaks. Adding `new` on the line
above `Build(raw).bind(null)` produces a span from the keyword through
`Build(raw)`. The trailing `.bind(null)` is a separate call. A timer needs a
known string in the first argument. Only tokens through that argument can trigger it.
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
Structural facts, call sites, native locations, symbol inventories and trees share 4,096 slots
and a 32 MiB estimated retention budget. Tree charges account for source length and descendant count. This
estimate does not bound process RSS. Oversized entries are evaluated without
retention. A failed parse or a recovered shell tree never satisfies another
check. Only identical edit selections can reuse completed changed-call facts.
For Python, Go and Java, a completed traversal can retain the set of
grammar symbols it visited. An exact path, language and content match can
prove that none of a rule's candidate kinds occur, even after tree eviction.
Any candidate requires the usual rule analysis. Only error-free trees whose
full descendant count fits two work steps per node qualify. Failed scans,
partial traversals and expired lookups cannot supply negative evidence.
Each rule enforces its scope, deadline and diagnostic limits. Sorted leaf positions allow
one search per new changed row instead of a tree-set search for every token.
For a rule with fixed node kinds, the matcher keeps only those nodes and
changed leaves within their subtrees, including nested interpolations. It
charges discarded matching steps to the same work limit. Shell checks and
binding lookups keep the context required by their scopes.

For an added file, `no-print`, `no-os-path`, `no-test-sleep`, `py-eval-exec` and `py-tempfile-mktemp`
share one completed Python call resolution per path and content digest. The retained array contains
targets, source ranges and the end of any multiline callee through its opening
parenthesis. All five use the same traversal and binding work limits.
Lookup checks the name before traversing parent scopes. A name absent
from the binding index uses the unbound-name rules immediately. A local
annotation without a value reserves its name. For indexed names, lookup
still handles `global` and `nonlocal` and consults each scope in source order.
Each changed-line rule checks the first row of the callee in the current diff.
When that row is selected, the cached call position suffices even after eviction
of the tree. A multiline callee whose first row is unchanged still needs its
changed tokens checked, excluding comments.
Each added-file rule applies its own scope. Incomplete resolutions, selected
rows and diagnostics never enter the array. Mutable defaults use a separate
index built on demand for changed calls. Literals need no name lookup.

For an edited Python file, `py-eval-exec` and `py-tempfile-mktemp` require a
complete module parse. The binding index can stop after the complete top-level
statement containing the last edited line. An edit inside a function, lambda
or generator expression needs bindings through the end of the file.

For up to 64 edited lines, these rules and the four TypeScript call checks
select whole top-level statements touching the edits when the tree exceeds
100,000 nodes. The same optimization applies from 25,000 nodes if the root
has at least 64 named children and at least 16 per edited line.
TypeScript includes adjacent statements for split constructors and searches
to EOF for lexical declarations. Search for the exact spelling of a target
name. Skip simple reads in call targets, arguments and assignment values.
Keep looking for writes in the same statement, including nested assignments
in arguments. Follow assignment sources only when their destinations are
needed. Consume each edge once, including in cycles.
The TypeScript resolver follows arguments only after
identifying a timer, then follows its first argument under the same budget.
An edit with no candidate call needs no name search.
Ignore occurrences embedded in longer ASCII identifiers. A text hit can
still include extra context such as a comment.
Only the parser and lexical bindings decide matches. Read the resulting
statements in source order. Each name search charges one step per 128 bytes
rounded up, plus work for hits and syntax. Dense references or too much work still give
an incomplete check under the original time, byte and work limits.

For modified Python files and all four TypeScript checks, a separate table stores
the operation and original byte and line ranges of changed calls. Its key
includes the path, grammar, source digest and a digest of the exact sorted
changed rows. Above 65,536 rows, compute the result without retaining it.
Empty completed selections are reusable. Failed traversals, borrowed nodes,
rule settings and verdicts never enter this table. It shares the existing
retention budget. Subsequent rules can reuse the call sites even if the
tree was too large to retain.

These six call checks and the ten native syntax checks use up to four workers per rule.
The worker pool can run a batch in parallel at 16 files or at two or more
files totaling at least 128 KiB. The largest input further limits concurrency
to at most 4 MiB of simultaneous source bytes. For unequal inputs totaling
at least 128 KiB, divide files in snapshot order into contiguous batches.
A binary search finds the smallest possible maximum byte count per batch.
At each trial limit, packing in order determines how many workers are needed.
Any spare workers split the longest remaining runs. This keeps diagnostics
and error selection in file order. The shared output budget is
charged before buffering each diagnostic. Only successful batches are combined,
in file order. Any failure keeps the check incomplete.

The original ten C and C++ `native-syntax` checks index the full walk outside
comments and literal contents on first use. Seven groups include a shared group
for calls and casts. After verifying the positions in the immutable tree,
the adapter records node kinds, source ranges and selection work for ten
syntax targets. The records can outlive the tree. Reuse requires the same
path, grammar, content and set of changed lines. Even an empty selection
requires a complete parse. The cache reserves space for the position index before retaining a tree.
Selected site capacities also count against the retention budget. Each rule pays for the full
walk and its own changed-token work. Exhausting that allowance blocks the
affected target independently of the others. Selection charges a node before
skipping descendants whose range misses every edit. Object macro records
hold the range of the replacement text and its selection cost. The macro
rule parses replacements itself. Only numeric values incur that selection cost.

### `source-pattern`

Declared builtin languages and optional `language_scope` metadata supply the
shared discovery/validation contract. Fixed scope preserves language ordering
and exact pattern keys; `subset` is explicit for `security-sensitive-api`.
Subset selection must contain at least one declared language after defaults are
merged. An empty list cannot turn an `all` pattern into an unrestricted scan.
Renaming a source-pattern rule no longer removes its declared language scope.
The `source-pattern` and `language-syntax` implementations accept built-in
`diagnostic: {message, fix}` metadata. Both literal fields must be nonblank
and at most 4,096 UTF-8 bytes each. Catalog loading and evaluation share this
validation. Unknown fields and other implementations are rejected. Policy
parameters cannot replace this metadata. Missing metadata uses generic wording.
Configuration compatibility accessors retain the previous
two exceptional scopes and three review messages for frozen definitions without
rewriting their serialized bytes. Check and selfcheck consume the same effective
metadata. Text changes do not change the finding fingerprint.

For each `language-syntax` evaluation, the engine measures the escaped JSON
payload of the configured message and fix once. Each worker charges those
bytes for every matching pair and serializes the rest of each finding to
measure its actual size. If either string differs, the worker measures the
entire finding. All workers reserve space from the same budget before storing
findings, including the quotes and array separators in the byte count.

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

[Schema publication](../../../src/qualitygate/rule_catalog/rule_schema.rs) uses
one inventory for documents, validators, raw-byte digests and family references.
[Rule validation](../../../src/qualitygate/rule_catalog/custom_validation.rs) and
evaluation resolve the same assertion body. V1 requires fixed assertions, V2
and V3 require `expression`, and V4 requires `assertion`. A missing or conflicting
body, missing required marker binding, duplicate source or reserved `entities`
name blocks direct evaluation without a verdict. A completed false assertion
produces a violation. If expression evaluation stops early, the report retains
earlier fixed findings and has no verdict.

For repeated evaluation, pass the rule bytes to `config::rule_schema::parse_validated`.
Supply the resulting read-only `ValidatedRule` to `rule_evaluation::custom_rules::evaluate_validated`
with the settings, snapshot and facts for each run. For authoring, `parse` still
validates the declaration and returns an editable `CustomRule`. Calling
`into_definition` also returns an editable declaration. Load the edited rule
again to obtain a new validated handle. A direct V1 file selector with an empty capability list retains
access to the supplied snapshot. Catalog declarations and named selectors
require an explicit capability. Declaring `dependency_resolution` requires
project evidence bound to the current snapshot even when no subject matches.

For a batch, load snapshot files with `config::ExecutionCatalog::load`.
The `entry(id)` method returns the entry and, for project rules, the validated rule.
The [execution catalog](../../../src/qualitygate/rule_catalog/execution_catalog.rs)
uses the same declaration for evaluation and reporting. For queries and editing,
`config::catalog::Catalog::load` releases temporary programs after validating
each declaration. Each catalog key
identifies exactly one matching definition. Worktree checks load the selected
policy snapshot. Signed policies and paired replay repeat schema and semantic
checks on frozen declarations. Archives, digests and reports retain the original
catalog representation. Restoration checks expression depth and node limits
before projecting a caller-built model into JSON for schema validation.

Each load owns the fixed regexes and path matchers for primary and named
selectors across all four versions. [Bounded V2 conversion](../../../src/qualitygate/rule_catalog/operator_v3.rs)
checks lengths and widths as it builds a typed tree without a JSON round trip.
V3 and V4 borrow their original trees and retain checked patterns and field
requirements. Loading the same ID and revision again prepares an independent
program. Each evaluation binds the current facts and snapshot, starts fresh
budgets and creates its own diagnostics and verdict.

Declare `max_lines`, `max_total_words` and `required_paths` on a file inventory
with `change: all`. The direct evaluator blocks a line limit on a delta that
selects files. A V1 file delta with no surviving files has no per-file limit
to apply. Word totals and required paths still require a complete inventory.

A named source borrows only its own selector. All sources in a rule share
acquisition limits. The parent feedback path, marker binding and aggregate
assertions apply to the primary selection. Built-in and custom marker checks
follow the matched baseline test across file moves, reusing its parsed file.
V4 checks producer scope, metric definitions and clone bounds against both
the declared output and the captured facts. Runtime validation also checks
completeness and snapshot identity. Filtered records consume input budget.

[Collection validation](../../../src/qualitygate/tool_evidence/collection_validation.rs)
is shared by normalization and V4 evaluation. The producer declaration and
both envelopes use the same [acquisition bounds](../../../src/qualitygate/tool_evidence/contracts.rs).
Check the minimum line count and similarity floor before dispatching by schema,
even for an empty inventory. A single evaluation verifies each
immutable producer inventory once. Each consumer source pays its own input and
projection charges and checks its own scope and thresholds. Metrics need one
observation per function and measurement. Clone pairs require canonical endpoints,
valid scores, line counts and node counts. A Dryer endpoint matching two functions
on the same line yields incomplete evidence.

Acquisition and evaluation use the same [Rust function extractor](../../../src/qualitygate/source_analysis/rust_functions.rs).
It retains inline modules and simple impl owners and excludes closures,
block-local functions and functions in `tests` modules. The [snapshot check](../../../src/qualitygate/tool_evidence/inventory.rs)
compares function counts, names, local qualifiers and inclusive ranges for
every declared file, even for an empty inventory. The invocation's syntax
cache keys complete function lists by path and content digest. Hits still
charge source bytes, visited nodes and function counts. Files above 4 MiB
bypass retention. Each inventory remains bounded by 32 MiB, 500,000 named
nodes, 50,000 functions and the acquisition deadline.

For caller-supplied `RuleFacts`, the library checks the listed files,
consistent module prefixes within each file and digest syntax. The producer
workflow verifies the full file scope, crate root and name, report bytes and
execution receipt. Low-level operators take field collections alone and cannot
verify the snapshot or producer.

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

V2–V4 defer rendering expression paths until a false observation or missing
item is retained. All branches still run, including those after a decisive
boolean operand. V3 and V4 represent each collection as a contiguous range
of fact indices and keep lexical bindings on a stack bounded by expression
depth. String literals and field values borrow their input. Concatenation
and replacement produce shared strings. Comparisons use the text in either
case. Only path fields and their direct replacements qualify for path previews.
Reported locations keep the original source and source-relative entity index.
Borrowed values still count against the same byte budgets.

V3 and V4 read [borrowed nodes](../../../src/qualitygate/rule_catalog/expression_node.rs)
from their public enums. The [type checker](../../../src/qualitygate/rule_catalog/expression_types.rs)
tracks the source of each lexical binding, checks fields and dimensions even
for empty selections and builds an `instance_path` on failure.
The [shared walk](../../../src/qualitygate/rule_engine/expression_walk.rs) uses
the same child roles for evaluation, binding lifetimes and budget charges.
V3 keeps signed integers and syntax entities. V4 keeps exact decimals, dimension
checks and both locations of a clone pair. Each adapter accounts for preparation
time and passes a deadline predicate to the walker. Each comparison checks the
deadline and its operation budget before comparing. Text comparisons charge the
byte lengths of both operands, even when the values are identical.

V4 uses the same [decimal ordering](../../../src/qualitygate/tool_evidence/decimal.rs)
for a single comparison, sorting and membership. After comparing signs, it
compares the digit counts at a common scale, then the significant digits.
An omitted suffix contains only zeros. This avoids allocating padded strings
and keeps the full precision of both operands.

For a loop with at least two rows and a direct `contains` body or predicate,
`independent_column` recognizes only a `map` reading a field on its own
unfiltered source row. These fields are text or numbers and cannot emit
boolean observations. `LoopBody` holds the projection for that loop alone.
Empty loops skip it. Each lookup uses the normal binding and observation
path. For q queries on n values, scan the column directly when 2 × q × n
fits the remaining operation budget. This avoids sorting long strings for
a few queries. Otherwise `Membership` picks a scan or index using the set
operation strategy. Projection storage, indexing and lookups all consume
the existing budgets.

Both versions share [expression evidence handling](../../../src/qualitygate/rule_engine/scalar_collections.rs).
Each recursive frame stores its parent and the current operand or argument index.
Only retained samples need the full pointer.
They retain the first 64 false observations in evaluation order and count later
ones in `omitted_observations`. When all 64 predicates of an `all` expression
are false, the root is observation 65 and the result is still false. Paths start
at `/expression` in V3 and `/assertion` in V4. V4 also reports related locations.
Both evaluators check the deadline again before returning the outcome.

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
