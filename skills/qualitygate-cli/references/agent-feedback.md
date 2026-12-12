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

`--feedback` is JSON regardless of `--format`. Its default budget is 32768
bytes including newline; `--feedback-max-bytes` accepts 4096–262144. The complete
unfiltered report is saved first. Verify `full_report` path, bytes and digest
before following its JSON Pointer references or original artifact paths.

- Interpret the original `gate` and exit codes: 0 pass, 1 violations, 2
  incomplete. A missing configuration may return the ordinary incomplete
  error object instead of an `agent_feedback` envelope.
- Keep `findings`, `execution_gaps` and `pending_delivery_checks` distinct.
  Partial import checks may report independently confirmed findings alongside a gap.
  Other diagnostics from an incomplete producer require inspection of the full report.
- Respect per-category `total`, `filtered`, `omitted`, `items`, and text
  truncation. The projection reserves space for delivery items, blockers, task
  acceptance and execution gaps, then uses the bytes left for actionable findings.
  Filtered or omitted findings do not change the gate.
- Use only complete `recheck.argv` or `delivery_recheck.argv` arrays. If omitted,
  read the corresponding full report context. Final delivery requires a full
  check with delivery or task scope. Recheck the combined snapshot after any
  merge or input change.
  Replays include `--expect-base`; a moved implicit base remains incomplete
  until the caller explicitly chooses a new comparison.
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
