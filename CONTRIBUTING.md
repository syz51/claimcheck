# Contributing to claimcheck

Thanks for helping. The project is pre-1.0, so open an issue before starting anything larger
than a focused fix so we can agree on the approach first.

## Set up

You need Rust 1.88 or later (`rustup` installs the stable toolchain).

```sh
git clone https://github.com/syz51/claimcheck
cd claimcheck
cargo test --locked
```

Try the bundled post-mortem fixture:

```sh
cargo run -- check --config examples/agent-postmortem/research.toml
```

## Before you push

Run the checks in [README.md](README.md#development):

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

CI runs these checks on stable Rust and runs `cargo test --locked` on the MSRV (`1.88.0`) on
every pull request.

## Conventions

- Keep `claimcheck` deterministic, offline, and free of LLM calls.
- Prefer false-positive-safe ("undecided, never falsely supported") semantics on every rule.
- Add unit or integration tests in `tests/rules.rs` for every behavior change or bug fix.
- Changes to `rf.reference/1`, `rf.finding/1`, or `rf.measure/1` schemas must stay backward
  compatible within `/1` (see [research-factory interfaces](https://github.com/syz51/research-factory/blob/main/docs/interfaces.md)).
