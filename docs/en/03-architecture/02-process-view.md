# Process view

[简体中文](../../zh/03-architecture/02-process-view.md) · [Volume index](README.md)

The process view explains runtime ordering, asynchronous ownership, concurrency,
deadlines, cancellation, and failure propagation for one check and its rechecks.

A check never treats mutable repository paths as execution truth. The snapshot
layer resolves the selector, inventories entries, applies byte/file/time bounds,
hashes acquired content, and produces an immutable input. Policy, task, custom
rules, source files, and build inputs are loaded from that selected view unless
the caller supplies an explicit external authority input.

```mermaid
sequenceDiagram
    actor Caller
    participant CLI as interfaces
    participant Snap as snapshot
    participant Config as config
    participant App as application
    participant Run as runner
    participant Adapt as adapters
    participant Domain as domain

    Caller->>CLI: selector + profile + authority inputs
    CLI->>Snap: capture staged/worktree/diff/MR
    Snap-->>CLI: immutable files + changes + identity
    CLI->>Config: load policy/task from selected view
    Config-->>App: validated dependency-aware plan
    App->>Run: bounded commands in materialization
    Run-->>Adapt: status + stdout/stderr + artifacts
    Adapt-->>Domain: normalized typed evidence
    Domain-->>App: completeness + pass/fail decision
    App-->>CLI: report + feedback references
    CLI-->>Caller: exit 0, 1, or 2
```

The immutable handoff is the key boundary. Later stages receive captured bytes
and digests, not permission to reopen the developer's mutable source paths.
External trust records are revalidated as protected caller inputs and are never
silently taken from the checked tree.

Materialization creates a disposable directory for project commands. A command
receives fixed argv, cwd, environment policy, deadline, output limits, and
expected artifacts. The runner drains stdout and stderr without unbounded
buffers, terminates the Unix process group or Windows Job on timeout or
cancellation, and preserves partial evidence. Unix descendants that create a
separate session or process group can leave that group; this is not an arbitrary
process-tree sandbox. Native Windows Job behavior requires its own platform tests.
Blocking operations do not hold asynchronous orchestration resources.

Baseline execution derives its identity and files directly from the captured
base in a blocking worker, retaining the parent scope binding and clearing
target change/history context. Report and compatibility executions share each
immutable execution snapshot between materialization and input guards. The
compatibility comparison takes ownership of its captured archives without
copying the source trees. Independent workspaces and input-mutation checks still
apply to every execution, including replacement with identical bytes.

An input guard over a shared snapshot reuses its captured content digest;
constructing a guard from an owned file map computes that digest in the blocking
worker. Both constructors inspect the materialized bytes, mode and file stamps
before accepting the guard. Later verification still latches the first failure,
even if a command restores the original content.

Policy and task bootstrap can ask Git for one or two literal filenames.
Globs and delivery capture retain the full inventory. Bootstrap resolves
built-in defaults once, or waits for the selected project rule files.
Execution loads a fresh catalog from its selected policy inputs. An active
policy uses its authenticated frozen catalog.

Within each acquisition Git reads each distinct blob ID once for sizing and
once for content, even across the base and index or two commits. Each path
keeps its own executable bit and counts against its tree's file and byte
limits. All sizes must fit before content requests begin. Buffered reads
check each blob header, size and terminator under the batch and stream limits.
The working tree always supplies its own bytes.

Change mapping walks the sorted trees together and pairs equal-content
renames in path order. Identical trees share one framed content digest.
When both changed trees contain at least 4 MiB and two reader slots are
available, their hashes run concurrently after the reads finish. The
verification digest keeps the original JSON field order and line sets.

Final verification resolves the refs again and rereads both trees under
fresh acquisition limits. Workers compare each path, executable bit and
file body directly with the immutable capture and retain the result per
path. The check also compares both inventories, commit messages, merge
request identity, scope, filters and exclusions. Exact equality preserves
the original change mapping and digest inputs without retaining another
pair of source trees. Changes invalidate the result. A read error or
timeout leaves verification incomplete.

Materialization and direct input validation use at most four workers. They
take batches of up to 128 files from the same ordered inventory, then join
all workers and restore input order before accepting results or reporting a
failure. Reusable paths hold only validated spellings. On Linux, `openat2`
rejects symlinks in the lookup, including ancestor components. The portable
path checks each component again. Reads verify the actual opened handle.

Sequential commands share dependency digests from one immutable snapshot.
Every command still collects its own executable identities, configured
version probes, exit status, logs and report evidence. Each probe checks
its executable before and after running. At a single command verification
point, the same program name in the same working directory needs one fresh
identity read. All recorded paths, digests and sizes for that name must
agree. The next verification reads the executables again. The end of one
command can also serve as the start of the next when the same guard consumes
its single-use proof immediately, with continuous observation. An intervening
check, an invalid input, a delayed handoff or loss of observation prevents
that reuse. Every probe phase and command is followed by input verification.

On Linux, large private command workspaces can use kernel notifications.
The CLI marks input inodes and parent directories with `fanotify` before
establishing the initial byte, mode and identity baseline. It then starts
`inotify` directory watches before exposing the workspace to any tool.
An open may enable a writable mapping that outlives a process. Every opened
input therefore stays in the byte comparison set through all later probe
and command phases. Each verification also checks the workspace identity
and mount table. A mutation notification, overflow, missing watch or
ambiguous observation switches the current and all remaining checks to
direct verification within the existing deadline. A final direct pass
always covers every input. Caller-supplied directories use direct checks
throughout. These protections assume a private workspace during setup and
provide evidence at check boundaries. They do not isolate untrusted tools.

On Windows the guard also retains handles that allow shared reads while denying
data-write and delete/rename access. This prevents in-place writes from being
hidden by restoring both bytes and modification time. Existing incompatible
writers prevent guard construction; there is no unprotected fallback. Handle
acquisition and initial validation share the 30-second work budget and the
100,000-file limit. Construction failure and guard drop release the handles.
Content, identity and attribute checks still apply; an observed attribute change
remains invalid after restoration. The native selfcheck records rejected mutation
as incomplete and retains the underlying prevention or detection error.
Report producers that terminate after a denied write retain their nonzero exit
and raw stderr as tool-error evidence while input integrity remains verified.
If termination prevents report creation, the missing report remains the reason;
the exit code and stderr still retain the denied-write evidence.
An actual attribute mutation instead invalidates the input and blocks execution.
Coverage, diagnostic baselines and paired test-effectiveness runs preserve this
distinction; neither path establishes a rule verdict.

Snapshot identity and policy/task digests flow into every plan and report.
Before a result is accepted, the application confirms that produced evidence
belongs to the same materialized snapshot. Mutation, missing objects, invalid
paths, or report identity mismatch invalidate affected checks.

Concurrency is bounded at acquisition, parsing, rule evaluation, and command
execution. Deadlines and counters are shared where work contributes to one
contract; splitting work cannot bypass a global cap. Deterministic ordering is
restored before serialization so parallel execution does not create unstable
reports.

Declaration history uses one 60-second deadline across subprocesses, tree reads
and blocking decoding/hashing; remaining time is propagated and completion is
checked again. Snapshot name, Git batch and blob loops also check their shared
acquisition deadline. Cancellation is cooperative for blocking workers: reader
permits remain held until the worker exits, and scoped workers are joined before
their storage is released. An OS filesystem call already in progress cannot be
forcibly interrupted by these Rust deadline checks.

Remote JSON response decoding and wire-byte SHA-256 calculation run on a blocking
worker after the 1 MiB response limit is enforced. Final report artifact
serialization and CLI text/JSON/envelope rendering also use blocking workers.
Rendering, feedback persistence and host compact projection transfer report
ownership instead of cloning the complete report. Severity filters still affect
only displayed diagnostics; stored evidence and gate decisions retain all findings.

CLI dispatch keeps the selected command future on the heap. The check command
uses a separate poll frame, so unrelated command branches do not add their local
stack storage to the active check path. Recognized Cargo test summaries are
parsed on a blocking worker; captured stdout and stderr retain the same shared
buffers, and process metadata survives parsing failures. Evidence saving,
input revalidation, timeout and capture failures keep their existing precedence
over test-count errors. A real-Cargo regression polls the dispatcher on a 768 KiB
test thread inside an isolated child process and checks failed, repaired and
zero-test outcomes. That allowance characterizes this fixture, not every command;
production Windows stack settings and gate requirements remain unchanged.

Feedback projection measures borrowed, typed diagnostic previews before
constructing owned JSON members. Acceptance lookup runs once per selected check.
If the remaining category allowance cannot fit even that check's smallest member,
only its diagnostic inventory stops; later checks with shorter identities and
independent execution gaps remain eligible. Oversized members do not hide later
smaller members. Totals, omissions, ordering, UTF-8 truncation, executable recheck
arguments and the original gate decision retain their existing meaning. Scanning
can still be necessary when a smaller later member might fit; output size alone
does not bound the number of input diagnostics inspected.

Network activity belongs to the remote adapter path and is never an implicit
fallback for local evidence. Credentials are caller inputs and are not copied
into reports. The CLI does not modify user Git configuration or the selected
source repository while materializing a check.

The final decision distinguishes a rule violation from an inability to finish.
Fail-closed handling is part of the architecture: an unavailable tool, timeout,
oversized report, parse error, conflict, symlink escape, or unsupported file
shape cannot be converted to a successful empty result.

The same sequence is used for quick and full profiles. Profiles change the plan,
not the meaning of evidence. A quick result carries the checks it omitted; a
recheck captures a new snapshot instead of attaching old evidence to new bytes.

---

[Previous: Logical view](01-logical-view.md) · [Contents](../README.md) · [Next: Development view](03-development-view.md)
