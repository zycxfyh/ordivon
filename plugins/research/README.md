# Research committed evidence

An independent Cargo package, not a dependency of the Ordivon core. Run `cargo test --locked -p ordivon-research` from the workspace. The existing `research_git_triad` binary consumes an exact local Git manifest on stdin; select the actual worktree using its working directory. It does not mutate the repository or authenticate publication authority. Use `cargo run --locked --manifest-path <ordivon>/Cargo.toml -p ordivon-research --bin research_git_triad` in that worktree.
