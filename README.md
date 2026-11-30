# Qualitygate CLI

[简体中文](README.zh-CN.md) · [Documentation](docs/en/README.md)

Qualitygate CLI is a repository quality and task acceptance gate for developers,
CI, and coding Agents. It checks a selected Git snapshot against repository
policy, runs existing project tools, and returns evidence for the delivery decision.

## Why Qualitygate

A green CI run tells a reviewer which jobs passed. To accept an Agent's change,
the reviewer also needs to know which requirements those jobs covered and which
revision they checked. Qualitygate brings the repository's rules, existing tools
and task requirements into one report.

- **Trace a pass to its inputs.** Each result identifies the Git snapshot, policy
  and task. After a repair, a new full check supplies evidence for the revised code.
- **Know what needs attention.** A blocking finding names the requirement the change
  violates. A timeout or missing report shows which check still needs evidence.

## How Qualitygate guides and verifies Agent changes

1. **Inject rule specs before coding.** Each packaged built-in pairs an executable check
   with a developer Spec. Feed the `agent-contract` prompt to the coding LLM so it
   sees the selected rules and their effective parameters while writing code.
2. **Verify generated code with deterministic checks.** Run `check --profile full` on
   the final Git snapshot. The same rule IDs connect the guidance to findings. The
   report binds the verdict to the snapshot, policy and task, and distinguishes a
   blocking violation from an incomplete check.
3. **Build repository-specific rules and tools.** An Agent can turn a recurring review
   finding into a source-bound rule in `qualitygate/rules/`. When it needs a new
   measurement, it can build and test a checker in the repository. Once adopted in
   policy, the whole team can reuse it on future changes. This is *agents as tool builders*.

[Follow a Shell rule from Spec to verification](docs/en/02-reference/02-rules.md#from-a-rule-spec-to-a-verified-change).

## Get started

Download the CLI or matching Agent Skill from the
[project site](https://coolplayagent.github.io/qualitygate-cli/). With Git and
`qualitygate` available on your PATH, initialize the repository:

```bash
qualitygate --root /path/to/repository init --format json
```

Review the candidate `qualitygate.yaml`, then check your changes:

```bash
qualitygate --root /path/to/repository check --worktree --profile quick --format json
qualitygate --root /path/to/repository check --worktree --profile full --format json
```

Use `quick` while editing and an unfiltered `full` check before delivery.
Exit `0` means complete pass, `1` a blocking violation, and `2` incomplete validation.
Continue with [installation and your first check](docs/en/01-user-guide/01-installation-and-first-check.md).
