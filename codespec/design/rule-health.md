# Rule health over retained reports (#85)

`rules health --reports DIR` reads a repository-relative collection of check
reports. The collection accepts direct `*.json` files and the CLI's
`run-*/report.json` layout. Read from a finished collection in a stable repository directory. The loader rejects symlink components, checks the opened regular file and its size and modification time, and checks its inode on Unix. Enumeration,
bounded regular-file reads and aggregation share one 30-second deadline. At
most 256 report files of up to 16 MiB each can participate. The command checks
the file limit before de-duplication. Identical bytes for one run ID count once.
A conflict, malformed input, filtered report or missing evidence directory yields
the usual incomplete error (exit 2), with no rows published.

The grouping key is the check ID, using the actual check results recorded by
the selected runs. Each row counts distinct runs, pass, fail, incomplete,
retained active diagnostics, suppressed diagnostics, matched entities and
unmatched suppressions. A positive skip contributes to runs only. The
suppression total is null when any contributing check lacks ledger evidence.
First and last observation are the minimum and maximum recorded execution times
in Unix milliseconds, null when none were recorded. Never infer an observation
time from file names or filesystem metadata.

Return rows in check ID order in JSON, table and Markdown; publish their
machine contract as `schema rule-health`. This is descriptive evidence for
maintainers considering rule changes. Individual ranking is outside its scope.
The three-run fixture and bounded input tests cover the required evidence.
