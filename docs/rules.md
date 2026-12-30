# Rules and matching semantics

## Rules

| Rule id | Default | What it reports |
| --- | --- | --- |
| `citation-unresolved` | error | A citation key is not in the registry. |
| `citation-duplicate` | warn | A citation uses a key whose registry entry duplicates another key. The message names the surviving key, or says that the `duplicate_of` chain is broken or cycles. |
| `citation-label-mismatch` | error | A citation's visible number differs from the key in its link, as in `[3](references.md#reference-4)`. |
| `quote-not-found` | error | Quoted text attached to a citation does not occur in the cited source text. Below `error_below` similarity it is an error; between that and verbatim, a warning. Both report the closest match with its line and similarity. |
| `quote-script-only` | warn | Since 0.16.0: quoted text is not verbatim in the cited source text, but it is the same text in the other Chinese script (traditional or simplified characters). The message names the characters that differ. See [Chinese script](#chinese-script). |
| `source-text-missing` | warn | A quotation or number needs a cited source's text, but the registry lists none or the file cannot be read. The check is undecided, never "supported". Since 0.12.0, the finding on a document line adds to its `evidence` each text path the registry gives for those references, once, with locator `missing text of reference <key>`, after a quotation's best match in another cited text. A duplicate gives its survivor's paths, and a reference that lists no text adds none. The finding for an unreadable file, under the reference key, names the file with locator `file`. |
| `source-text-changed` | warn | A source text file's SHA-256 differs from the registry's `sha256` (warn, reported once for the file under the reference key), or the registry records two or more different `sha256` values for the same text path (error, reported once under the text path with `data.conflict = true`, independent of registry order). A quotation or number that occurs only in such a file is unverified, never "supported": it gets its own finding on the document line, with the file in `data.changed_text`. A match in another cited text whose hash agrees still verifies it. |
| `number-not-in-source` | warn | A number in a citing sentence occurs in none of the cited source texts. Up to `nearest` numbers near the sentence's words in the source are reported. It is info when `numbers.links_are_evidence` is set and the sentence holds a non-citation link, and when the number matches a nearby source number only as a rounding or a percentage (see [Numbers](#numbers)). |
| `depth-insufficient` | error | A sentence makes a claim of a kind that needs deeper inspection than the cited reference's `depth`. It is info when the kind is uncertain (see [Claim kinds and depth](#claim-kinds-and-depth)). |
| `uncited-claim` | warn | A sentence makes a quantitative or comparative claim with no citation, link or evidence label. A sentence in a paper note cites the note's entry, except in a commentary section (see [Paper notes](#paper-notes)). |
| `evidence-label` | warn | A label is outside the vocabulary but close to it (error), a required label is missing (warn), or a label's `min_depth` is not met (error). |
| `reference-list-mismatch` | error | An entry in a document's own reference list disagrees with the registry on title, year or first author's surname, or names an unknown key. |
| `stale-kept-quote` | warn | Since 0.13.0: a `[[claimcheck.kept_quote]]` entry matches no unverified quotation in its file, and the run checked that file. See [Kept quotations](#kept-quotations). |

See [Configuration](configuration.md#configuration-researchtoml) for rule thresholds, [Keyword matching](configuration.md#keyword-matching), and [Severity overrides and suppressions](configuration.md#severity-overrides-and-suppressions).

## Citations

Citation patterns run on the raw Markdown, so link syntax such as `[3](references.md#reference-3)` is seen as written. Several things are not citations:

- citations inside code spans, code blocks, HTML or front matter;
- citations inside LaTeX math spans (`$...$`, `$$...$$`, `\(...\)`, `\[...\]`), such as closed intervals like `$\lambda^2 \in [5, 50]$`; escaped `\$`, inline code and currency amounts (`$5 [1] and $10`) do not start math spans;
- an inline link whose text happens to be a number, as in `[3](https://example.org)`;
- bracketed intervals that start at zero or below, such as `[0, 1]` or `[-3, 0]`. `[1, 2]` reads as two citations;
- bracketed intervals of numbers with thousands separators, such as the confidence interval `[118,900, 188,900]`. Each item must have thousands separators, and a comma plus a space must separate the items. This applies to every pattern with a `keys` group. `[487,598]` and `[323,579–583,590]` have no space after their commas, so they stay citations;
- plain bracketed four-digit years and year ranges within `[claimcheck.citations]` `year_min`..`year_max` (default `1000`..`2100`, controlled by `exclude_years`), such as catalogue dates `「道光15[1835]」` or `「明萬曆[1573-1620]」`, when none of their keys are in the registry. If any key in the bracket is in the registry, it resolves as a citation as usual. Explicit citation links (`[1835](references.md#reference-1835)`), Pandoc keys (`[@1835]`) and citations with locators (`[1835; p. 4]`) stay citations.

A citation placed right after a full stop, as in `… pipeline. [2]` or `… pipeline.[2] Next`, belongs to the sentence it ends. In `[3; 9]` both numbers are keys; text after a semicolon that does not start with a digit, as in `[3; p. 4]`, is a locator.

## Quotations

These are checked:

- text in straight `"…"` or curly `“…”` double quotes;
- curly single quotes `‘…’` (apostrophes are not quotes);
- guillemets `«…»`;
- Japanese `「…」` and `『…』`;
- blockquotes.

A quotation is checked when it has a citation in the same sentence or inside it, and has at least `min_words` words or `min_cjk_chars` CJK characters. Shorter ones are terms or scare quotes. A blockquote is checked when it contains a citation, or when the paragraph just before it cites and ends with a colon. A trailing attribution line such as `— Author [3]` is not part of the quoted text.

A sentence stop inside a checked inline quotation does not end the sentence that quotes it. In `Revenue rose 40 % and the CEO said "We grew fast this year. We will grow again." [1]`, the citation covers the whole sentence, as it would for a quotation of one sentence. The 40 % outside the quotation is checked against reference 1, and the quoted sentences are not uncited claims. A quotation that is too short or whose citations do not resolve is not checked, so a stop inside it still ends a sentence.

Both sides are normalized before comparison:

- Unicode NFKC, which covers full-width forms and ligatures such as `ﬁ`;
- quote and dash variants unified;
- soft hyphens and zero-width characters dropped.

The comparison then uses a skeleton of lowercase letters, digits and meaning-bearing symbols (`% < > = + ± × ≤ ≥ ≈ $ € £ ¥`). Whitespace, punctuation and line-break hyphenation (`evi-\ndence`) disappear. The skeleton keeps decimal points, minus signs and dashes between digits, so `1.5` and `15`, `−2.1` and `2.1`, and `10–20` and `1020` stay distinct.

A quotation is verbatim when its skeleton occurs exactly and the occurrence neither starts nor ends inside a word or number of the source. "our method reaches 12" is not verbatim in "Our method reaches 12.3 % accuracy", and neither is "reaches 12.3": the percent sign belongs to the number. Whitespace otherwise ends a number, so "66.31" is a whole token of the table cells "68.56 66.31", as it is for number checks. A word split by line-break hyphenation ("inter-⏎annotator") is one word, so a quotation ending at "inter-" cuts it. Chinese and Japanese text has no word boundaries, so only numbers are checked there. A quotation that occurs only by cutting a token is reported as a warning with similarity 0.99, and its `data` has `cuts_token: true`.

An ellipsis (`...`, `…`) or an editorial insertion in brackets (`[…]`, `[sic]`) splits a quotation into segments. Each segment must occur, in order. When a segment does not, it is located approximately. Candidate regions come from character-trigram votes, and the best placement is scored by edit distance as `similarity = 1 − distance / length`. The worst segment decides the result. The comparison is per character, so it works for Chinese and Japanese text.

### Kept quotations

Some quoted text beside a citation does not quote the cited source. Examples are the project's own slide text, a search query string or a venue name. Each `quote-not-found` finding on such text needs a reviewed decision. Since 0.13.0, a `[[claimcheck.kept_quote]]` entry records that decision with three fields, all required:

- `file`: the document, relative to the project root, as findings show it. A path that is absolute or has `.`, `..` or empty segments is an error.
- `quote`: the quoted text. It matches a checked quotation in `file` when both have the same skeleton (see above), so case, punctuation and spacing do not matter. A quote too short to be checked (fewer than `min_words` words and `min_cjk_chars` CJK characters, or fewer than 4 letters and digits) is an error, since no quotation could match it.
- `reason`: why the text is not a quote of the source. It must not be empty.

A matching `quote-not-found` finding (or, since 0.16.0, `quote-script-only` finding) becomes info, whatever its severity and any severity override other than `off`. Its message ends with `; kept by [[claimcheck.kept_quote]]: <reason>`, and `data.kept_reason` holds the reason. The same text in another file, and any other quotation in the same file, is still checked. A quotation whose cited text is missing or changed keeps its `source-text-missing` or `source-text-changed` finding.

An entry whose file the run checked, but that matched no quotation that was not found verbatim, is a `stale-kept-quote` warning. A match whose cited text is missing or changed counts as a match. The text may now be verbatim in a cited source, or no longer quoted beside a citation. The subject is the file; `data` holds `quote` and `reason`; the evidence names the configuration file that was loaded, such as `research.toml`, with locator `[[claimcheck.kept_quote]] entry <n>`. A run that does not check the file reports nothing for the entry. The same file and quote twice is an error.

### Chinese script

Since 0.16.0, a quotation that is not verbatim is compared again with the cited texts, character by character. A character of the quotation matches the same character, or the character that is its traditional or simplified form. When every part of the quotation occurs so, in order, the finding is `quote-script-only` instead of `quote-not-found`:

```text
notes.md:3: warn[quote-script-only] quoted text differs from the source text of reference lunyu only in script (traditional or simplified characters): 3 of its characters, 学 for 學, 时 for 時, 习 for 習
```

The message shows up to five distinct character pairs. `data` holds `script_only: true`, `script_difference_count` (the number of characters of the quotation that differ), `script_differences` (each distinct pair as `{"quote": "学", "source": "學"}`, in order) and `best_match` (reference, path, line and excerpt).

The check is strict, so that a wrong character keeps its `quote-not-found` finding:

- The pair must be in the table as a traditional character and one of its simplified forms. Two traditional characters with one simplified form, such as `發` and `髮`, do not match each other.
- Variant forms of one script, such as `逺` for `遠` or `爲` for `為`, do not match.
- Every other letter and digit must be equal, and none may be missing or added. As for a verbatim match, punctuation, spacing and case do not count.
- Every differing character of one quotation must go the same way: all simplified forms of the source's characters, or all traditional ones.
- A quotation with a reference whose text is missing keeps its `source-text-missing` finding.
- Only text files whose SHA-256 agrees with the registry are searched.

The default severity is warn, because the quotation does not keep the characters of the cited edition. A project that quotes in the other script on purpose sets `quote-script-only = "info"` or `"off"` in `[claimcheck.severity]`, and a project that must keep the characters sets `"error"`. A [kept quotation](#kept-quotations) entry makes one such finding info. A quotation without a CJK character never gets this check.

The table maps single characters, and some characters are valid in both scripts. `干` is the simplified form of `乾` and of `幹`, and also a traditional character of its own. So a traditional `乾涉` for a source's `干涉` is read as a script difference, although it is a wrong character. Review a `quote-script-only` finding before lowering its severity.

The table is `TSCharacters.txt` of [OpenCC](https://github.com/BYVoid/OpenCC) (Apache-2.0), in [`data/opencc/`](../data/opencc/README.md), built into the binary.

## Numbers

A number in a sentence that cites a reference with text must occur in that text. Matching uses canonical values:

- `1,234` = `1{,}234` = `1234`, `.5` = `0.5` and `12.30` = `12.3` (since 0.16.2, LaTeX `{,}` thousands groups of three digits join just like `,`, while non-thousands like `1{,}2` stay separate);
- `12.3 %` matches `12.3%`;
- `1.2k`, `3M` and `4bn` also match their scaled values. A scale may follow after one space (`26.6 M`, `4.57 bn`) and may be a word: `thousand`, `million`, `billion`, `trillion` (any case) or `mn`. This holds in documents and in source texts, so a source's `8.65 million` matches 8,650,000. A single letter after a space (`k`, `K`, `M`, `B`) is a scale only after a decimal or a currency sign (`$`, `€`, `£`, `¥`), so `Panel 5 B` keeps the plain 5. In a range, a scale after the second number also applies to the first: `$0.38–2.01M` matches 380,000 and 2,010,000, and `1.2–3.4bn` scales both. A range here is two numbers joined by a dash with no space on either side; the first number must have no sign, unit or scale of its own. A currency sign before the range counts for the second number, so `$10–20 M` scales both, while `10–20 M` and `5 - 10M` leave the first number plain. Spelled numbers such as `two thousand` are not read, and neither are Chinese numerals such as `三百一十六`;
- a negative number (`-2.1`, `(−2.1)`) needs a negative number in the source. An unsigned number ("fell by 2.1") matches either sign;
- a dash right after `%`, `‰` or `pp` is a range, not a minus sign: `52%–90%` holds 52% and 90%. In a source text such a number also counts as negative, because extracted table cells can run together (`-18.94%-43.50%`);
- in a source text, thousands groups split by a space or by a comma and a space (`1, 590, 436`, `$1 454`) also match the joined number (1,590,436 and 1,454). The groups keep their own values too, so table cells still match. A run starts with one to three digits and continues with groups of exactly three; a group with a fraction ends it. Only the whole run matches exactly. A scaled match also tries each prefix of two or more groups, because a table row's next cell can continue the run: in `$970 436 241`, a volume of 970,436 followed by 241 swaps, $0.97M matches 970,436. The whole run wins over its prefixes.

### Near matches (rounding, scaled, and percentage)

A number that matches no source number exactly may match one of the source numbers near the sentence's context words: the same candidates `number-not-in-source` reports as nearby, found within `context_window` characters. The window counts each run of spaces or tabs as one character, so the padding in a `pdftotext -layout` table row does not push its cells out of reach of the row or panel label; a line break still counts as one character. The match is reported as an info `number-not-in-source` finding that names the source value, such as "8.02 is rounded from 8.016 in the source text of reference 1". Its `data.match` holds the `kind`, `reference`, `path`, `line` and source `value`. Three kinds of match count:

- **Rounding** (`kind` `rounded`): the source number has more fractional digits than the document number has as written, and rounding it half-up or half-even to those digits gives the document number. So 8.016 matches 8.02, 1030.90 matches 1,031 and 41.8713 matches 41.9. Truncation does not match: 1,218.66 is not 1,218. A document number with fewer than 2 significant digits never matches by rounding, so 8 does not match 7.6, but 8.0 matches 7.96. `match_rounded = false` in `[claimcheck.numbers]` turns rounding off.
- **Scaled** (`kind` `scaled`): a document number with a scale of 10^k matches a source number whose full value, divided by 10^k, rounds to it as above. So 75.1M matches 75,088,497 ("75.1 is rounded from 75088497 in millions"), $4.3K matches 4,264.33 and $8.7M matches 8.65 million. The full value is the source number with its own scale applied, and space-split thousands groups count as the joined number (`$1 881 277` for 1.88 M) or as a joined prefix of two or more groups (`$1 881 277 251` for 1.88 M). The rounding rules above apply: 75.0M does not match 75,088,497, $4K does not match 4,264.33, and `match_rounded = false` turns this off too.
- **Fraction as a percentage** (`kind` `percent`, or `rounded-percent`): a document percentage (`%` or `pp`, not `‰`) matches a source number between 0 and 1 without a percent sign whose value × 100 equals it, so 8.2% matches 0.082. With rounding on, the value × 100 may also round to it as above, so 15.8% matches 0.1578.

Signs follow the exact rule: a negative document number needs a negative source number. When several candidates match, an exact percentage wins over a scaled match, and a scaled match over a rounding. Among matches of one kind, the candidate near more context words wins, then the one closest in value.

### Excluded numbers and fallbacks

These are not checked:

- years from `year_min` to `year_max`;
- plain integers below `min_integer`;
- numbers glued to letters (`A12`, `F1`, `gpt-4`) or dotted versions (`1.2.3`). Since 0.14.0, a CJK character (Chinese, kana or Hangul) does not glue: it ends a number as a space does, so the numbers in `共有1500条` and `高25%` are checked, and the dash in `同比为-2.1%` is a minus sign. Digits before a Chinese multiplier (`十`, `百`, `千`, `万`, `萬`, `亿`, `億`, `兆`) still count as glued, so `1500万` is not checked;
- section, table, figure and equation locators. Since 0.14.0, also a Chinese ordinal after `第`, alone or as a range (`第3章`, `第 176 页`, `第120-135页`, `第3节至第5节`). A page number without `第` (`见176页`) is checked as a number;
- reference numbers, `#N`, URLs, DOIs, arXiv ids, dates and times;
- shortened hex addresses (`0x0d4a…1852`, `0x0d4a...1852`);
- the number in an index name after Nikkei, TOPIX, S&P, Russell, FTSE, STOXX, KOSPI, CSI, Nasdaq, DAX or CAC (`Nikkei 225`, `S&P 500`), any case, with at most one space before it;
- numbers inside code, links or quotations that are checked as quotations.

A date, locator or identifier hides a number only when it covers the whole number. Dates need a plausible year, month and day, so `9999.99` and `55.1-58.4` are checked. Dates, locators and index names never hide a percentage, a scaled number or a number with thousands separators, so "level 95%" and "rows 2,378" are checked. Index names and dates also never hide a decimal. So in "the Nikkei 225 fell 12.4%" the 12.4% is checked.

A sentence whose cited references have no readable text gets one `source-text-missing` finding listing its unverifiable numbers. Since 0.16.2, when a cited reference (or its `duplicate_of` survivor) has no readable `texts` but has both a non-empty `abstract` and a non-empty `abstract_source` in the registry, cited numbers are checked against `abstract` (exact and near-match, with near-match findings reported as info with `data.match.abstract = true` and `data.match.abstract_source`). Numbers not found in `abstract` still emit `source-text-missing` (not `number-not-in-source`), quotations still require `texts`, and `depth-insufficient` checks remain unchanged.

With `links_are_evidence` set in `[claimcheck.numbers]` (off by default), a number missing from the cited texts is reported at info, not warn, when the same sentence holds a link that is not a citation, such as a link to the project's own measurement of a cited dataset. Such a finding has `"linked": true` in its data. A link in another sentence of the paragraph or table row does not count, so it cannot hide a misquoted number elsewhere. A bare `[N]` is still read as a citation, not as a link.

## Claim kinds and depth

Sentences that cite references are classified by keyword into claim kinds, `result` and `method` by default. A kind listed in `required_depth` has a required depth; other kinds are ignored by this rule, so they neither cause a finding nor make a sentence ambiguous. The severity depends on the evidence for the kind:

- **Error:** a keyword of the kind is within `window_chars` of the citation, in the same clause, with no `;` (or, since 0.15.0, `；`) between them, and the reference's depth is below the kind's requirement.
- **Info:**
  - several kinds are close and only some are short of depth (the kind is ambiguous);
  - only distant keywords, or only numbers, suggest a kind;
  - the reference has no recorded depth (`null`).

## Uncited claims

`uncited-claim` reports a sentence when it cites nothing and makes either of these claims:

- a quantitative claim, meaning it contains a checked number;
- a comparative claim, meaning it contains a `comparative` phrase.

These do not count:

- questions;
- sentences with a modal or conditional word (for numbers);
- numbers inside quotation marks;
- headings, tables and blockquotes;
- sentences in a paper note outside its commentary sections, which cite the note's entry (see [Paper notes](#paper-notes)).

A non-citation link in the same paragraph counts as evidence when `links_are_evidence` is set, and so does a valid evidence label.

## Paper notes

A paper note is a file that exactly one registry entry names as its `source.path`. Each prose sentence in it without a citation cites that entry, as if it ended with `[key]`. Prose means paragraphs and list items outside blockquotes. If the entry is a duplicate, the sentence cites the survivor at the end of its `duplicate_of` chain. A broken or cyclic chain gives no implied citation.

A file that two or more entries name, such as a shared catalogue, is not a paper note. Paths are compared after resolving `.`, `..` and symlinks.

An implied citation is checked less than a written one:

- `uncited-claim` does not fire, and the sentence counts as a `citing-sentence`.
- Numbers are checked against the entry's texts only when one of them can be read. Otherwise they are not checked, and no `source-text-missing` is reported for the sentence.
- Quotations are not checked. Notes quote titles and their own labels for methods, which are not verbatim in the text.
- Claim depth is not checked. Depth errors need a citation marker next to the claim keyword, and an implied citation has none.
- An evidence label is still required where `labels.require` asks for one.

A written citation in a sentence replaces the implied one for that sentence.

A note can also hold its author's own commentary, with numbers from other sources or the author's own arithmetic. `[claimcheck.paper_notes] commentary_sections` lists the headings of such sections. A sentence in one of them gets no implied citation, so the normal rules apply:

- An uncited claim gives `uncited-claim`. A link (with `uncited.links_are_evidence`) or a valid evidence label still counts as evidence.
- A sentence with a written citation is checked against what it cites.
- The sentence counts as an `uncited-sentence` unless it cites.

A heading matches when its visible text equals a listed text, ignoring case, surrounding spaces and a trailing colon. "Related" matches `## Related:` and `#### related`, but not `## Related work`. Headings match at any level. The section runs to the next heading of the same or a higher level, so its subsections are in it. This is how reference-list headings match too. The default lists no headings.

## Evidence labels

A label is the leading `Label:` or `**Label:**` of a paragraph or list item. With a vocabulary set, the rule reports:

- a near-miss label, differing only in case or by an edit distance of 2 or less (error);
- a missing label when `require` asks for one (warn);
- a cited reference shallower than the label's `min_depth` (error, or info when its depth is unknown).

Each of these findings has `paragraph_key` in its `data`: 16 hex digits of a SHA-256 hash. The hash covers the paragraph's first sentence with a letter or digit, without citation markers, and the reference keys that sentence cites. A paragraph without such a sentence hashes only the keys it cites. Sentences are split as claimcheck splits them before it checks inline quotations, so the key does not depend on the registry or the configuration. So the same finding in two paragraphs has distinct data, unless their first sentences have the same text and citations. A paragraph keeps its key when it moves, and when a sentence after its first one changes. Lab counts an introduced finding by its message and data, so this lets it count each paragraph.

## Reference lists

Entries under a reference-list heading are matched to the registry. The key comes from a leading citation such as `[N]` or `[@key]`, or from the number of an ordered-list item (`N.`). The entry text must contain the registry title or match it with at least `title_similarity`. It must also contain the year and the first author's surname, when the registry knows them. An entry with no year at all is a mismatch, a letter suffix counts as the year ("2025a" is 2025), and digits inside identifiers (`arXiv:2012.01234`, `10.1145/2009916`) are not years.
