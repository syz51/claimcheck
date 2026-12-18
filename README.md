# claimcheck

`claimcheck` checks that a Markdown research document is supported by the sources it cites. It resolves citations against a reference registry, verifies quoted passages and numbers in the cited source texts, flags claims that cite sources inspected too shallowly, and reports claims with no source at all.

It is built to avoid false positives on the "supported" side. A check that cannot be decided is reported as undecided and never counted as supported. A quotation that cites a source with no text on file gets `source-text-missing`, not a pass.

```text
notes.md:3: warn[quote-not-found] quoted text is not verbatim in the source text of reference 1; closest match similarity 0.95
    --> texts/1.txt (best match line 1, similarity 0.95)
    quote: "the retriever gathers supplementary evidence before answering"
    match: "Abstract. The retriever gathers complementary evi- dence before answering. Accuracy reaches 71.2 % on the held-out split of 1,234 questions."
notes.md:4: warn[number-not-in-source] 72.1% does not occur in the source text of reference 1; nearby numbers: 71.2, 1234
    --> texts/1.txt (line 2: 71.2)
    --> texts/1.txt (line 3: 1234)
notes.md:5: error[depth-insufficient] sentence makes a result claim but reference 2 was inspected only to depth abstract (claim kind 'result' requires depth >= method)
notes.md:6: warn[uncited-claim] sentence makes a comparative claim ("outperforms") without a citation or evidence label
notes.md:7: error[citation-unresolved] citation key 9 is not in the registry
```

## Install

Download a prebuilt binary (Linux `x86_64`/`aarch64`, macOS Apple Silicon/Intel) and verify `SHA256SUMS` from [GitHub Releases](https://github.com/syz51/claimcheck/releases), install a prebuilt release directly via [`cargo-binstall`](https://github.com/cargo-bins/cargo-binstall):

```sh
cargo binstall --strategies crate-meta-data --git https://github.com/syz51/claimcheck claimcheck
```

Or compile from source with Rust 1.88 or later:

```sh
cargo install --git https://github.com/syz51/claimcheck --locked
```

From a local clone:

```sh
cargo install --path . --locked
```

> **Warning:** The `claimcheck` crate on `crates.io` is an unrelated project. Do not run `cargo install claimcheck` or `cargo binstall claimcheck` without `--git https://github.com/syz51/claimcheck`. (The package name stays `claimcheck` for downstream GitHub Rust library consumers; `[package.metadata.binstall]` provides zero-compile GitHub Release installs.)

## Quickstart

### 1. Try on your own notes in two minutes (`claimcheck init`)

Point `claimcheck init` at a BibTeX file and/or a folder of plain-text source snapshots (`.txt`, `.md`, `.tex`) matched by citation-key filename stem:

```sh
claimcheck init --bib refs.bib --sources texts/
claimcheck check --summary
```

`init` generates `research.toml` (auto-excluding `texts/` from document checks) and an `rf.reference/1` `references.jsonl` with SHA-256 text hashes and BibTeX metadata/abstracts. Re-run with `--update-registry` whenever you add papers or update source texts.

### 2. Run the bundled post-mortem fixture

Run `claimcheck` on [`examples/agent-postmortem/`](examples/agent-postmortem/) (reproducing five real LLM citation, quote, number, depth, and reference-list failure modes against verbatim arXiv excerpts):

```sh
cargo run -- check --config examples/agent-postmortem/research.toml
```

This exits with status `1` (`5` errors, `0` warnings) showing side-by-side quote drift (with ANSI diff highlighting on TTYs), missing numbers with nearby source values, abstract-only depth violations, reference-list mismatches pointing directly to `references.jsonl:1`, and unresolved citations. By default, `number-not-in-source` and high-similarity quote near-misses (`similarity >= 0.8`) emit `warn`; the post-mortem fixture sets all five rules to `error` via `[claimcheck.severity]` so CI fails red.

## Running in CI

```yaml
- name: Check citations and quotes
  run: |
    version="0.17.0"
    archive="claimcheck-${version}-x86_64-unknown-linux-gnu.tar.gz"
    mkdir -p "$RUNNER_TEMP/claimcheck"
    curl -fsSL -o "$RUNNER_TEMP/claimcheck/${archive}" "https://github.com/syz51/claimcheck/releases/download/v${version}/${archive}"
    curl -fsSL -o "$RUNNER_TEMP/claimcheck/SHA256SUMS" "https://github.com/syz51/claimcheck/releases/download/v${version}/SHA256SUMS"
    (cd "$RUNNER_TEMP/claimcheck" && sha256sum --check --ignore-missing SHA256SUMS && tar -xzf "${archive}")
    "$RUNNER_TEMP/claimcheck/claimcheck-${version}-x86_64-unknown-linux-gnu/claimcheck" check --config research.toml --summary
```

## Usage and exit codes

```sh
claimcheck check [PATHS]... [--config research.toml] [--registry references.jsonl]
                 [--format text|jsonl] [--color auto|always|never]
                 [--summary] [--min-severity info|warn|error] [--measure]
claimcheck init  [--bib refs.bib] [--sources texts/] [--path PATH]...
                 [--depth metadata|abstract|method|full|artifact|reproduced]
                 [--config research.toml] [--registry references.jsonl]
                 [--force | --update-registry]
claimcheck rules
```

| Command | Summary |
| --- | --- |
| `claimcheck check [PATHS]...` | Check Markdown files or directories (or `[claimcheck] paths`) against the reference registry and extracted source texts. |
| `claimcheck init` | Scaffold `research.toml` and `references.jsonl` (with SHA-256 text hashes) from a `.bib` file and/or a local source text folder. |
| `claimcheck rules` | List every rule with its default severity and description. |

| Exit code | Meaning |
| --- | --- |
| `0` | No errors (warnings and info allowed). |
| `1` | At least one finding has severity `error`. |
| `2` | Usage, configuration, registry, or file read failure. |

Documents are checked in parallel, and source texts are read, hashed, and indexed lazily on first use. Full CLI flags, path traversal rules, and `research.toml` defaults live in [docs/configuration.md](docs/configuration.md).

## Limits

- **Strings, not meaning.** A quotation that occurs verbatim is supported only in the sense that the words are in the source. `claimcheck` does not judge whether the source supports the claim made with them. Numbers are matched by value, so a number that occurs anywhere in the source counts as found, even when it measures something else. A rounding, scaled, or percentage match is weaker still: any nearby source number that rounds to the document number counts, so it can be a coincidence. Such matches are info findings so that they can be reviewed.
- **Keyword heuristics.** Claim kinds and uncited claims come from keyword and number heuristics. Plans, design parameters, imperatives ("Keep 500 items in reserve"), and negated statements can still be reported as uncited claims. Lower `uncited-claim` to `info` or turn it off where that is noise.
- **Registry depth.** `depth-insufficient` is only as good as the registry's `depth`.
- **Source texts.** Text extracted from PDFs may lose tables, formulas, and reading order. A quotation from a table or a figure may then be reported as not found.
- **Approximate search.** It aligns only the six best candidate regions of a long source, so the reported closest match may not be the global best. Exact matches are always found.

## Documentation

- [docs/configuration.md](docs/configuration.md) — CLI flags, path discovery, registry lookup, `research.toml` reference, keyword matching, and severity overrides.
- [docs/rules.md](docs/rules.md) — all 13 rules, default severities, matching semantics, kept quotations, Chinese script checks, numbers, depth tiers, paper notes, evidence labels, and reference lists.
- [docs/schemas.md](docs/schemas.md) — `rf.reference/1`, `rf.finding/1`, and `rf.measure/1` schemas and denominator hashing semantics.
- [CHANGELOG.md](CHANGELOG.md) — version history and notable changes.

## Development

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

Tests use synthetic fixtures plus the bundled [`examples/agent-postmortem/`](examples/agent-postmortem/) regression fixture. See [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md) for contribution and vulnerability-reporting guidelines.

## Licence

Licensed under either the [Apache License, Version 2.0](LICENSE-APACHE) or the [MIT licence](LICENSE-MIT), at your option.
