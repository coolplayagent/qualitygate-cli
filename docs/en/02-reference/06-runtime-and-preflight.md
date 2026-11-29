# Runtime capabilities and environment preflight

[简体中文](../../zh/02-reference/06-runtime-and-preflight.md) · [Volume index](README.md)

These capabilities are available from v0.5.7. The package version alone
does not establish support: query the capability IDs and executable digest.

```bash
qualitygate capabilities --format json
qualitygate schema capabilities --format json
qualitygate schema doctor --format json
qualitygate doctor --diff BASE..HEAD --profile full --format json
qualitygate doctor --diff BASE..HEAD --profile full --probe-tools --format json
```

`capabilities` works offline without a repository, configuration or rule assets.
It reports `cli_version`, SHA-256 executable identity, OS/architecture, versioned
capability IDs, protocol schema versions and resource limits. Two builds sharing
a version can have different executable digests. The digest identifies bytes;
it does not authenticate a release or replace review of a development build.

Inspect the registered syntax adapters with `qualitygate capabilities --format table`.
The rows appear in registry order with columns for name, extensions, syntax
capabilities and marker options. Automation can read the same rows from
`languages[]` in JSON output. Explicit language declarations in `rules validate`
use this registry to check each requested syntax capability.

A top-level policy entry such as `languages: [rust]` adds the required
`language-allow-list` check to both profiles. For each added path in the
selected snapshot, a registered extension outside the allowlist produces a
`language-not-allowed` diagnostic and exit 1. Read
`checks[].metadata.undetected_languages` for the number of unclassified
added paths, such as `README.md`. Duplicate or unknown names produce exit 2.
An empty or omitted allowlist disables the check. Initialization writes the
registered languages found during discovery into a new policy.

`doctor` defaults to worktree/full. It accepts `--worktree`, `--staged`, `--diff
BASE..HEAD`, worktree `--base`, `--profile`, `--task`, `--policy-ref`, and the four
snapshot budget options shared with `check`. It does not accept MR, path-filter,
feedback, or decision-envelope options. Remote MR preflight is outside this
version's scope; use the formal MR workflow with explicit remaining gaps.

## Compact diagnostics and temporary reports

Runtimes advertising `doctor.summary.v1` show a bounded summary by default in
table/Markdown format. For automation use:

```bash
qualitygate doctor --worktree --profile full --summary --format json
qualitygate schema doctor-summary --format json
```

The summary has `kind: doctor_summary`, `scope: preflight`, `complete`,
`exit_code`, complete counts, and at most five diagnostics and five next steps.
Text fields show at most 240 characters plus an ellipsis; `details_truncated`
marks omitted summary details. `report.path`, `report.digest` and `report.bytes`
identify the complete JSON report saved as `qualitygate-doctor-*/report.json`
under the OS temporary directory. Read that file for all diagnostics, locations,
affected checks, identities, budgets and executable `next_steps[].command` argv.
The full report retains its existing bounded inventory details.

Each run uses a private unique directory, outside the repository by default,
and retains it after exit. Remove it when diagnosis is complete; these reports
do not use `QUALITYGATE_HOME`. The OS temporary-directory configuration applies.
An unavailable directory, failed write or report above 16 MiB produces exit 2,
`report.write_failed`, `complete: false` and `report: null`.
Exit 2 otherwise preserves the original blocked/incomplete preflight meaning;
saving a report never changes it to success. No delivery verdict is issued.

`doctor --format json` returns the full report directly. With no architecture
configuration, full and summary reports follow the published v1 schemas.
The missing-model hint appears in `next_steps`, so a healthy v1 report keeps
`diagnostics` empty. A policy with an architecture inventory opts into v2
reports, which include diagnostic severity. Architecture validation errors also
use v2. A general error that prevents policy loading, such as malformed YAML,
uses v1. Check the output's `schema_version` to choose `schema doctor` or
`schema doctor-v2` for full reports and `schema doctor-summary` or
`schema doctor-summary-v2` for summaries. A saved report has the same version
as its summary.

## Policy requirements

```yaml
schema_version: 1
requires:
  min_cli_version: '0.5.7'
  capabilities: [config.requires.v1, command.required-env.v1, doctor.static.v1]
checks:
  - id: verify
    argv: [git, --version]
    required_env: [PROJECT_TOOLCHAIN]
    tools:
      - id: git
        argv: [git, --version]
```

`requires` is optional. `min_cli_version` is a semantic version, including
prerelease ordering; `capabilities` requires exact IDs returned by the runtime.
The example declares both version and capability requirements so callers can
identify builds that support this workflow. Empty new fields are omitted
from serialized legacy configurations. Requirements are also validated by the
reusable planner and active-policy paths.

Command checks and task `acceptance[].verification` can declare `required_env`.
Names must be distinct portable identifiers (`[A-Za-z_][A-Za-z0-9_]*`), up to 128
names of 128 bytes each. Only presence and a nonempty value are checked. Values
are neither printed nor inferred from scripts; whitespace and non-UTF-8 values
are nonempty. Formal `check` enforces the same requirement, including paired
command execution. Manual checks cannot declare command environment inputs.

Parsing first validates YAML structure and duplicate keys, then explicit
runtime requirements, then strict configuration types/fields and semantics.
`runtime.version_too_old`, `runtime.capability_missing`, `config.unknown_field`,
`config.type`, and `config.syntax` remain distinct. Diagnostics retain original
parser text and available field/line/column. A spelling error is not automatically
classified as an old runtime. Old executables cannot emit the new diagnostics;
the Skill uses the verified history table, `--version` and command help.

## Execution and claim boundary

1. Resolve the same active policy or caller-selected policy reference, catalog,
   task and profile as `check`; expand selected check dependencies.
2. Inspect metadata for actual base and target (and a separate policy reference),
   applying exclusions and protecting verification inputs. Staged inspection
   reads index blob sizes; diff inspection reads commit endpoints.
3. If budgets fit, capture and materialize immutable inputs. Validate the full
   selected policy, working directories, executable identities, tool input files,
   required arguments and environment names. No project command runs by default.
4. With `--probe-tools`, run only selected `tools[].argv` in order. Reuse the
   formal check's bounded capture, executable identity and input guards. Probes
   share 120 seconds; individual probes keep their configured 1–60 second timeout.
   Source/policy identities are checked again at completion.

Timeouts, output overflow, empty/invalid version text, unsuccessful exits,
changed inputs and changed executables remain incomplete evidence. The report
retains exit/timing, tool-input and output digests, and byte counts. Raw probe
stdout/stderr and version text are not published, because producers can print
inherited credentials. Temporary probe logs disappear with the private workspace.
Checks, rule evaluations and unattempted probes appear in `not_executed`.

After capturing the selected snapshot, doctor applies the same command
`when_changed` selection and dependency closure as check. Non-applicable commands
keep their planned IDs and an explanation in `not_executed`; their environment,
working-directory and tool prerequisites are not inspected, and their probes do
not run. This is a scope decision, not evidence that those tools work. Commands
selected by policy/build-input changes or dependencies still receive preflight.

The report has `scope: preflight`, runtime/snapshot/policy identities, selected
and pending checks, per-side budgets, diagnostics and `next_steps`. Each optional
`next_steps[].command` is an argv array to invoke directly, never a shell string.
Exit `0` means only the requested preflight passed. Exit `2` means blocked or
incomplete preflight. There is no delivery gate or reusable check/cache credential.
After successful preflight, run the formal unfiltered full `check`.

## Large repository template

Default per-file capacity remains 2 MiB, with an 8 MiB maximum. Metadata reports
list up to 100 details per category while retaining complete counts and an
explicit truncation flag. Base-only oversized files still block acquisition.
For permitted files, the suggestion is the smallest sufficient integer MiB;
above 8 MiB the report states the capacity boundary and suggests reviewing
exclusions. It never edits policy. Increasing `--snapshot-max-mib` cannot fix a
per-file overflow. File-count limits include the inventoried excluded entries.

Use the following only when metadata or repository instructions justify 8 MiB:

```bash
qualitygate doctor --root . --profile full \
  --diff BASE..HEAD --snapshot-max-file-mib 8 --format json
qualitygate check --root . --profile full \
  --diff BASE..HEAD --snapshot-max-file-mib 8 --format json
```

Review selected-policy exclusions for unrelated resources; excluded files are
unavailable to builds. Protected verification and declared tool inputs must stay
available. `init.snapshot_preflight` remains an advisory HEAD/worktree aid;
`doctor` supplies selected-snapshot readiness. A valid existing policy does not
need another `init`.

## Exclusions and execution context

Reviewed top-level policy exclusions can remove unrelated resources:

```yaml
exclude:
  - "gitbook/images/**"
  - "legacy/demos/**"
```

Globs are case-sensitive, repository-relative and use `/`. They also match
tracked files; `.gitignore` does not remove tracked inputs. Absolute paths,
parent traversal, negation and `.qualitygateignore` are unsupported.
Excluded content is not acquired, checked or materialized for project commands.
Policy/task files, project rules, normative sources and protected verification
assets cannot be excluded. Narrow exclusions if a build needs those resources.

Staged/diff/MR checks use the selected policy source, not unrelated dirty worktree
exclusions. Include reviewed configuration in the chosen snapshot. Both diff/MR
sides retain unexcluded context; rule language/path filters do not omit content.
Reports retain exclusions, empty delivery and execution-context identity.
Test-effectiveness overlays use the same per-file capacity. Protected policy
validation instead uses its [signed suite budget](04-policy-task-and-signed-evidence.md).

## Compatibility and shells

Git history and tagged source confirm these earliest published versions:

| Surface | First published version | Evidence |
| --- | --- | --- |
| Declared bounded tool version probes | v0.3.0 | `a7f9550`, contained in v0.3.0 |
| File contracts and report ratchets | v0.4.0 | `baa1eb3`, contained in v0.4.0 |
| `exclude`, per-file budget and `init.snapshot_preflight` | v0.5.5 | `98c0a66`; absent in v0.5.1–v0.5.4 tagged source |
| Runtime capabilities, `requires`, `required_env`, doctor | v0.5.7 | `82f51a8`; require the exported versioned IDs; v0.5.6 lacks these additions |
| Constraint coverage and typed bounded operators | v0.5.8 | `aaa82ff`, `59c91f5`; require `constraints.coverage.v1` and `rules.operators.v2` |
| Consuming-agent contracts, Rust host and immutable delivery | v0.5.8 | `a780603`, `4579f40`, `8c4488a`; require `agent.contracts.v1`, `agent.host.v1` and `agent.delivery.v1` |
| Default document/media exclusions, retention and classified inventory evidence | v0.5.9 | `be889e9`; require `snapshot.unstructured-documents.v1` |
| Named fact collections and lexical lambdas | v1.0.0 | Require `rules.operators.v3`; export `schema operator-rule-v3`; v1/v2 remain supported. |

Use Windows assets in PowerShell or native Windows Git Bash/MSYS2; use Linux
assets in Linux and WSL. Windows Git Bash can invoke `.exe` directly. Quote
paths with spaces and convert repository/asset environment paths with `cygpath
-m`; disable automatic argument conversion only for that explicit native call.
The packaged [Skill workflow](../../../skills/qualitygate-cli/SKILL.md) contains
complete examples. This follows the documented
[MSYS2 path conversion behavior](https://www.msys2.org/docs/filesystem-paths/).

The Windows CI lane executes the Rust regression suite and direct PowerShell
and Git Bash invocations in paths containing spaces. A Linux test run does not
establish native Windows acceptance; retain the actual Windows job result.


## Initialization diagnostics

Before initialization, `config --show` reports incomplete validation with exit
code 2. JSON retains `schema_version`, `gate`, and `verification`, and adds
`next_steps` only when a reliable action is known. A missing local policy gives
an `init` command with the selected `--root` and any custom `--config`; review
the generated candidate before retrying. `next_steps[].command` is an array
containing the executable and literal arguments, for direct process execution
without shell parsing. Table and Markdown render it with an explicit shell label
(PowerShell on Windows, POSIX shell elsewhere); `cmd.exe` callers should use the
structured arguments instead of copying the PowerShell rendering.
A policy missing from a selected snapshot instead guides you to include the
reviewed file in that snapshot. With an explicit `--policy-ref`, only selecting
a reference containing the policy is suggested, even if no local policy exists.
Other read, path, and parse errors do not suggest `init`. On Windows, ordinary
paths are shown without the internal `\\?\` prefix when that conversion is safe.
`init` also emits an advisory `snapshot_preflight` over HEAD and eligible
worktree metadata, including tracked files ignored by discovery. It lists up to
100 oversized/unsupported entries of each kind, counts all observed entries,
and marks truncated details or incomplete inspection explicitly. This does not
validate arbitrary diff/MR endpoints, staged bytes, total budgets or toolchains.

For existing files above the default 2 MiB limit, follow the suggested
`--snapshot-max-file-mib N` (1–8 MiB) on `check`. This is caller-controlled
acquisition capacity, not a policy exemption. `--with-checks` adds reviewed
command candidates; it neither installs their dependencies nor runs them.
Review the candidate once within the authorized adoption scope; ordinary
acquisition retries do not require editing repository rules.

Discovery is bounded. Unreadable files, malformed manifests, unsupported
ecosystems, and exhausted budgets remain explicit gaps rather than successful
fallbacks.

---

[Previous: Exit codes and resource limits](05-exit-codes-and-resource-limits.md) · [Contents](../README.md) · [Next: Constraint coverage](07-constraint-coverage.md)
