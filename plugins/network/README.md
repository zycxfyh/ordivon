# Network readout

`cargo run --locked --bin network_readout -- windows --port 9090` (or `wsl`) reads one configured loopback Prometheus. Fixed PromQL selects Windows lane probes or WSL blackbox target probes, excluding the exporter self-scrape. No redirects, proxy, arbitrary queries, provider changes, or deployment. Only aggregate counts leave the process. Missing, stale and failed-scrape evidence means unknown; an explicit fresh failed probe means degraded. Exit 0/1/2 distinguish healthy/degraded/unknown. This is not proof of discovery completeness, route readiness, failover eligibility, or historical continuity.

`cargo run --locked --features mcp --bin network_mcp -- --port 9090` serves only `network_readout(scope)` using the [official Rust MCP SDK](https://github.com/modelcontextprotocol/rust-sdk). Port is trusted startup configuration, not a tool argument. The tool cannot select a host, port, path, query, shell or write operation. Stdio authority is the launching local OS user; no HTTP service, remote authorization, or live deployment is included.

Build and install the reviewed binary before using the inert `mcp.example.json` with its native executable name (or explicit executable path). Use one project-scoped registration via [Orca](https://orca.dev/docs/agents/mcp-servers) or [Pi](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/mcp.md). Do not install duplicates or bypass project trust. Existing restricted/no-MCP sessions remain unchanged.

`mise run --skip-tools --raw verify:mcp` qualifies real subprocess stdio and synthetic local HTTP. Cargo owns the cross-platform lock and Dependabot consumes the same declaration. CI verifies Linux and Windows independently.
