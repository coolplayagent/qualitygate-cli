# Versioned decisions and optional judgment

Use `--envelope --format json` on `check`, `check --feedback`, `rules validate`,
`selfcheck`, policy transitions or pilot summaries to receive a versioned
decision envelope. Export the pinned JSON Schemas with `qualitygate schema
decision`, `qualitygate schema feedback`, or `qualitygate schema project-rule`.
Check `command_kind` and validate the selected payload. An incomplete outcome
always has exit 2 and route `inspect_gap`; review warnings, pending checks and
preview omissions even when a complete gate passes. The `decision_id` binds
the complete envelope except the ID itself. Evidence pointers include digests.
Protocol 1.1 includes `summary.suppressed` on check and feedback envelopes.
The full report retains suppressed diagnostics and ledger attribution per rule.
Protocol 1.0 envelopes retain their original shape and identity.

For each feedback section verify `total = items.length + filtered + omitted`
and inspect `execution.omissions` for hidden sections or shapes. Check the
actual report bytes and provenance independently. A recomputed digest alone
cannot certify who produced a decision or what ran.
When `feedback.verify.v1` is present, [replay archived feedback](agent-feedback.md#verify-an-archived-pair)
against the explicitly selected report. Keep `matched` separate from the
original gate. An incomplete archived run remains incomplete on a match.

## Delivery and display

### Full-delivery eligibility

Run `qualitygate check --envelope --delivery-eligibility --format json` when a host
needs to decide whether the checked snapshot qualifies for export. Add
`--feedback` for the bounded projection. Discover support with capability
`decision.delivery-eligibility.v1`. Both commands opt into decision 1.2.0.
Validate using `qualitygate schema decision` and check
`delivery_eligibility.eligible`. Without the selector, the CLI still emits 1.1.0.
Readers pinned to a 1.1 schema or parser must use the default command. Readers
that require eligibility must recognize version 1.2.0 and the explicit boolean.

The exporter uses the same predicate. It requires a complete, passing full
profile with no pending delivery checks and an unfiltered delivery selection,
including task checks on that selection. A quick pass can have route `accept`
and reason `full_profile_required`. A path-filtered or repository check has
reason `delivery_scope_required`. Other reasons are `incomplete`,
`blocking_findings`, `pending_checks` and `eligible`, in evaluation order after
profile and scope. `selection_mode` records the underlying scope, including
`null` for older reports that lack selection evidence. An early snapshot or
configuration failure can return exit 2 before an envelope exists. Require a
valid affirmative envelope before scheduling export. Export rechecks the
snapshot and writes its own artifact. For a feedback audit, verify the
referenced full report's digest and inspect its selection evidence. The feedback payload's existing
`delivery_ready` flag requires a full, unfiltered task delivery check. A path
filter or repository selection cannot establish it.

For `import-boundary`, a configured import may have a confirmed error even when
another changed language or import lacks a declaration. With capability
`rules.independent-findings.v1`, a check can record `independent_findings: true`
and an execution gap together. An optional check's confirmed error blocks a
completed gate. A required gap keeps exit 2. Feedback includes the finding and
the gap with their full-report pointers. A producer that times out or fails to
finish has unverified diagnostics.

### SARIF output

With `reports.sarif-output.v1`, `check --format sarif` emits a SARIF 2.1.0
view for CI. It cannot be combined with `--envelope`, `--feedback` or
`--export-delivery`. Inspect both `results` and invocation notifications,
including on exit 0. Severity filtering affects the display. Keep the
unfiltered report and exit status for the [verification workflow](verification.md).
Resolve `%SRCROOT%` against the checked source tree. Never submit a filtered
SARIF view as evidence of a clean run, even when the results array is empty.
For a Qualitygate-to-Qualitygate import, check `reports.sarif-reimport.v1`
on both runtimes. Retain `runs[].properties.qualitygate`, including the
original gate, `diagnostics_total` and `diagnostics_filtered`. Regenerate
older views with missing fields from the selected inputs. Do not fill in
unknown counts or infer the decision from invocation success.

## Advisory judgment

Save the full check JSON as `$QUALITYGATE_WORK/check.json` in the
[run directory](operations.md#skill-workspace) when preparing a judgment.
`qualitygate judgment run --report "$QUALITYGATE_WORK/check.json" --policy judgment.yaml
--output-dir "$QUALITYGATE_WORK/judgments" --format json` optionally sends one warning to an
external provider. The strict version 1 policy declares fixed `argv`,
`version_argv`, input paths, a versioned question, timeout, `shadow` or
`advisory` mode, and optional calibration. Use `qualitygate judgment
question-digest --input question.yaml --format json` to derive a question's
source digest from its exact text, criteria and choices. The provider emits a
tagged deterministic, probabilistic, abstained or execution-gap assessment.
Probability requires a target event, normalized closed choice distribution,
matching evidence and valid in-domain calibration. Missing or invalid output,
timeout, changed scope and stale calibration produce an execution gap. A
successful abstention remains separate from an execution gap. The original
repository gate and findings are retained in both modes.

The run directory retains request, raw response, stderr, policy, report and
decision with digests. `qualitygate judgment pilot --runs "$QUALITYGATE_WORK/judgments" --labels
labels.json --audit-seed <at-least-16-byte-seed> --format json` compares retained
runs with independently declared labels in a later time cohort. It reports
calibration metrics, risk coverage, review count, slices and a seeded audit
sample. Missing labels or broken evidence produce an incomplete pilot result.
Provider and reviewer truth claims require external review; this workflow does
not approve or promote active policy. See the repository's
`docs/en/02-reference/04-policy-task-and-signed-evidence.md` for policy fields and limits.
