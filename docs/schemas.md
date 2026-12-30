# Input and output schemas

`claimcheck` exchanges JSON Lines records using the shared `rf.*` contracts defined in [`research-factory`](https://github.com/syz51/research-factory/blob/main/docs/interfaces.md). For TOML configuration keys and CLI flags, see [Configuration](configuration.md#configuration-researchtoml).

## Reference registry: `rf.reference/1`

The registry is a JSON Lines file with one reference per line, using the [`rf.reference/1`](https://github.com/syz51/research-factory/blob/main/docs/interfaces.md) schema written by [`papers`](https://github.com/syz51/papers) (part of [`research-factory`](https://github.com/syz51/research-factory)). `claimcheck` reads these fields and ignores unknown ones:

| Field | Use |
| --- | --- |
| `schema` | Must be `rf.reference/1` or `rf.reference/1.x`. Another major version is rejected. |
| `key` | The citation key (unique). |
| `title`, `authors`, `year` | Compared with a document's own reference list. |
| `depth` | How far the source was inspected: `metadata` < `abstract` < `method` < `full` < `artifact` < `reproduced`. Null means unknown. |
| `texts[].path`, `texts[].sha256` | Extracted source text, relative to the project root, with an optional hash. |
| `abstract`, `abstract_source` | Optional abstract text and its provenance (as written by `papers registry abstracts`). Since 0.16.2, when an entry (or its `duplicate_of` survivor) has no readable `texts` and both fields are non-empty, cited numbers are checked against `abstract`; numbers absent from `abstract` still get `source-text-missing`. |
| `duplicate_of` | The key this entry duplicates. An entry with no `texts` is checked against the texts of the survivor at the end of its chain; findings then name it in `data.survivors`. |
| `source.path` | The file the entry was built from, such as its paper note, relative to the project root. See [Paper notes](rules.md#paper-notes). |

See [Registry lookup](configuration.md#registry-lookup) for how `claimcheck` locates the registry file.

## Output: `rf.finding/1`

With `--format jsonl`, `claimcheck check` emits one `rf.finding/1` JSON object per line:

```json
{"schema":"rf.finding/1","tool":"claimcheck","rule":"number-not-in-source","severity":"warn",
 "subject":"notes.md:4","message":"72.1% does not occur in the source text of reference 1; nearby numbers: 71.2, 1234",
 "evidence":[{"path":"texts/1.txt","locator":"line 2: 71.2"},{"path":"texts/1.txt","locator":"line 3: 1234"}],
 "data":{"number":"72.1%","references":["1"],"sentence":"Accuracy reaches 72.1% on 1,234 questions."},
 "at":"2026-01-01T00:00:00Z"}
```

`subject` is `path:line`, with the path relative to the project root. Registry-level findings such as `source-text-changed` use the reference key (or the shared text path when conflicting SHA-256 values are recorded for one path). `evidence` points into source texts or the registry. `data` carries rule-specific fields such as `quote`, `similarity`, `best_match`, `sentence`, `kinds`, `near_citation`, `required`, and `paragraph_key`.

In the default `--format text` mode, each finding is printed as `file:line: severity[rule] message`, followed by indented evidence lines (`--> path:line` for pure line locators such as registry references, or `--> path (locator)`) and (when present) `quote:` and `match:` lines with word-boundary excerpts of about `excerpt_chars` (default `200`) characters. On interactive TTYs (when `NO_COLOR` is unset, or with `--color always`), differing token spans between `quote:` and `match:` are highlighted in bold red and bold green.

## Denominator: `rf.measure/1`

With `--measure`, `claimcheck check` appends two `rf.measure/1` JSONL lines last on stdout (in both `text` and `jsonl` formats):

```json
{"schema":"rf.measure/1","tool":"claimcheck","unit":"citing-sentence","count":412,"keys":["0a3f5c1e9b2d7480","…"]}
{"schema":"rf.measure/1","tool":"claimcheck","unit":"uncited-sentence","count":958,"keys":["03b7e2a9c4d16f58","…"]}
```

`lab check` stores these records, so lab can judge a check-run lesson by findings per new sentence ([interfaces](https://github.com/syz51/research-factory/blob/main/docs/interfaces.md), "Check-run denominators"). `uncited-claim` fires only on sentences that do not cite, so `citing-sentence` never grows when it fires; `uncited-sentence` does. Lab 0.9.0 and earlier read a check that prints several units as measuring no interval, so they need a lab that picks the unit per rule.

There is one line per unit, always in this order:

1. **`citing-sentence`**: the sentences that cite at least one reference, resolved or not, including the uncited prose sentences of a [paper note](rules.md#paper-notes). A non-prose block, such as a table row, counts as one sentence. Each sentence of a blockquote that is checked as a cited quotation also counts. A sentence with a checked inline quotation counts once, however many sentences it quotes (see [Quotations](rules.md#quotations)).
2. **`uncited-sentence`**: the sentences without a citation in prose, meaning paragraphs and list items, outside blockquotes and outside paper notes. These are the sentences where `uncited-claim` can fire.

A checked sentence is in at most one unit. These are in neither: table rows that cite nothing; sentences without a citation in a blockquote that is not checked as a cited quotation, including its list items; headings; reference-list entries; and units with no text besides citations. So a commit that adds an uncited table adds no units, just as `uncited-claim` cannot fire in it.

- `count` is the number of the unit's sentences over all checked files.
- `keys` are the sorted, distinct first 16 lowercase hex digits of the SHA-256 of each sentence's text. The text is normalized as a finding's `sentence`, with whitespace collapsed and trimmed, but in NFC and not truncated. Citation markers are left out together with the whitespace before them, so moving a citation within a sentence keeps its key: `helps [1].` and `helps.[1]` both read `helps.`. The cited references are not part of the key, so citing another reference adds no new unit. The same sentence in two places has one key, so a unit has at most `count` keys.
- Both units make keys the same way. A prose sentence that gains a citation therefore keeps its key but moves from `uncited-sentence` to `citing-sentence`. The same text cited in one place and uncited in another has its key in both units.
