# Ordivon

A small Rust substrate for evidence contracts and portable plugin adapters. Cargo owns the implementation and lock; the repository does not require a Python interpreter. Prefer native Git, native package managers and official provider interfaces over duplicate orchestration.

`mise run --skip-tools --raw verify` runs the core contracts and evaluations through cargo-nextest. `mise run --skip-tools --raw verify:mcp` exercises the optional official Rust MCP SDK over real stdio and synthetic loopback HTTP. Both use the Cargo lock, fail on empty selected suites, and include ignored tests. CI independently qualifies core, Linux/Windows MCP protocol jobs, and the Linux Kani proof before the required final `verify` check.

The evaluation fixtures are controlled historical-pattern reproductions, not private user or agent history. They retain original fixture bytes and provenance. `cargo run --locked --bin evaluate -- --help` discovers the independent verifier entry. The release JSON Schema validates evidence shape and gate consistency, not physical provenance or actual consumer truth.

`cargo run --locked --bin pi_catalog_readback -- --help` exposes the read-only Pi catalog handoff. Pass actual scoped policy/settings, native no-session RPC replies, Orca catalog and the independent default/router binding. `--pi-rpc -` reads stdin; no provider credentials, model invocation, or release authentication. The Research verifier consumes its JSON request on stdin in the selected Git checkout; see `research_git_triad`. Finance is an offline library; Network provides read-only native CLI and optional MCP stdio.

No production connector, persistent service, or deployment is installed by this repository. Use mature vendor plugins and standard MCP to adapt additional capabilities without duplicating their runtimes.

Run `mise run --skip-tools --raw verify:formal` on Linux with the native Kani verifier. The three named proofs directly import the production network state kernel instead of modeling a second implementation; covers establish reachability of the specified classifications and boundaries. Exhaustive Rust tests qualify the finite handoff, release contract quotient, and network label-state combinations. The proof does not model HTTP, actual network health, Git provenance, provider authorization, or other modules.

For native Pi interoperability, run `mise run --skip-tools --raw verify:pi <absolute-pi-executable>` against an already installed official Pi CLI. It creates disposable configuration, requires exactly one discovered Rust tool, rejects an unavailable executable, and must make no domain HTTP read. No account or model is used. CI installs the latest public vendor package in its temporary runner directory for this qualification on both platforms; this is discovery, not a production registration or proof of model use.
