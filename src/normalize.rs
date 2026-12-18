//! Text normalization shared by the document and source sides.
//!
//! Two forms are produced:
//!
//! - [`normalize`] keeps every visible character but applies Unicode NFKC
//!   (full-width forms, ligatures, superscripts), unifies quote and dash
//!   variants, and drops soft hyphens and zero-width characters. Each output
//!   character remembers the byte offset of the input character it came from.
//! - [`skeleton`] reduces normalized text to lowercase letters and digits
//!   (plus a few meaning-bearing symbols such as `%` and decimal points). It
//!   removes whitespace, line-break hyphenation and punctuation, so PDF
//!   extraction artifacts such as `retriev-\nal`, `ﬁ`, missing or doubled
//!   spaces and curly quotes do not prevent an exact match. Minus signs and
//!   dashes between digits are kept, so `-2.1` differs from `2.1` and
//!   `10-20` from `1020`.

use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// A normalized character with the byte offset of the original character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NChar {
    pub c: char,
    pub off: u32,
}

fn unify(c: char) -> Option<char> {
    match c {
        // Soft hyphen, zero-width characters and byte-order marks.
        '\u{00AD}' | '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{2060}' | '\u{FEFF}' => None,
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{2032}' | '\u{0060}'
        | '\u{00B4}' => Some('\''),
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{2033}' | '\u{00AB}'
        | '\u{00BB}' => Some('"'),
        '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}'
        | '\u{2212}' | '\u{FE58}' | '\u{FE63}' | '\u{FF0D}' => Some('-'),
        c if c != '\n' && c.is_whitespace() => Some(' '),
        c => Some(c),
    }
}

/// Normalizes `(char, byte offset)` pairs. Combining marks are normalized
/// together with their base character so that NFKC can compose them.
pub fn normalize(chars: &[(char, u32)]) -> Vec<NChar> {
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    let mut cluster = String::new();
    while i < chars.len() {
        let off = chars[i].1;
        cluster.clear();
        cluster.push(chars[i].0);
        i += 1;
        while i < chars.len() && is_combining_mark(chars[i].0) {
            cluster.push(chars[i].0);
            i += 1;
        }
        if cluster.is_ascii() {
            for c in cluster.chars() {
                if let Some(c) = unify(c) {
                    out.push(NChar { c, off });
                }
            }
        } else {
            for c in cluster.nfkc() {
                if let Some(c) = unify(c) {
                    out.push(NChar { c, off });
                }
            }
        }
    }
    out
}

/// Normalizes a whole string, recording byte offsets into it.
pub fn normalize_str(text: &str) -> Vec<NChar> {
    let pairs: Vec<(char, u32)> = text
        .char_indices()
        .map(|(i, c)| (c, u32::try_from(i).unwrap_or(u32::MAX)))
        .collect();
    normalize(&pairs)
}

/// Symbols that change the meaning of a quotation and survive in the skeleton.
fn is_kept_symbol(c: char) -> bool {
    matches!(
        c,
        '%' | '<' | '>' | '=' | '+' | '±' | '×' | '≤' | '≥' | '≈' | '$' | '€' | '£' | '¥'
    )
}

/// Letters, digits and kept symbols of normalized text, lowercased, with the
/// original byte offset of each output character.
///
/// A decimal point between digits is kept so that `1.5` and `15` differ; a
/// comma is dropped only when it separates thousands. Whitespace between two
/// digits becomes a single space so that `1 5` and `15` differ. A dash is kept
/// as `-` when it is a minus sign (`(-2.1)`) or joins two numbers (`10 - 20`).
pub fn skeleton(chars: &[NChar]) -> (Vec<char>, Vec<u32>) {
    let mut out = Vec::with_capacity(chars.len());
    let mut offs = Vec::with_capacity(chars.len());
    let next_non_space = |from: usize| {
        chars[from..]
            .iter()
            .map(|n| n.c)
            .find(|c| *c != ' ' && *c != '\n')
    };
    let prev_non_space = |before: usize| {
        chars[..before]
            .iter()
            .rev()
            .map(|n| n.c)
            .find(|c| *c != ' ' && *c != '\n')
    };
    let digit_at = |i: usize| chars.get(i).is_some_and(|n| n.c.is_ascii_digit());
    let numeric_dash = |i: usize| {
        let starts_number =
            digit_at(i + 1) || (chars.get(i + 1).is_some_and(|n| n.c == '.') && digit_at(i + 2));
        let minus = starts_number && (i == 0 || !chars[i - 1].c.is_alphanumeric());
        let between = prev_non_space(i).is_some_and(|c| c.is_ascii_digit())
            && next_non_space(i + 1).is_some_and(|c| c.is_ascii_digit());
        minus || between
    };
    for (i, n) in chars.iter().enumerate() {
        let c = n.c;
        let prev_digit = out.last().is_some_and(|p: &char| p.is_ascii_digit());
        let next = chars.get(i + 1).map(|n| n.c);
        if c.is_alphanumeric() {
            for l in c.to_lowercase() {
                out.push(l);
                offs.push(n.off);
            }
        } else if is_kept_symbol(c) {
            out.push(c);
            offs.push(n.off);
        } else if c == '-' && numeric_dash(i) {
            out.push('-');
            offs.push(n.off);
        } else if c == '.' && prev_digit && next.is_some_and(|d| d.is_ascii_digit()) {
            out.push('.');
            offs.push(n.off);
        } else if c == ',' && prev_digit && next.is_some_and(|d| d.is_ascii_digit()) {
            let digits = chars[i + 1..]
                .iter()
                .take_while(|n| n.c.is_ascii_digit())
                .count();
            if digits != 3 {
                out.push(',');
                offs.push(n.off);
            }
        } else if (c == ' ' || c == '\n')
            && prev_digit
            && next_non_space(i).is_some_and(|d| d.is_ascii_digit())
            && out.last() != Some(&' ')
        {
            out.push(' ');
            offs.push(n.off);
        }
    }
    (out, offs)
}

/// Skeleton of a plain string, without offsets.
pub fn skeleton_str(text: &str) -> String {
    skeleton(&normalize_str(text)).0.into_iter().collect()
}

/// Lowercased words of at least three letters outside CJK scripts, as
/// `(start, end, word)` character ranges of `chars`.
pub fn words(chars: &[char]) -> Vec<(usize, usize, String)> {
    let letter = |c: char| c.is_alphabetic() && !is_cjk(c);
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !letter(chars[i]) {
            i += 1;
            continue;
        }
        let s = i;
        while i < chars.len() && letter(chars[i]) {
            i += 1;
        }
        if i - s >= 3 {
            out.push((
                s,
                i,
                chars[s..i].iter().flat_map(|c| c.to_lowercase()).collect(),
            ));
        }
    }
    out
}

/// True for characters of scripts written without spaces between words.
pub fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3005..=0x3007   // 々, 〆, 〇
        | 0x3040..=0x30FF // Hiragana, Katakana
        | 0x3400..=0x4DBF // CJK extension A
        | 0x4E00..=0x9FFF // CJK unified ideographs
        | 0xF900..=0xFAFF // compatibility ideographs
        | 0xAC00..=0xD7AF // Hangul syllables
        | 0xFF66..=0xFF9F // half-width Katakana
        | 0x20000..=0x323AF) // CJK extensions B to H, compatibility supplement
}

/// The characters of [`is_cjk`] as the inside of a regex character class.
pub const CJK_CLASS: &str = r"\x{3005}-\x{3007}\x{3040}-\x{30FF}\x{3400}-\x{4DBF}\x{4E00}-\x{9FFF}\x{F900}-\x{FAFF}\x{AC00}-\x{D7AF}\x{FF66}-\x{FF9F}\x{20000}-\x{323AF}";

/// Collapses whitespace and truncates to `max` characters for display.
pub fn excerpt(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            count += 1;
            space = false;
        }
        if count >= max {
            out.push('…');
            return out;
        }
        out.push(c);
        count += 1;
    }
    out
}

/// Collapses whitespace and truncates to `max` characters, backing up to a
/// word boundary when truncation would cut through a Latin/alphanumeric word.
pub fn excerpt_words(text: &str, max: usize) -> String {
    let mut collapsed = String::new();
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = !collapsed.is_empty();
            continue;
        }
        if space {
            collapsed.push(' ');
            space = false;
        }
        collapsed.push(c);
    }
    let chars: Vec<(usize, char)> = collapsed.char_indices().collect();
    if chars.len() <= max {
        return collapsed;
    }
    if max == 0 {
        return "…".to_string();
    }
    let mut cut = max;
    let is_word = |c: char| c.is_alphanumeric() && !is_cjk(c);
    // If cutting in the middle of a non-CJK word, back up to the preceding space
    // within a bounded window so single huge tokens still truncate cleanly.
    if cut < chars.len() && is_word(chars[cut - 1].1) && is_word(chars[cut].1) {
        let floor = cut.saturating_sub(24);
        if let Some(sp) = (floor..cut).rev().find(|&i| chars[i].1 == ' ')
            && sp > 0
        {
            cut = sp;
        }
    }
    let byte_end = chars[cut].0;
    let trimmed = collapsed[..byte_end].trim_end();
    format!("{trimmed}…")
}

/// The `rf.measure/1` key of a sentence: the first 8 bytes of the SHA-256 of
/// its text in NFC, with whitespace collapsed and trimmed as in a finding's
/// `sentence` but not truncated. `None` when no text remains.
pub fn sentence_key(text: &str) -> Option<[u8; 8]> {
    let nfc: String = text.nfc().collect();
    let text = excerpt(&nfc, usize::MAX);
    if text.is_empty() {
        return None;
    }
    let digest = Sha256::digest(text.as_bytes());
    let mut key = [0; 8];
    key.copy_from_slice(&digest[..8]);
    Some(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_class_is_is_cjk() {
        let re = regex::Regex::new(&format!("^[{CJK_CLASS}]$")).unwrap();
        for c in (0..=0x3FFFFu32).filter_map(char::from_u32) {
            assert_eq!(re.is_match(c.encode_utf8(&mut [0; 4])), is_cjk(c), "{c:?}");
        }
    }

    #[test]
    fn nfkc_ligatures_and_full_width() {
        assert_eq!(
            skeleton_str("ﬁnancial ＲＡＧ １２．５％"),
            "financialrag12.5%"
        );
    }

    #[test]
    fn hyphenation_across_line_breaks() {
        assert_eq!(
            skeleton_str("evidence retriev-\nal is hard"),
            skeleton_str("evidence retrieval is hard")
        );
        assert_eq!(
            skeleton_str("state-of-the-\nart"),
            skeleton_str("state-of-the-art")
        );
    }

    #[test]
    fn quotes_dashes_and_spacing_variants() {
        assert_eq!(
            skeleton_str("“Don’t  stop” — now"),
            skeleton_str("\"Don't stop\" - now")
        );
        assert_eq!(skeleton_str("soft\u{00AD}hyphen"), "softhyphen");
    }

    #[test]
    fn digits_keep_their_structure() {
        assert_ne!(skeleton_str("1.5 points"), skeleton_str("15 points"));
        assert_ne!(skeleton_str("1 5"), skeleton_str("15"));
        assert_eq!(skeleton_str("1,234 rows"), skeleton_str("1234 rows"));
        assert_ne!(skeleton_str("1,2"), skeleton_str("12"));
    }

    #[test]
    fn minus_signs_and_numeric_dashes_are_kept() {
        assert_ne!(
            skeleton_str("fell by \u{2212}2.1 points"),
            skeleton_str("fell by 2.1 points")
        );
        assert_eq!(skeleton_str("(\u{2212}2.1)"), skeleton_str("(-2.1)"));
        assert_eq!(skeleton_str("10 \u{2013} 20"), skeleton_str("10-20"));
        assert_ne!(skeleton_str("10-20"), skeleton_str("1020"));
        assert_eq!(
            skeleton_str("state-of-the-art BGE-M3"),
            "stateoftheartbgem3"
        );
    }

    #[test]
    fn combining_marks_compose() {
        assert_eq!(skeleton_str("Cafe\u{0301}"), skeleton_str("Café"));
    }

    #[test]
    fn offsets_point_into_the_original() {
        let text = "ab ﬁ";
        let n = normalize_str(text);
        let (sk, offs) = skeleton(&n);
        assert_eq!(sk, vec!['a', 'b', 'f', 'i']);
        assert_eq!(offs, vec![0, 1, 3, 3]);
    }

    #[test]
    fn sentence_key_hashes_collapsed_untruncated_nfc_text() {
        // printf 'It reaches 12.3 %% accuracy.' | shasum -a 256
        let want = Some([0x52, 0x79, 0x55, 0x04, 0x1d, 0x16, 0x02, 0x6a]);
        assert_eq!(sentence_key("It reaches 12.3 %\n   accuracy. "), want);
        assert_eq!(sentence_key(" It reaches 12.3 % accuracy."), want);
        assert_eq!(sentence_key("Caf\u{e9}."), sentence_key("Cafe\u{301}."));
        assert_eq!(sentence_key(" \n "), None);
        let long = "a".repeat(250);
        assert_ne!(
            sentence_key(&format!("{long} b")),
            sentence_key(&format!("{long} c"))
        );
    }

    #[test]
    fn excerpt_truncates() {
        assert_eq!(excerpt("a  b\n c", 10), "a b c");
        assert_eq!(excerpt("abcdef", 3), "abc…");
    }
}
