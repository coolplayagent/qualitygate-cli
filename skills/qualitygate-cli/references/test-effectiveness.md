# Test effectiveness

To check that the declared case ran, use [JUnit evidence](junit-evidence.md).
Use this paired workflow when the question is whether a changed test can
expose an assertion failure on the selected base. Keep the two checks
separate. `expected_cases` and `maximum_flaky_tests` belong only on ordinary
full JUnit reports.

Use an explicitly configured command or task verification with
`test_effectiveness`. The CLI runs current tests first, then the same command
on old code plus the selected current independent test/support files. Each
added or content-modified test file must contain a matching case that passes
currently and fails an assertion on the old code.

When the task names a regression, require the specific case as well. Confirm
`reports.junit.required-counterexamples.v1` on the selected runtime. Read the
captured file path and decoded `classname` and `name` from a real report.
For example, an invoice assertion in `tests/orders.case` can distinguish the
two versions while a weak duplicate-order check still passes on both.

```yaml
id: behavior
argv: [project-test-runner, --junit, target/tests.xml]
findings_exit_codes: [1]
tools:
  - id: producer
    argv: [project-test-runner, --version]
reports:
  - path: target/tests.xml
    format: junit
test_effectiveness:
  source_paths: ['src/**']
  test_paths: ['tests/**']
  support_paths: ['test-data/**']
  assertion_failure_types: [AssertionError]
  required_counterexamples:
    - {file: tests/orders.case, classname: Orders, name: duplicate}
```

Adopt the actual command, selectors and exact failure types through the caller's
policy workflow. Report-producing wrappers need tool version and input identity
evidence. No guessed runner, title exemption, installed-dependency copying or
inline Rust test extraction is provided. Path groups accept at most 256 globs;
source/test groups and the bounded assertion-type list must be nonempty.

Omit `required_counterexamples` for a file-level obligation. A declared list
requires 1–256 distinct triples. Use a normalized repository-relative file
matching `test_paths`. Each field must be nonempty, at most 1024 UTF-8 bytes
and free of surrounding whitespace and control characters. Include parameter
suffixes exactly. Keep the same targets and assertion types for the replay.

The report profile requires an explicit captured file and nonempty name on each
JUnit testcase, unique `(file, classname, name)` identities, consistent counters
and comparable selected case inventories. A `<failure>` requires an allowed
`type`; `<error>`, absent/unknown types, selected skips, missing cases, compiler
errors, absent reports, timeout and input mutation remain incomplete. The
producer owns these classifications. A weaker JUnit export cannot establish the
requested proof. Do not accept a generic runner failure or an omitted failure
type as an assertion. A disabled case counts as skipped. Merged retry records on
either side leave the comparison incomplete. Retain both reports and rerun
without retries in a controlled environment. A stable assertion difference
still needs review against the intended behavior.

The old code is the invocation's resolved base. Production selectors cannot
overlap test/support files. The overlay retains additions, removals and file
modes and rejects replacement of protected policy/build inputs. New dependencies
that prevent baseline execution require a separate verification strategy, not a
successful fallback. Both runs share the configured deadline and preserve fresh
report, input guard and tool comparability evidence.

For file-level checks, unchanged production files make the check inapplicable.
A production change without changed independent tests fails. An empty source
scan and an all-skipped plan are incomplete. Explicit targets need both a
production change and the selected changed test files. If either is missing,
the required check is incomplete before the command runs. Quick/path checks
cannot establish delivery readiness.

Inspect the check's `metadata` and retained report digests.

1. Compare `test_effectiveness.required_counterexamples` with the agreed
   targets. Check `current_test_execution` first. A current failure is a
   violation. A missing target leaves a gap before baseline execution.
2. Check `baseline_test_execution` and `test_effectiveness_files`. Only a
   comparable pair yields `required_counterexamples` results in declaration
   order. Each target must show `counterexample: true`. A false value means
   that case passed on the old code too, a violation even if its file has
   other counterexamples.
3. Use the pinned recheck. Review whether each assertion observes the promised
   effect. Preserve failure types, baseline, tests and other policy requirements.
