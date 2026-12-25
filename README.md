# Ordivon

[RSI and memetics](AGENTS.md) · [Verification](mise.toml)

Use an isolated copy of `fixture/` for each trial. From a separate trusted checkout, grade the candidate without executing it:

```sh
cargo run --locked --bin evaluate -- 006 <candidate-dir>  # evidence: decisions.json
cargo run --locked --bin evaluate -- 008 <candidate-dir>  # handoff: plan.json
```

Exit 0 accepts, 1 rejects, 2 indicates an unqualified fixture or CLI error. These public cases test behavior, not transfer to unseen tasks.

[Network MCP](plugins/network/README.md), Pi and Codex tests check tool interoperability, not model performance. For `pi_catalog_readback`, capture `get_available_models`, `get_state`, `get_available_thinking_levels`, `get_state` in order from one fresh process without changing the selection.
