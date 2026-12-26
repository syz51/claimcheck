//! Markdown documents as blocks of plain text with citation markers.
//!
//! The CommonMark parser yields the visible text of each leaf block
//! (paragraph, list item, heading, table row); code, HTML, images and front
//! matter are dropped. Citation patterns run on the raw Markdown outside
//! LaTeX math spans (`$...$`, `$$...$$`, `\(...\)`, `\[...\]`). Visible
//! characters inside a citation's span collapse into one [`MARK`] character
//! that points at the citation, so every later step sees `text MARK text`
//! with the original byte offset of every character.

use std::sync::LazyLock;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use regex::Regex;

use crate::config::{CitationPattern, CitationYearsConfig};

/// Stands for one citation in block text.
pub const MARK: char = '\u{FFFC}';

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Citation {
    pub keys: Vec<String>,
    /// Visible label when the pattern has a `label` group.
    pub label: Option<String>,
    pub start: usize,
    pub end: usize,
    pub raw: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    ListItem,
    Heading(u8),
    TableRow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PChar {
    pub c: char,
    pub off: u32,
    pub code: bool,
    pub strong: bool,
    /// Inside the text of a link that is not a citation.
    pub link: bool,
    pub cite: Option<u32>,
}

impl PChar {
    fn separator(off: u32) -> PChar {
        PChar {
            c: '\n',
            off,
            code: false,
            strong: false,
            link: false,
            cite: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Block {
    pub kind: BlockKind,
    /// Blockquote this block belongs to (outermost), numbered per document.
    pub quote_group: Option<u32>,
    pub chars: Vec<PChar>,
    /// Links that are not citations.
    pub links: usize,
    /// Number of an ordered-list item.
    pub ordinal: Option<u64>,
    pub in_reference_list: bool,
}

impl Block {
    fn new(kind: BlockKind, quote_group: Option<u32>, ordinal: Option<u64>) -> Block {
        Block {
            kind,
            quote_group,
            chars: Vec::new(),
            links: 0,
            ordinal,
            in_reference_list: false,
        }
    }

    pub fn is_prose(&self) -> bool {
        matches!(self.kind, BlockKind::Paragraph | BlockKind::ListItem)
    }

    /// Citation indexes in `start..end`, in order, without repeats.
    pub fn cites_in(&self, start: usize, end: usize) -> Vec<u32> {
        let mut out = Vec::new();
        for p in &self.chars[start..end] {
            if let Some(c) = p.cite
                && !out.contains(&c)
            {
                out.push(c);
            }
        }
        out
    }

    /// Whether `start..end` holds the visible text of a link that is not a
    /// citation.
    pub fn has_link(&self, start: usize, end: usize) -> bool {
        self.chars[start..end].iter().any(|p| p.link)
    }

    /// Visible text of `start..end` without citation markers, with a map from
    /// each byte of the returned string to its index in `chars`.
    pub fn text(&self, start: usize, end: usize) -> (String, Vec<usize>) {
        let mut s = String::with_capacity(end - start);
        let mut map = Vec::with_capacity(end - start);
        for (i, p) in self.chars[start..end].iter().enumerate() {
            if p.c == MARK {
                continue;
            }
            s.push(p.c);
            map.resize(s.len(), start + i);
        }
        (s, map)
    }

    /// Like [`Block::text`], but also without the text of non-citation links
    /// (for example `[A12 method audit](notes.md)`), which labels a pointer
    /// rather than stating a claim.
    pub fn claim_text(&self, start: usize, end: usize) -> (String, Vec<usize>) {
        let mut s = String::with_capacity(end - start);
        let mut map = Vec::with_capacity(end - start);
        for (i, p) in self.chars[start..end].iter().enumerate() {
            if p.c == MARK || p.link {
                continue;
            }
            s.push(p.c);
            map.resize(s.len(), start + i);
        }
        (s, map)
    }

    pub fn first_offset(&self) -> usize {
        self.chars
            .iter()
            .find(|p| !p.c.is_whitespace())
            .or(self.chars.first())
            .map_or(0, |p| p.off as usize)
    }
}

/// A sentence (prose) or a whole heading or table row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub start: usize,
    pub end: usize,
    pub cites: Vec<u32>,
}

pub struct Doc {
    pub src: String,
    line_starts: Vec<usize>,
    pub citations: Vec<Citation>,
    pub blocks: Vec<Block>,
}

static PANDOC_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"@([\p{L}\p{N}_][\p{L}\p{N}_:.#$%&+?<>~/-]*)").expect("valid regex")
});

/// Splits the text of a `keys` group into keys: `@key` tokens when present,
/// otherwise comma- or semicolon-separated items with numeric ranges expanded.
pub fn parse_keys(s: &str) -> Vec<String> {
    if s.contains('@') {
        return PANDOC_KEY
            .captures_iter(s)
            .map(|c| c[1].trim_end_matches(['.', ':', ',', ';', '?']).to_string())
            .filter(|k| !k.is_empty())
            .collect();
    }
    let mut out = Vec::new();
    for part in s.split([',', ';']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let range = part.split_once(['-', '\u{2013}']).and_then(|(a, b)| {
            let a: u64 = a.trim().parse().ok()?;
            let b: u64 = b.trim().parse().ok()?;
            (b >= a && b - a <= 200).then_some((a, b))
        });
        match range {
            Some((a, b)) => out.extend((a..=b).map(|n| n.to_string())),
            None => out.push(part.to_string()),
        }
    }
    out
}

static NUMBER_INTERVAL: LazyLock<Regex> = LazyLock::new(|| {
    let n = r"[-\x{2212}]?\d{1,3}(?:,\d{3})+";
    Regex::new(&format!(r"^\s*{n}(?:\s*,\s+{n})+\s*$")).expect("valid regex")
});

/// True when a `keys` group is an interval of thousands-formatted numbers,
/// such as the confidence interval in `[118,900, 188,900]`: every item has
/// thousands separators, and a comma plus whitespace separates the items.
/// Citation lists such as `[487,598]` or `[323,579–583,590]` have no space
/// after their commas, so they stay citations.
fn is_number_interval(keys: &str) -> bool {
    NUMBER_INTERVAL.is_match(keys)
}

fn is_four_digit_year(s: &str, year_min: u64, year_max: u64) -> bool {
    if s.len() != 4 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    s.parse::<u64>()
        .is_ok_and(|v| (year_min..=year_max).contains(&v))
}

fn is_year_key(key: &str, year_min: u64, year_max: u64) -> bool {
    if is_four_digit_year(key, year_min, year_max) {
        return true;
    }
    // `parse_keys` leaves ranges wider than 200 (such as `[1644-1911]`) unexpanded.
    if let Some((a, b)) = key.split_once(['-', '\u{2013}']) {
        let (a, b) = (a.trim(), b.trim());
        if is_four_digit_year(a, year_min, year_max)
            && is_four_digit_year(b, year_min, year_max)
            && let (Ok(av), Ok(bv)) = (a.parse::<u64>(), b.parse::<u64>())
        {
            return av <= bv;
        }
    }
    false
}

/// True when a matched citation is a plain bracketed four-digit year or year
/// range (such as `[1835]` or `[1573-1620]`) in `cfg.year_min..=cfg.year_max`
/// whose keys are all absent from the registry.
pub fn is_bracketed_year(
    c: &Citation,
    cfg: &CitationYearsConfig,
    has_key: impl Fn(&str) -> bool,
) -> bool {
    if !cfg.exclude_years || c.label.is_some() || c.keys.is_empty() {
        return false;
    }
    let Some(inner) = c.raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return false;
    };
    if !inner.chars().all(|ch| {
        ch.is_ascii_digit() || ch.is_whitespace() || matches!(ch, ',' | ';' | '-' | '\u{2013}')
    }) {
        return false;
    }
    if c.keys.iter().any(|k| has_key(k)) {
        return false;
    }
    c.keys
        .iter()
        .all(|k| is_year_key(k, cfg.year_min, cfg.year_max))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MathOpen {
    Dollar { start: usize, depth: usize },
    DoubleDollar(usize),
    Paren { start: usize, depth: usize },
    Bracket(usize),
}

fn is_escaped(src: &str, pos: usize) -> bool {
    src.as_bytes()[..pos]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count()
        % 2
        == 1
}

/// True when `gap` contains a blank line (a line of only whitespace or
/// blockquote `>` markers strictly between two newlines).
fn has_blank_line(gap: &str) -> bool {
    let mut lines = gap.split('\n');
    lines.next();
    let Some(mut prev) = lines.next() else {
        return false;
    };
    for next in lines {
        if prev
            .bytes()
            .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'>'))
        {
            return true;
        }
        prev = next;
    }
    false
}

/// True when an unescaped `\]` appears in `src[after_open..]` before the next
/// blank line or another unescaped `\[`. Keeps an unclosed escaped `\[foo]`
/// from swallowing later inline math in the same paragraph.
fn has_closing_bracket_before_blank(src: &str, after_open: usize) -> bool {
    let bytes = src.as_bytes();
    let mut i = after_open;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                let mut j = i + 1;
                while j < bytes.len() && matches!(bytes[j], b' ' | b'\t' | b'\r' | b'>') {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'\n' {
                    return false;
                }
                i += 1;
            }
            b'[' if is_escaped(src, i) => return false,
            b']' if is_escaped(src, i) => return true,
            _ => i += 1,
        }
    }
    false
}

fn can_open_inline_dollar(src: &str, pos: usize) -> bool {
    src[pos + 1..]
        .chars()
        .next()
        .is_some_and(|c| !c.is_whitespace())
}

fn can_close_inline_dollar(src: &str, pos: usize) -> bool {
    let Some(prev) = src[..pos].chars().next_back() else {
        return false;
    };
    if prev.is_whitespace()
        || crate::normalize::is_cjk(prev)
        || matches!(
            prev,
            '(' | '"'
                | '（'
                | '“'
                | '‘'
                | '「'
                | '『'
                | '【'
                | '《'
                | '«'
                | '—'
                | '–'
                | '，'
                | '。'
                | '、'
                | '：'
                | '；'
        )
    {
        return false;
    }
    let next = src[pos + 1..].chars().next();
    if next.is_some_and(|c| c.is_ascii_digit() || c == '\\') {
        return false;
    }
    // Wrapper delimiters (`*$x$*`, `'$x$'`, `[$x$]`, `-$x$`) immediately
    // before an opening `$` followed by non-whitespace are not closing `$`s,
    // while math endings (`$f'$`, `$a^*$`, `$0^-$`) still close.
    if matches!(prev, '*' | '_' | '~' | '\'' | '[' | '-')
        && next.is_some_and(|c| !c.is_whitespace())
    {
        let before_run = src[..pos]
            .trim_end_matches(['*', '_', '~', '\'', '[', '-'])
            .chars()
            .next_back();
        if before_run.is_none_or(|c| {
            c.is_whitespace()
                || crate::normalize::is_cjk(c)
                || matches!(
                    c,
                    '(' | '"'
                        | '（'
                        | '“'
                        | '‘'
                        | '「'
                        | '『'
                        | '【'
                        | '《'
                        | '«'
                        | '—'
                        | '–'
                        | ','
                        | ';'
                        | ':'
                        | '，'
                        | '。'
                        | '、'
                        | '：'
                        | '；'
                        | ']'
                        | ')'
                )
        }) {
            return false;
        }
    }
    true
}

/// Byte spans of LaTeX math (`$...$`, `$$...$$`, `\(...\)`, `\[...\]`) in
/// visible Markdown text, ignoring code spans, code blocks, HTML, front
/// matter, images, link URLs and escaped `\$`.
///
/// Inline `$...$` follows Pandoc-style boundary checks so currency amounts
/// such as `$5 [1] and $10 [2]` do not swallow prose between them. Returned
/// spans are sorted and non-overlapping.
fn find_math_spans(
    src: &str,
    events: &[(Event<'_>, std::ops::Range<usize>)],
) -> Vec<(usize, usize)> {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut open: Option<MathOpen> = None;
    let mut skip: usize = 0;
    // Tracks `Tag::Strong` and `Tag::Link` nesting only — not `Tag::Emphasis`
    // or `Tag::Strikethrough`, since CommonMark pairs math operators (`*`, `_`,
    // `~~`) across separate math spans.
    let mut depth: usize = 0;
    let mut last_leaf_end: usize = 0;
    let mut after_inline_html = false;

    let open_paren = |open: &mut Option<MathOpen>, start: usize, depth: usize| {
        if matches!(
            open,
            None | Some(MathOpen::Dollar { .. } | MathOpen::Paren { .. })
        ) {
            *open = Some(MathOpen::Paren { start, depth });
        }
    };
    let close_paren = |open: &mut Option<MathOpen>, spans: &mut Vec<(usize, usize)>, end: usize| {
        if let Some(MathOpen::Paren { start, .. }) = *open {
            spans.push((start, end));
            *open = None;
        }
    };
    let open_bracket = |open: &mut Option<MathOpen>, start: usize, after_open: usize| {
        if !matches!(open, Some(MathOpen::DoubleDollar(_)))
            && has_closing_bracket_before_blank(src, after_open)
        {
            *open = Some(MathOpen::Bracket(start));
        }
    };
    let close_bracket =
        |open: &mut Option<MathOpen>, spans: &mut Vec<(usize, usize)>, end: usize| {
            if let Some(MathOpen::Bracket(start)) = *open {
                spans.push((start, end));
                *open = None;
            }
        };

    for (event, range) in events {
        if skip > 0 {
            match event {
                Event::Start(
                    Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::MetadataBlock(_) | Tag::Image { .. },
                ) => skip += 1,
                Event::End(
                    TagEnd::CodeBlock
                    | TagEnd::HtmlBlock
                    | TagEnd::MetadataBlock(_)
                    | TagEnd::Image,
                ) => skip -= 1,
                _ => {}
            }
            continue;
        }
        let is_leaf = matches!(
            event,
            Event::Text(_)
                | Event::Code(_)
                | Event::SoftBreak
                | Event::HardBreak
                | Event::InlineHtml(_)
                | Event::Html(_)
        );
        if is_leaf {
            if range.start > last_leaf_end && has_blank_line(&src[last_leaf_end..range.start]) {
                open = None;
                after_inline_html = false;
            }
            last_leaf_end = range.end;
        }
        match event {
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::MetadataBlock(_)) => {
                open = None;
                depth = 0;
                after_inline_html = false;
                skip = 1;
            }
            Event::Start(Tag::Image { .. }) => {
                skip = 1;
            }
            Event::Start(Tag::Heading { .. } | Tag::TableCell)
            | Event::End(TagEnd::Heading(_) | TagEnd::TableCell)
            | Event::Rule => {
                open = None;
                depth = 0;
                after_inline_html = false;
            }
            Event::Start(Tag::Paragraph | Tag::Item | Tag::BlockQuote(_) | Tag::Table(_))
            | Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::BlockQuote(_)) => {
                if matches!(open, Some(MathOpen::Dollar { .. } | MathOpen::Paren { .. })) {
                    open = None;
                }
                after_inline_html = false;
            }
            Event::Start(Tag::Strong | Tag::Link { .. }) => {
                depth += 1;
            }
            Event::End(TagEnd::Strong | TagEnd::Link) => {
                depth = depth.saturating_sub(1);
                if matches!(
                    open,
                    Some(MathOpen::Dollar { depth: d, .. } | MathOpen::Paren { depth: d, .. })
                        if depth < d
                ) {
                    open = None;
                }
            }
            Event::InlineHtml(_) => {
                after_inline_html = true;
            }
            Event::Code(_) | Event::SoftBreak | Event::HardBreak | Event::Html(_) => {
                after_inline_html = false;
            }
            Event::Text(text) => {
                let preceded_by_html = after_inline_html;
                after_inline_html = false;
                let raw = src.get(range.clone());
                if raw != Some(text.as_ref()) {
                    // HTML entities (such as `&#36;`) are never math delimiters;
                    // also handle backslash escapes if the parser includes `\` in `range`.
                    match raw {
                        Some(r"\(") => open_paren(&mut open, range.start, depth),
                        Some(r"\)") => close_paren(&mut open, &mut spans, range.end),
                        Some(r"\[") => open_bracket(&mut open, range.start, range.end),
                        Some(r"\]") => close_bracket(&mut open, &mut spans, range.end),
                        _ => {}
                    }
                    continue;
                }
                let bytes = text.as_bytes();
                let mut i = 0;
                while i < bytes.len() {
                    let pos = range.start + i;
                    match bytes[i] {
                        b'(' if is_escaped(src, pos) => {
                            open_paren(&mut open, pos - 1, depth);
                            i += 1;
                        }
                        b')' if is_escaped(src, pos) => {
                            close_paren(&mut open, &mut spans, pos + 1);
                            i += 1;
                        }
                        b'[' if is_escaped(src, pos) => {
                            open_bracket(&mut open, pos - 1, pos + 1);
                            i += 1;
                        }
                        b']' if is_escaped(src, pos) => {
                            close_bracket(&mut open, &mut spans, pos + 1);
                            i += 1;
                        }
                        b'$' => {
                            if is_escaped(src, pos) {
                                i += 1;
                                continue;
                            }
                            let run_start = i;
                            while i < bytes.len() && bytes[i] == b'$' {
                                i += 1;
                            }
                            let run = i - run_start;
                            if run >= 3 {
                                continue;
                            }
                            if run == 2 {
                                match open {
                                    Some(MathOpen::DoubleDollar(start)) => {
                                        spans.push((start, pos + 2));
                                        open = None;
                                    }
                                    None
                                    | Some(MathOpen::Dollar { .. } | MathOpen::Paren { .. }) => {
                                        open = Some(MathOpen::DoubleDollar(pos));
                                    }
                                    Some(MathOpen::Bracket(_)) => {}
                                }
                            } else {
                                match open {
                                    None => {
                                        if can_open_inline_dollar(src, pos) {
                                            open = Some(MathOpen::Dollar { start: pos, depth });
                                        }
                                    }
                                    Some(MathOpen::Dollar { start, depth: d }) => {
                                        let html_boundary = run_start == 0 && preceded_by_html;
                                        if depth == d
                                            && !html_boundary
                                            && can_close_inline_dollar(src, pos)
                                        {
                                            spans.push((start, pos + 1));
                                            open = None;
                                        } else if can_open_inline_dollar(src, pos) {
                                            open = Some(MathOpen::Dollar { start: pos, depth });
                                        } else {
                                            open = None;
                                        }
                                    }
                                    Some(
                                        MathOpen::DoubleDollar(_)
                                        | MathOpen::Paren { .. }
                                        | MathOpen::Bracket(_),
                                    ) => {}
                                }
                            }
                        }
                        _ => i += 1,
                    }
                }
            }
            _ => {}
        }
    }
    spans
}

fn overlaps_span(spans: &[(usize, usize)], start: usize, end: usize) -> bool {
    let i = spans.partition_point(|&(_, e)| e <= start);
    spans.get(i).is_some_and(|&(s, _)| s < end)
}

fn find_citations(
    src: &str,
    patterns: &[CitationPattern],
    math: &[(usize, usize)],
    keep: impl Fn(&Citation) -> bool,
) -> Vec<Citation> {
    let mut found: Vec<Citation> = Vec::new();
    for p in patterns {
        for caps in p.regex.captures_iter(src) {
            let Some(span) = caps.name("cite").or_else(|| caps.get(0)) else {
                continue;
            };
            // `[3](url)` is an inline link. The label of a reference-style link
            // (`[text][3]`) never reaches the visible text, so it never becomes a marker.
            if src[span.end()..].starts_with('(') {
                continue;
            }
            if overlaps_span(math, span.start(), span.end()) {
                continue;
            }
            let keys = match (caps.name("key"), caps.name("keys")) {
                (Some(k), _) => vec![k.as_str().trim().to_string()],
                (None, Some(k)) if is_number_interval(k.as_str()) => continue,
                (None, Some(k)) => parse_keys(k.as_str()),
                (None, None) => continue,
            };
            if keys.is_empty() || keys.iter().any(String::is_empty) {
                continue;
            }
            if found
                .iter()
                .any(|c| c.start < span.end() && span.start() < c.end)
            {
                continue;
            }
            let cite = Citation {
                keys,
                label: caps.name("label").map(|m| m.as_str().to_string()),
                start: span.start(),
                end: span.end(),
                raw: span.as_str().to_string(),
            };
            if !keep(&cite) {
                continue;
            }
            found.push(cite);
        }
    }
    found.sort_by_key(|c| c.start);
    found
}

struct Builder<'a> {
    src: &'a str,
    citations: &'a [Citation],
    blocks: Vec<Block>,
    cur: Option<Block>,
    quote_depth: usize,
    quote_group: u32,
    skip: usize,
    strong: usize,
    lists: Vec<Option<u64>>,
    /// For each open link: whether it is a non-citation link.
    link_stack: Vec<bool>,
}

impl Builder<'_> {
    fn group(&self) -> Option<u32> {
        (self.quote_depth > 0).then_some(self.quote_group)
    }

    fn flush(&mut self) {
        if let Some(b) = self.cur.take()
            && b.chars.iter().any(|p| !p.c.is_whitespace())
        {
            self.blocks.push(b);
        }
    }

    fn open(&mut self, kind: BlockKind, ordinal: Option<u64>) {
        self.flush();
        self.cur = Some(Block::new(kind, self.group(), ordinal));
    }

    fn ensure_open(&mut self) -> &mut Block {
        if self.cur.is_none() {
            self.cur = Some(Block::new(BlockKind::Paragraph, self.group(), None));
        }
        self.cur.as_mut().expect("block is open")
    }

    fn citation_at(&self, off: usize) -> Option<u32> {
        let i = self.citations.partition_point(|c| c.end <= off);
        let c = self.citations.get(i)?;
        (c.start <= off).then_some(i as u32)
    }

    fn push_text(&mut self, text: &str, range: std::ops::Range<usize>, code: bool) {
        let linear = self.src.get(range.clone()) == Some(text);
        let strong = self.strong > 0;
        let link = self.link_stack.contains(&true);
        let cites: Vec<Option<u32>> = text
            .char_indices()
            .map(|(i, _)| {
                if code {
                    None
                } else {
                    self.citation_at(if linear { range.start + i } else { range.start })
                }
            })
            .collect();
        let block = self.ensure_open();
        for ((i, c), cite) in text.char_indices().zip(cites) {
            let off = if linear { range.start + i } else { range.start };
            let off = u32::try_from(off).unwrap_or(u32::MAX);
            if let Some(ci) = cite {
                if block.chars.last().and_then(|p| p.cite) != Some(ci) {
                    block.chars.push(PChar {
                        c: MARK,
                        off,
                        code: false,
                        strong,
                        link: false,
                        cite: Some(ci),
                    });
                }
                continue;
            }
            block.chars.push(PChar {
                c,
                off,
                code,
                strong,
                link,
                cite: None,
            });
        }
    }

    fn event(&mut self, event: Event<'_>, range: std::ops::Range<usize>) {
        match event {
            Event::Start(tag) => self.start(tag, range),
            Event::End(tag) => self.end(tag),
            _ if self.skip > 0 => {}
            Event::Text(t) => self.push_text(&t, range, false),
            Event::Code(t) => self.push_text(&t, range, true),
            Event::SoftBreak | Event::HardBreak => {
                let off = u32::try_from(range.start).unwrap_or(u32::MAX);
                self.ensure_open().chars.push(PChar::separator(off));
            }
            Event::Rule => self.flush(),
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>, range: std::ops::Range<usize>) {
        if self.skip > 0 {
            if matches!(
                tag,
                Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::MetadataBlock(_) | Tag::Image { .. }
            ) {
                self.skip += 1;
            }
            return;
        }
        match tag {
            Tag::Paragraph => {
                let keep = self.cur.as_ref().is_some_and(|b| {
                    b.kind == BlockKind::ListItem && b.chars.iter().all(|p| p.c.is_whitespace())
                });
                if !keep {
                    self.open(BlockKind::Paragraph, None);
                }
            }
            Tag::Heading { level, .. } => self.open(BlockKind::Heading(level as u8), None),
            Tag::BlockQuote(_) => {
                self.flush();
                if self.quote_depth == 0 {
                    self.quote_group += 1;
                }
                self.quote_depth += 1;
            }
            Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::MetadataBlock(_) => {
                self.flush();
                self.skip += 1;
            }
            Tag::Image { .. } => self.skip += 1,
            Tag::List(first) => {
                self.flush();
                self.lists.push(first);
            }
            Tag::Item => {
                let ordinal = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        let v = *n;
                        *n += 1;
                        Some(v)
                    }
                    _ => None,
                };
                self.open(BlockKind::ListItem, ordinal);
            }
            Tag::TableHead | Tag::TableRow => self.open(BlockKind::TableRow, None),
            Tag::Table(_) | Tag::FootnoteDefinition(_) => self.flush(),
            Tag::Strong => self.strong += 1,
            Tag::Link { .. } => {
                let plain = self.citation_at(range.start).is_none();
                if plain {
                    self.ensure_open().links += 1;
                }
                self.link_stack.push(plain);
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        if self.skip > 0 {
            if matches!(
                tag,
                TagEnd::CodeBlock | TagEnd::HtmlBlock | TagEnd::MetadataBlock(_) | TagEnd::Image
            ) {
                self.skip -= 1;
            }
            return;
        }
        match tag {
            TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::Item
            | TagEnd::TableHead
            | TagEnd::TableRow => {
                self.flush();
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::TableCell => {
                if let Some(b) = self.cur.as_mut() {
                    let off = b.chars.last().map_or(0, |p| p.off);
                    b.chars.push(PChar::separator(off));
                }
            }
            TagEnd::Strong => self.strong = self.strong.saturating_sub(1),
            TagEnd::Link => {
                self.link_stack.pop();
            }
            _ => {}
        }
    }
}

fn heading_key(s: &str) -> String {
    s.trim().trim_end_matches([':', '：']).trim().to_lowercase()
}

/// For each block, whether it lies in the section of one of `headings`:
/// after a heading whose text matches one of them (case-insensitive, any
/// level, a trailing colon ignored), up to the next heading of the same or a
/// higher level. Headings themselves are not in a section.
fn under_headings(blocks: &[Block], headings: &[String]) -> Vec<bool> {
    let headings: Vec<String> = headings.iter().map(|h| heading_key(h)).collect();
    let mut section: Option<u8> = None;
    blocks
        .iter()
        .map(|block| {
            let BlockKind::Heading(level) = block.kind else {
                return section.is_some();
            };
            let (text, _) = block.text(0, block.chars.len());
            if headings.contains(&heading_key(&text)) {
                section = Some(level);
            } else if section.is_some_and(|l| level <= l) {
                section = None;
            }
            false
        })
        .collect()
}

impl Doc {
    pub fn parse(src: String, patterns: &[CitationPattern], reference_headings: &[String]) -> Doc {
        Self::parse_with_filter(src, patterns, reference_headings, |_| true)
    }

    pub fn parse_with_filter(
        src: String,
        patterns: &[CitationPattern],
        reference_headings: &[String],
        keep_citation: impl Fn(&Citation) -> bool,
    ) -> Doc {
        let mut line_starts = vec![0];
        line_starts.extend(src.match_indices('\n').map(|(i, _)| i + 1));
        let opts = Options::ENABLE_TABLES
            | Options::ENABLE_FOOTNOTES
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
        let events: Vec<(Event<'_>, std::ops::Range<usize>)> =
            Parser::new_ext(&src, opts).into_offset_iter().collect();
        let math = find_math_spans(&src, &events);
        let citations = find_citations(&src, patterns, &math, keep_citation);
        let mut b = Builder {
            src: &src,
            citations: &citations,
            blocks: Vec::new(),
            cur: None,
            quote_depth: 0,
            quote_group: 0,
            skip: 0,
            strong: 0,
            lists: Vec::new(),
            link_stack: Vec::new(),
        };
        for (event, range) in events {
            b.event(event, range);
        }
        b.flush();
        let mut blocks = b.blocks;
        let in_list = under_headings(&blocks, reference_headings);
        for (block, inside) in blocks.iter_mut().zip(in_list) {
            block.in_reference_list = inside;
        }
        Doc {
            src,
            line_starts,
            citations,
            blocks,
        }
    }

    /// For each block, whether it lies in the section of one of `headings`;
    /// sections are found as for reference lists.
    pub fn under_headings(&self, headings: &[String]) -> Vec<bool> {
        under_headings(&self.blocks, headings)
    }

    /// 1-based line of a byte offset.
    pub fn line_of(&self, off: usize) -> usize {
        self.line_starts.partition_point(|s| *s <= off)
    }
}

const ABBREVIATIONS: &[&str] = &[
    "e.g", "i.e", "et al", "al", "vs", "cf", "fig", "figs", "sec", "secs", "eq", "eqs", "no",
    "nos", "vol", "pp", "p", "ch", "approx", "resp", "incl", "dr", "mr", "ms", "mrs", "prof", "st",
    "jr", "ref", "refs", "tab", "app", "est", "ca", "viz",
];

/// Mathematical locator abbreviations (`Prop. 8.18`, `Rem. 8.10`, `Thm. 1.3`).
/// Only suppress a sentence break when immediately followed by whitespace and a
/// digit, so ordinary words like `REM.` or `props.[1]` still end sentences.
const LOCATOR_ABBREVIATIONS: &[&str] = &[
    "thm", "thms", "lem", "lems", "prop", "props", "cor", "cors", "def", "defs", "rem", "rems",
    "hyp", "hyps", "conj", "conjs", "obs",
];

fn is_closing(c: char) -> bool {
    matches!(
        c,
        '"' | '\'' | ')' | ']' | '”' | '’' | '」' | '』' | '）' | '»'
    )
}

/// Sentences of a prose block, or the whole block for headings and table rows.
pub fn units(block: &Block) -> Vec<Unit> {
    let chars = &block.chars;
    let n = chars.len();
    let make = |s: usize, e: usize| Unit {
        start: s,
        end: e,
        cites: block.cites_in(s, e),
    };
    if !block.is_prose() {
        return vec![make(0, n)];
    }
    let mut out: Vec<Unit> = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < n {
        let c = chars[i].c;
        let boundary = if chars[i].code {
            false
        } else if matches!(c, '。' | '！' | '？') {
            true
        } else if matches!(c, '!' | '?' | '.') {
            let mut j = i + 1;
            while j < n && is_closing(chars[j].c) {
                j += 1;
            }
            // A citation may sit between the stop and the space: "pipeline.[2] Next".
            let mut k = j;
            while k < n && chars[k].c == MARK {
                k += 1;
            }
            let spaced = k == n || chars[k].c.is_whitespace();
            let next = chars[j..]
                .iter()
                .map(|p| p.c)
                .find(|c| !c.is_whitespace() && *c != MARK);
            spaced
                && next.is_none_or(|c| !c.is_lowercase())
                && (c != '.' || !abbreviation_before(chars, i))
        } else {
            false
        };
        if boundary {
            let mut j = i + 1;
            while j < n && is_closing(chars[j].c) {
                j += 1;
            }
            // Citations right after a full stop belong to the sentence it ends.
            let mut k = j;
            while k < n && (chars[k].c.is_whitespace() || chars[k].c == MARK) {
                k += 1;
            }
            if k == n || chars[j..k].iter().any(|p| p.c == MARK) {
                j = k;
            }
            out.push(make(start, j));
            start = j;
            i = j;
            continue;
        }
        i += 1;
    }
    if start < n {
        out.push(make(start, n));
    }
    out.retain(|u| {
        chars[u.start..u.end].iter().any(|p| p.c.is_alphanumeric()) || !u.cites.is_empty()
    });
    out
}

fn abbreviation_before(chars: &[PChar], dot: usize) -> bool {
    let mut s = dot;
    while s > 0 && !chars[s - 1].c.is_whitespace() && !matches!(chars[s - 1].c, '(' | '[' | MARK) {
        s -= 1;
    }
    let word: String = chars[s..dot]
        .iter()
        .flat_map(|p| p.c.to_lowercase())
        .collect();
    if word.chars().count() == 1 && word.chars().all(char::is_alphabetic) {
        return true; // an initial such as "J. Smith"
    }
    if word.ends_with('.') || word.is_empty() {
        return false;
    }
    if ABBREVIATIONS.contains(&word.as_str()) {
        return true;
    }
    if LOCATOR_ABBREVIATIONS.contains(&word.as_str()) {
        let next_direct = chars[dot + 1..]
            .iter()
            .map(|p| p.c)
            .find(|c| !c.is_whitespace());
        if next_direct.is_some_and(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    // "et al."
    word == "al"
}

/// Character ranges (content, without the marks) of quotations in a block.
/// Quotations nested in another quotation are dropped.
pub fn quotes(block: &Block) -> Vec<(usize, usize)> {
    let chars = &block.chars;
    let n = chars.len();
    let alnum = |i: Option<usize>| {
        i.and_then(|i| chars.get(i))
            .is_some_and(|p| p.c.is_alphanumeric())
    };
    let mut found: Vec<(usize, usize)> = Vec::new();
    let mut curly: Vec<usize> = Vec::new();
    let mut single: Vec<usize> = Vec::new();
    let mut cjk: Vec<(char, usize)> = Vec::new();
    let mut straight: Option<usize> = None;
    for i in 0..n {
        if chars[i].code {
            continue;
        }
        let prev = i.checked_sub(1);
        match chars[i].c {
            '“' => curly.push(i),
            '”' => {
                if let Some(s) = curly.pop() {
                    found.push((s + 1, i));
                }
            }
            '‘' if !alnum(prev) => single.push(i),
            '’' if !alnum(Some(i + 1)) => {
                if let Some(s) = single.pop() {
                    found.push((s + 1, i));
                }
            }
            '「' | '『' | '«' => cjk.push((chars[i].c, i)),
            c @ ('」' | '』' | '»') => {
                let open = match c {
                    '」' => '「',
                    '』' => '『',
                    _ => '«',
                };
                if let Some(pos) = cjk.iter().rposition(|(o, _)| *o == open) {
                    let (_, s) = cjk[pos];
                    cjk.truncate(pos);
                    found.push((s + 1, i));
                }
            }
            '"' => match straight {
                None if !alnum(prev) && chars.get(i + 1).is_some_and(|p| !p.c.is_whitespace()) => {
                    straight = Some(i)
                }
                Some(s) if prev.is_some_and(|p| !chars[p].c.is_whitespace()) => {
                    found.push((s + 1, i));
                    straight = None;
                }
                _ => {}
            },
            _ => {}
        }
    }
    found.sort_unstable();
    let all = found.clone();
    found.retain(|&(s, e)| {
        !all.iter()
            .any(|&(s2, e2)| (s2, e2) != (s, e) && s2 <= s && e <= e2)
    });
    found
}

/// A leading `Label:` of a block: the label text and whether it is bold.
pub fn leading_label(block: &Block) -> Option<(String, bool)> {
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*([^\s:：][^:：\n]{0,40}?)\s*[:：](?:\s|$)").expect("valid regex")
    });
    let (text, map) = block.text(0, block.chars.len());
    let caps = LABEL.captures(&text)?;
    let m = caps.get(1)?;
    let strong = block.chars[map[m.start()]].strong;
    Some((m.as_str().trim().to_string(), strong))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::path::Path;

    fn doc(src: &str) -> Doc {
        let cfg = Config::from_toml(Path::new("/p"), "").unwrap();
        Doc::parse(
            src.to_string(),
            &cfg.citations,
            &cfg.reference_list.headings,
        )
    }

    fn unit_texts(d: &Doc, b: usize) -> Vec<String> {
        units(&d.blocks[b])
            .iter()
            .map(|u| d.blocks[b].text(u.start, u.end).0.trim().to_string())
            .collect()
    }

    #[test]
    fn citation_patterns() {
        let d = doc(
            "A [87](references.md#reference-87) and [3, 5–7] and [@smith2020; @doe:x]. See [x](http://e.com) and [2](u).\n\n```\n[9]\n```\n",
        );
        let keys: Vec<Vec<String>> = d.citations.iter().map(|c| c.keys.clone()).collect();
        assert_eq!(
            keys,
            vec![
                vec!["87".to_string()],
                vec!["3", "5", "6", "7"]
                    .into_iter()
                    .map(String::from)
                    .collect(),
                vec!["smith2020".to_string(), "doe:x".to_string()],
                vec!["9".to_string()]
            ]
        );
        // The fenced [9] never reaches block text.
        let marks: usize = d
            .blocks
            .iter()
            .flat_map(|b| &b.chars)
            .filter(|p| p.c == MARK)
            .count();
        assert_eq!(marks, 3);
        assert_eq!(d.blocks[0].links, 2);
    }

    #[test]
    fn number_intervals_are_not_citations() {
        // The default `[N]` pattern matches these items, so they reach the interval rule.
        let d = doc(
            "| Context tokens per question, mean [95% CI] | 153,900 [118,900, 188,900] | 101,500 [87,700, 115,400] |\n\nAlso [14,500, 90,300].\n",
        );
        assert!(d.citations.is_empty(), "{:?}", d.citations);
        // Signed or zero-led groups never match the default pattern; a looser
        // custom pattern reaches the rule with them, and its plain keys still cite.
        let cfg = Config::from_toml(
            Path::new("/p"),
            "[claimcheck.citations]\npatterns = ['\\[(?P<keys>[-\\x{2212}\\d][-\\x{2212}\\d, ]*)\\]']\n",
        )
        .unwrap();
        let d = Doc::parse(
            "A [−90,300, −14,500], [-1,000, 2,000] and [1,234,567, 2,000,000]; cite [0, 12].\n"
                .to_string(),
            &cfg.citations,
            &cfg.reference_list.headings,
        );
        let keys: Vec<Vec<String>> = d.citations.iter().map(|c| c.keys.clone()).collect();
        assert_eq!(keys, [vec!["0".to_string(), "12".to_string()]]);
        for s in [
            "118,900, 188,900",
            "−90,300, −14,500",
            "-1,000, 2,000",
            " 1,234,567 , 2,000,000 ",
        ] {
            assert!(is_number_interval(s), "{s}");
        }
        for s in [
            "487,598",
            "118,900",
            "118,900,188,900",
            "3, 5-7",
            "1,234, 56",
            "12, 34",
            "1,2345, 6,789",
        ] {
            assert!(!is_number_interval(s), "{s}");
        }
    }

    #[test]
    fn citation_lists_with_three_digit_keys_stay_citations() {
        let d = doc("See [487,598], [180,695], [323,579–583,590], [3, 5-7] and [3; p. 4].\n");
        let keys: Vec<Vec<String>> = d.citations.iter().map(|c| c.keys.clone()).collect();
        let want: Vec<Vec<&str>> = vec![
            vec!["487", "598"],
            vec!["180", "695"],
            vec!["323", "579", "580", "581", "582", "583", "590"],
            vec!["3", "5", "6", "7"],
            vec!["3"],
        ];
        assert_eq!(keys, want);
    }

    #[test]
    fn adjacent_bare_citations_and_reference_links() {
        let d = doc(
            "Prior [87][174] work; see [the docs][1] and [0, 0].\n\n[1]: https://example.com\n",
        );
        let used: Vec<Vec<String>> = d.blocks[0]
            .chars
            .iter()
            .filter_map(|p| p.cite)
            .map(|c| d.citations[c as usize].keys.clone())
            .collect();
        assert_eq!(used, [vec!["87".to_string()], vec!["174".to_string()]]);
        assert_eq!(d.blocks[0].links, 1);
    }

    #[test]
    fn label_mismatch_is_captured() {
        let d = doc("See [12](references.md#reference-21).");
        assert_eq!(d.citations[0].label.as_deref(), Some("12"));
        assert_eq!(d.citations[0].keys, ["21"]);
    }

    #[test]
    fn sentences_and_citation_attachment() {
        let d =
            doc("HiREC [87] uses queries, e.g. BM25. Dr. Smith agrees. It reports 12.3%. [5]\n");
        let u = units(&d.blocks[0]);
        assert_eq!(
            unit_texts(&d, 0),
            [
                "HiREC  uses queries, e.g. BM25.",
                "Dr. Smith agrees.",
                "It reports 12.3%."
            ]
        );
        assert_eq!(u[0].cites, [0]);
        assert_eq!(u[2].cites, [1]);
    }

    #[test]
    fn cjk_sentences() {
        let d = doc("本手法は有効である。精度は向上した［3］。");
        assert_eq!(units(&d.blocks[0]).len(), 2);
    }

    #[test]
    fn quote_kinds() {
        let d =
            doc("He said “a b c” and ‘d e f’ but HiREC’s \"g h\" and 「日本語の引用」 『内側』.");
        let b = &d.blocks[0];
        let got: Vec<String> = quotes(b).into_iter().map(|(s, e)| b.text(s, e).0).collect();
        assert_eq!(got, ["a b c", "d e f", "g h", "日本語の引用", "内側"]);
    }

    #[test]
    fn nested_quotes_are_dropped() {
        let d = doc("「外の『内』引用」");
        let b = &d.blocks[0];
        assert_eq!(quotes(b).len(), 1);
    }

    #[test]
    fn blocks_lists_tables_and_reference_sections() {
        let d = doc(
            "# Title\n\n1. first\n2. second [4]\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n> quoted [3]\n\n## References\n\n[4] Smith. A title. 2020.\n\n## Next\n\nafter\n",
        );
        let kinds: Vec<BlockKind> = d.blocks.iter().map(|b| b.kind).collect();
        assert_eq!(
            kinds,
            [
                BlockKind::Heading(1),
                BlockKind::ListItem,
                BlockKind::ListItem,
                BlockKind::TableRow,
                BlockKind::TableRow,
                BlockKind::Paragraph,
                BlockKind::Heading(2),
                BlockKind::Paragraph,
                BlockKind::Heading(2),
                BlockKind::Paragraph,
            ]
        );
        assert_eq!(d.blocks[2].ordinal, Some(2));
        assert_eq!(d.blocks[5].quote_group, Some(1));
        assert!(d.blocks[7].in_reference_list);
        assert!(!d.blocks[9].in_reference_list);
        assert_eq!(d.line_of(d.blocks[7].first_offset()), 14);
    }

    #[test]
    fn labels() {
        let d = doc("**Verified:** text.\n\nHypothesis: more.\n\nNo label here.");
        assert_eq!(
            leading_label(&d.blocks[0]),
            Some(("Verified".to_string(), true))
        );
        assert_eq!(
            leading_label(&d.blocks[1]),
            Some(("Hypothesis".to_string(), false))
        );
        assert_eq!(leading_label(&d.blocks[2]), None);
    }

    #[test]
    fn math_spans_hide_intervals_and_preserve_outer_citations() {
        let d = doc(
            "Range $\\lambda^2 \\in [5, 50]$ and $[9, 50]$; cite [1] and [5, 6].\n\
             Display $$\\lambda^2 \\in [7, 8]$$, \\([11, 12]\\), \\[[13, 14]\\], \\\\$[15, 16]$.\n\
             CJK 区间$[17, 18]$与文献[19]–[21]。\n\
             Escaped \\$5 [22] and \\$10; code `$x` [23] and `$y`; link [a](https://e.com/$x) [24] [b](https://e.com/$y).\n\
             Triple $$$ [25] $$$ and unclosed \\[ [26] and unclosed \\( [27].\n",
        );
        let keys: Vec<Vec<String>> = d.citations.iter().map(|c| c.keys.clone()).collect();
        let want: Vec<Vec<&str>> = vec![
            vec!["1"],
            vec!["5", "6"],
            vec!["19"],
            vec!["21"],
            vec!["22"],
            vec!["23"],
            vec!["24"],
            vec!["25"],
            vec!["26"],
            vec!["27"],
        ];
        assert_eq!(keys, want);

        // Even a loose custom pattern that matches decimal intervals skips math spans.
        let cfg = Config::from_toml(
            Path::new("/p"),
            "[claimcheck.citations]\npatterns = ['\\[(?P<keys>[\\d., ]+)\\]']\n",
        )
        .unwrap();
        let d = Doc::parse(
            "In $S_{\\mathrm{pole},\\perp} \\in [0.93, 1.42]$ cite [27].\n".to_string(),
            &cfg.citations,
            &cfg.reference_list.headings,
        );
        let keys: Vec<Vec<String>> = d.citations.iter().map(|c| c.keys.clone()).collect();
        assert_eq!(keys, [vec!["27".to_string()]]);
    }

    #[test]
    fn bracketed_catalogue_years_are_filtered_when_absent_from_registry() {
        let cfg = Config::from_toml(Path::new("/p"), "").unwrap();
        let src = concat!(
            "「道光15[1835]」 and \"光緒14 [1888]\" and 「明萬曆[1573-1620]」 and 「清[1644-1911]」.\n",
            "Keep [1835](references.md#reference-1835), [@1835], [1835; p. 4], [999], [2101], [1840-1835].\n",
        );
        let d = Doc::parse_with_filter(
            src.to_string(),
            &cfg.citations,
            &cfg.reference_list.headings,
            |c| !is_bracketed_year(c, &cfg.citation_years, |_| false),
        );
        let raws: Vec<&str> = d.citations.iter().map(|c| c.raw.as_str()).collect();
        assert_eq!(
            raws,
            [
                "[1835](references.md#reference-1835)",
                "[@1835]",
                "[1835; p. 4]",
                "[999]",
                "[2101]",
                "[1840-1835]",
            ]
        );
        // When a key exists in the registry, it stays a citation.
        let d_reg = Doc::parse_with_filter(
            "See [1835] and [1573-1575].\n".to_string(),
            &cfg.citations,
            &cfg.reference_list.headings,
            |c| !is_bracketed_year(c, &cfg.citation_years, |k| matches!(k, "1835" | "1574")),
        );
        let raws: Vec<&str> = d_reg.citations.iter().map(|c| c.raw.as_str()).collect();
        assert_eq!(raws, ["[1835]", "[1573-1575]"]);
    }
}
