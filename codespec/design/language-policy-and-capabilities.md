# Language policy and adapter discovery

## Added paths (#86)

A non-empty top-level `languages` list enables the required synthetic check
`language-allow-list` in both profiles. Policy loading validates unique
names against the syntax adapter registry. The check ID is reserved while
the policy enables the check. Initialization writes only registered language
names from discovery and keeps evidence of unsupported languages in its
discovery report.

Evaluation uses the immutable snapshot's added paths in feedback scope.
The registry classifies paths by their final extension. Each prohibited
path yields one file-level `language-not-allowed` finding with path and
detected language. The check records its ID, the effective allowlist in
policy order, and the count of unclassified paths. An empty list leaves
planning and execution disabled. The existing snapshot and diagnostic
budgets apply.

## Adapter matrix (#87)

The standalone `capabilities` renderer serializes the registry into the
`languages` array in declaration order. Each row supplies `name`,
`extensions`, `syntax_capabilities` and `marker_options`. Table output uses
these same four columns and row order. The rule validator reads the same
registry when checking explicit language and syntax capability declarations.

## Verification

`tests/language_policy.rs` exercises delivered CLI behavior, including
invalid policy, staged and path-filtered checks, and schema-valid matrix
output. The CLI unit test compares rendered rows with registry entries.
