# Rule suppressions and scoped exceptions (#82, #83)

The selected policy carries two bounded lists. A suppression binds one configured
rule and its diagnostic fingerprint to an explicit category and reason. Loading
normalizes hexadecimal SHA-256 fingerprints to the emitted lowercase spelling
before validation checks for duplicate bindings.
An exception binds a configured rule to path globs and/or languages, an owner,
a reason and an inclusive UTC calendar date. The config loader checks identities,
scope and dates before the plan copies entries from the selected policy.

Before rule execution, compare each exception individually with the changed file
paths in the rule's applicability range, including both sides of a rename.
A full nonempty match skips the rule and records who owns the exception and when
it expires. An expired full match blocks the gate. Partial matches retain their
IDs in the result and the rule evaluates normally. A list command displays
the authenticated active policy's entries, or the local candidate when it is the
selected authority, together with their date-derived status.

After delivery filtering, match active rule findings by rule ID and fingerprint.
Move matched findings to a separate array and derive the completed verdict from
the remaining diagnostics. Keep execution gaps, expired entries and stale policy
evidence visible. Preserve a shared diagnostic budget for active and suppressed
findings. Reports carry the suppressed total. Decision protocol 1.1 adds the
same count to check and feedback envelopes. Older reports and 1.0 envelopes
can still be read. Integration tests exercise the public policy and check commands.
