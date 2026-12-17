# Agent Post-Mortem Repro

Minimal runnable example reproducing five deterministic failure modes caught in AI-assisted research notes against verbatim excerpts from two public arXiv preprints (`arXiv:2508.10857v1` and `arXiv:1305.4618v1`):

1. **`quote-not-found`** — a 0.92-similarity near-quote that silently flips `"but does not assume that the zeros are simple"` into `"and assumes that the zeros are simple"`.
2. **`number-not-in-source`** — a dropped digit (`1.2735` vs. `1.29735` in Remark 4), reporting the actual nearby numbers and line locations.
3. **`depth-insufficient`** — a method claim citing a reference whose registry entry records `depth: "abstract"` (`method` requires `method` or deeper).
4. **`citation-unresolved`** — a phantom citation `[9]` absent from `references.jsonl`.
5. **`reference-list-mismatch`** — a Markdown reference-list year (`2024`) disagreeing with the verified registry year (`2025`).

## Run

From the repository root:

```sh
cargo run --quiet -- check --config examples/agent-postmortem/research.toml
```

Exits with status `1` (5 errors, 0 warnings under strict severity config).
