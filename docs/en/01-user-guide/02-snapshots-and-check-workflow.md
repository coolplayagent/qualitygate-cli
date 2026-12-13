# Snapshots and the check workflow

[简体中文](../../zh/01-user-guide/02-snapshots-and-check-workflow.md) · [Volume index](README.md)

## Understand the inputs

| Concept | What it fixes |
| --- | --- |
| Snapshot | The exact captured files and Git change selection used for execution. |
| Policy | Rules, command checks, severity and profiles selected for this run. |
| Task contract | Additional acceptance items for a specific request, when supplied. |
| Evidence | Results and artifacts tied to those inputs; an edit requires new verification. |

`quick` and `full` choose checks. A snapshot selector chooses the bytes and
changes being verified. A full check therefore does not automatically mean
repository-wide findings: the CLI evaluates delivery selected by Git changes.

## Select the snapshot

Choose one selector that matches the delivery surface:

```bash
qualitygate check --staged --profile full --format json
qualitygate check --worktree --profile quick --format json
qualitygate check --diff BASE..HEAD --profile full --format json
qualitygate check --mr https://github.com/owner/repository/pull/123 --format json
```

- `--staged` reads index bytes, not the working-tree copy.
- `--worktree` captures the current worktree plus eligible untracked files.
- `--diff` compares two resolved commits.
- `--mr` resolves a GitHub or GitLab merge request and records the actual base,
  head, merge base, provider, and acquisition evidence.

MR access uses caller-provided credentials and endpoints. Authentication,
network, ref drift, rate limits, and unsupported provider responses are
incomplete execution, never a clean result.

## Recheck a particular candidate

A worktree recheck reads the files present when it runs. `--expect-base` checks
the Git base. Uncommitted files can change in the same worktree while its
base and HEAD stay fixed. For a check of a previously selected candidate, append
`--expect-content-digest` with its independently retained `snapshot.content_digest`
(`sha256:` followed by 64 lowercase hexadecimal digits).

```bash
qualitygate check --worktree --profile full --format json \
  --expect-base "$BASE_COMMIT" --expect-content-digest "$CANDIDATE_DIGEST"
```

Preserve applicable options such as `--base`, `--task` and `--policy-ref`.
If the argv already specifies the digest, replay the complete array unchanged.
A malformed or mismatched digest exits 2 before running project tools or
exporting a ZIP. Compare the expected and observed identities. Never replace
the expectation automatically. Restored bytes still require a new check.

In this example, the caller saved their own unpinned path-check envelope as
`path-receipt.json` and retained a plain report as `candidate-A-report.json`
when selecting A. Keep both outside the worktree. Append the expected digest
to the advertised command to retain its selector, policy and budgets. If that
command already includes the intended pin, replay its argv unchanged.

```python
import json
import subprocess
from pathlib import Path

path_receipt = json.loads(Path("path-receipt.json").read_bytes())
target = json.loads(Path("candidate-A-report.json").read_bytes())
argv = path_receipt["payload"]["context"]["delivery_recheck"]["argv"]
expected = target["snapshot"]["content_digest"]
raise SystemExit(subprocess.run([*argv, "--expect-content-digest", expected]).returncode)
```

With matching content, checks run and return their own gate decision. If an edit
turns failing A into passing B, a recheck pinned to A exits 2 (incomplete) with
the expected and captured content digests. An unpinned recheck evaluates B.
Restoring A makes its digest match again, so A is checked again. Both
`context.recheck.argv` and `context.delivery_recheck.argv` retain an explicit
pin. The content digest covers the paths, executable bits and bytes of captured
files. Path and delivery checks of A can share that digest while having different
`snapshot.verification_digest` values and run IDs.

## Plan, execute, decide

The CLI loads strict configuration from the selected snapshot (or an explicit
policy reference), validates an optional task contract, maps changed files and
project facts, then builds a dependency-aware plan. Commands run in a disposable
materialization of that snapshot. Their stdout, stderr, status, duration,
version, and report artifacts are captured within configured bounds.

Commands may opt into [change-based selection](03-rule-configuration.md#4-select-commands-by-changed-language-and-project)
with explicit language, project-path and additional-input conditions. Selection
retains required dependencies and records why a command runs or is not applicable.
Commands without conditions retain their existing behavior.

`quick` and `--path` deliberately omit work and list the omitted delivery
checks. Only an unfiltered `full` report whose scope is `delivery` or `task`,
whose pending delivery list is empty, and whose gate is complete can establish
the configured delivery decision.

## Read the report as evidence

| Field | Read it for |
| --- | --- |
| `snapshot` and `policy` | Which captured inputs and policy produced the result. |
| `selection` | Changed files/lines, exclusions, empty delivery and execution context. |
| `profile` and `scope` | Which checks ran and whether this is delivery, task or path feedback. |
| `plan.pending_delivery_checks` | Work still required for a delivery decision. |
| `checks[].metadata.change_selection` | The command's change-based execution or non-applicability explanation. |
| `gate.complete` and `gate.decision` | Whether validation finished and whether blockers remain. |

By default, line findings apply to changed lines. Findings without line
positions apply to changed files, including deletions, renames, binary and
mode changes. Explicit `mode: project` reports can retain findings on unchanged
files even with an empty delivery. Review the [producer and report mode](../02-reference/03-projects-and-tool-reports.md). Unlocated
command failures, timeouts and missing evidence remain gate inputs. An empty
delivery does not prove repository-wide quality.

Exact-content renames pair removed paths with new paths one-to-one in lexical
path order. Each old path can supply only one rename: surplus identical copies
are additions, with their text lines and new-file rules checked normally.
Unmatched old paths remain deletions. A retained original is not a rename source;
binary and empty files keep their normal changed-file semantics without invented
line positions. Rename matching compares bytes, not executable mode.

Retain the JSON report and referenced evidence together. Content identity and
verification scope are distinct; see [evidence bindings](../02-reference/04-policy-task-and-signed-evidence.md).
If files, policy, task or report inputs change, capture and check a new snapshot.

## Work with large repositories

Builds and tests need unexcluded dependency context, even for a small diff.
Language selection or `--path` does not remove those inputs. Start with `doctor`
for your actual selector; its metadata identifies capacity or unsupported-file gaps.

Command selection reduces producer executions, while the complete unexcluded
snapshot and input-integrity checks remain required. A single check shares bounded
syntax facts between structure rules; built-in language declarations supply the
default language filter where the rule has no explicit filter. Facts are scoped
to that check, not reused as evidence across snapshots. There is no persistent
command-result cache; temporary workspaces may still require builds unless the
configured tool supplies its own build cache.

1. Keep files needed by checks and choose a supported acquisition budget when justified.
2. Review precise policy exclusions for unrelated resources; they also disappear from command inputs.
3. Repeat doctor and the final full check with the same selector and budget.

For example, if the report calls for 4 MiB per file:

```bash
qualitygate doctor --worktree --profile full --snapshot-max-file-mib 4 --format json
qualitygate check --worktree --profile full --snapshot-max-file-mib 4 --format json
```

Exclusion syntax, protected files and selected-policy behavior are defined in
[runtime and preflight](../02-reference/06-runtime-and-preflight.md).
[Resource limits](../02-reference/05-exit-codes-and-resource-limits.md) lists all
budget options. Increasing capacity changes acquisition, not policy approval.


---

[Previous: Installation and first check](01-installation-and-first-check.md) · [Contents](../README.md) · [Next: Rule configuration](03-rule-configuration.md)
