# Contributing to Glide

Contributions are welcome. Before opening a pull request:

1. Run `cargo clippy --workspace --all-targets -- -D warnings` (must pass with zero warnings).
2. Run `cargo test --workspace` (all unit and integration tests must pass).
3. Keep `unsafe` blocks strictly isolated to FFI boundaries with explicit `// SAFETY:` comments.
4. Keep the default execution path dry-run safe.
