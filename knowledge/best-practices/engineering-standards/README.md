# External engineering standards archive

This directory records reviewed public guidance that informs qualitygate rule
definitions. The archive keeps short, dated summaries and stable source links;
it does not copy full pages or PDFs.

The machine-readable index is [registry.yaml](registry.yaml); the rule-to-stage
contracts are in [lifecycle-rule-matrix.yaml](lifecycle-rule-matrix.yaml) and
the validated [Python supplement](lifecycle-rule-matrix-python.yaml). Each
supplement has its own schema version; duplicate IDs across files are rejected.
Each source note records the company, authority level, topics, and the evidence
that qualitygate can reasonably consume. The source IDs and normalized control
IDs in built-in rule files, and their lifecycle input IDs, are checked against
both files when the rule catalog loads. The registry also declares its required
organizations, language lanes, lifecycle stages, and concerns. Catalog loading rejects an archive that
can no longer substantiate that breadth, or a lifecycle matrix that leaves any
declared organization, language lane, stage, or concern without a direct
rule-input path. A universal (`all`) input does not substitute for a declared
language lane.

Registry schema v5 fixes the requested research scope: Alibaba, Google, Huawei
Cloud, NVIDIA, AWS, Microsoft Azure, Cloudflare, and Meta; Java, Python, Rust,
C++/CUDA, TypeScript, and Go; every lifecycle stage; and the coding,
architecture, security, performance, static-gate, and quality-gate concerns.
An edit cannot silently narrow that set while leaving a self-consistent archive.
It also requires each source to declare its own normalized `controls`; a
built-in reference cannot invent a control name for a source. These labels are
archive vocabulary, not vendor-verbatim requirements, and a declaration is
provenance only—not permission to enforce a rule.

The archive covers six concerns:

- coding: naming, formatting, comments, exceptions, and API shape;
- architecture: boundaries, dependency direction, threat modeling, and public surface;
- security: authorization, input/output handling, secure design, and static analysis;
- performance: bounded work, measurement, benchmarking, parallelism, memory and load;
- static gates: deterministic analysis, tool identity, bounded reports, and suppression evidence;
- quality gates: automated review, report normalization, change evidence, and CI feedback.

These references are inputs to policy design. They do not silently impose a
company's complete internal standard on another repository. A rule must state
its applicability, evidence source, severity, and whether a result is a
violation or incomplete evidence.

The [production incident studies](guides/production-incident-patterns.md) trace operator reports and historical defects to scoped acceptance criteria.

Source notes:

- [Alibaba](sources/alibaba.md)
- [Google](sources/google.md)
- [Huawei](sources/huawei.md)
- [Internal C/C++ standards](sources/internal-c-cpp.md)
- [Internal Python, Go, Shell and TypeScript standards](sources/internal-language-standards.md)
- [Internal Java and Rust standards](sources/internal-java-rust.md)
- [Internal developer-testing standards](sources/internal-developer-testing.md)
- [NVIDIA](sources/nvidia.md)
- [AWS](sources/aws.md)
- [Azure](sources/azure.md)
- [Cloudflare](sources/cloudflare.md)
- [Meta](sources/meta.md)
- [Go Project supplemental language guidance](sources/go.md)
- [Rust Project supplemental language guidance](sources/rust.md)
- [cross-industry security and supply-chain foundations](sources/foundations.md)

The archive is organized for review from three directions:

- [lifecycle rulebook](guides/lifecycle-rulebook.md) and
  [critical adoption](guides/critical-adoption.md), plus the
  [research method](guides/research-method.md) and
  [clean code and executable contracts](guides/clean-contracts.md), plus
  [design principles in Skill guidance](guides/skill-contracts.md) and
  [Skill and rule evidence boundaries](guides/skill-rule-boundaries.md), plus
  [architecture quality, clean code and programming-standard methods](guides/internal-architecture-quality-and-clean-code.md);
- [language lanes](languages/java.md) for Java,
  [Python](languages/python.md), [Rust](languages/rust.md),
  [C++ and CUDA](languages/cpp-cuda.md), and
  [TypeScript and Go](languages/typescript-go.md);
- [architecture](concerns/architecture.md),
  [secure coding](concerns/secure-coding.md),
  [performance](concerns/performance.md), and
  [static gates](concerns/static-gates.md), and
  [supply chain and release evidence](concerns/supply-chain.md).

The research snapshot was reviewed on 2026-11-30. Recheck live pages before
changing a rule, especially where a vendor guide is updated continuously.

The [Java lifecycle supplement](lifecycle-rule-matrix-java.yaml) binds the optional Java source review signals to recorded standards and their narrow adoption limits.
