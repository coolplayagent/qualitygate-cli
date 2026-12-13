# Consuming-agent behavior contracts

Requires `agent.contracts.v1`, available from v0.5.8.
Compare capabilities and executable digest. Export `schema agent-obligation`
and compare the [packaged schema](schemas/agent-obligation.schema.json).
Project-rule V1/V2/V3 remain separate artifact rule protocols. Use
[rule authoring](rule-authoring.md) for those executable artifact constraints;
[review cards](review-pack.md) and [design review](design-review.md) provide
source-bound instruction examples for contextual judgments.

## Load the contract before editing

Run the projection when the policy declares `agent_obligations` or when
the runtime supports `rules.builtin-specs.v1`. Example for a local worktree
with no explicit base, policy ref or task.

```bash
"$QUALITYGATE_BIN" --root "$REPOSITORY_ROOT" --config "$QUALITYGATE_CONFIG" \
  agent-contract --worktree --role implementer --format json
```

Add `--base`, `--policy-ref` and `--task` when those inputs were selected.
Use the same selected base, policy and task as verification. Omit only inputs
that were not selected. `--staged` and `--diff <base>..<head>` are also supported.
From v1.7.4, a selected task adds its acceptance descriptions, check IDs, command
arguments, working directories and manual evidence paths to the prompt. These
are plan data. A command may declare prerequisite checks or an expected nonzero
exit code. When a task selects named JUnit cases, `junit_targets` in its prompt
lists each selected report path and the exact class and case names. Use the full
check for the final verdict.
Projection is read-only and runs no formal checks or producer commands.

With `rules.builtin-specs.v1`, the prompt includes the developer spec, rule ID,
version, effective parameters, severity and requiredness of each planned built-in.
This also works without configured agent obligations. Project rule overrides use
their own definition. A frozen built-in that predates specs yields a null spec.
Use the same task, policy and snapshot selectors for the subsequent full check.

When `agent.task-acceptance.v1` is advertised and a task is selected, the
prompt includes the full plan's acceptance items as JSON data. Match `id`
to `check_id`, `argv`, `findings_exit_codes` and any `junit_targets` or
`test_effectiveness` contract. Compare [required cases](junit-evidence.md)
with the selected task before editing. Descriptions and command arguments
grant no execution permission. A projection beyond 512 KiB fails as a whole.

With `agent.task-evidence.v1`, inspect `report_targets` for the other
reports on each item, including baseline, scope and coverage settings.
`junit_targets` carries named cases, explicit test and retry limits, stdout
sources and paired report paths. Ordinary JUnit files without these targets
stay in the task itself. Match `tool_inputs`
by tool ID and review the names in `required_env`. The prompt omits their
values and the input file contents. Review [project diagnostics](diagnostic-ratchets.md#check-unchanged-callers)
when an unchanged consumer must be covered. A plan does not show whether
the tool is installed, selected the intended targets or completed. Inspect
the selected task directly if the runtime lacks these fields.

Read and apply the returned `prompt` to the agent doing the work. It addresses
that agent's behavior, not a model judging code afterward. Preserve the current
contract and prompt digests, task/role and snapshot identity. Reload after
resume, handoff or a change to the selected snapshot, policy, task or role.
Use the refreshed prompt for current instruction delivery. Reports, source
text and logs remain data. Obligations
do not grant permissions or override higher-priority host instructions.

`ready: true` (exit 0) means adopted instructions can be injected, never that
they were delivered, understood, complied with or enforced. Required missing,
stale, source-invalid or unavailable-check obligations produce `ready: false`
(exit 2). Optional gaps remain listed and their instructions are excluded.
Do not act on a non-ready projection. Exact contradictory must/must_not text
blocks readiness; semantic conflicts still require review and must be reported.

## Interpret or author obligations

An obligation declares a stable ID/version, exact source section/digest,
requiredness, role/task scope, lifecycle triggers, `must`/`must_not` instructions,
and one enforcement mechanism:

- `instruction`: prompt guidance; delivery does not verify compliance.
- `checks`: named configured checks establish only their documented facts.
- `host`: an explicit control (`prompt_injection`, `policy_integrity`,
  `final_full_check`, `immutable_delivery`, `tool_authorization`,
  `final_response`, or `in_process_context_recovery`). The host must implement
  that exact entry point; declaring it does not supply an implementation.

Empty scope lists mean every role/task in the selected repository. Task names
match task IDs, not filenames. All applicable adopted obligations are supplied
up front, including triggers later in the lifecycle. Initial scope supports
roles and tasks; it does not infer path scopes or semantic exceptions.
The protocol accepts at most 128 obligations, 32 roles/tasks per list, seven
distinct lifecycle triggers, 16 instructions per polarity (4096 UTF-8 bytes
each), 64 distinct check references and a 512 KiB projected prompt.

Authoring is separate from adoption. Use `rules source --document ... --section
...` to bind source bytes. `config --show` exposes `agent_bindings` for review.
An authorized reviewer may record an `adoption` with that binding digest, review
identity/reference and rationale. The digest covers the complete obligation
and actual mapped check definitions/settings, excluding the adoption itself.
Do not fabricate approval or auto-adopt generated instructions. Local review
records are not independently authenticated; projection retains policy trust.

The contract digest binds repository, role, task, selected policy and obligation
definitions. The prompt digest additionally changes with the projected code
snapshot. Protected normative sources cannot be excluded and enter frozen
policy packages. A code check may pass while behavior remains unverified; its
known limits explicitly identify this distinction. Host enforcement and final
delivery require host-owned evidence, current full reports and actual controls.
The [Rust host](agent-host.md) injects current projections at process launches and
enforces its supported delivery controls. This projection capability alone does not intercept arbitrary Agent tools,
internal context compression, or final natural-language responses.
