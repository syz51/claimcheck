//! `research.toml` discovery and the `[claimcheck]` table.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use regex::Regex;
use serde::Deserialize;

use crate::Error;
use crate::finding::{Rule, Severity};
use crate::registry::Depth;

/// Default citation patterns: `[N](references.md#reference-N)`, `[N]` and `[@key]`.
pub const DEFAULT_CITATION_PATTERNS: &[&str] = &[
    r"\[(?P<label>\d+)\]\([^)\s]*#reference-(?P<key>\d+)\)",
    r"\[(?P<keys>[1-9]\d*(?:\s*[,;\x{2013}-]\s*[1-9]\d*)*)(?:\s*;\s*[^\[\]\n\d\s][^\[\]\n]*)?\]",
    r"\[(?P<keys>[^\[\]]*@[^\[\]]+)\]",
];

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct QuotesConfig {
    /// Quotations shorter than this many words (and `min_cjk_chars` CJK
    /// characters) are terms, not quotations, and are not checked.
    pub min_words: usize,
    pub min_cjk_chars: usize,
    /// Best similarity below this is an error; between it and an exact match, a warning.
    pub error_below: f64,
    pub excerpt_chars: usize,
}

impl Default for QuotesConfig {
    fn default() -> Self {
        QuotesConfig {
            min_words: 3,
            min_cjk_chars: 6,
            error_below: 0.8,
            excerpt_chars: 200,
        }
    }
}

impl QuotesConfig {
    /// Whether quoted text is long enough to be checked as a quotation: at
    /// least `min_words` words, or `min_cjk_chars` CJK characters.
    pub fn long_enough(&self, text: impl Iterator<Item = char>) -> bool {
        let mut cjk = 0;
        let text: String = text
            .map(|c| {
                if crate::normalize::is_cjk(c) {
                    cjk += 1;
                    ' '
                } else {
                    c
                }
            })
            .collect();
        let words = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .count();
        words >= self.min_words || (cjk > 0 && cjk >= self.min_cjk_chars)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NumbersConfig {
    /// Plain integers below this are not checked (percentages, decimals and
    /// numbers with thousands separators always are).
    pub min_integer: u64,
    pub exclude_years: bool,
    pub year_min: u64,
    pub year_max: u64,
    /// Normalized characters around a context word searched for nearby
    /// numbers; each run of spaces or tabs counts as one character.
    pub context_window: usize,
    pub nearest: usize,
    /// A link that is not a citation (to a local file or URL) in the same
    /// sentence lowers `number-not-in-source` to info: the sentence points
    /// to its own evidence, such as the project's count of a dataset beside
    /// the dataset's citation. Off by default.
    pub links_are_evidence: bool,
    /// A number that misses the exact keys may match a nearby source number
    /// it rounds (see [`crate::numbers::NumTok::near_match`]). On by default.
    pub match_rounded: bool,
}

impl Default for NumbersConfig {
    fn default() -> Self {
        NumbersConfig {
            min_integer: 100,
            exclude_years: true,
            year_min: 1900,
            year_max: 2100,
            context_window: 150,
            nearest: 3,
            links_are_evidence: false,
            match_rounded: true,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClaimsToml {
    /// Claim kind → words or phrases (case-insensitive, whole words; see
    /// [`phrase_regex`] for CJK text).
    pub kinds: BTreeMap<String, Vec<String>>,
    /// Claim kind → minimum reference depth. When absent, the defaults
    /// (`result` and `method` need `method`) apply to the kinds that exist.
    pub required_depth: Option<BTreeMap<String, Depth>>,
    /// Kind suggested by a checked number in the sentence. Numbers alone
    /// give info, never an error.
    pub number_kind: Option<String>,
    /// A keyword counts toward an error only within this many characters of
    /// the citation, in the same clause; farther ones give info.
    pub window_chars: usize,
}

impl Default for ClaimsToml {
    fn default() -> Self {
        let mut kinds = BTreeMap::new();
        kinds.insert(
            "result".to_string(),
            words(&[
                "outperform",
                "outperforms",
                "outperformed",
                "achieves",
                "achieved",
                "improves",
                "improvement",
                "accuracy",
                "state of the art",
                "state-of-the-art",
                "sota",
                "surpasses",
                "surpassed",
                "beats",
                "better than",
                "worse than",
                "results show",
                "we find",
                "finds that",
                "found that",
                "shows that",
                "show that",
                "demonstrates",
                "demonstrated",
                "gains",
                "reduces",
                "increases",
                "significantly",
            ]),
        );
        kinds.insert(
            "method".to_string(),
            words(&[
                "proposes",
                "proposed",
                "introduces",
                "introduced",
                "algorithm",
                "pipeline",
                "trains",
                "trained",
                "fine-tunes",
                "fine-tuned",
                "implements",
                "implemented",
                "employs",
                "uses",
                "applies",
                "loss function",
                "ablation",
            ]),
        );
        ClaimsToml {
            kinds,
            required_depth: None,
            number_kind: Some("result".to_string()),
            window_chars: 80,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UncitedToml {
    pub comparative: Vec<String>,
    /// A link that is not a citation (to a local file or URL) anywhere in the
    /// paragraph counts as evidence.
    pub links_are_evidence: bool,
}

impl Default for UncitedToml {
    fn default() -> Self {
        UncitedToml {
            comparative: words(&[
                "outperform",
                "outperforms",
                "outperformed",
                "outperforming",
                "state of the art",
                "state-of-the-art",
                "sota",
                "first to",
                "surpasses",
                "surpassed",
                "beats",
                "better than",
                "worse than",
                "superior to",
                "inferior to",
                "more accurate than",
                "best-performing",
            ]),
            links_are_evidence: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LabelRequire {
    /// Only check labels that are present.
    None,
    /// Paragraphs that cite or make a quantitative or comparative claim need a label.
    Claims,
    /// Every prose paragraph needs a label.
    All,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LabelsConfig {
    pub vocabulary: Vec<String>,
    pub require: LabelRequire,
    /// Label → minimum depth of every reference the paragraph cites.
    pub min_depth: BTreeMap<String, Depth>,
}

impl Default for LabelsConfig {
    fn default() -> Self {
        LabelsConfig {
            vocabulary: Vec::new(),
            require: LabelRequire::None,
            min_depth: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReferenceListConfig {
    /// Headings (case-insensitive) that start a document's own reference list.
    pub headings: Vec<String>,
    /// Minimum similarity of the registry title to the entry text.
    pub title_similarity: f64,
}

impl Default for ReferenceListConfig {
    fn default() -> Self {
        ReferenceListConfig {
            headings: words(&[
                "references",
                "reference list",
                "bibliography",
                "works cited",
                "literature cited",
                "sources",
                "参考文献",
                "引用文献",
            ]),
            title_similarity: 0.9,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PaperNotesConfig {
    /// Headings (case-insensitive, any level) whose sections hold the note
    /// author's own commentary: sentences there get no implied citation.
    pub commentary_sections: Vec<String>,
}

/// One `[[claimcheck.kept_quote]]` entry as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct KeptQuoteToml {
    file: String,
    quote: String,
    reason: String,
}

/// A quotation known not to quote its cited source, such as text quoted from
/// the project's own slide beside a citation, with the reason it is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptQuote {
    /// The document, relative to the project root, as findings show it.
    pub file: String,
    pub quote: String,
    pub reason: String,
    /// [`crate::normalize::skeleton_str`] of `quote`, compared with the
    /// skeleton of each checked quotation in `file`.
    pub skeleton: String,
}

/// Controls when plain bracketed four-digit years and year ranges (such as
/// `[1835]` or `[1573-1620]`) are ignored as citations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CitationYearsConfig {
    pub exclude_years: bool,
    pub year_min: u64,
    pub year_max: u64,
}

impl Default for CitationYearsConfig {
    fn default() -> Self {
        CitationYearsConfig {
            exclude_years: true,
            year_min: 1000,
            year_max: 2100,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct CitationsToml {
    patterns: Option<Vec<String>>,
    exclude_years: bool,
    year_min: u64,
    year_max: u64,
}

impl Default for CitationsToml {
    fn default() -> Self {
        let years = CitationYearsConfig::default();
        CitationsToml {
            patterns: None,
            exclude_years: years.exclude_years,
            year_min: years.year_min,
            year_max: years.year_max,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ClaimcheckToml {
    registry: Option<PathBuf>,
    paths: Vec<PathBuf>,
    exclude: Vec<PathBuf>,
    citations: CitationsToml,
    quotes: QuotesConfig,
    numbers: NumbersConfig,
    claims: ClaimsToml,
    uncited: UncitedToml,
    labels: LabelsConfig,
    reference_list: ReferenceListConfig,
    paper_notes: PaperNotesConfig,
    severity: BTreeMap<String, String>,
    kept_quote: Vec<KeptQuoteToml>,
}

#[derive(Debug, Default, Deserialize)]
struct PapersToml {
    registry: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize)]
struct ResearchToml {
    #[serde(default)]
    papers: PapersToml,
    #[serde(default)]
    claimcheck: ClaimcheckToml,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeverityOverride {
    Off,
    Set(Severity),
}

/// A compiled citation pattern.
#[derive(Debug)]
pub struct CitationPattern {
    pub regex: Regex,
}

#[derive(Debug)]
pub struct Claims {
    pub kinds: Vec<(String, Regex)>,
    pub required_depth: BTreeMap<String, Depth>,
    pub number_kind: Option<String>,
    pub window_chars: usize,
}

#[derive(Debug)]
pub struct Uncited {
    pub comparative: Option<Regex>,
    pub links_are_evidence: bool,
}

/// Fully resolved configuration.
#[derive(Debug)]
pub struct Config {
    /// Project root: the directory of `research.toml`, or the working directory.
    pub root: PathBuf,
    pub config_path: Option<PathBuf>,
    pub registry: PathBuf,
    pub paths: Vec<PathBuf>,
    pub exclude: Vec<PathBuf>,
    pub citations: Vec<CitationPattern>,
    pub citation_years: CitationYearsConfig,
    pub quotes: QuotesConfig,
    pub numbers: NumbersConfig,
    pub claims: Claims,
    pub uncited: Uncited,
    pub labels: LabelsConfig,
    pub reference_list: ReferenceListConfig,
    pub paper_notes: PaperNotesConfig,
    pub severity: HashMap<Rule, SeverityOverride>,
    pub kept_quotes: Vec<KeptQuote>,
}

/// Words that make a following claim hypothetical or normative ("must
/// outperform", "whether it improves") rather than asserted.
const MODALS: &[&str] = &[
    "must", "should", "could", "would", "might", "may", "can", "cannot", "whether", "if", "unless",
];

/// The words of `text` with their byte offsets.
fn words_at(text: &str) -> impl DoubleEndedIterator<Item = (usize, &str)> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(move |w| (w.as_ptr().addr() - text.as_ptr().addr(), w))
}

/// True when the word `w` at byte `at` of the sentence `text` is one of
/// [`MODALS`]. A capitalised "May" is the month, unless it opens the sentence
/// and no number follows it ("May we…", but not "May 2025 …").
fn is_modal(text: &str, at: usize, w: &str) -> bool {
    if !MODALS.contains(&w.to_lowercase().as_str()) {
        return false;
    }
    if w != "May" {
        return true;
    }
    let first = !text[..at].contains(char::is_alphanumeric);
    let number_follows = text[at + w.len()..]
        .trim_start()
        .starts_with(|c: char| c.is_ascii_digit());
    first && !number_follows
}

/// True when the sentence `text` contains one of [`MODALS`] as a word.
pub fn has_modal(text: &str) -> bool {
    words_at(text).any(|(at, w)| is_modal(text, at, w))
}

/// Finance/tax modifiers that turn a following whitespace-separated "gains"
/// (or configured "gain") into a compound noun phrase ("capital gains",
/// "tax gains", "realized gains", "unrealized gains") rather than a
/// comparative result claim.
const GAINS_COMPOUND_PREFIXES: &[&str] = &["capital", "tax", "realized", "unrealized"];

fn keyword_match<'t>(re: &Regex, text: &'t str, m: regex::Match<'t>) -> Option<regex::Match<'t>> {
    re.captures_at(text, m.start())
        .and_then(|c| c.iter().skip(1).flatten().next())
}

fn is_finance_gains_compound(
    re: &Regex,
    text: &str,
    m: regex::Match<'_>,
    map: Option<&[usize]>,
) -> bool {
    if !m
        .as_str()
        .as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"gain"))
    {
        return false;
    }
    let Some(kw) = keyword_match(re, text, m) else {
        return false;
    };
    let kw_str = kw.as_str();
    if !kw_str.eq_ignore_ascii_case("gains") && !kw_str.eq_ignore_ascii_case("gain") {
        return false;
    }
    let before = &text[..kw.start()];
    if !before.chars().next_back().is_some_and(char::is_whitespace) {
        return false;
    }
    let trimmed = before.trim_end();
    let Some((at, prev_word)) = words_at(trimmed).next_back() else {
        return false;
    };
    if at + prev_word.len() != trimmed.len() {
        return false;
    }
    if !GAINS_COMPOUND_PREFIXES
        .iter()
        .any(|p| prev_word.eq_ignore_ascii_case(p))
    {
        return false;
    }
    if let Some(map) = map {
        let ws_chars = text[trimmed.len()..kw.start()].chars().count();
        let prev_idx = map[trimmed.len() - 1];
        let kw_idx = map[kw.start()];
        if kw_idx.saturating_sub(prev_idx) != ws_chars + 1 {
            return false;
        }
    }
    true
}

/// Matches of `re` in `text` that are not within three words after a modal,
/// not hyphenated to another word, and not an exempted finance/tax "gains"
/// compound noun phrase.
pub fn asserted_matches<'t>(re: &Regex, text: &'t str) -> Vec<regex::Match<'t>> {
    asserted_matches_inner(re, text, None)
}

/// Like [`asserted_matches`], but also accepts the byte-to-block-character
/// map from [`crate::doc::Block::claim_text`] so words separated by a stripped
/// citation or link are not treated as an adjacent compound noun phrase.
pub fn asserted_matches_mapped<'t>(
    re: &Regex,
    text: &'t str,
    map: &[usize],
) -> Vec<regex::Match<'t>> {
    asserted_matches_inner(re, text, Some(map))
}

fn asserted_matches_inner<'t>(
    re: &Regex,
    text: &'t str,
    map: Option<&[usize]>,
) -> Vec<regex::Match<'t>> {
    let hyphen = |c: char| matches!(c, '-' | '\u{2010}' | '\u{2011}');
    re.find_iter(text)
        .filter(|m| {
            // A keyword hyphenated to another word is part of a compound
            // modifier ("outcome-trained agents"), not a verb.
            let joined_before = m.as_str().starts_with(hyphen)
                && text[..m.start()]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric);
            let joined_after = m.as_str().ends_with(hyphen)
                && text[m.end()..]
                    .chars()
                    .next()
                    .is_some_and(char::is_alphanumeric);
            !joined_before && !joined_after
        })
        .filter(|m| !is_finance_gains_compound(re, text, *m, map))
        .filter(|m| {
            !words_at(&text[..m.start()])
                .rev()
                .take(3)
                .any(|(at, w)| is_modal(text, at, w))
        })
        .collect()
}

/// Compiles a case-insensitive alternation of literal phrases, each in its
/// own capture group (see [`keyword_of`]). A phrase matches as whole words.
/// CJK text has no spaces between words, so an end of a phrase that is a CJK
/// character needs no boundary (`优于` matches inside `甲本优于乙本`), and a
/// CJK character next to another end is a boundary (`SOTA` matches inside
/// `达到SOTA水平`). A match includes the boundary characters.
pub fn phrase_regex(phrases: &[String]) -> Result<Option<Regex>, regex::Error> {
    let edge = format!(r"(?:[^\p{{L}}\p{{N}}]|[{}])", crate::normalize::CJK_CLASS);
    let cjk = |c: Option<char>| c.is_some_and(crate::normalize::is_cjk);
    let alts: Vec<String> = phrases
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(|p| {
            let words = regex::escape(&p.to_lowercase())
                .replace(r"\ ", r"\s+")
                .replace(' ', r"\s+");
            let left = if cjk(p.chars().next()) {
                String::new()
            } else {
                format!("(?:^|{edge})")
            };
            let right = if cjk(p.chars().next_back()) {
                String::new()
            } else {
                format!("(?:$|{edge})")
            };
            format!("{left}({words}){right}")
        })
        .collect();
    if alts.is_empty() {
        return Ok(None);
    }
    Regex::new(&format!("(?i)(?:{})", alts.join("|"))).map(Some)
}

/// The phrase of a match `m` of a [`phrase_regex`] in `text`, without the
/// boundary characters around it.
pub fn keyword_of<'t>(re: &Regex, text: &'t str, m: regex::Match<'t>) -> &'t str {
    keyword_match(re, text, m).map_or(m.as_str(), |k| k.as_str())
}

/// Finds `research.toml` by walking up from `start`.
pub fn discover(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .map(|d| d.join("research.toml"))
        .find(|p| p.is_file())
}

impl Config {
    /// Loads configuration. `explicit` is `--config`; otherwise `research.toml`
    /// is searched upward from `cwd`.
    pub fn load(cwd: &Path, explicit: Option<&Path>) -> Result<Config, Error> {
        let config_path = match explicit {
            Some(p) => {
                let p = cwd.join(p);
                if !p.is_file() {
                    return Err(Error::new(format!(
                        "config file not found: {}",
                        p.display()
                    )));
                }
                Some(p)
            }
            None => discover(cwd),
        };
        let (root, parsed) = match &config_path {
            Some(path) => {
                let text = std::fs::read_to_string(path)
                    .map_err(|e| Error::new(format!("cannot read {}: {e}", path.display())))?;
                let parsed: ResearchToml = toml::from_str(&text).map_err(|e| {
                    Error::new(format!("{}: {}", path.display(), e.to_string().trim_end()))
                })?;
                (
                    path.parent()
                        .map_or_else(|| cwd.to_path_buf(), Path::to_path_buf),
                    parsed,
                )
            }
            None => (cwd.to_path_buf(), ResearchToml::default()),
        };
        Config::from_parsed(root, config_path, parsed)
    }

    /// Configuration from TOML text, rooted at `root` (for tests and tools).
    pub fn from_toml(root: &Path, text: &str) -> Result<Config, Error> {
        let parsed: ResearchToml = toml::from_str(text).map_err(|e| Error::new(e.to_string()))?;
        Config::from_parsed(root.to_path_buf(), None, parsed)
    }

    fn from_parsed(
        root: PathBuf,
        config_path: Option<PathBuf>,
        parsed: ResearchToml,
    ) -> Result<Config, Error> {
        let cc = parsed.claimcheck;
        let where_ = config_path
            .as_ref()
            .map_or_else(|| "config".to_string(), |p| p.display().to_string());
        let registry = root.join(
            cc.registry
                .or(parsed.papers.registry)
                .unwrap_or_else(|| PathBuf::from("references.jsonl")),
        );
        let pattern_src: Vec<String> = cc.citations.patterns.unwrap_or_else(|| {
            DEFAULT_CITATION_PATTERNS
                .iter()
                .map(|s| (*s).to_string())
                .collect()
        });
        let mut citations = Vec::new();
        for (i, p) in pattern_src.iter().enumerate() {
            let regex = Regex::new(p).map_err(|e| {
                Error::new(format!(
                    "{where_}: [claimcheck.citations] pattern {}: {e}",
                    i + 1
                ))
            })?;
            let names: Vec<&str> = regex.capture_names().flatten().collect();
            if !names.contains(&"key") && !names.contains(&"keys") {
                return Err(Error::new(format!(
                    "{where_}: [claimcheck.citations] pattern {} needs a named group `key` or `keys`",
                    i + 1
                )));
            }
            citations.push(CitationPattern { regex });
        }
        let mut kinds = Vec::new();
        for (kind, list) in &cc.claims.kinds {
            let re = phrase_regex(list).map_err(|e| {
                Error::new(format!("{where_}: [claimcheck.claims.kinds] {kind}: {e}"))
            })?;
            if let Some(re) = re {
                kinds.push((kind.clone(), re));
            }
        }
        let known = |kind: &str| {
            cc.claims.kinds.contains_key(kind) || cc.claims.number_kind.as_deref() == Some(kind)
        };
        let required_depth = match cc.claims.required_depth {
            Some(map) => {
                if let Some(kind) = map.keys().find(|k| !known(k)) {
                    return Err(Error::new(format!(
                        "{where_}: [claimcheck.claims.required_depth] unknown claim kind `{kind}`"
                    )));
                }
                map
            }
            None => ["result", "method"]
                .into_iter()
                .filter(|k| known(k))
                .map(|k| (k.to_string(), Depth::Method))
                .collect(),
        };
        let comparative = phrase_regex(&cc.uncited.comparative)
            .map_err(|e| Error::new(format!("{where_}: [claimcheck.uncited] comparative: {e}")))?;
        for label in cc.labels.min_depth.keys() {
            if !cc.labels.vocabulary.contains(label) {
                return Err(Error::new(format!(
                    "{where_}: [claimcheck.labels.min_depth] `{label}` is not in the vocabulary"
                )));
            }
        }
        let mut severity = HashMap::new();
        for (id, value) in &cc.severity {
            let rule = Rule::from_id(id).ok_or_else(|| {
                Error::new(format!(
                    "{where_}: [claimcheck.severity] unknown rule `{id}`"
                ))
            })?;
            let value = match value.as_str() {
                "off" => SeverityOverride::Off,
                "info" => SeverityOverride::Set(Severity::Info),
                "warn" => SeverityOverride::Set(Severity::Warn),
                "error" => SeverityOverride::Set(Severity::Error),
                other => {
                    return Err(Error::new(format!(
                        "{where_}: [claimcheck.severity] {id} = `{other}`: expected error, warn, info or off"
                    )));
                }
            };
            severity.insert(rule, value);
        }
        let mut kept_quotes: Vec<KeptQuote> = Vec::new();
        for (i, k) in cc.kept_quote.into_iter().enumerate() {
            let at = format!("{where_}: [[claimcheck.kept_quote]] entry {}", i + 1);
            let relative = !k.file.starts_with('/')
                && k.file.split('/').all(|seg| !matches!(seg, "" | "." | ".."));
            if !relative {
                return Err(Error::new(format!(
                    "{at}: file `{}` must be a relative path below the project root without `.`, `..` or empty segments",
                    k.file
                )));
            }
            let skeleton = crate::normalize::skeleton_str(&k.quote);
            // `check_quote` skips quotations this short, so no entry for one
            // could ever match.
            if skeleton.chars().count() < 4 || !cc.quotes.long_enough(k.quote.chars()) {
                return Err(Error::new(format!(
                    "{at}: quote is too short to be checked as a quotation (min_words, min_cjk_chars, or 4 letters or digits)"
                )));
            }
            let reason = k.reason.trim();
            if reason.is_empty() {
                return Err(Error::new(format!("{at}: reason is empty")));
            }
            if kept_quotes
                .iter()
                .any(|o| o.file == k.file && o.skeleton == skeleton)
            {
                return Err(Error::new(format!(
                    "{at}: the quote is already kept for {}",
                    k.file
                )));
            }
            kept_quotes.push(KeptQuote {
                reason: reason.to_string(),
                file: k.file,
                quote: k.quote,
                skeleton,
            });
        }
        if !(0.0..=1.0).contains(&cc.quotes.error_below)
            || !(0.0..=1.0).contains(&cc.reference_list.title_similarity)
        {
            return Err(Error::new(format!(
                "{where_}: similarity thresholds must be between 0 and 1"
            )));
        }
        Ok(Config {
            paths: cc.paths.iter().map(|p| root.join(p)).collect(),
            exclude: cc.exclude.iter().map(|p| root.join(p)).collect(),
            root,
            config_path,
            registry,
            citations,
            citation_years: CitationYearsConfig {
                exclude_years: cc.citations.exclude_years,
                year_min: cc.citations.year_min,
                year_max: cc.citations.year_max,
            },
            quotes: cc.quotes,
            numbers: cc.numbers,
            claims: Claims {
                kinds,
                required_depth,
                number_kind: cc.claims.number_kind,
                window_chars: cc.claims.window_chars,
            },
            uncited: Uncited {
                comparative,
                links_are_evidence: cc.uncited.links_are_evidence,
            },
            labels: cc.labels,
            reference_list: cc.reference_list,
            paper_notes: cc.paper_notes,
            severity,
            kept_quotes,
        })
    }

    /// Path shown in findings: relative to the project root when inside it.
    pub fn display_path(&self, path: &Path) -> String {
        if let Ok(rel) = path.strip_prefix(&self.root) {
            return rel.to_string_lossy().into_owned();
        }
        if let (Ok(root), Ok(p)) = (self.root.canonicalize(), path.canonicalize())
            && let Ok(rel) = p.strip_prefix(&root)
        {
            return rel.to_string_lossy().into_owned();
        }
        path.to_string_lossy().into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capitalised_may_is_a_month_unless_it_opens_a_question_like_sentence() {
        assert!(has_modal("Results may vary."));
        assert!(has_modal("May we assume 500 runs?"));
        assert!(!has_modal("May 2025 accuracy rose to 87.5%."));
        assert!(!has_modal("In May accuracy rose to 87.5%."));
        let re = phrase_regex(&["outperforms".into()]).unwrap().unwrap();
        assert_eq!(
            asserted_matches(&re, "In May it outperforms BM25.").len(),
            1
        );
        assert!(asserted_matches(&re, "It may outperform or outperforms BM25.").is_empty());
    }

    #[test]
    fn asserted_matches_skip_modals_and_compounds() {
        let re = phrase_regex(&["trained".into(), "fine-tuned".into()])
            .unwrap()
            .unwrap();
        assert_eq!(
            asserted_matches(&re, "The model was trained on news.").len(),
            1
        );
        assert!(asserted_matches(&re, "Outcome-trained agents exist.").is_empty());
        assert!(asserted_matches(&re, "It could be trained later.").is_empty());
        assert_eq!(asserted_matches(&re, "A fine-tuned model.").len(), 1);
    }

    #[test]
    fn asserted_matches_skip_finance_gains_compounds() {
        let re = phrase_regex(&["gains".into(), "gain".into()])
            .unwrap()
            .unwrap();
        // Whitespace-separated finance/tax compound noun phrases are exempted (case-insensitive).
        for phrase in [
            "Lower capital gains taxes encourage trading.",
            "Capital Gains are taxed asymmetrically.",
            "Deferred TAX\tgains reduce turnover.",
            "Realized gains offset short-term losses.",
            "Unrealized GAINS are deferred until sale.",
            "Short-term capital gain rates apply.",
            "After-tax gains compound faster.",
        ] {
            assert!(
                asserted_matches(&re, phrase).is_empty(),
                "expected exemption for: {phrase}"
            );
        }
        // Punctuation-separated pairs and true result-claim uses still trigger.
        for phrase in [
            "For capital, gains remain significant.",
            "With tax; gains exceed benchmarks.",
            "The method yields gains over baselines.",
            "Gains exceed 5% across regimes.",
            "The strategy produces a 3% gain.",
        ] {
            assert_eq!(
                asserted_matches(&re, phrase).len(),
                1,
                "expected trigger for: {phrase}"
            );
        }
    }

    #[test]
    fn defaults_without_file() {
        let c = Config::from_toml(Path::new("/p"), "").unwrap();
        assert_eq!(c.registry, Path::new("/p/references.jsonl"));
        assert_eq!(c.citations.len(), 3);
        assert!(c.citation_years.exclude_years);
        assert_eq!(c.citation_years.year_min, 1000);
        assert_eq!(c.citation_years.year_max, 2100);
        assert_eq!(c.quotes.min_words, 3);
    }

    #[test]
    fn citation_years_config_overrides() {
        let c = Config::from_toml(
            Path::new("/p"),
            "[claimcheck.citations]\nexclude_years = false\nyear_min = 1900\nyear_max = 2000\n",
        )
        .unwrap();
        assert!(!c.citation_years.exclude_years);
        assert_eq!(c.citation_years.year_min, 1900);
        assert_eq!(c.citation_years.year_max, 2000);
    }

    #[test]
    fn registry_precedence() {
        let c = Config::from_toml(
            Path::new("/p"),
            "[papers]\nregistry = \"a.jsonl\"\nother = 1\n",
        )
        .unwrap();
        assert_eq!(c.registry, Path::new("/p/a.jsonl"));
        let c = Config::from_toml(
            Path::new("/p"),
            "[papers]\nregistry = \"a.jsonl\"\n[claimcheck]\nregistry = \"b.jsonl\"\n",
        )
        .unwrap();
        assert_eq!(c.registry, Path::new("/p/b.jsonl"));
    }

    #[test]
    fn rejects_unknown_keys_rules_and_patterns() {
        assert!(Config::from_toml(Path::new("/p"), "[claimcheck]\nregistr = \"x\"\n").is_err());
        let e = Config::from_toml(Path::new("/p"), "[claimcheck.severity]\nnope = \"off\"\n")
            .unwrap_err();
        assert!(e.to_string().contains("unknown rule `nope`"));
        let e = Config::from_toml(
            Path::new("/p"),
            "[claimcheck.citations]\npatterns = ['\\[(\\d+)\\]']\n",
        )
        .unwrap_err();
        assert!(e.to_string().contains("named group"));
    }

    #[test]
    fn phrases_match_whole_words() {
        let re = phrase_regex(&words(&["state of the art", "uses"]))
            .unwrap()
            .unwrap();
        assert!(re.is_match("is State of  the art."));
        assert!(re.is_match("X uses Y"));
        assert!(!re.is_match("X reuses Y"));
    }

    #[test]
    fn cjk_phrases_match_without_spaces() {
        let re = phrase_regex(&words(&["优于", "证明", "uses", "比BM25"]))
            .unwrap()
            .unwrap();
        assert_eq!(re.find("甲本优于乙本。").unwrap().as_str(), "优于");
        assert!(re.is_match("作者证明甲本较早"));
        assert!(re.is_match("甲本 优于 乙本"));
        assert!(!re.is_match("甲本劣于乙本"));
        // A Latin end still needs a word boundary.
        assert!(!re.is_match("X reuses Y"));
        assert!(re.is_match("结果比BM25高"));
        assert!(!re.is_match("结果比BM250高"));
        // A CJK character is a boundary of a Latin end.
        let text = "该方法uses了BM25。";
        let m = re.find(text).unwrap();
        assert_eq!(m.as_str(), "法uses了");
        assert_eq!(keyword_of(&re, text, m), "uses");
        let text = "X uses Y";
        assert_eq!(keyword_of(&re, text, re.find(text).unwrap()), "uses");
        // Kana, the iteration mark and Hangul are CJK ends too.
        let re = phrase_regex(&words(&["様々", "より高い", "보다"]))
            .unwrap()
            .unwrap();
        assert!(re.is_match("結果は様々である"));
        assert!(re.is_match("精度はBM25より高いです"));
        assert!(re.is_match("이것보다높다"));
    }
}
