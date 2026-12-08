# Contributing

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

- Keep `engine::decide` **pure** (no I/O). Every new rule needs a row in [docs/DECISION-ENGINE.md](docs/DECISION-ENGINE.md), a unit test, and, if it touches intervals, must keep `tests/invariants.rs` green.
- Public items need doc comments (`#![warn(missing_docs)]`).
- Never delete facts: change `status` and close intervals instead.
