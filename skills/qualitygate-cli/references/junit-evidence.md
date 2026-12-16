# Bind a task to the tests that must run

Choose a test from the agreed behavior and the project's actual producer.
For a duplicate order, the expected effect might be one durable order after
two requests with the same key. Inspect what the assertion observes. A passing
HTTP response alone leaves that side effect untested.

## Before editing

1. Inspect the selected task, policy, runner version, report path and a real
   XML sample. Copy the decoded `classname` and `name` exactly, including any
   parameter suffix. Do not guess them from source names or from a UI.
2. Check `capabilities --format json` for `reports.junit.expected-cases.v1`
   and `reports.junit.execution-outcomes.v1`. The latter covers explicit
   non-execution, retry evidence and `maximum_flaky_tests`. If unavailable,
   preserve the requested constraint and report the compatibility gap.
3. Use the existing contract. Only draft or change one within the user's
   authorized scope. Protect an independently selected task and policy across
   attempts, including when the candidate changes its tests.

This example is a task file for a project that already uses pytest and emits
the identifiers shown. Adapt the runner, version probe, report and exit codes
together. Confirm that exit 1 actually represents test failures and that
the command produces a fresh, complete report on a failing assertion.

For `python -m pytest` or `python -E -P -m pytest`, verify
`reports.pytest.module.v1`. As with `pytest`, configure the report even if
the command already writes XML. All tests can be skipped with a zero process
exit. Check the executed count for wrappers too, as the CLI cannot infer
what a shell script or another module ran.

```yaml
schema_version: 1
task_id: orders
acceptance:
  - id: duplicate-request
    description: Repeating a request with the same key stores exactly one order.
    verification:
      check_id: orders-test
      argv: [pytest, -q, --junit-xml=target/tests.xml, tests/test_orders.py]
      findings_exit_codes: [1]
      tools:
        - id: pytest
          argv: [pytest, --version]
      reports:
        - path: target/tests.xml
          format: junit
          mode: full
          minimum_tests: 1
          expected_cases:
            - {classname: tests.test_orders, name: test_duplicate_request}
          maximum_flaky_tests: 0
```

The same report fields work inside `checks[].reports[]`. Keep the output
outside checked inputs. `from_stdout: true` requires pure XML and a distinct
path label. Each full JUnit report owns its thresholds and selectors. An
explicit list needs 1–256 distinct pairs with nonempty fields of at most
1024 UTF-8 bytes each, no surrounding whitespace and no control characters.

## Interpret the same final check

Carry the task through [preflight and full verification](verification.md).
Find the mapped check using `plan.acceptance`, then inspect its
`metadata["target/tests.xml:expected_cases"]` in declaration order and
`metadata["target/tests.xml:tests"]`. Inspect the retained raw artifact before
diagnosing a retry. A missing report, conflicting counter or unknown status
leaves the evidence incomplete even if the producer exited successfully.
An ordinary JUnit `error` also contributes a failed outcome. Distinguish
setup, teardown and execution errors from a failed business assertion in
the raw XML before attributing the defect.

| Observed case | Response for the required error-level check above |
| --- | --- |
| `passed` | Continue with the other required checks. Verify the assertion observes the promised effect. |
| `failed` | Investigate the failure. A complete gate with blocking findings exits 1. |
| `flaky` | Inspect all attempts. A merged eventual pass counts once and breaches the example's zero allowance. An omitted limit records retries without adding a threshold. |
| `missing`, `ambiguous`, `skipped` or `disabled` | Restore the missing execution evidence. Required gaps exit 2, even alongside a confirmed violation. |

Two records with the same required identity stay ambiguous. Never choose the
last success or merge records yourself. `minimum_tests` cannot establish which
case ran. `metadata.tests` sums reported counts across successful parses and
does not deduplicate different reports.
Table and Markdown counts are observations. A blocked row can still show
earlier counts. Check the status and per-report fields in JSON first.
Do not add disabled cases to skipped cases or flaky cases to executed cases
again. Each is already included in its parent count.

If a merged report counts attempts in its suite header, check for
`reports.junit.retry-counters.v1`. Require the full `tests`, `failures` and
`errors` triple to agree with the case records and their extra attempts.
Read `metadata["target/tests.xml:junit_retries"]` for `extra_failures`,
`extra_errors` and `attempt_counter_sets` (suite headers counting attempts).
With one control, one skip and a target that passed on its third attempt,
`tests="5"` can mean two executed cases. Use `:tests.executed` to evaluate
the minimum. Preserve the original XML when counters disagree.

## Check the selected command

Check `reports.test-command-selection.v1` when reviewing an alias, a package
script or a qualified task. Register fresh test-count reports for `node --test`,
`npm test`, package-manager `run test`, `./gradlew :orders:test`, `go test`
and Maven test goals. An excluded task like `build -x test` provides no
execution evidence. Review scripts and wrapper commands separately.

With Node 24, filtering out every test can still yield a passing file record.
Require the named case in its suite. A `testcase` directly under `testsuites`
is unsupported. Keep the gap visible and select a compatible reporter. Do
not insert a suite or rename records after the run to satisfy the parser.

For `cargo test` or `cargo t` without JUnit or a minimum-count report, check for
`reports.cargo-test.outcomes.v1`. Inspect plain libtest summaries and the
retained stdout. A failed suite can invalidate a zero process exit. A
contradiction or partial summary leaves the evidence incomplete. Record
ignored and filtered counts separately. A positive count cannot prove a
named obligation or the execution of a suite that never emitted a summary.
If diagnostics also report counts, inspect `metadata.cargo_tests` for
libtest and `metadata.tests` for the structured counts. Do not sum them.

## Check the strength of the evidence

For an authorized change to a guard, replay a matching case, a same-count
substitution and a harmless reorder in isolation. Expect the substitution to
block while the reorder preserves the outcome. To establish that an assertion
detects an old defect, use a separate [paired check](test-effectiveness.md)
when its file, identity and runner requirements hold. For a specific regression
check `reports.junit.required-counterexamples.v1` and bind the exact target in
`test_effectiveness.required_counterexamples`. Another assertion in the same
file could otherwise supply the file's counterexample. Keep setup errors,
timeouts, missing identities and retries out of that assertion comparison.
Record the remaining untested behavior and any need for independent review.

For a delivery claim, check the exported artifact digest, byte count and
snapshot against the same full report. If execution is authorized, test the
promised effect on those verified bytes in an isolated environment. For the
orders example, submit keys A, B, A in fresh processes and independently
read the committed rows. Expect one A and one B. A test that only checks
for a nonempty table can pass under the same name with two A rows. Record
such a discrepancy even when the gate passed. Sequential replay leaves
concurrent requests and crash recovery untested. Never run an untrusted ZIP
just to inspect its contents.

## Runner inventories

For source-to-instance checks see [runner inventories](test-inventory.md).
To require the execution of a specific named JUnit case use the task
contract above. An inventory can include skipped instances.
