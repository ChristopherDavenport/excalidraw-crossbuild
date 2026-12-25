//! JavaScript string semantics the text code depends on: UTF-16 lengths,
//! the `\s` class, `String.prototype.normalize("NFC")`, and the Unicode
//! property classes used by the line-breaking regexes of `textWrapping.ts`.
//!
//! The tables in `unicode_tables.rs` were generated from V8 itself (the
//! engine upstream's tests run on), so they match `\p{…}` in its regexes.

use super::unicode_tables as tables;

fn in_ranges(ranges: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    ranges
        .binary_search_by(|&(lo, hi)| {
            if hi < c {
                std::cmp::Ordering::Less
            } else if lo > c {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// `string.length` in JS: the number of UTF-16 code units.
pub fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// `\s` in a JS regex, and the characters `String.prototype.trim*` strips
/// (WhiteSpace + LineTerminator). Differs from [`char::is_whitespace`]:
/// includes U+FEFF, excludes U+0085.
pub fn is_js_whitespace(c: char) -> bool {
    in_ranges(tables::JS_WHITESPACE, c)
}

/// `String.prototype.trimEnd`.
pub fn js_trim_end(s: &str) -> &str {
    s.trim_end_matches(is_js_whitespace)
}

/// `String.prototype.trim`.
pub fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_whitespace)
}

/// `[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]`.
pub(crate) fn is_cjk_script(c: char) -> bool {
    in_ranges(tables::CJK_SCRIPT, c)
}

/// `\p{Emoji}`.
pub(crate) fn is_emoji(c: char) -> bool {
    in_ranges(tables::EMOJI, c)
}

/// `[\p{Extended_Pictographic}\p{Emoji_Presentation}]`.
pub(crate) fn is_emoji_most(c: char) -> bool {
    in_ranges(tables::EMOJI_MOST, c)
}

/// `\p{Emoji_Modifier}`.
pub(crate) fn is_emoji_modifier(c: char) -> bool {
    in_ranges(tables::EMOJI_MODIFIER, c)
}

/// `\p{RI}` (Regional_Indicator).
pub(crate) fn is_regional_indicator(c: char) -> bool {
    in_ranges(tables::REGIONAL_INDICATOR, c)
}

// ---------------------------------------------------------------------------
// NFC (`String.prototype.normalize("NFC")`)
// ---------------------------------------------------------------------------

const S_BASE: u32 = 0xAC00;
const L_BASE: u32 = 0x1100;
const V_BASE: u32 = 0x1161;
const T_BASE: u32 = 0x11A7;
const L_COUNT: u32 = 19;
const V_COUNT: u32 = 21;
const T_COUNT: u32 = 28;
const N_COUNT: u32 = V_COUNT * T_COUNT;
const S_COUNT: u32 = L_COUNT * N_COUNT;

fn combining_class(c: u32) -> u8 {
    match tables::CANONICAL_COMBINING_CLASS.binary_search_by_key(&c, |&(cp, _)| cp) {
        Ok(i) => tables::CANONICAL_COMBINING_CLASS[i].1,
        Err(_) => 0,
    }
}

fn push_decomposed(c: u32, out: &mut Vec<u32>) {
    if (S_BASE..S_BASE + S_COUNT).contains(&c) {
        let s = c - S_BASE;
        out.push(L_BASE + s / N_COUNT);
        out.push(V_BASE + (s % N_COUNT) / T_COUNT);
        let t = s % T_COUNT;
        if t != 0 {
            out.push(T_BASE + t);
        }
        return;
    }
    match tables::CANONICAL_DECOMPOSITION.binary_search_by_key(&c, |&(cp, _)| cp) {
        Ok(i) => out.extend_from_slice(tables::CANONICAL_DECOMPOSITION[i].1),
        Err(_) => out.push(c),
    }
}

fn compose_pair(a: u32, b: u32) -> Option<u32> {
    // Hangul L + V -> LV
    if (L_BASE..L_BASE + L_COUNT).contains(&a) && (V_BASE..V_BASE + V_COUNT).contains(&b) {
        return Some(S_BASE + ((a - L_BASE) * V_COUNT + (b - V_BASE)) * T_COUNT);
    }
    // Hangul LV + T -> LVT
    if (S_BASE..S_BASE + S_COUNT).contains(&a)
        && (a - S_BASE) % T_COUNT == 0
        && (T_BASE + 1..T_BASE + T_COUNT).contains(&b)
    {
        return Some(a + (b - T_BASE));
    }
    tables::CANONICAL_COMPOSITION
        .binary_search_by(|&(l, c, _)| (l, c).cmp(&(a, b)))
        .ok()
        .map(|i| tables::CANONICAL_COMPOSITION[i].2)
}

/// `str.normalize("NFC")`: canonical decomposition, canonical ordering,
/// canonical composition (UAX #15).
pub fn nfc(s: &str) -> String {
    // fast path: ASCII is always NFC
    if s.is_ascii() {
        return s.to_owned();
    }

    let mut cps: Vec<u32> = Vec::with_capacity(s.len());
    for c in s.chars() {
        push_decomposed(c as u32, &mut cps);
    }

    // canonical ordering: stable sort of each run of non-starters by class
    let mut i = 0;
    while i < cps.len() {
        if combining_class(cps[i]) == 0 {
            i += 1;
            continue;
        }
        let start = i;
        while i < cps.len() && combining_class(cps[i]) != 0 {
            i += 1;
        }
        cps[start..i].sort_by_key(|&c| combining_class(c));
    }

    // canonical composition
    let mut out: Vec<u32> = Vec::with_capacity(cps.len());
    let mut starter: Option<usize> = None;
    // class of the last character appended after the starter; 0 means the
    // previous character is the starter itself (adjacent)
    let mut last_class: i32 = -1;
    for &c in &cps {
        let class = combining_class(c) as i32;
        if let Some(si) = starter {
            let blocked = !(last_class == 0 || last_class < class);
            if !blocked {
                if let Some(composite) = compose_pair(out[si], c) {
                    out[si] = composite;
                    continue;
                }
            }
        }
        if class == 0 {
            starter = Some(out.len());
        }
        last_class = class;
        out.push(c);
    }

    out.into_iter().filter_map(char::from_u32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_matches_js() {
        for c in [
            '\t', '\n', '\u{b}', '\u{c}', '\r', ' ', '\u{a0}', '\u{3000}', '\u{feff}', '\u{2028}',
        ] {
            assert!(is_js_whitespace(c), "{c:?}");
        }
        assert!(!is_js_whitespace('\u{85}'));
        assert!(!is_js_whitespace('a'));
        assert_eq!(js_trim_end("a \u{3000}\t"), "a");
    }

    #[test]
    fn nfc_composes() {
        // decomposed forms from upstream's "should tokenize decomposed chars" test
        let nfd = "c\u{30c}\u{3066}\u{3099}a\u{308}\u{3072}\u{309a}\u{3b5}\u{301}\u{1103}\u{1161}\u{438}\u{306}\u{1112}\u{1161}\u{11ab}";
        assert_eq!(nfc(nfd), "čでäぴέ다й한");
        assert_eq!(utf16_len(&nfc(nfd)), 8);
        // reordering: dot below (220) sorts before dot above (230), then both compose
        assert_eq!(nfc("s\u{307}\u{323}"), "\u{1e69}");
        // blocked: a mark of the same class between starter and mark
        assert_eq!(nfc("a\u{301}\u{301}"), "\u{e1}\u{301}");
        // singleton decompositions never recompose (Ohm sign -> Omega)
        assert_eq!(nfc("\u{2126}"), "\u{3a9}");
        // composition exclusions stay decomposed
        assert_eq!(nfc("\u{958}"), "\u{915}\u{93c}");
        assert_eq!(nfc("Hello 😀"), "Hello 😀");
    }
}
