//! Number tokens and their canonical forms.
//!
//! The scanner runs on normalized characters (see [`crate::normalize`]), so
//! full-width digits are already ASCII and dash variants are `-`. A token's
//! canonical value drops thousands separators, leading zeros and trailing
//! fractional zeros: `1,234`, `1{,}234`, `1234` and `1234.0` all become `1234`; `.5` and
//! `0.50` become `0.5`. Percent signs and spacing do not change the value, so
//! `12.3%`, `12.3 %` and a table cell `12.3` match. A minus sign is kept
//! apart: a negative number in a document needs a negative number in the
//! source, while an unsigned one ("fell by 2.1") also matches `-2.1`.
//!
//! A scale written after a number, glued or after one space, gives it a
//! scaled value too: `1.2k`, `26.6 M`, `4.57 bn` and `8.65 million`. A lone
//! letter after a space (`26.6 M`) counts only after a decimal or a currency
//! sign, so `Figure 3 B` and `5 M HCl`-like labels keep their plain value.
//! In a range written with a dash and no spaces, a scale after the second
//! end applies to the first too: `$0.38–2.01M` is 380000 to 2010000.
//!
//! A CJK character next to a number is a boundary, not part of a word: in
//! `共有1500条` and `高25%` the numbers are plain tokens, `25k人` keeps its
//! scale, and the dash in `同比为-2.1%` is a minus sign. Chinese numerals are
//! not read: digits before a multiplier (`1500万`, `3亿`) count as glued.
//!
//! A document number that misses every exact key may still match a nearby
//! source number approximately: see [`NumTok::near_match`].

/// A number found in normalized text. Positions are indices into the scanned
/// character slice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumTok {
    pub start: usize,
    pub end: usize,
    /// Canonical value.
    pub value: String,
    /// Value with a scale such as `k`, `M`, `bn` or `million` applied, when
    /// one follows.
    pub scaled: Option<Scaled>,
    /// Followed by `%`, `‰` or `pp`.
    pub percent: bool,
    /// Followed by `‰`: per mille, not per cent.
    pub permille: bool,
    pub decimal: bool,
    /// Fractional digits as written, trailing zeros included (`8.20` has 2).
    pub places: usize,
    pub separated: bool,
    /// Directly preceded by a letter (an identifier such as `F1` or `H133`).
    pub glued_left: bool,
    /// Directly followed by a letter that is not a recognized unit.
    pub glued_right: bool,
    /// More than one decimal point (`1.2.3`), or a dotted identifier.
    pub dotted: bool,
    /// Preceded by a minus sign that is not a hyphen or range dash.
    pub negative: bool,
    /// Preceded by a dash right after a percent sign, as in `52%-90%`: a
    /// range, but in extracted source text also table cells run together
    /// (`-18.94%-43.50%`), so a source indexes such a number under both signs.
    pub percent_dash: bool,
}

/// A number's value with its scale applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scaled {
    /// The power of ten the scale stands for: 3, 6, 9 or 12.
    pub shift: usize,
    /// Canonical value.
    pub value: String,
}

/// A scale of 10^`shift` as a word: `thousand`, `million`, `billion` or
/// `trillion`.
pub fn scale_word(shift: usize) -> &'static str {
    match shift {
        3 => "thousand",
        6 => "million",
        9 => "billion",
        _ => "trillion",
    }
}

impl NumTok {
    /// The canonical values a matching source number may have.
    pub fn values(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.value.as_str()).chain(self.scaled.as_ref().map(|s| s.value.as_str()))
    }

    /// The value as written in full: the scaled value when a scale follows.
    pub fn full_value(&self) -> &str {
        self.scaled.as_ref().map_or(&self.value, |s| &s.value)
    }

    /// Integer value, when the token has no fraction or separator.
    pub fn as_plain_integer(&self) -> Option<u64> {
        if self.decimal || self.separated {
            return None;
        }
        self.value.parse().ok()
    }

    pub fn as_f64(&self) -> Option<f64> {
        let v: f64 = self.value.parse().ok()?;
        Some(if self.negative { -v } else { v })
    }

    /// Canonical value with its sign, for display.
    pub fn signed(&self) -> String {
        if self.negative {
            format!("-{}", self.value)
        } else {
            self.value.clone()
        }
    }

    /// [`NumTok::full_value`] with its sign, for display.
    pub fn signed_full(&self) -> String {
        let sign = if self.negative { "-" } else { "" };
        format!("{sign}{}", self.full_value())
    }

    /// Keys under which a source number is indexed: its values, and for a
    /// negative number, or one after a [`NumTok::percent_dash`], also the
    /// signed values.
    pub fn index_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.values().map(str::to_string).collect();
        if self.negative || self.percent_dash {
            keys.extend(self.values().map(|v| format!("-{v}")).collect::<Vec<_>>());
        }
        keys
    }

    /// Keys a document number looks up in a source index.
    pub fn lookup_keys(&self) -> Vec<String> {
        let sign = if self.negative { "-" } else { "" };
        self.values().map(|v| format!("{sign}{v}")).collect()
    }

    /// Significant digits as written: every digit from the first non-zero
    /// one, so `8` has 1, `0.082` has 2 and `8.20` has 3.
    fn significant_digits(&self) -> usize {
        let (int, frac) = self.value.split_once('.').unwrap_or((&self.value, ""));
        let digits = int.len() + frac.len();
        let leading = int
            .bytes()
            .chain(frac.bytes())
            .take_while(|b| *b == b'0')
            .count();
        digits - leading + self.places.saturating_sub(frac.len())
    }

    /// How this document number matches source number `s` when their values
    /// differ, if it does. A negative document number needs a negative `s`
    /// (or one after a [`NumTok::percent_dash`]), as for exact matches.
    ///
    /// - Scaled: this number has a scale of 10^k, and the full value of `s`
    ///   (see [`NumTok::full_value`]) divided by 10^k rounds to this value as
    ///   below (`75,088,497` as `75.1M`, `8.65 million` as `$8.7M`).
    /// - Rounded: `s` has more fractional digits than this number has as
    ///   written, and rounding `s` half-up or half-even to those digits
    ///   gives this value (`8.016` as `8.02`, `1030.90` as `1,031`).
    ///   Truncation does not match (`1218.66` as `1218`).
    /// - Percent: this number is a percentage (`%` or `pp`, not `‰`), `0 < |s| < 1` and `s` has no
    ///   percent sign, and `s` × 100 equals this value
    ///   (`0.082` as `8.2%`), or rounds to it as above.
    ///
    /// Rounding needs `rounding` and at least 2 significant digits in this
    /// number, so `8` never matches `7.6`.
    pub fn near_match(&self, s: &NumTok, rounding: bool) -> Option<NearMatch> {
        if self.negative && !(s.negative || s.percent_dash) {
            return None;
        }
        let rounds = |value: &str| {
            rounding
                && self.significant_digits() >= 2
                && rounded(value, self.places).is_some_and(|r| r.contains(&self.value))
        };
        if let Some(sc) = &self.scaled
            && rounds(&unshifted(s.full_value(), sc.shift))
        {
            return Some(NearMatch::Scaled(sc.shift));
        }
        if rounds(&s.value) {
            return Some(NearMatch::Rounded);
        }
        if !self.percent || self.permille || s.percent {
            return None;
        }
        let frac = s.value.strip_prefix("0.")?;
        let pct = shifted("0", frac, 2);
        if pct == self.value {
            Some(NearMatch::Percent)
        } else if rounds(&pct) {
            Some(NearMatch::RoundedPercent)
        } else {
            None
        }
    }
}

/// How a document number matched a source number with another value, from
/// the closest kind of match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NearMatch {
    /// A fraction written as a percentage.
    Percent,
    /// A full number written rounded with a scale of 10^shift.
    Scaled(usize),
    Rounded,
    /// A fraction written as a rounded percentage.
    RoundedPercent,
}

impl NearMatch {
    pub fn as_str(self) -> &'static str {
        match self {
            NearMatch::Scaled(_) => "scaled",
            NearMatch::Rounded => "rounded",
            NearMatch::Percent => "percent",
            NearMatch::RoundedPercent => "rounded-percent",
        }
    }
}

/// `value`, a canonical unsigned decimal, rounded to `places` fractional
/// digits half-up and half-even, as canonical values. `None` unless `value`
/// has more than `places` fractional digits.
fn rounded(value: &str, places: usize) -> Option<[String; 2]> {
    let (int, frac) = value.split_once('.')?;
    if frac.len() <= places {
        return None;
    }
    let (keep, rest) = frac.split_at(places);
    let digits: Vec<u8> = int.bytes().chain(keep.bytes()).collect();
    let first = rest.as_bytes()[0];
    let half = first == b'5' && rest[1..].bytes().all(|b| b == b'0');
    let odd = digits.last().is_some_and(|d| (d - b'0') % 2 == 1);
    let round = |up: bool| {
        let mut d = digits.clone();
        if up {
            let mut i = d.len();
            loop {
                if i == 0 {
                    d.insert(0, b'1');
                    break;
                }
                i -= 1;
                if d[i] == b'9' {
                    d[i] = b'0';
                } else {
                    d[i] += 1;
                    break;
                }
            }
        }
        let (int, frac) = d.split_at(d.len() - places);
        // Digits are ASCII, so both halves are valid UTF-8.
        canonical(
            std::str::from_utf8(int).unwrap_or_default(),
            std::str::from_utf8(frac).unwrap_or_default(),
        )
    };
    Some([
        round(first >= b'5'),
        round(first > b'5' || (first == b'5' && (!half || odd))),
    ])
}

/// Numbers written with a space, or a comma and a space, between thousands
/// groups: `1, 590, 436` and `1 454`, which [`scan`] reads as separate
/// numbers. Each run is returned as the index of its first token in `toks`
/// and the joined canonical values of its prefixes of two or more groups,
/// the whole run first: `970 436 241` gives 970436241, then 970436, since a
/// table row's next cell can continue a run. A run starts with one to three
/// digits and continues with groups of exactly three; a group with a fraction
/// or glued to a letter ends it, so `1 454.5` and `12 345abc` are not joined.
pub fn split_groups(chars: &[char], toks: &[NumTok]) -> Vec<(usize, Vec<String>)> {
    let gap = |a: &NumTok, b: &NumTok| matches!(&chars[a.end..b.start], [' '] | [',', ' ']);
    let plain = |t: &NumTok| {
        !t.decimal && !t.separated && !t.dotted && !t.glued_right && t.scaled.is_none()
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        let starts = plain(t)
            && !t.percent
            && !t.glued_left
            && t.end - t.start <= 3
            && !(i > 0 && gap(&toks[i - 1], t));
        let mut j = i;
        while starts
            && j + 1 < toks.len()
            && !toks[j].percent
            && gap(&toks[j], &toks[j + 1])
            && plain(&toks[j + 1])
            && toks[j + 1].end - toks[j + 1].start == 3
        {
            j += 1;
        }
        if j > i {
            let mut digits = String::new();
            let mut joined: Vec<String> = toks[i..=j]
                .iter()
                .map(|t| {
                    digits.extend(&chars[t.start..t.end]);
                    canonical(&digits, "")
                })
                .skip(1)
                .collect();
            joined.reverse();
            out.push((i, joined));
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

fn canonical(int: &str, frac: &str) -> String {
    let int = int.trim_start_matches('0');
    let int = if int.is_empty() { "0" } else { int };
    let frac = frac.trim_end_matches('0');
    if frac.is_empty() {
        int.to_string()
    } else {
        format!("{int}.{frac}")
    }
}

/// Multiplies a decimal number given as integer and fraction digits by 10^shift.
fn shifted(int: &str, frac: &str, shift: usize) -> String {
    let mut digits = String::with_capacity(int.len() + shift);
    digits.push_str(int);
    let mut frac = frac.to_string();
    while frac.len() < shift {
        frac.push('0');
    }
    digits.push_str(&frac[..shift]);
    canonical(&digits, &frac[shift..])
}

/// Divides a canonical unsigned decimal by 10^shift.
fn unshifted(value: &str, shift: usize) -> String {
    let (int, frac) = value.split_once('.').unwrap_or((value, ""));
    let int = format!("{int:0>width$}", width = shift + 1);
    let (int, moved) = int.split_at(int.len() - shift);
    canonical(int, &format!("{moved}{frac}"))
}

/// A letter that can glue to a number as part of a word or an identifier.
/// CJK scripts write a number with no space on either side (`共有1500条`), so
/// their characters end a number like a space does.
fn is_letter(c: char) -> bool {
    c.is_alphabetic() && !crate::normalize::is_cjk(c)
}

/// A letter or digit that a dash joins to a following number (`BGE-3`,
/// `10-20`), so the dash is no minus sign.
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() && !crate::normalize::is_cjk(c)
}

/// A Chinese numeral that multiplies the digits before it (`1500万`, `3亿`).
/// Chinese numerals are not read, so such a number is skipped like one glued
/// to a letter, rather than checked by its digits alone.
fn is_cjk_scale(c: char) -> bool {
    matches!(c, '十' | '百' | '千' | '万' | '萬' | '亿' | '億' | '兆')
}

/// What the letters at `chars[k..]` say as a suffix of a number: the power of
/// ten of a scale (`k`, `K`, `M`, `B`, `bn`, `mn`, `thousand`, `million`,
/// `billion`, `trillion`, any case for the words), `Some(0)` for a `x`
/// multiplier, `None` for other letters or none. The letters must end at a
/// character that is not a letter or `_`, so `Microsoft` is no scale.
fn suffix_at(chars: &[char], k: usize) -> Option<usize> {
    let rest = chars.get(k..).unwrap_or_default();
    let len = rest
        .iter()
        .take_while(|c| is_letter(**c) || **c == '_')
        .count();
    let word: String = rest[..len].iter().collect();
    match word.as_str() {
        "k" | "K" => Some(3),
        "M" | "mn" => Some(6),
        "B" | "bn" => Some(9),
        "x" => Some(0),
        _ => match word.to_lowercase().as_str() {
            "thousand" => Some(3),
            "million" => Some(6),
            "billion" => Some(9),
            "trillion" => Some(12),
            _ => None,
        },
    }
}

/// Scans every number token in `chars`.
pub fn scan(chars: &[char]) -> Vec<NumTok> {
    let mut out = Vec::new();
    let n = chars.len();
    let at = |i: usize| chars.get(i).copied();
    let digit = |i: usize| at(i).is_some_and(|c| c.is_ascii_digit());
    let mut i = 0;
    while i < n {
        let starts_here = digit(i) || (at(i) == Some('.') && digit(i + 1));
        if !starts_here {
            i += 1;
            continue;
        }
        let start = i;
        let mut int = String::new();
        let mut separated = false;
        while digit(i) {
            int.push(chars[i]);
            i += 1;
        }
        // Thousands groups: ",ddd" or LaTeX "{,}ddd" not followed by another
        // digit, after one to three digits.
        let group = |i: usize| {
            let sep = if at(i) == Some(',') {
                1
            } else if at(i) == Some('{') && at(i + 1) == Some(',') && at(i + 2) == Some('}') {
                3
            } else {
                return None;
            };
            ((0..3).all(|k| digit(i + sep + k)) && !digit(i + sep + 3)).then_some(sep)
        };
        if (1..=3).contains(&int.len())
            && let Some(sep) = group(i)
        {
            separated = true;
            while group(i) == Some(sep) {
                int.extend(&chars[i + sep..i + sep + 3]);
                i += sep + 3;
            }
        }
        let mut frac = String::new();
        let mut decimal = false;
        if at(i) == Some('.') && digit(i + 1) {
            decimal = true;
            i += 1;
            while digit(i) {
                frac.push(chars[i]);
                i += 1;
            }
        }
        let mut dotted = false;
        // A further ".d" makes a version or section number such as 1.2.3.
        while at(i) == Some('.') && digit(i + 1) {
            dotted = true;
            i += 1;
            while digit(i) {
                i += 1;
            }
        }
        let end = i;
        // "-2.1" or "(-2.1)", not "10-20", "52%-90%", "BGE-3" or "x-2".
        // After a CJK character the dash is a minus sign: "同比为-2.1%".
        let dash = start > 1 && chars[start - 1] == '-';
        let percent_dash = dash && matches!(chars[start - 2], '%' | '‰');
        let negative = start > 0
            && chars[start - 1] == '-'
            && (start == 1 || !(is_word_char(chars[start - 2]) || percent_dash));
        let glued_left = start > 0 && {
            let p = chars[start - 1];
            is_letter(p)
                || p == '_'
                || ((p == '-' || p == '/' || p == '.') && start > 1 && is_letter(chars[start - 2]))
        };
        // The previous token, when it starts a range ending here: a dash with
        // no space on either side, and a first end with no sign, unit, scale
        // or other dash before it, so `5 - 10M` and `-5-3M` are no ranges.
        let range_from = out.len().checked_sub(1).filter(|&k| {
            let p: &NumTok = &out[k];
            p.end + 1 == start
                && chars[p.end] == '-'
                && !dotted
                && !p.dotted
                && !p.glued_left
                && !(p.start > 0 && chars[p.start - 1] == '-')
        });
        // Suffixes: optional space, then a unit.
        let mut percent = false;
        let mut scaled = None;
        let mut glued_right = false;
        let after_space = if at(end) == Some(' ') { end + 1 } else { end };
        let permille = at(after_space) == Some('‰');
        let pp = at(after_space) == Some('p')
            && at(after_space + 1) == Some('p')
            && !at(after_space + 2).is_some_and(is_letter);
        if matches!(at(after_space), Some('%' | '‰')) || pp {
            percent = true;
        } else if at(end).is_some_and(is_cjk_scale) {
            glued_right = true;
        } else if at(end).is_some_and(|c| is_letter(c) || c == '_') {
            match suffix_at(chars, end) {
                Some(0) => {}
                Some(shift) => scaled = Some(shift),
                None => glued_right = true,
            }
        } else if after_space > end {
            // A lone letter after a space is often a label (`Figure 3 B`),
            // so it is a scale only after a decimal or a currency sign. A
            // currency sign before a range applies to both ends (`$10-20 M`).
            let lone = !at(after_space + 1).is_some_and(is_letter);
            let money = |s: usize| s > 0 && matches!(chars[s - 1], '$' | '€' | '£' | '¥');
            let range_money = range_from.is_some_and(|k| money(out[k].start));
            scaled = suffix_at(chars, after_space)
                .filter(|&shift| shift > 0 && (!lone || decimal || money(start) || range_money));
        }
        let scaled = scaled.map(|shift| Scaled {
            shift,
            value: shifted(&int, &frac, shift),
        });
        // The first end of a range takes the second end's scale: `$0.38-2.01M`.
        if let (Some(k), Some(sc)) = (range_from, &scaled) {
            let (int, frac) = out[k].value.split_once('.').unwrap_or((&out[k].value, ""));
            out[k].scaled = Some(Scaled {
                shift: sc.shift,
                value: shifted(int, frac, sc.shift),
            });
        }
        out.push(NumTok {
            start,
            end,
            value: canonical(&int, &frac),
            scaled,
            percent,
            permille,
            decimal,
            places: frac.len(),
            separated,
            glued_left,
            glued_right,
            dotted,
            negative,
            percent_dash,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(s: &str) -> Vec<String> {
        let chars: Vec<char> = s.chars().collect();
        scan(&chars).into_iter().map(|t| t.value).collect()
    }

    fn one(s: &str) -> NumTok {
        let chars: Vec<char> = s.chars().collect();
        let mut toks = scan(&chars);
        assert_eq!(toks.len(), 1, "{s}: {toks:?}");
        toks.remove(0)
    }

    #[test]
    fn cjk_characters_end_a_number() {
        for s in ["共有1500条", "は1500である", "은1500개"] {
            let t = one(s);
            assert!(!t.glued_left && !t.glued_right, "{s}");
            assert_eq!(t.value, "1500");
        }
        assert_eq!(one("共25k人").scaled.unwrap().value, "25000");
        assert!(one("高25%").percent);
        // A Chinese multiplier glues, and so does a Latin letter.
        assert!(one("共1500万条").glued_right);
        assert!(one("共3亿").glued_right);
        assert!(one("用H133").glued_left);
        // A dash after a CJK character is a minus sign; after a Latin
        // letter or a digit it is not.
        assert!(one("同比为-2.1%").negative);
        assert!(!one("BGE-3").negative);
        assert_eq!(
            scan(&"第10-20页".chars().collect::<Vec<_>>())
                .iter()
                .map(|t| t.negative)
                .collect::<Vec<_>>(),
            [false, false]
        );
    }

    #[test]
    fn canonical_forms() {
        assert_eq!(
            values("1,234 and 1234 and 1234.0"),
            ["1234", "1234", "1234"]
        );
        assert_eq!(values(".5 0.50 00.5"), ["0.5", "0.5", "0.5"]);
        assert_eq!(values("12,345,678"), ["12345678"]);
        assert_eq!(values("1,2"), ["1", "2"]);
    }

    #[test]
    fn latex_braced_comma_thousands_separators() {
        assert_eq!(values("$106{,}994$"), ["106994"]);
        assert_eq!(values("$8{,}800$ and $16{,}704$"), ["8800", "16704"]);
        assert_eq!(values("1{,}234{,}567"), ["1234567"]);
        let t = one("$106{,}994.50$");
        assert_eq!(t.value, "106994.5");
        assert!(t.separated && t.decimal && t.places == 2);
        let neg = one("$-8{,}800$");
        assert_eq!(neg.value, "8800");
        assert!(neg.negative && neg.separated);
        // Non-thousands stay separate, matching plain commas.
        assert_eq!(values("1{,}2"), ["1", "2"]);
        assert_eq!(values("1{,}23"), ["1", "23"]);
        assert_eq!(values("1{,}2345"), ["1", "2345"]);
        assert_eq!(values("1234{,}567"), ["1234", "567"]);
        assert_eq!(values("1,234{,}567"), ["1234", "567"]);
    }

    #[test]
    fn percent_with_and_without_space() {
        let a = one("12.3%");
        let b = one("12.3 %");
        assert!(a.percent && b.percent);
        assert_eq!(a.value, b.value);
        assert!(one("4.5 pp gain").percent);
    }

    #[test]
    fn identifiers_are_glued() {
        assert!(one("F1").glued_left);
        assert!(one("H133").glued_left);
        assert!(one("BGE-M3").glued_left);
        assert!(one("12abc").glued_right);
        assert!(!one("(12)").glued_left);
        assert!(one("v2").glued_left);
    }

    #[test]
    fn dotted_versions() {
        assert!(one("1.2.3").dotted);
        assert!(!one("1.2").dotted);
    }

    fn scaled(s: &str) -> Option<String> {
        one(s).scaled.map(|s| s.value)
    }

    #[test]
    fn multipliers() {
        assert_eq!(scaled("1.2k").as_deref(), Some("1200"));
        assert_eq!(scaled("3M docs").as_deref(), Some("3000000"));
        assert_eq!(scaled("2.5bn").as_deref(), Some("2500000000"));
        assert_eq!(scaled("4.5mn").as_deref(), Some("4500000"));
        assert_eq!(one("2.5bn").scaled.unwrap().shift, 9);
        assert!(!one("3x faster").glued_right);
        assert!(one("5kg").glued_right && one("5kg").scaled.is_none());
    }

    #[test]
    fn scales_after_a_space_and_scale_words() {
        assert_eq!(scaled("2.5 bn").as_deref(), Some("2500000000"));
        assert_eq!(scaled("4.57 bn of supply").as_deref(), Some("4570000000"));
        assert_eq!(scaled("26.6 M trades").as_deref(), Some("26600000"));
        assert_eq!(scaled("1.38 M.").as_deref(), Some("1380000"));
        assert_eq!(scaled("$5 M").as_deref(), Some("5000000"));
        assert_eq!(scaled("8.65 million USD").as_deref(), Some("8650000"));
        assert_eq!(scaled("10 thousand dollars").as_deref(), Some("10000"));
        assert_eq!(scaled("3 Billion").as_deref(), Some("3000000000"));
        assert_eq!(scaled("1.2 trillion").as_deref(), Some("1200000000000"));
        assert_eq!(scaled("12 mn").as_deref(), Some("12000000"));
        assert_eq!(scaled("8.65million").as_deref(), Some("8650000"));
        // A space-separated scale does not make the number glued.
        assert!(!one("26.6 M").glued_right);
    }

    #[test]
    fn false_scales_after_a_space() {
        // A capitalised word starting with M or B is no scale.
        assert_eq!(scaled("26.6 Microsoft shares"), None);
        assert_eq!(scaled("4.5 Bitcoin"), None);
        assert_eq!(scaled("12 millions"), None);
        // A lone letter after an integer without a currency sign is a label.
        assert_eq!(scaled("Panel 5 B shows"), None);
        assert_eq!(scaled("Figure 3 M"), None);
        assert_eq!(scaled("top 5 k results"), None);
        // Two spaces, or a line break, end the number.
        assert_eq!(scaled("2.5  bn"), None);
        assert_eq!(scaled("2.5\nbn"), None);
    }

    /// Scaled values of every token in `s`, after normalization.
    fn range(s: &str) -> Vec<Option<String>> {
        let norm: Vec<char> = crate::normalize::normalize_str(s)
            .iter()
            .map(|n| n.c)
            .collect();
        scan(&norm)
            .into_iter()
            .map(|t| t.scaled.map(|s| s.value))
            .collect()
    }

    fn both(a: &str, b: &str) -> Vec<Option<String>> {
        vec![Some(a.to_string()), Some(b.to_string())]
    }

    #[test]
    fn a_range_carries_its_scale_to_the_first_end() {
        assert_eq!(range("$0.38–2.01M each"), both("380000", "2010000"));
        assert_eq!(range("1.2–3.4bn"), both("1200000000", "3400000000"));
        assert_eq!(range("1.2-3.4bn"), both("1200000000", "3400000000"));
        assert_eq!(range("5-10k"), both("5000", "10000"));
        assert_eq!(
            range("1,200–1,500 million"),
            both("1200000000", "1500000000")
        );
        // A currency sign before the range makes a lone letter a scale.
        assert_eq!(range("$10–20 M"), both("10000000", "20000000"));
        assert_eq!(range("10–2.5 M"), both("10000000", "2500000"));
    }

    #[test]
    fn a_scale_is_not_carried_outside_a_range() {
        // A lone letter after an integer without a currency sign is a label.
        assert_eq!(range("10–20 M"), [None, None]);
        // A dash with spaces is no range.
        assert_eq!(range("5 - 10M"), [None, Some("10000000".into())]);
        assert_eq!(range("5 – 10M"), [None, Some("10000000".into())]);
        // A first end with its own scale or unit keeps it.
        assert_eq!(range("2k-3M"), both("2000", "3000000"));
        assert_eq!(range("5%-10M"), [None, Some("10000000".into())]);
        // A negative first end, a chain of dashes, an identifier or a
        // version number is no range.
        assert_eq!(range("-5-3M"), [None, Some("3000000".into())]);
        assert_eq!(range("1-5-3M"), [None, None, Some("3000000".into())]);
        assert_eq!(range("BGE-3-5M"), [None, Some("5000000".into())]);
        assert_eq!(range("1.2.3-4M"), [None, Some("4000000".into())]);
        // Table cells such as `5-3` with no scale stay plain.
        assert_eq!(range("5-3 and 12-7"), [None, None, None, None]);
    }

    #[test]
    fn ranges_keep_their_signs() {
        let chars: Vec<char> = "$0.38-2.01M and 5-3 and -0.5-1.5M".chars().collect();
        let toks = scan(&chars);
        let signs: Vec<bool> = toks.iter().map(|t| t.negative).collect();
        assert_eq!(signs, [false, false, false, false, true, false]);
        assert!(toks[4].scaled.is_none());
    }

    #[test]
    fn scaled_index_keys() {
        assert_eq!(one("8.65 million").index_keys(), ["8.65", "8650000"]);
        assert_eq!(one("26.6 M").lookup_keys(), ["26.6", "26600000"]);
        assert_eq!(one("8.65 million").full_value(), "8650000");
        assert_eq!(one("75,088,497").full_value(), "75088497");
    }

    #[test]
    fn minus_signs() {
        assert!(one("fell to -2.1").negative);
        assert!(one("(-0.5)").negative);
        assert_eq!(one("(-0.5)").lookup_keys(), ["-0.5"]);
        assert_eq!(one("-2.5k").index_keys(), ["2.5", "2500", "-2.5", "-2500"]);
        let chars: Vec<char> = "10-20 BGE-3".chars().collect();
        assert!(scan(&chars).iter().all(|t| !t.negative));
    }

    #[test]
    fn ranges_split_into_endpoints() {
        assert_eq!(values("10-20%"), ["10", "20"]);
        assert_eq!(values("865/1192"), ["865", "1192"]);
    }

    #[test]
    fn dash_after_a_percent_is_a_range() {
        for s in ["52%–90%", "48%-73%", "2‰-5‰", "4 pp-6 pp"] {
            let norm: Vec<char> = crate::normalize::normalize_str(s)
                .iter()
                .map(|n| n.c)
                .collect();
            let toks = scan(&norm);
            assert_eq!(toks.len(), 2, "{s}");
            assert!(toks.iter().all(|t| !t.negative), "{s}: {toks:?}");
        }
        let toks = scan(&"52%-90%".chars().collect::<Vec<_>>());
        assert!(toks[1].percent_dash && !toks[0].percent_dash);
        // A source indexes it under both signs: cells may have run together.
        assert_eq!(toks[1].index_keys(), ["90", "-90"]);
        assert!(one("fell to -2.1%").negative);
        assert!(one("(-0.5%)").negative);
        assert!(!one("(-0.5%)").percent_dash);
    }

    fn near(doc: &str, src: &str, rounding: bool) -> Option<NearMatch> {
        one(doc).near_match(&one(src), rounding)
    }

    #[test]
    fn rounded_values_match() {
        assert_eq!(near("8.02", "8.016", true), Some(NearMatch::Rounded));
        assert_eq!(near("1,031", "1030.90", true), Some(NearMatch::Rounded));
        assert_eq!(near("41.9", "41.8713", true), Some(NearMatch::Rounded));
        assert_eq!(near("-14,451", "-14451.4", true), Some(NearMatch::Rounded));
        assert_eq!(near("8.20", "8.196", true), Some(NearMatch::Rounded));
        assert_eq!(near("10.0", "9.96", true), Some(NearMatch::Rounded));
        // Half-up and half-even both count.
        assert_eq!(near("8.03", "8.025", true), Some(NearMatch::Rounded));
        assert_eq!(near("8.02", "8.025", true), Some(NearMatch::Rounded));
        assert_eq!(near("8.04", "8.035", true), Some(NearMatch::Rounded));
        assert_eq!(near("8.03", "8.035", true), None);
        // An unsigned number matches either sign, a negative one only a negative.
        assert_eq!(near("4.47", "-4.4749", true), Some(NearMatch::Rounded));
        assert_eq!(near("-4.47", "4.4749", true), None);
    }

    #[test]
    fn rounding_needs_more_digits_two_significant_digits_and_the_switch() {
        // Truncation is not rounding.
        assert_eq!(near("1,218%", "1,218.66%", true), None);
        assert_eq!(near("0.002995", "0.002995509", true), None);
        // Fewer than 2 significant digits.
        assert_eq!(near("8", "7.6", true), None);
        assert_eq!(near("0.07", "0.06849", true), None);
        assert_eq!(near("0.068", "0.06849", true), Some(NearMatch::Rounded));
        // The source must have more fractional digits than the document.
        assert_eq!(near("8.02", "8.0", true), None);
        assert_eq!(near("8.02", "8.016", false), None);
    }

    #[test]
    fn fractions_match_percentages() {
        assert_eq!(near("8.2%", "+0.082", true), Some(NearMatch::Percent));
        assert_eq!(near("15.8%", "0.158", false), Some(NearMatch::Percent));
        assert_eq!(near("5%", "0.05", true), Some(NearMatch::Percent));
        assert_eq!(
            near("15.8%", "0.1578", true),
            Some(NearMatch::RoundedPercent)
        );
        assert_eq!(near("15.8%", "0.1578", false), None);
        assert_eq!(near("-8.2%", "-0.082", true), Some(NearMatch::Percent));
        // Only a percentage, only a fraction below 1 and not one with a percent sign.
        assert_eq!(near("8.2", "0.082", true), None);
        assert_eq!(near("120%", "1.2", true), None);
        assert_eq!(near("8.2%", "0.082%", true), None);
        assert_eq!(near("8.2 pp", "0.082", true), Some(NearMatch::Percent));
        assert_eq!(near("8.2‰", "0.082", true), None);
        assert_eq!(near("8.2‰", "8.21", true), Some(NearMatch::Rounded));
        assert_eq!(near("0%", "0", true), None);
    }

    #[test]
    fn scaled_numbers_match_full_values_they_round() {
        let scaled = Some(NearMatch::Scaled(6));
        assert_eq!(near("75.1M", "75,088,497", true), scaled);
        assert_eq!(near("$209.98M", "209,981,692.18", true), scaled);
        assert_eq!(near("1.38 M", "1,381,928", true), scaled);
        assert_eq!(near("$4.3K", "4,264.33", true), Some(NearMatch::Scaled(3)));
        assert_eq!(
            near("$1.07B", "1,072,698,770", true),
            Some(NearMatch::Scaled(9))
        );
        assert_eq!(near("75M", "75,088,497", true), scaled);
        // A source written with a scale matches by its full value.
        assert_eq!(near("$8.7M", "8.65 million", true), scaled);
        // Another scale matches only as a rounding of the written value, as
        // before: a table may state its unit elsewhere.
        assert_eq!(
            near("$8.7k", "8.65 million", true),
            Some(NearMatch::Rounded)
        );
        // Rounding rules: no truncation, 2+ significant digits, the switch.
        assert_eq!(near("75.0M", "75,088,497", true), None);
        assert_eq!(near("$4K", "4,264.33", true), None);
        assert_eq!(near("75.1M", "75,088,497", false), None);
        assert_eq!(near("75.1M", "750,884", true), None);
        // Signs follow the exact rule.
        assert_eq!(near("-2.5M", "2,514,046", true), None);
        assert_eq!(near("2.5M", "-2,514,046", true), scaled);
    }

    #[test]
    fn unshifting_moves_the_decimal_point() {
        assert_eq!(unshifted("75088497", 6), "75.088497");
        assert_eq!(unshifted("4264.33", 3), "4.26433");
        assert_eq!(unshifted("5", 6), "0.000005");
        assert_eq!(unshifted("8650000", 6), "8.65");
        assert_eq!(unshifted("1000", 3), "1");
    }

    #[test]
    fn rounding_carries() {
        assert_eq!(rounded("9.996", 2).unwrap(), ["10", "10"]);
        assert_eq!(rounded("0.0049", 2).unwrap(), ["0", "0"]);
        assert_eq!(rounded("2.5", 0).unwrap(), ["3", "2"]);
        assert_eq!(rounded("8.2", 1), None);
    }

    fn groups(s: &str) -> Vec<String> {
        let chars: Vec<char> = s.chars().collect();
        split_groups(&chars, &scan(&chars))
            .into_iter()
            .map(|(_, v)| v.join("/"))
            .collect()
    }

    #[test]
    fn space_split_thousands_groups() {
        assert_eq!(groups("users 1, 590, 436 in total"), ["1590436/1590"]);
        assert_eq!(
            groups("profit $1 454 and 26, 603, 038"),
            ["1454", "26603038/26603"]
        );
        assert_eq!(groups("1 045"), ["1045"]);
        // A group of other than three digits, a fraction or a glued letter ends a run.
        assert!(groups("12 34 and 1 2345 and 1 454.5 and 12 345abc").is_empty());
        assert!(groups("1,234 567 and 1.5 234").is_empty());
        // A run starts at its first group.
        assert_eq!(groups("2020 454 123"), Vec::<String>::new());
        assert_eq!(groups("12 345 678"), ["12345678/12345"]);
        // Every prefix of two or more groups, the whole run first.
        assert_eq!(
            groups("496 $970 436 241 $1 002 020"),
            ["970436241/970436", "1002020/1002"]
        );
    }
}
