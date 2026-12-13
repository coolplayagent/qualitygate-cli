# Bounded Agent feedback

Use bounded feedback to locate repairs and missing evidence after a check.
Check `check --help` for `--feedback` in the selected runtime. If the flag is
unavailable, use the full JSON report from [repository verification](verification.md).

For an authorized check, preserve the caller's task, snapshot and policy:

```bash
"$QUALITYGATE_BIN" --root "$REPOSITORY_ROOT" --config "$QUALITYGATE_CONFIG" check --worktree \
  --profile full --feedback --output-dir "$QUALITYGATE_WORK"
```

Include `--base`, `--policy-ref` and `--task` when selected for the check.

`--feedback` emits JSON. It conflicts with `--format sarif`. Its default budget is 32768
bytes including newline; `--feedback-max-bytes` accepts 4096–262144. The complete
unfiltered report is saved first. Verify `full_report` path, bytes and digest
before following its JSON Pointer references or original artifact paths.

- Interpret the original `gate` and exit codes: 0 pass, 1 violations, 2
  incomplete. A missing configuration may return the ordinary incomplete
  error object instead of an `agent_feedback` envelope.
- Keep `findings`, `execution_gaps` and `pending_delivery_checks` distinct.
  With `rules.independent-findings.v1` one blocked check may appear in both
  findings and gaps. Preserve only CLI-confirmed findings. For example, a
  proven forbidden import can coexist with a missing declaration for another
  language. `unverified_diagnostics` from a failed producer are unconfirmed.
- Respect per-category `total`, `filtered`, `omitted`, `items`, and text
  truncation. Filtered or omitted findings do not change the gate.
  Check `execution_gaps.items[].reason` before retrying. Spare bytes can
  retain a missing case identity and a complete replay even at 4096 bytes.
  When a section is omitted, resolve the corresponding pointer in the full
  report. Never infer success from an empty preview.
- At a small budget a [decision envelope](decision-protocol.md) can retain
  only the outcome, inventory counts and report pointers. Inspect the saved
  report for omitted rows, verified shapes or complete replay arguments.
  For an incomplete gate, check the remaining gap first. Use `execution.omissions`
  for sections and shapes, each command's `omitted` for argv, and individual
  text fields' `truncated` for shortened strings.
  If identity and location fields cannot fit, retain the presentation error
  and use the full report. Never reinterpret that error as a completed pass.
- Use only complete `recheck.argv` or `delivery_recheck.argv` arrays. If omitted,
  read the corresponding full report context. Final delivery requires a full
  check with delivery or task scope. Recheck the combined snapshot after any
  merge or input change.
  Replays include `--expect-base`; a moved implicit base remains incomplete
  until the caller explicitly chooses a new comparison.
  Preserve any explicit [candidate digest](operations.md#replay-a-specific-candidate)
  on both replay paths. A repair that changes these bytes needs a new selection.
- Fixed caller-selected policies remain fixed. Do not remove rules, lower
  severity, delete acceptance items or invent trusted references to pass.
- Full report locations and artifact references do not promise continued
  availability. Missing evidence remains a gap. A model's claim is not a gate.

`check --feedback` does not invoke a model. The separately authorized
[Agent host](agent-host.md) and [judgment workflow](decision-protocol.md) can
launch configured agent or provider commands. An external loop may manage retries,
resource limits, no-progress termination, patches and human review records.
Preserve all failed/unfinished attempts and original full reports; compact feedback is not
an evidence replacement. Output bytes alone do not establish token savings or
business benefit.

## Verify an archived pair

With `feedback.verify.v1`, save the exact compact stdout of `check --feedback`
and a byte-for-byte copy of the unfiltered `report.json`. Use the matching CLI
build. Select both files yourself from the intended archive. Pass a report
digest from an independent record when you need to identify a specific run.

```bash
"$QUALITYGATE_BIN" verify-feedback --feedback "$SAVED_FEEDBACK" \
  --report "$SAVED_REPORT" --expect-report-digest "$RECORDED_REPORT_DIGEST" --format json
```

- Repeat the original `--severity` if used. The CLI detects bare v1 or a
  feedback decision (1.1.0 or 1.2.0) and replays the recorded byte budget.
  Keep compact JSON unchanged, with or without the final LF. The two inputs
  must be ordinary files, up to 256 KiB and 32 MiB respectively.
- Require `kind: feedback_verification` and `matched: true`. Validate the receipt
  against the schema exported by `qualitygate schema feedback-verification --format json`.
  Keep `selection_mode` alongside the task or path scope. Exit 0, 1 or 2
  still means the original pass, violation or incomplete run. A mismatch,
  absent file or unsupported representation yields incomplete exit 2 without
  a matching receipt. Never recover by dropping the pin or original checks.
- The verifier checks the conclusion and ordered `verified_shapes` against
  recorded check IDs, matched counts and verdicts. It also requires the
  standard limits and assumptions. Review any added project claims separately.
  A matching digest cannot resolve a contradiction inside a report.
- Check the execution context, changed files, resource exclusions and scope
  notes in `report.json`. A deletion can have zero added lines. The verifier
  checks the recorded inventories against each other. It has no source tree
  from which to reproduce the original diff or independently classify files.
- Without an independent pin, omit the option and record
  `report_digest_pinned: false`. Even a matching pair can be stale. This command needs no repository,
  follows no embedded locator, runs no command and issues no new decision.
  Authenticate provenance and verify external evidence separately. Use a new
  full check for the current candidate before delivery.
