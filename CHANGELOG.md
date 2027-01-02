# Changelog

Notable changes to `claimcheck`, in reverse chronological order.

## 0.17.3 — 2027-01-02

- Write `references.jsonl` and `research.toml` atomically in `claimcheck init` via unique sibling staging files synced before rename, cleaning up staging files on write, sync, or rename errors (`#44`).
- Add `AGENTS.md` and a Tier-1 public-repository structural hygiene check (`scripts/check_public_hygiene.py`) to CI (`#43`).

## 0.17.2 — 2026-12-31

- Map BibTeX/BibLaTeX entry types in `claimcheck init` onto the valid `rf.reference/1` `type` vocabulary (`paper`, `dataset`, `software`, `web`, `standard`, `other`) (`#36`).
- Extract BibTeX venues (`journal`/`journaltitle`/`booktitle`), `doi`/`arxiv`/`url` identifiers (with arXiv `version`), and classify arXiv `@misc` preprints as `paper` in `claimcheck init` (`#37`), falling back to BibTeX `url` and `10.48550/arXiv.*` `doi` fields for arXiv IDs (`#38`).
- Refuse shared source text paths with conflicting non-null `sha256` hashes across registry entries via an order-independent `source-text-changed` error (`data.conflict = true`), and adopt a later entry's `sha256` when an earlier entry omits it (`#40`).
- Export `claimcheck::script::fold(char) -> char` backed by OpenCC `TSCharacters.txt`, set `publish = false` in `Cargo.toml`, and SHA-pin `.github/workflows/ci.yml` actions with `rustup`, `persist-credentials: false`, and `timeout-minutes: 30` (`#41`).

## 0.17.1 — 2026-12-29

- Ignore plain bracketed four-digit catalogue years and ascending year ranges (e.g. `[1835]`, `[1573-1620]`) absent from the registry via `[claimcheck.citations]` `exclude_years` (default `true`), `year_min` (default `1000`), and `year_max` (default `2100`), while keeping registry keys, out-of-range numbers, reversed ranges, explicit reference links, Pandoc keys, and locator citations checked (`#33`).
- CI: pin the MSRV job to `dtolnay/rust-toolchain@master` with `toolchain: "1.88.0"` and ignore `dtolnay/rust-toolchain` in Dependabot (`#34`), and bump `actions/checkout` from v5 to v7 (`#29`).

## 0.17.0 — 2026-12-18

- Add `claimcheck init` (`--bib`, `--sources`, `--path`, `--depth`, `--config`, `--registry`, `--force`, `--update-registry`) to scaffold `research.toml` and an `rf.reference/1` `references.jsonl` (with SHA-256 text hashes, BibTeX metadata/abstracts, and source-directory auto-exclusion) without hand-authoring JSONL.
- Break `quote-not-found` source excerpts on word boundaries (`…Hypothesis…` instead of mid-word fragments) and add token-level ANSI diff highlighting (`--color auto|always|never`, honoring `NO_COLOR` and TTY detection) between `quote:` and `match:`.
- Report the actual registry display path (`--> references.jsonl:1` instead of `--> registry (line 1)`) in `reference-list-mismatch` and abstract-fallback evidence.
- Replace tautological `(method needs method)` phrasing in `depth-insufficient` with `(claim kind '<kind>' requires depth >= <depth>)`.
- Add `[package.metadata.binstall]` to `Cargo.toml` for zero-compile GitHub Release installs via `cargo binstall --strategies crate-meta-data --git https://github.com/syz51/claimcheck claimcheck`.

## 0.16.3 — 2026-12-18

- Exempt whitespace-separated finance/tax compound noun phrases (`capital`, `tax`, `realized`, or `unrealized` directly before `gains`, or configured singular `gain`) from `depth-insufficient` unless separated by punctuation, a citation, or a link.
- Add the runnable [`examples/agent-postmortem/`](examples/agent-postmortem/) fixture reproducing five deterministic citation, quote, number, depth, and reference-list failure modes.
- Add release workflow for Linux (`x86_64`/`aarch64`) and macOS (Apple Silicon/Intel) archives with `SHA256SUMS` and build provenance attestation, MSRV `1.88.0` CI job, `CONTRIBUTING.md`, `SECURITY.md`, and `CODE_OF_CONDUCT.md`.

## 0.16.2 — 2026-12-16

- Parse LaTeX `{,}` thousands separators in numbers (e.g. `1{,}234`).
- Fall back to verified registry `abstract` (when both `abstract` and `abstract_source` are non-empty and no readable `texts` exist) for cited-number checks; numbers absent from `abstract` still emit `source-text-missing`.

## 0.16.1 — 2026-11-29

- Ignore citations inside LaTeX math spans (`$...$`, `$$...$$`, `\(...\)`, `\[...\]`).
- Mask math theorem, fact, and remark locators from number checks and suppress false sentence splits after digit-gated math locator abbreviations.

## 0.16.0 — 2026-11-20

- Add `quote-script-only` (default `warn`), backed by OpenCC `TSCharacters.txt`, to report quotations that differ from their cited source solely in traditional vs. simplified Chinese script.
- Keep `source-text-missing` ahead of script matching, require a single conversion direction per quotation, and support `[[claimcheck.kept_quote]]` for `quote-script-only`.

## 0.15.0 — 2026-11-20

- Match claim keywords ending in CJK characters without spaces, treat CJK characters as word boundaries for Latin keywords, and treat `；` as a clause boundary for `depth-insufficient`.

## 0.14.0 — 2026-11-20

- Check numbers adjacent to CJK characters (reading `-` after a CJK character as a minus sign while keeping Chinese multipliers such as `万` and `亿` glued) and mask Chinese `第` ordinals and ranges.

## 0.13.1 — 2026-11-14

- Exclude thousands-separated numeric intervals (such as `[118,900, 188,900]`) from `keys` citation patterns.

## 0.13.0 — 2026-11-14

- Add `[[claimcheck.kept_quote]]` to record reviewed non-source quotations beside citations, and `stale-kept-quote` (default `warn`) when a kept quote no longer matches an unverified quotation.

## 0.12.0 — 2026-11-12

- Attach registry text paths (`missing text of reference <key>`) to document-line `source-text-missing` findings' `evidence`.

## 0.11.0 — 2026-11-12

- Treat quotation and number matches occurring only in a `source-text-changed` file as unverified (with `data.changed_text`).

## 0.10.0 — 2026-11-08

- Mask market index names (`Nikkei 225`, `S&P 500`, etc.) and shortened hex addresses (`0x0d4a…1852`) from number checks.

## 0.9.0 — 2026-11-08

- Add `[claimcheck.paper_notes] commentary_sections` so author commentary headings in paper notes opt out of implied citations.

## 0.8.0 – 0.8.3 — 2026-11-08

- Match scale-suffixed numbers (`k`, `M`, `bn`, `million`, etc.) against full source numbers (`0.8.0`).
- Try split thousands-group prefixes as scaled near matches (`0.8.1`), count space runs as one character in `context_window` (`0.8.2`), and propagate a range's trailing scale to its first number (`0.8.3`).

## 0.7.0 — 2026-11-08

- Report rounded values (`match_rounded`) and fractions written as percentages as `info` near-match findings, and index space/comma-split thousands groups in source texts as exact matches.

## 0.6.0 — 2026-11-08

- Treat a unique `source.path` registry entry as an implied citation for prose sentences in its paper note.

## 0.5.0 — 2026-11-08

- Add deterministic 16-hex `paragraph_key` hashes to `evidence-label` findings' `data`.

## 0.4.0 — 2026-11-08

- Count only prose sentences outside blockquotes as `uncited-sentence` denominators.

## 0.3.0 — 2026-11-08

- Treat sentence stops inside checked inline quotations as belonging to the enclosing citing sentence.

## 0.2.0 — 2026-11-08

- Add `claimcheck check --measure` emitting `rf.measure/1` (`citing-sentence` and `uncited-sentence`) denominator records.
- Fall back to `duplicate_of` survivor texts when a duplicate entry has no `texts`, and add `[claimcheck.numbers] links_are_evidence`.

## 0.1.0 — 2026-11-07

- Initial release: `claimcheck check` and `claimcheck rules` CLI, `rf.reference/1` registry reader, `rf.finding/1` JSONL and text output, citation/quote/number/depth/uncited/label/reference-list checks, symlink-safe traversal, and CI workflow.
