---
name: qualitygate-cli
description: "Use Qualitygate CLI throughout implementation, bug fixes and refactors to load task-relevant rules before editing, check code during development, and run the full check before delivery. Use it to bind task acceptance to named tests, verify delivery evidence, author source-bound repository rules and review design contracts with evidence. Also use for rule configuration, runtime verification and selfcheck."
metadata:
  version: "1.15.1"
  homepage: "https://github.com/coolplayagent/qualitygate-cli"
---

# Qualitygate CLI

Use this Skill to select the appropriate evidence and workflow; use the matching
`qualitygate` executable for Schema export, source binding, validation, generation,
planning and checks. An agent's interpretation never replaces a CLI result.
Preserve the user's scope, selected runtime and existing authorization.

## Skill workspace

Save intermediate files under `.ai/qualitygate/` in the **target repository**.
When a task first needs files, create a fresh run directory using the
[workspace setup](references/operations.md#skill-workspace). Reuse it for
draft rules, schema exports, source bindings, review notes, check and doctor
reports, feedback, logs and selfcheck results. Read-only queries can use stdout.
Read project sources and installed assets in place. Write requested deliverables
to their agreed destinations. Policy history, published rules and external
trust, host and delivery artifacts follow their respective CLI contracts.

## Choose the task before running commands

| Task | Read when applicable | Boundary |
| --- | --- | --- |
| Implement, fix or refactor code | [Development workflow](#development-workflow) | Require the coding LLM to use this Skill before editing, during implementation and at final verification. |
| Confirm a required test ran or investigate a retry | [JUnit evidence](references/junit-evidence.md) | Match the exact reported case, check execution and inspect the assertion separately. |
| Inspect help, capabilities or schemas; verify the runtime | [Runtime startup](references/runtime-startup.md), [compatibility](references/runtime-compatibility.md), [selfcheck](references/selfcheck.md) | These operations need no repository policy; do not initialize one for them. |
| Discover or configure rules | [Rule management](references/rule-management.md), [bundled rules](references/builtin-rules.md) | Read-only discovery can precede initialization; policy context requires the selected existing policy. Candidate edits need authorization within the current task. |
| Translate explicit repository constraints into rules | [Rule authoring](references/rule-authoring.md) | Select V1/V2/V3/V4 by supported evidence and runtime capabilities, export the matching Schema, bind sources and validate before generation. Generation is not adoption. |
| Review responsibility, dependencies, duplicated knowledge or interface behavior | [Design review](references/design-review.md) | Apply Clean Code, Clean Architecture, DRY and SOLID to concrete contracts and counterexamples. Contextual review is not a deterministic gate. |
| Review concurrency, lifetime, bounds, cross-path behavior or tests | [Public review pack](references/review-pack.md) | Select the relevant cards and retain evidence gaps; do not infer safety from text patterns. |

Read only the references needed for the task. Runtime inspection, rule discovery
and review-only requests do not imply a full repository check or policy adoption.
For code changes, the verification workflow remains a prerequisite to completion.

## Development workflow

Every LLM that writes or changes code must use this Skill throughout the task.
If you delegate coding, include this Skill and the applicable rule context in
the handoff and require each coding agent to apply the workflow to its changes.

### Before editing

1. Identify the planned change, affected paths and languages, and applicable
   task contract. Resolve the runtime and effective policy using the startup and
   initialization guidance below. Keep the selected root, config, policy, task
   and snapshot options consistent across planning and verification.
2. With `rules.builtin-specs.v1`, use `rules categories --format json` to identify
   available categories. Load the mandatory baseline and expand only categories
   relevant to the work with
   `rules context --specs --category <category> --format json`. For example, load
   test guidance when changing tests, and architecture guidance when moving a
   dependency across modules. Open a rule's linked source only when its details
   affect a decision. Follow [rule management](references/rule-management.md).
3. Run `agent-contract` with the selected snapshot, policy, task and role (such as
   `implementer`) to obtain the obligations and rule specs for the actual full
   plan. For a selected task, identify its observable acceptance behavior and
   the verification command or manual evidence in the prompt. Check that the
   named target exists in this repository. With an older runtime, read those
   fields from the selected task. Use this projection when supported even if the policy declares no
   agent obligations. Apply the prompt to the agent doing the work. Keep the
   relevant rule IDs and source references with the implementation plan, and
   turn applicable guidance into concrete code or test criteria. Refresh the
   projection on resume, handoff or a change to its inputs. If the runtime lacks
   rule projections, record the capability gap and use the available policy and
   rule descriptions. Resolve any required obligation or host-control gaps
   before acting. Required host controls need a supporting host. Follow [agent contracts](references/agent-contracts.md).

### While coding

1. Apply the loaded rules to each coherent change and its tests. If the task
   expands to new paths, languages or concerns, load the newly relevant rule
   guidance and refresh the applicable contract before editing that area.
2. At each coherent change point, use `check --profile quick` for fast feedback
   or `check --path <path>` for a focused check, as supported by the selected
   runtime and policy. Inspect findings and execution gaps before building on
   the change. Fix applicable blocking findings within scope and recheck.
   Report unavailable checks and carry pending delivery checks into final
   verification.
3. For a behavior change, run the smallest named regression that exercises it.
   For a bug fix, reproduce the failing input and exercise the nearest valid
   case with the same check. Inspect the executed test names and counts.

### After editing

1. Run an unfiltered `check --profile full --format json` against the final
   delivery snapshot. For a local worktree, use `--worktree`. Carry forward
   required policy, task, base and evidence options. The final report must cover
   the full selected delivery.

   ```bash
   "$QUALITYGATE_BIN" --root "$REPOSITORY_ROOT" --config "$QUALITYGATE_CONFIG" check --worktree --profile full --output-dir "$QUALITYGATE_WORK" --format json
   ```
2. Inspect rule IDs, locations and evidence. On exit `1`, repair blocking
   violations within scope using the report or `check --feedback`. On exit
   `2`, diagnose the missing prerequisite or incomplete evidence. After any
   change to checked inputs, run the full check again on the new snapshot.
3. Accept delivery only with `profile: full`, `scope: delivery` or `scope: task`,
   empty `plan.pending_delivery_checks`, `gate.complete: true`,
   `gate.decision: pass` and exit `0`. Run separately required repository checks
   and retain the report, warnings, snapshot and policy evidence. Report any
   rules or evidence that could not be verified. Follow
   [verification](references/verification.md) and [agent feedback](references/agent-feedback.md).
4. For a requested GitHub delivery, verify the required checks for the exact
   submitted commit. After merging, verify the destination commit's required
   push workflows before tagging a release.

## Execution and authority invariants

Use the existing repository policy and applicable task contract. When the Skill
is upgraded, keep the project's selected rule schemas, rule revisions, source
reviews and minimum CLI version. Adopt a newer rule format only when the
requested change needs it. Preserve
higher-priority instructions and permissions. Never weaken required checks,
fabricate approvals, invent a trusted ref or suppress gaps to obtain a pass.
Review guidance and prompt delivery supply context. Enforcement comes from the
checks selected and executed under the effective policy.

When consuming JSON envelopes, check [delivery eligibility](references/decision-protocol.md)
before exporting. A clean route can describe a quick or filtered check. Keep an
independently confirmed violation visible even when another input is missing.

When reporting `check` or `selfcheck`, preserve `verification.conclusion`,
`verified_shapes`, `known_limits` and `unverified_assumptions`. A pass concerns
the verified shapes and scope; it is not proof of a defect-free deployment.

For rule authoring, the LLM may draft a candidate but must use the matching CLI's
source and validation results. Read the complete exported Schema and keep
unsupported obligations explicit. Do not extend the finite DSL from memory or
describe a review signal as proof of a semantic defect. Existing authorization
can cover candidate edits; approval and adoption remain separate decisions.

## Runtime and path conventions

Resolve the installed Skill and target repository independently:

| Input | Owner and path |
| --- | --- |
| `QUALITYGATE_SKILL_ROOT` | Absolute installation directory containing this `SKILL.md` |
| `QUALITYGATE_BIN` | Explicitly selected trusted executable, otherwise the matching `assets/<platform>-<architecture>/qualitygate[.exe]` or verified published PATH runtime |
| Built-in assets | Installation's `references/rules/`; optional explicit `QUALITYGATE_BUILTIN_RULES_DIR` |
| Schemas | Installation's `references/schemas/`, compared with runtime exports |
| `REPOSITORY_ROOT` | Absolute root of the target repository, when needed |
| `QUALITYGATE_CONFIG` | `qualitygate.yaml`, or the caller's normalized repository-relative `--config` path |
| Project candidates | Repository's `qualitygate/rules/`; discovery honors legacy `custom_rules` |
| Policy history | Repository's `.qualitygate/policy/` |

Use the shell-specific [startup examples](references/runtime-startup.md). Preserve
an explicit executable or asset override and report invalid selections; do not
silently replace them. Choose assets for the actual OS and architecture. Do not
build an untrusted checkout as the runtime. Version equality does not establish
build identity: inspect capabilities, executable digest and matching assets.

Carry the same `--root`, `--config` and selected policy/task inputs through relevant
commands. Reference examples without `--config` assume the default. Bind variables
again across isolated tool calls. `skill:references/rules/...` is provenance, not
a repository-relative path. Built-in YAML is runtime data; project configuration
is the candidate-edit surface. Discovery does not enable enforcement.

## Initialization prerequisite

For repository verification, follow the canonical
[configuration prerequisite](references/verification.md#initialization-prerequisite).
Identify the selected policy authority first. A confirmed missing local candidate
requires ordinary automatic `init` when no active policy or explicit policy ref
is selected. Missing or invalid selected refs and signed policies require their
own diagnosis; local initialization cannot repair them. Keep discovery and
runtime-only tasks outside this prerequisite. Initialization does not authorize
command adoption, rule enabling or policy adoption.

## Additional workflows

| Need | Reference and control surface |
| --- | --- |
| Select snapshots, trim acquisition inputs or preserve trust evidence | [Operations](references/operations.md); snapshot selectors, reviewed exclusions and external evidence |
| Select syntax reviews for changed code or YAML | [Opt-in rules and evidence](references/builtin-rules.md#configuring-the-additional-syntax-checks) covers language packs, project name lists, warning defaults and parser limits. |
| Bound instruction size or retain required paths | [File contracts](references/file-contracts.md); `file` with `change: all` |
| Require assertion counterexamples against old code | [Test effectiveness](references/test-effectiveness.md) covers `test_effectiveness` per changed file and optional `required_counterexamples` per exact case. |
| Prevent analyzer debt growth | [Diagnostic ratchets](references/diagnostic-ratchets.md); report `mode: ratchet` with a fresh base run |
| Block project deprecation findings | [Language policies](references/deprecation-policies.md) with project diagnostic scope |
| Check unchanged callers after API or policy changes | [Project diagnostics](references/diagnostic-ratchets.md#check-unchanged-callers) covers `mode: project`, partial paths and a Rust example |
| Compose typed predicates and bounded counts | [V2 operators](references/operators.md); `rules.operators.v2` |
| Relate collections with lexical lambdas and projections | [V3 operators](references/operators-v3.md); `rules.operators.v3` |
| Assert typed external metrics and clone relations | [V4 operators](references/operators-v4.md); `rules.operators.v4`, explicit producer dependencies and complete tool-facts v1 evidence |
| Track declared clauses, adoption, unsupported gaps and snapshot execution | [Constraint coverage](references/constraint-coverage.md); `schema constraint`, automatic `constraint-coverage` check |
| Run the selected Rust Agent host with guarded delivery | [Agent host](references/agent-host.md); `agent-run`, injection receipts, fresh full checks and immutable export |
| Supply or verify bounded repair context | [Agent feedback](references/agent-feedback.md) covers `check --feedback`, offline `verify-feedback` and full rechecks |
| Consume versioned decisions or assess warnings | [Decision protocol](references/decision-protocol.md); schemas, optional `--envelope` and advisory judgment |
| Seal or independently accept a declared pilot inventory | [Pilot evidence](references/pilot-evidence.md); signed owner/reviewer records and full-report bindings |

File contracts and diagnostic ratchets are not additional built-in IDs for
`rules enable`. The CLI advertises actual rule definitions and parameter contracts
through `rules list` and `rules describe`; use that inventory rather than treating
this Skill's examples as exhaustive. A missing capability is a compatibility gap.
Neither a prompt's design recommendation nor an enabled pattern signal proves
that a repository satisfies Clean Architecture or SOLID.
