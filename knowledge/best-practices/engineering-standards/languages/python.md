# Python practice lane

## Source coverage

Google Python guidance connects style with linting, imports, documentation, and
small exception boundaries. Huawei CodeArts exposes Python critical and general
rule-set categories. Meta's public security-analysis work demonstrates that
taint analysis must preserve its dependency and type information to be useful
in CI.[1] [2] [3]

## Current rule inputs

| Qualitygate rule | Evidence | Decision boundary |
| --- | --- | --- |
| pytest-naming | parsed added pytest tests | violation only when pytest discovery applies |
| test-naming | recognized test entities | generic pattern must not supersede pytest discovery |
| parameterized-tests | similar parsed test shapes | warning because structural similarity is not semantic equivalence |
| comment-language | changed parsed comments | warning with terminology exemptions |
| ten opt-in `py-*` syntax rules | changed tokens and their enclosing syntax | lexical scope and selected file-local bindings |
| eight opt-in `py-*` text rules | selected changed Python lines | bounded pattern matches can include documentation |

## Explicit state ownership

Ruff distinguishes [updates through global declarations](https://docs.astral.sh/ruff/rules/global-statement/)
from [declarations without assignment](https://docs.astral.sh/ruff/rules/global-variable-not-assigned/).
[Issue #117](https://github.com/coolplayagent/qualitygate-cli/issues/117) covers
both. The opt-in `py-no-global-in-function` rule reports each changed statement
in function scope once. Removing an unnecessary declaration is enough for
reads. For writes, return the new value or pass a caller-owned registry.
Aliased mutable objects and indirect writes still require review.

## Security and static analysis

Exception handling, input validation, taint flows, dependency closure, and
framework behavior require semantic evidence. A Pysa-like report must identify
tool version, configuration, selected snapshot, dependency model, and
suppression rationale. A report that omits dependencies or source scope is
incomplete evidence, not a clean security result.

Ruff's [rules reference](https://docs.astral.sh/ruff/rules/) informs the
optional Python review patterns, while a pinned Ruff JSON ratchet supplies
semantic findings on both snapshots. `yaml.load` and `assert` patterns flag
calls for contextual review; the source patterns do not establish whether a
safe Loader is supplied or whether an assertion runs in production. Python
rule inputs and their source links are recorded in the validated
[matrix supplement](../lifecycle-rule-matrix-python.yaml).

## Sources

1. Google, [Google Python Style Guide](https://google.github.io/styleguide/pyguide.html).
2. Huawei Cloud, [CodeArts Check Rule Set](https://support.huaweicloud.com/intl/en-us/usermanual-codecheck/devcloud_hlp_00116.html).
3. Meta, [Pysa GitHub Action](https://github.com/facebook/pysa-action) (archived; historical CI evidence only).

[1]: https://google.github.io/styleguide/pyguide.html
[2]: https://support.huaweicloud.com/intl/en-us/usermanual-codecheck/devcloud_hlp_00116.html
[3]: https://github.com/facebook/pysa-action
