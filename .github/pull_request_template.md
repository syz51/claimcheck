## What and why

<!-- The change, the reason for it, and the issue it closes (Closes #...). -->

## Checklist

- [ ] `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, and `cargo test --locked` pass.
- [ ] Unit or integration tests (`tests/rules.rs`) cover the changed behavior.
- [ ] Any `rf.reference/1`, `rf.finding/1`, or `rf.measure/1` schema changes remain backward compatible within `/1`.
- [ ] No private documents, personal paths, or secrets in code, fixtures, tests, or this description.
