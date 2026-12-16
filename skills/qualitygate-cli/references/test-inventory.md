# Runner inventories

Use `reports.test-inventory.v1` when a project requires declaration and
instance evidence together. Keep the approved selection and protect both
the producer and its measured tool version. This Node.js policy expects
five executed instances in a file using static `node:test` bindings.

```yaml
schema_version: 1
requires:
  capabilities: [reports.test-inventory.v1]
checks:
  - id: node-orders
    argv:
      - node
      - --test
      - "--test-reporter=data:text/javascript,export default async function*(events){for await (const event of events)yield JSON.stringify(event)+'%5Cn'}"
      - orders.test.cjs
    tools:
      - id: node
        argv: [node, --version]
    reports:
      - path: orders.events
        from_stdout: true
        format: test_inventory
        minimum_tests: 5
        inventory:
          runner: node_test
          tool_id: node
          tool_version: v22.22.1
          paths: [orders.test.cjs]
          minimum_instances: 5
```

Use a full report, positive thresholds and 1–128 relative source globs under
`inventory.paths`. Each glob must match captured files. The probe's complete
trimmed output must equal `tool_version`. Every selected supported registration
must appear. Copy exact IDs from trusted evidence to `required_instances` to
detect individual missing calls when one site registers several instances.

For `google_test`, run `--gtest_list_tests --gtest_output=json:listed.json` and
set `path: listed.json`. Omit `from_stdout` and `minimum_tests`. Pin the version
of the linked framework, select the C++ sources and use the full IDs, including
parameter suffixes such as `Sizes/Checks.Renders/2`. All methods in a typed
suite must carry the same type parameter.

GoogleTest listing proves discovery only. For `junit_jupiter`, supply legacy
Jupiter XML with engine unique IDs, display names and complete suite counts.
For `node_test`, use one native reporter event per JSON line, including file
and final summaries. A fixed title without escapes must agree with its
registration. Suite failures require a failing child in the same suite.
Both execution runners support `minimum_tests` and retain
skips separately. All three accept `name_pattern` and exact `required_instances`.
A skipped instance can satisfy presence. To require an actual named execution
use the [required JUnit cases](junit-evidence.md). Do not infer missing dynamic cases
from a source count alone.

Inspect `metadata["listed.json:inventory"]` and the corresponding normalized
inventory artifact. An ambiguous source, duplicated instance, mismatched
version, missing registration or missing required ID makes evidence incomplete.
Protect original logs and XML as they may include sensitive properties.
