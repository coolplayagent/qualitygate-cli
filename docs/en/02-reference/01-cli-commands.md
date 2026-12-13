# CLI commands

[简体中文](../../zh/02-reference/01-cli-commands.md) · [Volume index](README.md)

Use `qualitygate --help` and subcommand help for the installed runtime's exact
options. Repository commands accept `--root`; examples below run from the root.
Use `--format json` for automation and inspect both exit status and report fields.
Uppercase identifiers and example paths must be replaced with your inputs.

## Initialization and inspection

`qualitygate version` prints the same line as `--version` from any directory. Use `qualitygate version --format json` to read the `version` field.

```bash
qualitygate init --format json
qualitygate config --show --format json
qualitygate capabilities --format json
qualitygate doctor --worktree --profile full --format json
```

`init` creates a missing candidate configuration. `init --with-checks` also adds
command candidates. `config --show` and `capabilities` are read-only; default
`doctor` runs no project commands. `doctor --probe-tools` executes declared tool
probes. See [runtime and preflight](06-runtime-and-preflight.md) for diagnostics,
compatibility and initialization behavior.

For automated delivery decisions use `check --envelope --delivery-eligibility --format json`. Read `delivery_eligibility.eligible` and `reason` alongside the current gate. [Decision and export contract](04-policy-task-and-signed-evidence.md)

## Changed-file architecture coverage

Add this optional section to `qualitygate.yaml` to enable the required
`architecture-coverage` check in both quick and full profiles.

```yaml
architecture:
  path: architecture.yaml
  source_paths: ["src/**"]
  require_mapping: true
```

The example inventory declares two elements. The interface and edge refer to their IDs.

```yaml
schema_version: 1
elements:
  - {id: billing, kind: module, paths: ["src/billing/**"]}
  - {id: ledger, kind: module, paths: ["src/ledger/**"]}
interfaces:
  - {id: balances, direction: provided, element: ledger}
edges:
  - {from: billing, to: ledger, kind: uses}
```

The inventory accepts 1–256 elements, at most 1024 edges, and at most 1 MiB of
YAML. Interface direction is `provided` or `required`. Paths and globs are
relative to the repository root. Use `**` to cross directory boundaries.
The inventory comes from the selected policy snapshot or frozen policy package.

`doctor --format json` validates the inventory and reports independent errors
with the offending ID in `field` in its v2 report. With no architecture
configuration, the v1 report includes `architecture.model_missing` as a
nonblocking action in `next_steps`. An invalid configured inventory stops
`check` before execution with exit 2.

`check` matches each changed path in scope to distinct element IDs. With
`require_mapping: true` (the default), a missing owner produces exit 1 with
`evidence.code: unmapped_element`, `path` and `matched_elements: []`. False allows
missing owners. Multiple owners always produce an incomplete result (exit 2).
A byte-identical move checks the new path once. A move that also changes the
file contents checks both paths as a deletion and an addition, even when Git
displays a rename. Both use the selected inventory. Deletions check the old path,
and `--path` filters the paths included in feedback. A run with zero in-scope changes completes successfully. Editing only
the inventory or narrowing the scope does not rescan unchanged source files.

The check reports inventory counts under `metadata.architecture.elements` and
`.interfaces`. With no model the check is absent from the plan and results.
Consumers should read absent counts as zero. The runtime advertises
`architecture.coverage.v1`.

## Rule discovery and authoring

```bash
qualitygate rules categories --format json
qualitygate rules list --language rust --source all --format json
qualitygate rules describe RULE_ID --format json
qualitygate rules schema --format json
qualitygate rules schema --builtin import-boundary
qualitygate rules source --document AGENTS.md --section "Quality contract" --format json
qualitygate rules validate candidate.yaml --format json
qualitygate rules generate --input candidate.yaml --format json
```

Read one developer spec with `rules describe RULE_ID`. Load a category with
`rules context --specs --category core --format json`; `selected` can include
disabled rules, and `mandatory` includes required enabled rules across categories.
Project definitions and mandatory command checks remain available in this view.
For the agent doing the work, `agent-contract` projects only built-ins selected by
the full plan. Use the same policy and task with `check --profile full` for the verdict.

`generate` writes a structured rule candidate; it does not turn arbitrary prose
into an adopted rule. `rules enable`, `rules disable` and `rules configure` mutate
candidate policy. Listing, describing, source binding, schema export and validation
are read-only. See [rules](02-rules.md) and the
[authoring tutorial](../01-user-guide/06-schema-guided-repository-rules.md).

`rules validate`, `rules generate`, and `rules list` when loading project rules
return exit code 1 when a well-formed language name has no registered adapter
or a declared language lacks a required syntax capability. An unregistered
name reports `no syntax adapter` and lists the supported names. `check` returns
exit code 2 if the selected policy loads an invalid declaration or a required
rule reaches evaluation with one.
See the [language adapter capabilities](02-rules.md#language-adapter-capabilities).

## Snapshot checks

```bash
qualitygate check --staged --profile full --format json
qualitygate check --worktree --profile quick --feedback --format json
qualitygate verify-feedback --feedback saved.json --report report.json --format json
qualitygate check --worktree --profile full --envelope --delivery-eligibility --format json
qualitygate check --worktree --profile full --format sarif
qualitygate check --diff BASE..HEAD --profile full --task task.yaml --format json
qualitygate check --mr URL --profile full --format markdown
```

Choose one snapshot selector; omitted selection uses the worktree. `--path`
narrows feedback. `--policy-ref` selects a resolved policy commit without proving
its approval. `--trust-store` and `--evidence-dir` supply caller-controlled signed
evidence. Check commands execute the project tools selected by policy.
[Exit codes and limits](05-exit-codes-and-resource-limits.md) define outcomes.

For a plain unfiltered `check --format json`, remove the final stdout newline
to get the bytes saved at `context.report_path`. Display filters leave this
file intact. Snapshot capture and evaluator hashing run concurrently. Both
must succeed before checks run.

Use the [delivery decision](04-policy-task-and-signed-evidence.md) for export
eligibility. With `reports.sarif-output.v1`, `--format sarif` is exclusive to
`check` and conflicts with `--feedback`, `--envelope` and `--export-delivery`.
SARIF 2.1.0 results carry confirmed fingerprints and repository-relative URIs.
Read invocation notifications for execution gaps. An optional gap can set
`executionSuccessful` to false even when required execution completed. See
`runs[0].properties.qualitygate` for the original decision, `diagnostics_total`
and `diagnostics_filtered`.
Keep the full JSON report for verification. A severity filter never changes the gate.
With `reports.sarif-reimport.v1`, a SARIF run from the `qualitygate` driver
needs successful invocation evidence, a complete gate, zero filtering, the
original diagnostic count and a consistent set of blocking results. Regenerate
older exports missing this metadata before using them as evidence. The adapter
cannot distinguish a filtered empty legacy view from a clean run. Other drivers
keep their own completion conventions. These checks do not authenticate the
producer or bind a run to the intended comparison. `%SRCROOT%` names
the checked source tree. A description-only declaration of that name avoids
embedding a machine path. Literal braces in messages are doubled. See
[SARIF 2.1.0 with Errata 01](https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html),
sections 3.4.4, 3.11.5 and 3.14.14.

## Schemas and Agent integration

```bash
qualitygate schema capabilities --format json
qualitygate schema feedback-verification --format json
qualitygate schema doctor --format json
qualitygate schema constraint --format json
qualitygate schema operator-rule --format json
qualitygate schema operator-rule-v4 --format json
qualitygate schema tool-facts-v1 --format json
qualitygate schema project-rule-family --format json
qualitygate schema agent-obligation --format json
qualitygate agent-contract --worktree --role implementer --format json
qualitygate agent-run --help
qualitygate check --worktree --profile full --export-delivery /external/delivery --format json
```

Query capabilities before using these interfaces. Schema export and contract
projection are read-only; projection does not run checks. `agent-run` launches a
configured Agent, may change its checkout and writes evidence. Delivery export
writes outside the repository. Follow [Agent contracts](09-agent-contracts.md)
and [host setup](10-agent-host-and-delivery.md) for required inputs and limits.

## Selfcheck and pilot evaluation

```bash
qualitygate selfcheck --format json
qualitygate pilot seal --input pilot-plan.json --format json
qualitygate pilot authorization-subject --input observations.json --format json
qualitygate pilot acceptance-subject --input observations.json --trust-store /external/trust.json --authorization /external/start.dsse.json --format json
qualitygate pilot summarize --input observations.json --format json
```

Selfcheck executes bundled fixtures against independent goldens. Pilot commands
validate supplied plans and records; they do not sign subjects or manufacture
observations. See [selfcheck](../04-contributor-guide/02-selfcheck-and-fixtures.md)
and [pilot evaluation](../04-contributor-guide/04-pilot-evaluation.md).

---

[Previous: Evaluating adoption in a real repository](../01-user-guide/05-real-repository-pilot.md) · [Contents](../README.md) · [Next: Built-in and custom rules](02-rules.md)

### Rule health

`qualitygate rules health --reports evidence --format json` aggregates check
IDs across retained, unfiltered reports. Place JSON reports directly in
`evidence/`, or use the `evidence/run-*/report.json` layout from
`check --output-dir`. Use a finished collection in a directory under the repository root. Keep the directory and its ancestors in place while reading. The command
also accepts `--format table` and `--format markdown`. Export its JSON
contract with `qualitygate schema rule-health`.

Each row gives run and verdict counts, active and suppressed diagnostics,
matched entities and unmatched suppressions. A skipped run counts toward
`runs` only. If any contributing check lacks a suppression ledger, its
aggregate `suppressed` is null. `first_seen` and `last_seen` are the earliest
and latest available check execution timestamps in Unix milliseconds. Missing
times remain null. Use these observations to review rules. The command does
not produce individual rankings.

The limit is 256 files of up to 16 MiB each with a shared 30-second deadline.
Duplicate run IDs count once when the report bytes match. Conflicts, invalid
reports and input-limit failures produce exit 2 without partial statistics.

## SARIF code scanning

Run `qualitygate check --format sarif` to emit SARIF 2.1.0. Redirect stdout to
a file for CI. With `--output-dir DIR`, the run directory also contains
`report.sarif`. Exit codes 0, 1 and 2 indicate pass, violation and incomplete
execution. Inspect invocation notifications for missing tools and timeouts.

GitHub Actions steps after checkout and installation, with the job granted
`security-events: write`:

```yaml
- run: qualitygate check --format sarif > qualitygate.sarif
- uses: github/codeql-action/upload-sarif@v4
  if: always()
  with:
    sarif_file: qualitygate.sarif
```

GitLab Ultimate ingests SARIF findings from a successful producer job.
Use a second job to enforce the original decision. This example requires
a runner with qualitygate installed. [GitLab SARIF report artifacts](https://docs.gitlab.com/ci/yaml/artifacts_reports/#artifactsreportssarif)

```yaml
qualitygate-scan:
  script:
    - code=0; qualitygate check --format sarif > qualitygate.sarif || code=$?
    - echo "$code" > gate-exit
    - test "$code" -le 1
  artifacts:
    when: always
    reports:
      sarif: qualitygate.sarif
    paths: [gate-exit]

qualitygate-decision:
  needs: [qualitygate-scan]
  script:
    - exit "$(cat gate-exit)"
```
