# Qualitygate CLI Skill

This ClawHub-compatible skill teaches agents to use the published
`qualitygate` executable for snapshot-bound repository policy and task
acceptance checks and for Schema-guided translation of repository instructions
such as `AGENTS.md` into structured project-rule candidates. It is a decision
and safety layer over the CLI, not a replacement for its executable validation,
repository policy, protected references, human approval, or evidence.

## Distribution shape

The tracked skill directory is intentionally lightweight:

- [SKILL.md](SKILL.md) contains executable-agent guidance and version metadata.
- [agents/openai.yaml](agents/openai.yaml) supplies optional UI metadata.
- [verification](references/verification.md) owns repository initialization,
  preflight, final checks and completion requirements; [operations](references/operations.md)
  records task, snapshot and trust boundaries.
- [runtime startup](references/runtime-startup.md) resolves and identifies the
  runtime independently of repository configuration.
- [bundled rule guide](references/builtin-rules.md) tells agents how to select
  the shipped general-language, quality, security, and architecture rules.
  [Trial policy for 22 syntax checks](references/examples/syntax-reviews.yaml)
  includes the project-specific identifier lists to review before use.
- `references/rules/**` contains the versioned built-in YAML assets read by the
  matching CLI release at runtime.
- [rule authoring](references/rule-authoring.md) and the executable
  [project rule schema](references/schemas/project-rule.schema.json) guide
  source-bound, schema-validated extraction from repository prose into
  `qualitygate/rules`; the matching CLI remains authoritative for Schema
  export, source binding, validation, and generation.
- [decision protocol](references/decision-protocol.md) and the pinned
  [decision](references/schemas/decision.schema.json),
  [feedback](references/schemas/feedback.schema.json) and
  [offline receipt](references/schemas/feedback-verification.schema.json)
  schemas describe machine envelopes and archived feedback verification.
- [public review pack](references/review-pack.md) contains five semantic review
  cards and workflow obligations, with an unadopted
  [Agent obligation example](references/examples/review-obligations.yaml).
  Instructions request evidence and counterexamples; they do not prove code
  correctness or change deterministic gates.
- [design review](references/design-review.md) applies Clean Code, Clean Architecture,
  DRY and SOLID principles through evidence-based review, with an unadopted
  [source-bound obligation example](references/examples/design-review-obligations.yaml).
  These instructions guide design review without automatically adopting policy
  or treating a principle checklist as proof of design quality.
- [file contracts](references/file-contracts.md) cover instruction budgets,
  unchanged file inventories, required files and evidence-driven repair.
- [diagnostic ratchets](references/diagnostic-ratchets.md) cover comparable
  analyzer runs, count growth, report evidence and rechecks.
- [JUnit evidence](references/junit-evidence.md) binds named test outcomes
  and retry limits to a task. [Test effectiveness](references/test-effectiveness.md)
  checks a separate assertion counterexample on old code.
- [rule management](references/rule-management.md) covers policy context,
  candidate changes, lifecycle and signed adoption; [selfcheck](references/selfcheck.md)
  covers bundled runtime regression.
- [pilot evidence](references/pilot-evidence.md) and the bundled
  [v10 manifest template](assets/pilot/observation-v10.json) cover trial sealing,
  attempt model and execution records, and independently signed acceptance.
  The [v7 template](assets/pilot/observation-v7.json) and
  [v8 template](assets/pilot/observation-v8.json) and
  [v9 template](assets/pilot/observation-v9.json) remain for older priced plans.

A tag release creates `qualitygate-cli-skill-<tag>.tar.gz`. Its root is this
skill directory plus these platform-specific runtime assets:

```text
qualitygate-cli-skill-<tag>/
├── SKILL.md
├── README.md
├── agents/openai.yaml
├── references/operations.md
├── references/verification.md
├── references/runtime-startup.md
├── references/builtin-rules.md
├── references/rule-authoring.md
├── references/file-contracts.md
├── references/diagnostic-ratchets.md
├── references/junit-evidence.md
├── references/test-effectiveness.md
├── references/agent-feedback.md
├── references/ruff-ratchet.yaml
├── references/gcc-analyzer-ratchet.yaml
├── references/clang-static-analyzer-ratchet.yaml
├── references/{checkstyle,pmd,spotbugs}-ratchet.yaml
├── references/rule-management.md
├── references/selfcheck.md
├── references/pilot-evidence.md
├── references/decision-protocol.md
├── references/review-pack.md
├── references/examples/review-obligations.yaml
├── references/examples/syntax-reviews.yaml
├── references/design-review.md
├── references/examples/design-review-obligations.yaml
├── references/schemas/project-rule.schema.json
├── references/schemas/language-syntax.schema.json
├── references/schemas/decision.schema.json
├── references/schemas/feedback.schema.json
├── references/schemas/feedback-verification.schema.json
├── references/rules/{core,shared,lang-java,lang-python,lang-typescript,lang-go,lang-c,lang-cpp,lang-rust,lang-shell,lang-yaml}/*.yaml
├── assets/pilot/observation-v7.json
├── assets/pilot/observation-v8.json
├── assets/pilot/observation-v9.json
├── assets/pilot/observation-v10.json
├── assets/linux-x86_64/qualitygate
├── assets/linux-aarch64/qualitygate
├── assets/windows-x86_64/qualitygate.exe
└── assets/windows-aarch64/qualitygate.exe
```

Agents prefer the matching bundled asset only when it is executable and
`qualitygate --version` succeeds. Windows assets run in native Windows shells,
including PowerShell and Git Bash/MSYS2; Linux and WSL use Linux assets.
There is no bundled macOS asset. A registry distribution may omit the binaries to respect
registry file limits; it then uses a verified published `qualitygate` executable
on `PATH` rather than building an arbitrary checkout. In both distributions,
the rule assets and selection guide stay with the skill. Complete archives resolve
their own rule assets. PATH fallback or custom layouts can set
`QUALITYGATE_BUILTIN_RULES_DIR`; agents compare the loaded catalog with `rules list`
before recommending a policy change. The Skill provides PowerShell and Linux Bash
startup examples that select the matching bundled architecture. Follow
[runtime startup](references/runtime-startup.md) to retain executable and asset
bindings across commands and preserve explicit runtime and asset overrides.
For repository verification, continue with [verification](references/verification.md)
to inspect configuration before doctor or formal checks. Runtime-only operations
do not initialize a repository.

## Release contract

The repository's tag-triggered release workflow requires a semantic-version
tag that matches the CLI package version. It runs Rust quality
gates and package verification, builds Linux x64/ARM64 and Windows x64/ARM64
binaries, smoke-tests the natively runnable Linux variants and Windows x64, and
verifies the Windows ARM64 PE architecture before injecting all four assets into
the release skill archive. It verifies archive contents before publishing the
GitHub Release. If `CLAWHUB_TOKEN` is configured, the same versioned lightweight
skill is published to ClawHub after the GitHub Release succeeds.

`workflow_dispatch` creates a dry-run artifact only. It does not publish a
GitHub Release or contact ClawHub. A real public release still requires a
maintainer-controlled tag and credentials.

## Operating boundary

Use [SKILL.md](SKILL.md) for normal agent operation. In particular, do not use
the skill to write a policy, choose a trusted reference, manufacture manual
evidence, downgrade a failure, or publish external results unless the user has
separately authorized that action.

Existing repositories: follow [the trimming workflow](references/operations.md#existing-repository-trimming).
Checks derive delivery from the chosen snapshot; use reviewed top-level `exclude`
globs to omit historical resources from acquisition and tool inputs. Preserve the
report selection and exclusion evidence. The profile selects checks, not scope.

The [runtime compatibility workflow](references/runtime-compatibility.md) adds
offline capability fingerprints, strict runtime requirements and selected-snapshot
preflight. It ships [capabilities](references/schemas/capabilities.schema.json)
and [doctor](references/schemas/doctor.schema.json) schemas. These capabilities
are available from v0.5.7; inspect capability IDs when selecting a runtime.

From v0.5.8, [constraint coverage](references/constraint-coverage.md) tracks
declared clauses and their evidence, [typed operators](references/operators.md)
compose bounded rule expressions, and [agent contracts](references/agent-contracts.md)
project adopted instructions. The optional [Rust host](references/agent-host.md)
injects current contracts and guards immutable delivery with full checks.

From v0.5.9, known document and media suffixes are excluded before snapshot
content acquisition, including for existing policies. The
`snapshot.unstructured-documents.v1` capability identifies this behavior.
Use `unstructured_documents.retain` for command dependencies or `enabled: false`
to disable the defaults; declared verification inputs are retained automatically.
Excluded resources are not checked or available to commands. See the
[resource exclusions](references/operations.md#default-document-and-media-acquisition-exclusions)
workflow for the suffix list, evidence and unchanged acquisition limits.
