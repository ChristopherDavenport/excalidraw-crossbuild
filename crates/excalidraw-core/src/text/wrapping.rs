//! Soft wrapping. Port of `packages/element/src/textWrapping.ts`.
//!
//! Upstream splits each hard line into breakable tokens with one big
//! unicode regex (`getLineBreakRegexAdvanced`) passed to `String.split`. We
//! have no regex engine, so [`parse_tokens`] reproduces `split`'s algorithm
//! (ECMAScript `RegExp.prototype[@@split]`) over a hand-written matcher that
//! tries the regex's alternatives in the same order. Offsets are in UTF-16
//! code units, as in JS.

use super::measurements::{char_width, get_line_width, TextMeasurer};
use super::unicode::{
    is_cjk_script, is_emoji, is_emoji_modifier, is_emoji_most, is_js_whitespace,
    is_regional_indicator, js_trim_end, nfc, utf16_len,
};

// ---------------------------------------------------------------------------
// Character classes (`COMMON`, `CJK` in textWrapping.ts)
// ---------------------------------------------------------------------------

/// `COMMON.HYPHEN`.
fn is_common_hyphen(c: char) -> bool {
    c == '-'
}

/// `COMMON.OPENING`: `<([{`.
fn is_common_opening(c: char) -> bool {
    matches!(c, '<' | '(' | '[' | '{')
}

/// `COMMON.CLOSING`: `>)]}.,:;!?…/`.
fn is_common_closing(c: char) -> bool {
    matches!(
        c,
        '>' | ')' | ']' | '}' | '.' | ',' | ':' | ';' | '!' | '?' | '…' | '/'
    )
}

/// `CJK.CHAR`: Han, Hiragana, Katakana and Hangul scripts plus a few symbols.
fn is_cjk_char(c: char) -> bool {
    is_cjk_script(c) || "｀＇＾〃〰〆＃＆＊＋－ー／＼＝｜￤〒￢￣".contains(c)
}

/// `CJK.OPENING`.
fn is_cjk_opening(c: char) -> bool {
    "（［｛〈《｟｢「『【〖〔〘〚＜〝".contains(c)
}

/// `CJK.CLOSING`.
fn is_cjk_closing(c: char) -> bool {
    "）］｝〉》｠｣」』】〗〕〙〛＞。．，、〟‥？！：；・〜〞".contains(c)
}

/// `CJK.CURRENCY`.
fn is_cjk_currency(c: char) -> bool {
    "￥￦￡￠＄".contains(c)
}

/// `containsCJK` (`textWrapping.ts`): any CJK character, symbol, punctuation
/// or currency sign.
pub fn contains_cjk(text: &str) -> bool {
    text.chars()
        .any(|c| is_cjk_char(c) || is_cjk_opening(c) || is_cjk_closing(c) || is_cjk_currency(c))
}

// ---------------------------------------------------------------------------
// The line-break regex
// ---------------------------------------------------------------------------

/// `EMOJI.JOINER`:
/// `(?:\p{Emoji_Modifier}|️⃣?|[\u{E0020}-\u{E007E}]+\u{E007F})?`.
/// Returns the index after it (it always matches, possibly empty).
fn match_emoji_joiner(chars: &[char], i: usize) -> usize {
    let Some(&c) = chars.get(i) else { return i };
    if is_emoji_modifier(c) {
        return i + 1;
    }
    if c == '\u{FE0F}' {
        return if chars.get(i + 1) == Some(&'\u{20E3}') {
            i + 2
        } else {
            i + 1
        };
    }
    let is_tag = |c: char| ('\u{E0020}'..='\u{E007E}').contains(&c);
    if is_tag(c) {
        let mut j = i;
        while chars.get(j).is_some_and(|&c| is_tag(c)) {
            j += 1;
        }
        // cancel tag is outside the tag range, so backtracking can't help
        if chars.get(j) == Some(&'\u{E007F}') {
            return j + 1;
        }
    }
    i
}

/// `EMOJI.FLAG`: `\p{RI}\p{RI}`.
fn match_flag(chars: &[char], i: usize) -> Option<usize> {
    let ri = |k: usize| chars.get(k).is_some_and(|&c| is_regional_indicator(c));
    (ri(i) && ri(i + 1)).then_some(i + 2)
}

/// `getEmojiRegexUnicode()` matched at `i` (sticky): returns the end of the
/// match.
///
/// `(FLAG|MOST JOINER (?:ZWJ(?:FLAG|ANY JOINER))*)`. Nothing follows the
/// star, so the first (greedy) path the backtracking engine finds is the
/// match.
fn match_emoji(chars: &[char], i: usize) -> Option<usize> {
    if let Some(end) = match_flag(chars, i) {
        return Some(end);
    }
    if !chars.get(i).is_some_and(|&c| is_emoji_most(c)) {
        return None;
    }
    let mut j = match_emoji_joiner(chars, i + 1);
    while chars.get(j) == Some(&'\u{200D}') {
        if let Some(end) = match_flag(chars, j + 1) {
            j = end;
        } else if chars.get(j + 1).is_some_and(|&c| is_emoji(c)) {
            j = match_emoji_joiner(chars, j + 2);
        } else {
            break;
        }
    }
    Some(j)
}

/// `getEmojiRegex().test(text)`: an emoji anywhere in the text.
fn contains_emoji(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    (0..chars.len()).any(|i| match_emoji(&chars, i).is_some())
}

/// The zero-width alternatives of `getLineBreakRegexAdvanced()`, at the
/// boundary before `chars[i]`.
fn is_break_opportunity(chars: &[char], i: usize) -> bool {
    let prev = i.checked_sub(1).and_then(|k| chars.get(k)).copied();
    let next = chars.get(i).copied();
    // positive lookbehind/lookahead on a class
    let prev_is = |f: &dyn Fn(char) -> bool| prev.is_some_and(f);
    let next_is = |f: &dyn Fn(char) -> bool| next.is_some_and(f);

    // Break.Before(COMMON.WHITESPACE)
    next_is(&is_js_whitespace)
        // Break.After(COMMON.WHITESPACE, COMMON.HYPHEN)
        || prev_is(&|c| is_js_whitespace(c) || is_common_hyphen(c))
        // Break.Before(CJK.CHAR, CJK.CURRENCY).NotPrecededBy(COMMON.OPENING, CJK.OPENING)
        || (!prev_is(&|c| is_common_opening(c) || is_cjk_opening(c))
            && next_is(&|c| is_cjk_char(c) || is_cjk_currency(c)))
        // Break.After(CJK.CHAR).NotFollowedBy(COMMON.HYPHEN, COMMON.CLOSING, CJK.CLOSING)
        || (prev_is(&is_cjk_char)
            && !next_is(&|c| is_common_hyphen(c) || is_common_closing(c) || is_cjk_closing(c)))
        // Break.BeforeMany(CJK.OPENING).NotPrecededBy(COMMON.OPENING)
        || (!prev_is(&is_common_opening) && !prev_is(&is_cjk_opening) && next_is(&is_cjk_opening))
        // Break.AfterMany(CJK.CLOSING).NotFollowedBy(COMMON.CLOSING)
        || (prev_is(&is_cjk_closing) && !next_is(&is_cjk_closing) && !next_is(&is_common_closing))
        // Break.AfterMany(COMMON.CLOSING).FollowedBy(COMMON.OPENING)
        || (prev_is(&is_common_closing) && !next_is(&is_common_closing) && next_is(&is_common_opening))
}

/// `parseTokens` (`textWrapping.ts`): splits a hard line into breakable
/// tokens, after normalizing it to NFC.
///
/// `line.normalize("NFC").split(getLineBreakRegex()).filter(Boolean)`.
pub fn parse_tokens(line: &str) -> Vec<String> {
    let line = nfc(line);
    let chars: Vec<char> = line.chars().collect();
    let size = chars.len();
    let slice = |a: usize, b: usize| chars[a..b].iter().collect::<String>();

    // RegExp.prototype[@@split]; positions are code points since the regex
    // has the `u` flag (AdvanceStringIndex steps by code point)
    let mut out: Vec<String> = Vec::new();
    let mut p = 0;
    let mut q = 0;
    while q < size {
        let (end, captured) = match match_emoji(&chars, q) {
            Some(e) => (Some(e), true),
            None if is_break_opportunity(&chars, q) => (Some(q), false),
            None => (None, false),
        };
        match end {
            Some(e) if e != p => {
                out.push(slice(p, q));
                if captured {
                    out.push(slice(q, e));
                }
                p = e;
                q = p;
            }
            _ => q += 1,
        }
    }
    out.push(slice(p, size));
    out.retain(|t| !t.is_empty());
    out
}

// ---------------------------------------------------------------------------
// Wrapping
// ---------------------------------------------------------------------------

/// `WrappedTextLine` (`textWrapping.ts`): a rendered visual line with its
/// source range. `start`/`end` are end-exclusive UTF-16 offsets into the
/// original text, excluding the soft breaks this module inserts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrappedTextLine {
    pub text: String,
    pub start: usize,
    pub end: usize,
}

impl WrappedTextLine {
    fn new(text: impl Into<String>, start: usize, end: usize) -> Self {
        Self {
            text: text.into(),
            start,
            end,
        }
    }
}

/// `wrapText` (`textWrapping.ts`): the text with soft line breaks inserted
/// so that no line is wider than `max_width` (where possible).
pub fn wrap_text(text: &str, font: &str, max_width: f64, m: &dyn TextMeasurer) -> String {
    get_wrapped_text_lines(text, font, max_width, m)
        .into_iter()
        .map(|l| l.text)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `getHardLineBreaks` (`textWrapping.ts`).
fn get_hard_line_breaks(text: &str) -> Vec<WrappedTextLine> {
    let mut offset = 0;
    text.split('\n')
        .map(|line| {
            let start = offset;
            let end = start + utf16_len(line);
            offset = end + 1;
            WrappedTextLine::new(line, start, end)
        })
        .collect()
}

/// `getWrappedTextLines` (`textWrapping.ts`): the visual lines together with
/// their source offsets.
pub fn get_wrapped_text_lines(
    text: &str,
    font: &str,
    max_width: f64,
    m: &dyn TextMeasurer,
) -> Vec<WrappedTextLine> {
    // a non-finite or negative width would loop forever
    if !max_width.is_finite() || max_width < 0.0 {
        return get_hard_line_breaks(text);
    }

    let mut lines = Vec::new();
    let mut offset = 0;
    for original_line in text.split('\n') {
        let original_line_width = get_line_width(original_line, font, m);
        let len = utf16_len(original_line);
        if original_line_width <= max_width {
            lines.push(WrappedTextLine::new(original_line, offset, offset + len));
        } else {
            lines.extend(wrap_line(original_line, font, max_width, offset, m));
        }
        offset += len + 1;
    }
    lines
}

/// `isSingleCharacter` (`textWrapping.ts`): `codePointAt(0)` defined and
/// `codePointAt(1)` undefined, i.e. exactly one UTF-16 code unit (so not an
/// astral character, despite the name).
fn is_single_character(s: &str) -> bool {
    utf16_len(s) == 1
}

/// `wrapLine` (`textWrapping.ts`): reflows one hard line.
fn wrap_line(
    line: &str,
    font: &str,
    max_width: f64,
    line_start: usize,
    m: &dyn TextMeasurer,
) -> Vec<WrappedTextLine> {
    let mut lines = Vec::new();
    let tokens = parse_tokens(line);

    let mut current_line = String::new();
    let mut current_line_start = line_start;
    let mut current_line_end = line_start;
    let mut current_line_width = 0.0;
    let mut token_offset = line_start;
    let mut token_index = 0;

    while token_index < tokens.len() {
        let token = tokens[token_index].as_str();
        let token_start = token_offset;
        let token_end = token_start + utf16_len(token);
        let test_line = format!("{current_line}{token}");

        let is_whitespace = token.chars().any(is_js_whitespace);

        // single code-unit tokens are summed from cached widths...
        let mut test_line_width = if is_single_character(token) {
            current_line_width + char_width(token, font, m)
        } else {
            get_line_width(&test_line, font, m)
        };

        // ...except before breaking on one: a letter kerns with its
        // neighbours, so measure the line as a whole
        if !current_line.is_empty()
            && !is_whitespace
            && test_line_width > max_width
            && is_single_character(token)
        {
            test_line_width = get_line_width(&test_line, font, m);
        }

        // build up the line, not checking the length of (possibly trailing) whitespace
        if is_whitespace || test_line_width <= max_width {
            if current_line.is_empty() {
                current_line_start = token_start;
            }
            current_line = test_line;
            current_line_end = token_end;
            current_line_width = test_line_width;
            token_offset = token_end;
            token_index += 1;
            continue;
        }

        if current_line.is_empty() {
            // the token alone is wider than `max_width`
            let mut wrapped_word = wrap_word(token, font, max_width, token_start, m);
            let trailing_line = wrapped_word
                .pop()
                .unwrap_or_else(|| WrappedTextLine::new("", token_start, token_start));
            lines.extend(wrapped_word);

            // the word's trailing line may still be joined with the next token(s)
            current_line_width = get_line_width(&trailing_line.text, font, m);
            current_line = trailing_line.text;
            current_line_start = trailing_line.start;
            current_line_end = trailing_line.end;
            token_offset = token_end;
            token_index += 1;
        } else {
            // push & reset, without consuming the token
            lines.push(trim_line_end_at_soft_break(
                &current_line,
                current_line_start,
                current_line_end,
            ));
            current_line.clear();
            current_line_start = token_start;
            current_line_end = token_start;
            current_line_width = 0.0;
        }
    }

    if !current_line.is_empty() {
        lines.push(trim_line(
            &current_line,
            current_line_start,
            current_line_end,
            font,
            max_width,
            m,
        ));
    }

    lines
}

/// `wrapWord` (`textWrapping.ts`): breaks a single token that doesn't fit on
/// an empty line, character by character.
fn wrap_word(
    word: &str,
    font: &str,
    max_width: f64,
    word_start: usize,
    m: &dyn TextMeasurer,
) -> Vec<WrappedTextLine> {
    // multi-codepoint emojis are already broken apart and mustn't be broken further
    if contains_emoji(word) {
        return vec![WrappedTextLine::new(
            word,
            word_start,
            word_start + utf16_len(word),
        )];
    }

    // `satisfiesWordInvariant` (throws in test/dev builds upstream)
    debug_assert!(
        !word.chars().any(is_js_whitespace),
        "Word should not contain any whitespaces!"
    );

    let mut lines = Vec::new();
    let mut current_line = String::new();
    let mut current_line_start = word_start;
    let mut current_line_end = word_start;
    let mut current_line_width = 0.0;
    let mut offset = word_start;

    let mut buf = [0u8; 4];
    for c in word.chars() {
        let ch: &str = c.encode_utf8(&mut buf);
        let char_start = offset;
        let char_end = char_start + c.len_utf16();
        let w = char_width(ch, font, m);
        let mut test_line_width = current_line_width + w;

        // the sum leaves out kerning, so measure the whole line before breaking
        if !current_line.is_empty() && test_line_width > max_width {
            test_line_width = get_line_width(&format!("{current_line}{ch}"), font, m);
        }

        if test_line_width <= max_width {
            if current_line.is_empty() {
                current_line_start = char_start;
            }
            current_line.push(c);
            current_line_end = char_end;
            current_line_width = test_line_width;
            offset = char_end;
            continue;
        }

        if !current_line.is_empty() {
            lines.push(WrappedTextLine::new(
                std::mem::take(&mut current_line),
                current_line_start,
                current_line_end,
            ));
        }

        current_line = ch.to_owned();
        current_line_start = char_start;
        current_line_end = char_end;
        current_line_width = w;
        offset = char_end;
    }

    if !current_line.is_empty() {
        lines.push(WrappedTextLine::new(
            current_line,
            current_line_start,
            current_line_end,
        ));
    }

    lines
}

/// `trimLine` (`textWrapping.ts`): for the last visual line of a hard line,
/// trims the trailing whitespace that exceeds `max_width`.
fn trim_line(
    line: &str,
    start: usize,
    end: usize,
    font: &str,
    max_width: f64,
    m: &dyn TextMeasurer,
) -> WrappedTextLine {
    let should_trim_whitespaces = get_line_width(line, font, m) > max_width;
    if !should_trim_whitespaces {
        return WrappedTextLine::new(line, start, end);
    }

    // split off the trailing whitespace, keeping at least one character
    // (`Math.max(1, line.trimEnd().length)`; whitespace is never astral)
    let trimmed_len = js_trim_end(line).len();
    let split_index = if trimmed_len == 0 {
        line.chars().next().map_or(0, char::len_utf8)
    } else {
        trimmed_len
    };
    let mut trimmed_line = line[..split_index].to_owned();
    let whitespaces = &line[split_index..];

    let mut trimmed_line_width = get_line_width(&trimmed_line, font, m);

    let mut buf = [0u8; 4];
    for c in whitespaces.chars() {
        let w = char_width(c.encode_utf8(&mut buf), font, m);
        let test_line_width = trimmed_line_width + w;
        if test_line_width > max_width {
            break;
        }
        trimmed_line.push(c);
        trimmed_line_width = test_line_width;
    }

    let removed = utf16_len(line) - utf16_len(&trimmed_line);
    WrappedTextLine::new(trimmed_line, start, end - removed)
}

/// `trimLineEndAtSoftBreak` (`textWrapping.ts`): drops trailing whitespace at
/// an internal soft break.
fn trim_line_end_at_soft_break(line: &str, start: usize, end: usize) -> WrappedTextLine {
    let trimmed_line = js_trim_end(line);
    let removed = utf16_len(line) - utf16_len(trimmed_line);
    WrappedTextLine::new(trimmed_line, start, end - removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_matcher() {
        let chars: Vec<char> = "👨‍👩‍👧‍👦x".chars().collect();
        assert_eq!(match_emoji(&chars, 0), Some(7));
        let chars: Vec<char> = "🏴\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F}"
            .chars()
            .collect();
        assert_eq!(match_emoji(&chars, 0), Some(chars.len()));
        // unterminated tag sequence: the joiner matches empty
        let chars: Vec<char> = "🏴\u{E0067}".chars().collect();
        assert_eq!(match_emoji(&chars, 0), Some(1));
        // a dangling ZWJ is not consumed
        let chars: Vec<char> = "😀\u{200D}a".chars().collect();
        assert_eq!(match_emoji(&chars, 0), Some(1));
        assert!(!contains_emoji("f0️⃣g"));
        assert!(contains_emoji("a😀"));
    }

    #[test]
    fn cjk_detection() {
        assert!(contains_cjk("Hello 世界"));
        assert!(contains_cjk("「"));
        assert!(contains_cjk("＄"));
        assert!(!contains_cjk("Hello, world!"));
    }
}
