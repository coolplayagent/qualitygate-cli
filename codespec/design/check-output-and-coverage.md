# Check output and coverage targets

## SARIF projection (#81)

Render one SARIF 2.1.0 run from the existing check report. The driver describes
the evaluated check IDs. Each active diagnostic retains its check ID, effective
severity, message, source range when available, and stable fingerprint. Encode
repository paths as relative URI references. Incomplete checks produce invocation
notifications. An early failure produces an unsuccessful invocation with the
error message. Use the gate decision for the process exit status. Explicit
output directories retain the projection beside the unfiltered JSON report.

## Coverage thresholds (#84)

Select lines and branches using the existing report mode. Compare integer counts
against the decimal floor and target before rounding for display. Both required
measurements must clear the floor, then the target. Preserve the historical
single-threshold behavior when the target is absent. With a target, a floor
violation is an error. A target shortfall defaults to warning and accepts an
explicit check severity. Carry the finding severity through the gate and output
projections so a warning in a multi-report command cannot hide a blocking error.
A completed producer with only target advisories retains its findings and can
supply evidence to dependents and mapped constraints. A mixed set containing
a floor violation or ordinary failing diagnostic still blocks its dependents.

## Verification

The SARIF unit tests cover all three levels, ranges and fingerprints. The CLI
fixture checks passing, failing and incomplete runs, persistence and incompatible
options. The coverage integration fixture exercises both selection modes, the
three threshold states, explicit escalation and invalid policies.
