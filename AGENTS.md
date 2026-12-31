# claimcheck

- **Archetype:** `cli-library-plugin` (Rust CLI & library: `claimcheck`, edition `2024`, MSRV `1.88`)
- **Board:** `research-factory` (track all work on the board, not ad-hoc TODO lists)
- **Day-0 `$0` Oracle:** Format, lint (`-D warnings`), locked unit/integration tests, and Tier-1 public-repository structural hygiene
- **Harness:** `AGENTS.md` + SHA-pinned PR CI (`.github/workflows/ci.yml`, `.github/workflows/release.yml`)

## Verification (`$0` Offline Floor)

Run these deterministic offline checks before committing or requesting review:

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked --quiet
uv run --no-project python -B scripts/check_public_hygiene.py
```

CI runs these checks on stable Rust and runs `cargo test --locked` on MSRV `1.88.0` on every pull request.

## Conventions

- Keep `claimcheck` deterministic, offline, and free of LLM calls (see [CONTRIBUTING.md](CONTRIBUTING.md)).
- Prefer false-positive-safe ("undecided, never falsely supported") semantics on every rule.
- Preserve backward compatibility within `/1` of shared schemas (`rf.reference/1`, `rf.finding/1`, `rf.measure/1`) documented in [docs/schemas.md](docs/schemas.md).
- Add unit or integration tests in `tests/rules.rs` for every behavior change or bug fix.
- Keep GitHub Actions workflows pinned to full 40-character commit SHAs with minimal `permissions`.

## Public-Repository Hygiene

- Keep `scripts/check_public_hygiene.py` free of personal hostnames, domains, usernames, or private repo names (Tier-1 generic structural regexes only).
- Avoid absolute local home directory paths, Tailscale hostnames, CGNAT IPs, PEM private keys, and secret token prefixes in source, tests, and docs; use neutral fixture paths such as `/tmp/...` or `/nonexistent/...`.
- Host-local Tier-2 deny-patterns stay off Git in `~/.local/state/agents/public-hygiene-deny.json`.
