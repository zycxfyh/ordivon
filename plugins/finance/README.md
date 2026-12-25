# Finance historical close admission

Reused unchanged under the repository Apache-2.0 license from public `ordivon-org/ordivon` commit `57eed5e098eac8614bedad43a07c91d0c4eac950`, blob `4b16cd5c87bb7c357210ab6d7baed1b18c1e82c7`, `domains/finance/src/ordivon_capital/markets/historical_close_snapshot.py` (offline research admission consumer `research/pit_joint_forecast.py`). No data, strategy, or consumer execution is migrated.

Call `admit_adjusted_close_csv` with caller-supplied CSV bytes, the independently expected SHA-256, instrument set and date bounds. The result admits structurally usable adjusted-close observations, **not** independently verified official settlement/close, PIT publication timing, data rights or financial authority. An explicitly empty rectangular row means missing quotes, never zero prices; missing dates are not attested market closures. No fetch, credentials, trading, storage, or scheduled action. Tests use synthetic records only.
