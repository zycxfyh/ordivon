# Ordivon Native (candidate)

This seed consists only of portable evaluation and release contracts. `mise run --skip-tools --raw verify` uses the native pytest and check-jsonschema commands; alternatively run `pytest tests -v` with pytest 9.2.0 and check-jsonschema 0.40.0 available. The strict pytest entry fails on empty collection rather than accepting a zero-test run. The core test suite also requires at least one ordinary passing call and rejects reported skips and expected failures/passes through native pytest hooks; existing nonzero exits are preserved.

The historical evidence-interpretation fixture is an unmodified controlled reproduction, not live user or agent history. Its original manifest identity is preserved. No production connector, model, deployment, domain package, or persistent service is included.

The release schema checks evidence shape and gate consistency, not cross-field identity or physical consumer truth; independent native readback remains authoritative.
