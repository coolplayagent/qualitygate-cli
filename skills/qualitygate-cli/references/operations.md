# Qualitygate operational boundaries

Read this reference for snapshot selection, acquisition limits, exclusions,
tasks and trusted evidence. [Verification](verification.md) owns initialization,
preflight, final-check completion and result handling.

For the check's configuration and repair evidence, read
[file contracts](file-contracts.md) when bounding instruction files or checking
required paths, and [diagnostic ratchets](diagnostic-ratchets.md) when preventing
analyzer debt growth. Both use the snapshot and policy boundaries below.

## Skill workspace

Start with the absolute target `REPOSITORY_ROOT` of the existing project. Create a
fresh directory for each task, keep the two paths across shell calls, and use
a distinct filename for each saved attempt. The per-run `.gitignore` keeps
new evidence out of subsequent Git worktree snapshots. Existing tracked
project inputs retain their normal visibility.

Bash (including WSL and Git Bash):

```bash
: "${REPOSITORY_ROOT:?Set the absolute target repository root}"
qualitygate_base="$REPOSITORY_ROOT/.ai/qualitygate"
test -d "$REPOSITORY_ROOT" && ! test -L "$REPOSITORY_ROOT/.ai" && ! test -L "$qualitygate_base" || exit 2
mkdir -p -- "$qualitygate_base" || exit 2
QUALITYGATE_WORK=$(mktemp -d "$qualitygate_base/run-XXXXXXXX") || exit 2
printf '*\n' > "$QUALITYGATE_WORK/.gitignore" || exit 2
QUALITYGATE_WORK_REL=".ai/qualitygate/${QUALITYGATE_WORK##*/}"
export QUALITYGATE_HOME="$QUALITYGATE_WORK"
```

PowerShell:

```powershell
if (-not [IO.Directory]::Exists($env:REPOSITORY_ROOT)) { throw 'Set the target repository root' }
$qualitygateParent = Join-Path $env:REPOSITORY_ROOT '.ai'
$qualitygateBase = Join-Path $qualitygateParent 'qualitygate'
foreach ($directory in @($qualitygateParent, $qualitygateBase)) {
  $item = Get-Item -LiteralPath $directory -Force -ErrorAction SilentlyContinue
  if ($item -and ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw "Linked workspace directory: $directory"
  }
}
$runName = 'run-' + [guid]::NewGuid().ToString('N')
$QUALITYGATE_WORK_REL = ".ai/qualitygate/$runName"
$QUALITYGATE_WORK = Join-Path $qualitygateBase $runName
New-Item -ItemType Directory -Path $QUALITYGATE_WORK -ErrorAction Stop | Out-Null
Set-Content -LiteralPath (Join-Path $QUALITYGATE_WORK '.gitignore') -Value '*' -Encoding ascii -ErrorAction Stop
$env:QUALITYGATE_HOME = $QUALITYGATE_WORK
```

Use the absolute `QUALITYGATE_WORK` for shell redirections and `check --output-dir`.
The session's `QUALITYGATE_HOME` also routes default check evidence on replays.
Use `QUALITYGATE_WORK_REL` for CLI inputs that require repository-relative
paths, including rule candidates. In Git Bash, convert absolute paths passed
to the native executable with `cygpath -m` as in [startup](runtime-startup.md).
Keep caller-selected final outputs and CLI-required external evidence at their
specified locations.

## Snapshot and policy selection

Choose exactly the selector the user requested:

- `--worktree` checks captured current files, including uncommitted changes.
- `--staged` checks index bytes.
- `--diff <base>..<head>` checks a named comparison.
- `--mr <URL>` resolves a GitHub or GitLab merge-request comparison.

Do not substitute one selector for another. Use `--path` only for explicitly
scoped feedback, and do not describe it as full delivery validation. Keep
`--profile quick` and `--profile full` distinct for the same reason.

`--path` can be combined with `--staged`, `--worktree`, or `--diff`; it filters
feedback while retaining the complete snapshot for policy and build inputs.
For large repositories, the default acquisition budget is 256 MiB per tree,
100,000 files, 2 MiB per file, four concurrent content readers and 120 seconds.
Git content is size-checked and acquired in batches of at most 4 MiB and 1,024
objects; explicitly allowed larger files use singleton batches up to 8 MiB.
The runner's 16 MiB per-stream limit remains unchanged. Caller controls
are `--snapshot-max-mib` (1–1024), `--snapshot-max-file-mib` (1–8, default 2), `--snapshot-jobs` (1–16) and
`--snapshot-timeout-secs` (1–3600). Choose them for available memory and retain
budget errors as incomplete execution. Recheck commands preserve these options.

Test-effectiveness overlays retain the selected per-file capacity and complete
historical inputs. Protected candidate validation instead uses the external
suite's `budget.snapshot_max_file_mib` (default 2, range 1–8), bound to the suite
digest and its external authorization. Ordinary check flags do not override it.

Worktree, staged, diff and MR selectors determine the delivery automatically.
With no selector, the CLI uses the worktree comparison.
By default it selects findings on changed lines, with changed-file selection for
findings without line positions. A [project diagnostic report](diagnostic-ratchets.md#check-unchanged-callers)
can retain unchanged locations even on an empty delivery.
Build/test commands retain unexcluded dependency context;
unlocated failures, timeouts and missing evidence still affect the gate.
The profile selects checks, independently of the selected snapshot.
`--diff` and `--mr` acquire unexcluded base/head inputs before computing changes.
A per-file acquisition error is not a rule violation. Rule path filters and
severity changes cannot fix it. Use reviewed policy `exclude` entries or the
suggested `--snapshot-max-file-mib` within its supported maximum; increasing only
the total budget is insufficient.
`init` includes advisory HEAD/worktree metadata preflight, counts and bounded
details for large/unsupported entries, plus actionable next steps. Its success
means a candidate was handled, not that snapshot acquisition or tools passed.
Human guidance escapes control characters in repository paths; JSON keeps the
original path value for machine consumers.
Respect the user's existing adoption authorization; capacity retries do not
mutate repository policy. Do not downgrade incomplete acquisition to a warning
and claim a complete gate.

```bash
qualitygate check --root "$REPOSITORY_ROOT" --staged --path src --profile quick --snapshot-jobs 4
```

An active signed policy selects its authenticated package first; conflicting
caller refs are rejected. Without an active policy, configuration, task and custom
rules come from the selected snapshot unless the caller supplies `--policy-ref`.
A caller-supplied reference resolves to a commit but is not proof of approval.
Read [verification](verification.md#initialization-prerequisite) before inferring
that a missing local file requires initialization. Never guess a protected
reference or replace a caller's selected reference with the current branch.

## Existing-repository trimming

Use this workflow for first-time adoption or explicitly requested exclusion of
historical resources. Use the matching Skill/runtime; an old executable rejecting
`exclude` is a compatibility gap, not permission to omit it. Verify that reports
contain delivery selection evidence before claiming the requested boundary.

1. Identify the repository, selector, policy source and intended delivery. Apply
   the [configuration prerequisite](verification.md#initialization-prerequisite).
   Use `init --with-checks` only when candidate command adoption is authorized;
   existing configurations are preserved, not augmented automatically.
2. Read `snapshot_preflight`: large/unsupported entries, excluded paths, truncation
   and incomplete reasons. This is HEAD/worktree metadata, not proof that a chosen
   MR, index, arbitrary refs or the build tools are ready.
3. Review precise exclusion candidates: show matched paths and explain why they
   are historical resources, including possible build/test dependencies. Prefer
   exact files or the smallest useful directory. Do not automatically exclude all
   large files or an entire legacy tree to obtain a pass.
4. With existing authorization for adoption and trimming, edit the candidate
   directly within that scope; do not request repeated approval for routine edits.
   Without that authorization, present a concrete proposed diff. Example:

   ```yaml
   exclude:
     - "gitbook/images/**"
     - "legacy/demos/**"
   ```

   Patterns are case-sensitive repository-relative globs with `/` separators.
   They affect tracked files too. No absolute paths, parent traversal, negation
   (`!`) or `.qualitygateignore` are supported. `.gitignore` alone does not remove
   tracked snapshot inputs. Excluded content is not read, checked or materialized
   for tools. Effective policy, tasks, custom rules, their sources and protected
   verification assets cannot be excluded.
   For `acceptance[].verification.tools[].inputs`, require
   `snapshot.task-tool-inputs.v1`. These are literal repository-relative paths.
   Check the selected task and actual input digests. Changing an input can
   activate scoped commands even if the language selector alone would skip
   them. Use independently protected verification assets for fixed fixtures.
5. Run `init --format json` again and inspect `excluded_file_count`,
   `excluded_paths`, remaining oversized entries and `complete`. Keep the candidate
   command review separate: `init --with-checks` does not install or execute tools.
6. Run the intended final check, for example:

   ```bash
   qualitygate check --worktree --profile full --format json
   qualitygate check --mr https://github.com/owner/repo/pull/123 --profile full --format json
   ```

   For staged/diff/MR, place the configuration in the selected index/commit first.
   A dirty local exclusion cannot alter a remote MR's policy. Respect any selected
   policy reference or active signed policy; a candidate edit does not replace it.
7. If exclusion removes a required resource, restore/narrow that exclusion and
   rerun. Preserve missing-dependency, build, test, timeout and evidence errors;
   never disable checks, relax severity or expand exclusions merely to make them
   disappear. Unexcluded historical inputs still obey acquisition limits.
8. Report the selector and commits, effective scope, exclusion patterns and matched
   paths, execution-context digest, checks, pending requirements and final result.
   Say "delivery-scope verification passed" when appropriate; do not claim full
   repository coverage. An empty or entirely excluded delivery must be explicit.

Example outcomes: excluding a historical demo permits acquisition; excluding a
resource used by the build produces a real failure and requires narrowing the
pattern; editing local YAML without committing it does not fix an MR capture.

## Commands and mutations

Use [verification](verification.md) for automatic initialization and checks;
use [rule management](rule-management.md) for read-only discovery and authorized
candidate edits. Existing task authorization carries forward. Creating or editing
a candidate does not establish team adoption or release a change.

`qualitygate check` materializes a selected Git snapshot and may run configured
project tools. Before running it, report the repository root, selector, profile,
task, policy reference, and whether it can access networked tools. Use the [Skill workspace](#skill-workspace) for check evidence.
Honor an explicitly requested output destination.

### Measuring a slow full check

Time the whole CLI process. Retain the JSON report and command logs from
each run. Compare the same selector, base, profile, rules, command plan,
snapshot budgets, CPU allocation and temporary filesystem. Include the first
run and alternate version order on repeats. Check both snapshot digests,
the required checks, exit status, diagnostics and raw evidence. The rules
digest binds the engine version, so verify it against the matching engine
and policy for each release.

Inspect each command's `execution.duration_ms` and the probes under
`metadata.tools`. The elapsed time also includes snapshot capture, input
checks, built-in rules, reporting and final verification. These phases can
overlap. Keep incomplete runs separate from complete checks with violations.

Starting in v1.15.0, Linux can track accesses in large private command
workspaces on ext filesystems and tmpfs. If kernel notification support or
capacity is unavailable, the CLI directly verifies the inputs. Both paths
run every planned command and probe, then verify all inputs at completion.
Keep existing checks and timeouts when diagnosing a slow run.

In v1.15.2, a single snapshot acquisition can read a shared Git blob once.
Each path still counts toward its own tree's byte limit. Final verification
resolves the source again and compares fresh paths, executable bits and bytes
with both captured trees. Rerun the check after upgrading so the evidence
binds the new engine version.

## Tasks, trust, and manual evidence

For a task that requires trusted policy or manual evidence, keep trust inputs
outside the checked repository and pass them explicitly:

```bash
qualitygate check --root "$REPOSITORY_ROOT" --worktree --profile full \
  --task tasks/request.yaml --policy-ref "$TRUSTED_COMMIT" \
  --trust-store /trusted/qualitygate/trust.json \
  --evidence-dir /trusted/qualitygate/records --format json
```

Do not create, sign, refresh, or reinterpret a manual approval. Missing, stale,
foreign, expired, or malformed evidence is incomplete validation. A local
configuration or a caller-supplied ref is not an approval decision.

`snapshot.content_digest` identifies the captured execution files.
`snapshot.verification_digest` additionally binds delivery/repository scope,
exclusions, changes and any path filter. Retain both in evidence; signed snapshot
bindings must include the verification digest when present. A matching content
digest alone cannot authorize evidence produced for another scope. Protected
policy comparisons capture each policy's exclusions independently against the
same Git revisions, and bind both input identities when their contents differ.

### Replay a specific candidate

When an independent caller selected exact bytes, append
`--expect-content-digest "$CANDIDATE_DIGEST"` to the complete check argv,
unless already present. Use the caller's retained `snapshot.content_digest`
(`sha256:` and 64 lowercase hex digits) and preserve `--expect-base` and all
applicable selector, policy and task inputs. Check [runtime support](runtime-compatibility.md)
before relying on this option. It also applies to feedback, envelopes and export.

An expectation mismatch exits 2 before running project checks or writing a ZIP.
Compare the selected and captured identities. Never copy the new value into
the expectation to clear the gap. A newly authorized candidate needs its own
check. When no digest was selected, ordinary repair rechecks follow the latest
input on the selected base. A path result can share a content digest with a
full result. Check the verification scope and required work separately.

## Runtime and selected-snapshot preflight

Follow [verification preflight](verification.md#preflight-the-intended-snapshot)
with the intended selector, profile, task, policy and budgets.
Use the large-repository template only when metadata or repository instructions
justify increasing the 2 MiB default toward the 8 MiB maximum. Total and per-file
budgets are independent. A preflight pass is not a delivery verdict.

Materializing an immutable snapshot has a separate bounded writer phase; a
filesystem timeout remains incomplete execution. On Windows, temporary storage
must be writable and large enough for the selected snapshot; inspect `TEMP`/`TMP`
and filesystem diagnostics instead of changing rule severity or skipping files.

## Default document and media acquisition exclusions

Runtimes advertising `snapshot.unstructured-documents.v1` default to excluding
known document/media suffixes before reading content, even with `exclude: []`.
Classifier v1 uses case-insensitive final suffixes: documents
`pdf doc docx xls xlsx ppt pptx odt ods odp rtf`, images
`png jpg jpeg gif webp bmp tif tiff ico avif heic heif`, audio/video
`mp3 wav flac aac ogg m4a mp4 mov avi mkv webm mpeg mpg`.
Markdown, HTML, SVG, fonts, archives and unknown `.bin` remain inputs. Use
`unstructured_documents: {enabled: false}` to disable defaults, or `retain`
repository-relative globs for command dependencies. Protected inputs remain
captured; explicit exclusions keep their existing protection errors. Restored
files still obey acquisition budgets. Do not claim excluded resources are checked.
Inspect `selection.resource_exclusions` and the corresponding doctor/init counts.
