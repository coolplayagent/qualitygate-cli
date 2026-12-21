# Runtime compatibility and doctor evidence

Use [runtime startup](runtime-startup.md) to select the executable. Compare
`--version` with Skill metadata, inspect
`--help`, then query `capabilities --format json` when advertised. Validate with
[capabilities schema](schemas/capabilities.schema.json). Record the executable
SHA-256, not just the version: builds with equal versions may differ. If the
capability command is absent, use the history table and `check --help`; do not
invent a capabilities response or relabel an arbitrary parse error as age.
Identity and compatibility evidence do not authenticate the binary's provenance.
Require capabilities for the requested operation; reading this reference does
not turn a runtime query or selfcheck into repository verification.

For the additional C/C++, Go, Shell, Python, TypeScript and YAML reviews,
confirm `rules schema --help` advertises `language-syntax` and the exact rule
ID is available through `rules describe`. Match the
[shipped definition schema](schemas/language-syntax.schema.json) to the
runtime export. A package lacking the requested rule cannot supply evidence
for it. See the [review guide](builtin-rules.md#structured-language-reviews).

## Existing projects after a Skill upgrade

Run the existing policy and its selected rules in place. The CLI version, the
project rule's `schema_version`, and its revision (`version`) are independent.
`requires.min_cli_version` is a lower bound. Keep a project's `custom_rules`
directory and its reviewed records, including when newer rule formats are available.

From v1.7.4 a source review binds the rule definition, source and effective
settings independently of the package version. A review from an earlier release
stays bound when its digest matches those same inputs. Changes to the reviewed
inputs still require review. Separately, a signed active policy pins a specific
evaluator executable. Use its approved runtime, or validate the same policy
with the replacement executable through the existing promotion workflow.

## Legacy runtime inspection

The startup scripts require the capabilities command. To inspect an explicitly
selected trusted binary whose help does not advertise it, retain that executable
and read `--version`, `--help` and the requested subcommand's `--help` directly.
Use the history below only to identify potential support; confirm the exact
requested syntax and schema exports from that build. Do not invoke unsupported
capabilities/doctor flags or interpret an arbitrary command failure as an old
version. This inspection needs no repository policy or initialization.

A legacy build may support a narrower operation, such as V1 schema export, while
lacking the capabilities required for this Skill's repository-verification
workflow. Report that gap and preserve the narrower result. Selecting, building,
installing or replacing a runtime still needs authorization within the task;
legacy inspection does not grant it.

## Capability history

Check the selected executable for the following operation-specific IDs.
Use these checks even when a published version has the same number as a
development build. A missing capability never justifies dropping a task field.
For rows listing several operations, check the ID for each selected operation.
Combine the applicable rows for workflows that use several features.
Earlier builds may expose `--expect-content-digest` only in `check --help`.
An explicit entry there supports that option. A policy requiring the ID
still needs a build that advertises it.

| Operation | Required capability |
| --- | --- |
| Inspect the executable and its protocols | `runtime.capabilities.v1` |
| Reject policy/runtime mismatches before selection | `config.requires.v1` |
| Require named environment inputs | `command.required-env.v1` |
| Run static preflight, add tool probes or read the summary | `doctor.static.v1`, `doctor.tool-probes.v1`, `doctor.summary.v1` respectively |
| Inspect architecture inventory diagnostics in the full or summary preflight | `doctor.static.v2` or `doctor.summary.v2` respectively |
| Select worktree, staged or diff inputs | `snapshot.worktree.v1`, `snapshot.staged.v1`, `snapshot.diff.v1` respectively |
| Apply exclusions, default document filtering or per-file budgets | `snapshot.exclusions.v1`, `snapshot.unstructured-documents.v1`, `snapshot.file-budget.v1` respectively |
| Retain task-declared tool inputs and trigger scoped commands on changes | `snapshot.task-tool-inputs.v1` |
| Read packaged developer specifications with the effective rules | `rules.builtin-specs.v1` |
| Check architecture inventory coverage or dependency relationships | `architecture.coverage.v1` or `architecture.dependency-graph.v1` respectively |
| Read javac, PMD suppression or Pyright diagnostics | `reports.javac.v1`, `reports.pmd-suppressed.v1` or `reports.pyright.v1` respectively |
| Check file contracts | `rules.file-contracts.v1` |
| Compare analyzer findings against a fresh baseline | `reports.ratchet.v1` |
| Keep project diagnostics on unchanged paths | `reports.project-diagnostics.v1` |
| Match exact JUnit cases | `reports.junit.expected-cases.v1` |
| Check [source-to-instance inventories](test-inventory.md) | `reports.test-inventory.v1` |
| Require a specific test to expose an old assertion failure | `reports.junit.required-counterexamples.v1` |
| Check status and counts across Cargo test summaries | `reports.cargo-test.outcomes.v1` |
| Recognize Cargo's test alias, Node tests, qualified Gradle tasks and direct Maven test goals | `reports.test-command-selection.v1` |
| Require a test-count report for Python module invocations of pytest | `reports.pytest.module.v1` |
| Distinguish disabled, skipped and retried cases, or enforce a retry limit | `reports.junit.execution-outcomes.v1` |
| Validate suite counters that include merged retry attempts | `reports.junit.retry-counters.v1` |
| Project agent obligations | `agent.contracts.v1` |
| Read selected task acceptance from the prompt | `agent.task-acceptance.v1` |
| Inspect task report modes, declared tool inputs and required environment names | `agent.task-evidence.v1` |
| Run the agent host or export a verified delivery | `agent.host.v1` or `agent.delivery.v1` respectively |
| Require unambiguous single-file proposals and current-turn checks | `agent.host.strict-replacement.v1` |
| Interpret confirmed findings on a blocked check | `rules.independent-findings.v1` |
| Request decision 1.2 export eligibility | `decision.delivery-eligibility.v1` |
| Verify an archived feedback preview or envelope against an explicit full report | `feedback.verify.v1` |
| Require the bytes of a selected candidate on replay or export | `snapshot.expect-content-digest.v1` |
| Produce a SARIF check view | `reports.sarif-output.v1` |
| Re-import a complete Qualitygate SARIF result with gate and count checks | `reports.sarif-reimport.v1` |
| Verify declared constraint coverage | `constraints.coverage.v1` |
| Use V2, V3 or V4 rule operators | `rules.operators.v2`, `rules.operators.v3`, `rules.operators.v4` respectively |
| Transform one literal prefix or suffix in V3 or V4 | `rules.operators.anchored-replace.v1` |
| Compute a V3 or V4 difference or inspect missing-item evidence | `rules.operators.difference.v1` |
| Consume tool facts | `tool-facts.v1` |
| Use native crapper or dryer evidence | `tool-facts.crapper.v1` or `tool-facts.dryer.v1` respectively |

### Published milestones

| Capability | First published version | Verified history |
| --- | --- | --- |
| Declared bounded tool version probes | v0.3.0 | `a7f9550` belongs to v0.3.0 |
| File contracts and report ratchets | v0.4.0 | `baa1eb3` belongs to v0.4.0 |
| `exclude`, `--snapshot-max-file-mib`, `init.snapshot_preflight` | v0.5.5 | `98c0a66`; absent in v0.5.1–v0.5.4 tagged source |
| Capabilities, runtime requirements, environment requirements and doctor | v0.5.7 | `82f51a8`; require exported capability IDs; v0.5.6 lacks these additions |
| Constraint coverage and typed bounded operators | v0.5.8 | `aaa82ff`, `59c91f5`; require `constraints.coverage.v1` and `rules.operators.v2` |
| Consuming-agent contracts, Rust host and immutable delivery | v0.5.8 | `a780603`, `4579f40`, `8c4488a`; require `agent.contracts.v1`, `agent.host.v1` and `agent.delivery.v1` |
| Default document/media exclusions, retention and classified inventory evidence | v0.5.9 | `be889e9`; require `snapshot.unstructured-documents.v1` |
| Named collections and lexical lambdas | v1.0.0 | `b8cb5c8`; require `rules.operators.v3` and export `schema operator-rule-v3`; v1/v2 remain supported. |
| Named JUnit targets, delivery eligibility and independent findings | v1.8.0 | Check for `reports.junit.expected-cases.v1`, `decision.delivery-eligibility.v1` and `rules.independent-findings.v1` respectively. |
| Retry outcomes, required counterexamples and offline feedback verification | v1.9.0 | Check for `reports.junit.execution-outcomes.v1`, `reports.junit.required-counterexamples.v1` and `feedback.verify.v1` respectively. |
| Test inventories, anchored replacements and set difference | v1.10.0 | Check for `reports.test-inventory.v1`, `rules.operators.anchored-replace.v1` and `rules.operators.difference.v1` respectively. |
| Syntax checks for `py-tempfile-mktemp`, `ts-no-new-function` and `ts-no-implied-eval` | v1.11.0 | Use `rules describe <id> --format json` to confirm version 2 and the `language-syntax` implementation. Frozen v1 definitions retain text matching. |
| Python function-level `global` declarations | v1.12.0 | Use `rules describe py-no-global-in-function --format json` to confirm version 1 and the `language-syntax` implementation. Enable the rule explicitly in `lang-python`. |
| Static field checks and Rust inventory validation | v1.13.0 | Run `rules validate` on project rules. V2–V4 reject `path` on commits. V4 requires source declarations for `target` and `configuration` and checks reported functions against captured Rust files. Existing schema versions stay valid. |
| 22 additional opt-in syntax reviews and the built-in definition schema | v1.14.0 | Export `rules schema --builtin language-syntax --format json` and check the IDs in the [trial policy](examples/syntax-reviews.yaml). Set `shared_structs` and `protocol_fields` for the project before adopting those checks. |
| Faster snapshot acquisition and command input verification | v1.15.0 | Keep the existing selection, profile and snapshot limits. Compare complete runs on the same inputs, including tool probes, command statuses and artifact digests. Linux filesystem observation is optional. The CLI uses direct verification when observation is unavailable. |

From v0.5.9, default document/media exclusions also apply to existing policies.
Compare `snapshot.unstructured-documents.v1` when relying on this behavior.
Restore command dependencies with `unstructured_documents.retain`, or set
`enabled: false` to disable defaults. See [operations](operations.md#default-document-and-media-acquisition-exclusions).

Repository preflight uses v0.5.7 or a later compatible runtime. Require
`runtime.capabilities.v1` and `doctor.static.v1`; require `config.requires.v1`,
`command.required-env.v1` and `doctor.tool-probes.v1` when using those contracts.
Old runtime conclusions remain valid only for the inspected build. Select an
already verified compatible install or report the capability gap. Existing
authorization may cover selecting or updating a development build; use the
[implementation workflow](selfcheck.md) for its verification. Do not delete
unsupported fields or lower requirements to accommodate an incompatible binary.

The [verification workflow](verification.md) owns configuration prerequisites,
doctor invocation and final-check acceptance. Preserve its selected root/config,
snapshot, profile, task, policy and acquisition budgets. Doctor currently has no
MR selector; retain that preflight gap without changing the requested comparison.

Default doctor only inspects prerequisites. `--probe-tools` executes selected
`tools[].argv` in private snapshots, in sequence, with a shared 120-second budget
and each probe's timeout. It never executes `checks[].argv`. Select probes when
the task authorizes producer execution; a normal requested repository check
already includes these declared probes. Do not claim installation/dependency
readiness from executable presence alone. Doctor does not infer environment
names embedded in scripts; declare `required_env` in command checks or task
verification. Names must exist and have nonempty values; never print values.
Formal check enforces the declarations too.

For a runtime advertising `doctor.summary.v1`, `--summary --format json` avoids
terminal truncation. For Skill-managed files, capture the full JSON directly as
shown in [verification](verification.md#preflight-the-intended-snapshot).

Default table/Markdown output also uses this summary. The
[summary schema](schemas/doctor-summary.schema.json) is separate from the full
doctor schema. `report.path` names a retained `qualitygate-doctor-*/report.json`
in OS temporary storage; `report.digest` and `report.bytes` identify its contents.
Read the saved report to inspect all diagnostics, identities, budgets, unexecuted
items and `next_steps[].command`. Summary details are limited to five diagnostics
and five next steps, with 240 characters of each text field; counts are complete
and `details_truncated` signals omitted summary detail. The saved report retains
the existing full protocol, including its own inventory detail limits.
Exit 2 still means blocked/incomplete. A failed write or the 16 MiB report limit
returns `report.write_failed` and `report: null`, never a successful receipt.
If the caller needs this summary during a project task, set the doctor process's
temporary directory to the [Skill workspace](operations.md#skill-workspace)
(`TMPDIR` on Unix, `TMP` and `TEMP` on Windows) so the retained report lands
there. Otherwise use the full JSON redirection above. `QUALITYGATE_HOME`
controls check evidence and has no effect on the doctor's temporary directory.
Older runtimes retain `--format json`; redirect stdout into the Skill run directory and
capture the CLI exit status before parsing it. Do not pass an unsupported flag.

Choose a schema using the report's `schema_version`. A policy without an
architecture inventory uses the [v1 full schema](schemas/doctor.schema.json)
and [v1 summary schema](schemas/doctor-summary.schema.json). Its optional
`architecture.model_missing` action appears in `next_steps`. Architecture
reports use the [v2 full schema](schemas/doctor-v2.schema.json) and
[v2 summary schema](schemas/doctor-summary-v2.schema.json). Retain
`scope: preflight`, identities, requested probe scope, diagnostics, unexecuted
items, pending checks and `next_steps`. Treat `next_steps[].command` as argv and
check it against the requested scope and existing authorization before execution.
Exit 0 means the requested preflight passed, not delivery acceptance. Exit 2 is
blocked/incomplete. Doctor's temporary probe evidence is not a check credential.
For a repository verification task, return to the verification workflow for the
formal check. A doctor-only request ends with its preflight evidence and limits.

`runtime.version_too_old` and `runtime.capability_missing` require a compatible
build; `config.unknown_field`, `config.type` and `config.syntax` require inspection
of the original error and available field/line/column. These are distinct from
an absent selected policy; use the verification workflow to handle that case.

## Acquisition diagnostics

Inspect selected-snapshot budgets. `init.snapshot_preflight` is the advisory
HEAD/worktree discovery report; doctor distinguishes base/index/diff inventories,
full counts, total bytes, unsupported entries and protected exclusions.

Default capacity remains 2 MiB; the maximum is 8 MiB. Prefer the smallest
sufficient integer MiB suggestion. Raising total `--snapshot-max-mib` does not
raise the per-file limit. Use metadata or repository instructions to justify a
capacity change. Above 8 MiB, review explicit policy exclusions for
unrelated resources; never automatically exclude or alter verification inputs.
Excluded files are unavailable to commands. Base-only oversize still matters,
and truncated detail lists retain complete counts. Follow
[snapshot and policy selection](operations.md#snapshot-and-policy-selection)
and [repository verification](verification.md) when applying a reviewed change.
