# Finance historical close admission

Rust port of the public Apache-2.0 source from `ordivon-org/ordivon` commit `57eed5e098eac8614bedad43a07c91d0c4eac950`, blob `4b16cd5c87bb7c357210ab6d7baed1b18c1e82c7`, `domains/finance/src/ordivon_capital/markets/historical_close_snapshot.py` (offline research admission consumer `research/pit_joint_forecast.py`). No data, strategy, or consumer execution is migrated.

Call `ordivon_finance::admit_adjusted_close_csv` with caller-supplied CSV bytes, the independently expected SHA-256, instrument set and date bounds. This admits structurally usable observations, not official close, publication timing, data rights, trading or financial authority. An explicitly empty rectangular row means missing quotes, never zero prices; missing dates are not attested market closures. No fetch, credentials, trading, storage, or scheduled action. Tests use synthetic records only.

Run `cargo test --locked -p ordivon-finance` from the workspace. The core does not link this crate; no model, scheduled task, or data collection is added.
