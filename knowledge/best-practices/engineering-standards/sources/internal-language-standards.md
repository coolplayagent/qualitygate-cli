# Internal Python, Go, Shell and TypeScript standards

Source IDs:

- `internal-python-coding`
- `internal-go-coding`
- `internal-shell-coding`
- `internal-typescript-coding`

| Source ID | Document | Reviewed | Notes |
| --- | --- | --- | --- |
| `internal-python-coding` | Internal Python Language Coding Specification V3.4 | 2026-03 | Python 3.10 and later; replaces earlier general and secure Python guidance. |
| `internal-go-coding` | Internal Go Language Coding Specification V3.4 | 2026-03 | Consolidates style, error handling, concurrency, resource and security guidance. |
| `internal-shell-coding` | Internal Shell Language Coding Specification V2.2 | 2025-12 | Covers style, secure scripting, signals, permissions and command usage. |
| `internal-typescript-coding` | Internal JavaScript and TypeScript Language Coding Specification V3.2 | 2026-03 | Company-wide guidance; supersedes the earlier device-focused V1.0 for general development. Many clauses require type evidence. |

These are internal company standards. The registry uses `example.invalid`
placeholder URLs so the archive does not disclose internal locations. The
archive records only reviewed summaries and the clauses used by bounded rules;
it does not copy the full specifications.

Rule adoption is deliberately narrow. The twelve adopted clauses use bounded
`language-syntax` parsing and file-local context. Comments and literal text are
excluded, while executable interpolations remain in scope. Cross-file types,
ownership, runtime expansion and data-flow analysis remain capability gaps.
Findings are optional review warnings, not proof of conformance.