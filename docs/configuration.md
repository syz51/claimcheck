# Configuration and CLI reference

## CLI usage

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

### Input discovery and symlinks

`PATHS` are Markdown files or directories. Directories are searched recursively for `.md` and `.markdown` files, and hidden entries are skipped. When no path is given, the `paths` from the configuration are used; if those are empty too (the default), `check` exits with status `2`.

The search follows symbolic links, but walks each directory only once, so a link loop cannot repeat files. A file reached by several paths is checked once. A link that cannot be followed (dangling, or a loop the operating system refuses) is an error, since skipping it could silently hide documents; add it to `exclude` to skip it.

Documents are checked in parallel. Source texts are read, hashed, and indexed once, when a check first needs them, so a large corpus costs little more than the documents themselves.

### Flags and commands

| Command / Flag | Behaviour |
| --- | --- |
| `--config <PATH>` | Path to `research.toml` (overrides upward search from the working directory). |
| `--registry <PATH>` | Reference registry JSONL path (overrides configuration). |
| `--format text\|jsonl` | **Text output** (default) prints one finding per line as `file:line: severity[rule] message`. Indented lines give source evidence (`--> path:line` for pure line locators, or `--> path (locator)`), the quotation, and the closest word-boundary match; excerpts are about 200 characters. **`--format jsonl`** prints one [`rf.finding/1`](schemas.md#output-rffinding1) record per line. |
| `--color auto\|always\|never` | Controls ANSI bold red/green diff highlighting on differing word spans between `quote:` and `match:` in text output. `auto` (default) enables color only on interactive TTYs when `NO_COLOR` is unset and `TERM` is not `dumb`. |
| `--summary` | Adds a table of counts by rule and severity, plus totals: files, citations resolved, quotations verbatim, and numbers found. It goes to stdout in text mode and to stderr with `--format jsonl`. |
| `--min-severity info\|warn\|error` | Hides lower-severity findings. The exit code still counts every error. |
| `--measure` | Prints two [`rf.measure/1`](schemas.md#denominator-rfmeasure1) lines, last on stdout, in both formats: the sentences that cite a reference (`citing-sentence`), then the sentences without a citation in paragraphs and list items outside blockquotes (`uncited-sentence`). Without it, the output is unchanged. |
| `claimcheck init` | Scaffolds `research.toml` and `references.jsonl` from `--bib <FILE>` (BibTeX keys, titles, authors, years, venues, `doi`/`arxiv`/`url` identifiers with arXiv `version`, and abstracts with `abstract_source: "bibtex"`) and/or `--sources <DIR>` (plain-text `.txt`, `.md`, `.markdown`, `.rst`, `.tex` snapshots matched by key stem or `<key>/` subdirectory, hashed with SHA-256). Auto-excludes `--sources` when it sits inside checked `--path`s, refuses to overwrite existing files without `--force`, and supports `--update-registry` to refresh `references.jsonl` while keeping `research.toml` untouched. |
| `claimcheck rules` | Lists every rule with its default severity and description. |

### Exit codes

| Code | Meaning |
| --- | --- |
| `0` | No errors (warnings and info allowed). |
| `1` | At least one finding has severity `error`. |
| `2` | Usage, configuration, registry, or file read failure. |

## Registry lookup

`claimcheck` reads a JSON Lines reference registry in [`rf.reference/1`](schemas.md#reference-registry-rfreference1) format. The registry is located by the first of these that is set:

1. `--registry`;
2. `[claimcheck] registry`;
3. `[papers] registry`;
4. `references.jsonl` in the project root.

## Configuration: `research.toml`

`research.toml` is found by walking up from the working directory; `--config` overrides the search. Relative paths in it resolve against its directory, the project root. All keys are optional; unknown keys are an error. The defaults:

```toml
[claimcheck]
registry = "references.jsonl"
paths = []                # checked when no path is given, e.g. ["docs"]
exclude = []              # paths skipped while walking directories; compared after
                          # resolving symlinks, `.` and `..`, so `check ../docs` honours them

[claimcheck.citations]
# Regexes with named groups: `key`, or `keys` (a list such as "3, 5-7" or
# "@a; @b"), optional `label` (the visible number, compared with `key`) and
# optional `cite` (the span that counts as the citation; default: the whole match).
patterns = [
  '\[(?P<label>\d+)\]\([^)\s]*#reference-(?P<key>\d+)\)',              # [3](references.md#reference-3)
  '\[(?P<keys>[1-9]\d*(?:\s*[,;\x{2013}-]\s*[1-9]\d*)*)(?:\s*;\s*[^\[\]\n\d\s][^\[\]\n]*)?\]', # [3], [3, 5-7], [3; 9], [3; p. 4]
  '\[(?P<keys>[^\[\]]*@[^\[\]]+)\]',                                    # [@key], [see @a; @b]
]
exclude_years = true      # ignore plain bracketed four-digit years/ranges absent from the registry
year_min = 1000
year_max = 2100

[claimcheck.quotes]
min_words = 3          # shorter quotations are terms, not quotations
min_cjk_chars = 6      # the same for Chinese and Japanese text
error_below = 0.8      # closest-match similarity below this is an error; above, a warning
excerpt_chars = 200

[claimcheck.numbers]
min_integer = 100      # plain integers below this are not checked
exclude_years = true
year_min = 1900
year_max = 2100
context_window = 150   # characters searched around a context word for nearby numbers
nearest = 3            # nearby numbers reported
links_are_evidence = false  # a non-citation link in the same sentence lowers number-not-in-source to info
match_rounded = true   # a number may match a nearby source number it rounds (info)

[claimcheck.claims]
number_kind = "result" # kind suggested by a checked number (info only, never an error)
window_chars = 80      # a keyword must be this close to the citation, in the same clause

[claimcheck.claims.kinds]
result = ["outperforms", "achieves", "improves", "accuracy", "state of the art",
          "better than", "shows that", "reduces", "increases", "significantly", "..."]
method = ["proposes", "introduces", "algorithm", "pipeline", "trained", "fine-tuned",
          "implements", "uses", "applies", "loss function", "ablation", "..."]

[claimcheck.claims.required_depth]
# When this table is absent, `result` and `method` need "method", for whichever
# of them are kinds (or `number_kind`). When present, it replaces the defaults
# and every key must be a kind.
result = "method"
method = "method"

[claimcheck.uncited]
comparative = ["outperforms", "state of the art", "first to", "better than",
               "superior to", "more accurate than", "best-performing", "..."]
links_are_evidence = true  # a non-citation link in the paragraph counts as evidence

[claimcheck.labels]
vocabulary = []        # e.g. ["Verified", "Author-reported", "Inferred", "Hypothesis"]
require = "none"       # "none", "claims" (paragraphs that cite or claim) or "all"

[claimcheck.labels.min_depth]
# Verified = "full"    # every reference cited under this label needs this depth

[claimcheck.reference_list]
headings = ["references", "reference list", "bibliography", "works cited",
            "literature cited", "sources", "参考文献", "引用文献"]
title_similarity = 0.9

[claimcheck.paper_notes]
commentary_sections = []  # headings of the author's own commentary in paper notes,
                          # e.g. ["Trading implications", "Related"]

[claimcheck.severity]
# rule-id = "error" | "warn" | "info" | "off"

# [[claimcheck.kept_quote]]  # repeatable; see Kept quotations in docs/rules.md
# file = "docs/notes.md"
# quote = "Search and rank source material using the initial query"
# reason = "slide 2's own text beside its citation, not a quote of the paper"
```

### Depth tiers

Registry `depth` values and `[claimcheck.claims.required_depth]` / `[claimcheck.labels.min_depth]` use an ordered inspection scale:

`metadata` < `abstract` < `method` < `full` < `artifact` < `reproduced`

`null` means unknown depth. See [Claim kinds and depth](rules.md#claim-kinds-and-depth) and [Evidence labels](rules.md#evidence-labels) for how depth requirements are evaluated.

### Keyword matching

The full default keyword lists are defined in [`src/config.rs`](../src/config.rs) (run `claimcheck rules` for rule IDs, default severities, and summaries).

- Keyword phrases match whole words, case-insensitively.
- Since 0.15.0, CJK text (Chinese, kana, or Hangul) needs no spaces: an end of a phrase that is a CJK character needs no word boundary, so a configured `优于` matches inside `甲本优于乙本`, and a CJK character next to a phrase is a word boundary, so `SOTA` matches inside `达到SOTA水平`. The default lists are English only.
- A keyword within three words after a modal or conditional word does not count. Those words are `must`, `should`, `could`, `would`, `might`, `may`, `can`, `cannot`, `whether`, `if`, and `unless`. A capitalised "May" is read as the month, unless it opens the sentence with no number after it.
- A keyword hyphenated to another word, as in "outcome-trained agents", does not count either.
- Since 0.16.3, whitespace-separated finance/tax compound noun phrases ("capital", "tax", "realized", or "unrealized" directly before "gains", or configured singular "gain") are exempted unless separated by punctuation, a citation, or a link.

### Severity overrides and suppressions

A `[claimcheck.severity]` override sets the severity of every finding of the rule, whatever severity the rule would have given it. For example, `quote-not-found = "info"` makes both near misses (`warn`) and fabricated quotations (`error`) `info`, and `depth-insufficient = "error"` makes its `info` findings errors too. `off` drops every finding of the rule.

A [kept quotation](rules.md#kept-quotations) (`[[claimcheck.kept_quote]]`) stays `info` under any override except `off`, which drops it too. See [Paper notes](rules.md#paper-notes) for `[claimcheck.paper_notes] commentary_sections` and [Rules](rules.md#rules) for rule-specific severity nuances.
