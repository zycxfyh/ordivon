# Agent entry point

Run `mise run --skip-tools --raw verify` (or `pytest tests -v`) for core; pass the path to the reviewed isolated MCP interpreter to `mise run --skip-tools --raw verify:mcp <python-executable>` (or run that interpreter with `-B -m plugins.network.verify_mcp`). Keep model output separate from independent evidence; a passing candidate is not a deployed consumer. Never commit credentials, private receipts or data. Use Orca and existing native package and service managers, not a duplicate runtime.
