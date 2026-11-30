# Internal Java and Rust standards

Source IDs: `internal-java-coding`, `internal-rust-coding`.

| Source ID | Document | Reviewed | Notes |
| --- | --- | --- | --- |
| `internal-java-coding` | Internal Java Language Coding Specification V5.4 | 2026-03 | Consolidates style, secure coding and Clean Code expectations for Java. |
| `internal-rust-coding` | Internal Rust Language Coding Specification V1.2 | 2025-12 | Consolidates style, error handling, concurrency, resource and security guidance for Rust. |

These are internal company standards. The registry uses `example.invalid`
placeholder URLs so the archive does not disclose internal locations. The
archive records only reviewed summaries and the clauses used by bounded rules;
it does not copy the full specifications.

Rule adoption is deliberately narrow. The packaged Java and Rust review rules
use bounded same-line `source-pattern` matching on changed source lines.
Comments and strings can match; aliases, multiline forms, receiver types,
ownership, lifetime and data flow are not resolved. The public CodeArts Check
rule-set source remains archived separately as a public vendor reference.
Findings are optional review signals, not proof of conformance.