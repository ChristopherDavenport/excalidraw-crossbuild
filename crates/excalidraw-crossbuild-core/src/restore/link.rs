//! Link sanitising: `normalizeLink` (`packages/common/src/url.ts`) and the
//! `sanitizeUrl` it calls (`@braintree/sanitize-url` 6.0.2, MIT).

use crate::text::unicode::js_trim;

/// `normalizeLink` (`packages/common/src/url.ts`).
pub fn normalize_link(link: &str) -> String {
    let link = js_trim(link);
    if link.is_empty() {
        return String::new();
    }
    sanitize_url(&escape_double_quotes(link))
}

/// `escapeDoubleQuotes` (`packages/common/src/utils.ts`).
fn escape_double_quotes(s: &str) -> String {
    s.replace('"', "&quot;")
}

/// `sanitizeUrl` from `@braintree/sanitize-url` 6.0.2.
pub fn sanitize_url(url: &str) -> String {
    let decoded = decode_html_characters(url);
    let without_entities = remove_html_ctrl_entities(&decoded);
    let without_ctrl: String = without_entities
        .chars()
        .filter(|c| !is_ctrl_character(*c))
        .collect();
    let sanitized = js_trim(&without_ctrl);
    if sanitized.is_empty() {
        return "about:blank".into();
    }
    // isRelativeUrlWithoutProtocol
    if sanitized.starts_with('.') || sanitized.starts_with('/') {
        return sanitized.into();
    }
    let Some(url_scheme) = first_url_scheme_match(sanitized) else {
        return sanitized.into();
    };
    if is_invalid_protocol(url_scheme) {
        return "about:blank".into();
    }
    sanitized.into()
}

/// `\w`
fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `str.replace(/&#(\w+)(^\w|;)?/g, (match, dec) => String.fromCharCode(dec))`.
///
/// `^` cannot match mid-string, so the optional group only ever takes a `;`.
fn decode_html_characters(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '&' && chars.get(i + 1) == Some(&'#') {
            let start = i + 2;
            let mut end = start;
            while end < chars.len() && is_word(chars[end]) {
                end += 1;
            }
            if end > start {
                let dec: String = chars[start..end].iter().collect();
                out.push(from_char_code(super::js::string_to_number(&dec)));
                i = if chars.get(end) == Some(&';') {
                    end + 1
                } else {
                    end
                };
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// `String.fromCharCode(n)`: one UTF-16 code unit (`ToUint16`).
///
/// DEVIATION: a lone surrogate cannot live in a Rust string and becomes U+FFFD.
fn from_char_code(n: f64) -> char {
    let unit = if n.is_finite() {
        (n.trunc().rem_euclid(65536.0)) as u32
    } else {
        0
    };
    char::from_u32(unit).unwrap_or('\u{FFFD}')
}

/// `str.replace(/&(newline|tab);/gi, "")`.
fn remove_html_ctrl_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let matched = ["newline;", "tab;"].iter().find_map(|word| {
            let head = after.get(..word.len())?;
            head.eq_ignore_ascii_case(word).then_some(word.len())
        });
        match matched {
            Some(len) => rest = &after[len..],
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `/[\u0000-\u001F\u007F-\u009F -‍﻿]/`
fn is_ctrl_character(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{1F}' | '\u{7F}'..='\u{9F}' | '\u{2000}'..='\u{200D}' | '\u{FEFF}')
}

fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// The first match of `/^.+(:|&colon;)/gim`: the longest line prefix (of at
/// least one character before the colon) that ends in `:` or `&colon;`,
/// in the first line that has one.
fn first_url_scheme_match(s: &str) -> Option<&str> {
    let mut line_start = 0;
    loop {
        let line_end = s[line_start..]
            .find(is_line_terminator)
            .map_or(s.len(), |p| line_start + p);
        let line = &s[line_start..line_end];
        // greedy `.+`: try the last possible end first
        let mut best: Option<usize> = None;
        for (i, _) in line.char_indices().skip(1) {
            let tail = &line[i..];
            if tail.starts_with(':') {
                best = Some(i + 1);
            } else if tail.starts_with("&colon;") {
                best = Some(i + "&colon;".len());
            }
        }
        if let Some(end) = best {
            return Some(&line[..end]);
        }
        if line_end >= s.len() {
            return None;
        }
        let terminator_len = s[line_end..].chars().next().map_or(1, char::len_utf8);
        line_start = line_end + terminator_len;
    }
}

/// `/^([^\w]*)(javascript|data|vbscript)/im.test(scheme)`.
fn is_invalid_protocol(scheme: &str) -> bool {
    scheme.split(is_line_terminator).any(|line| {
        let rest = line.trim_start_matches(|c: char| !is_word(c));
        ["javascript", "data", "vbscript"].iter().any(|p| {
            rest.get(..p.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(p))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_like_braintree() {
        assert_eq!(sanitize_url("https://example.com"), "https://example.com");
        assert_eq!(sanitize_url("javascript:alert(1)"), "about:blank");
        assert_eq!(sanitize_url("  JaVaScRiPt:alert(1)"), "about:blank");
        assert_eq!(sanitize_url("&#106;avascript:alert(1)"), "about:blank");
        assert_eq!(sanitize_url("java\u{0}script:alert(1)"), "about:blank");
        assert_eq!(sanitize_url("data:text/html,x"), "about:blank");
        assert_eq!(sanitize_url("javascript&colon;alert(1)"), "about:blank");
        assert_eq!(
            sanitize_url("/relative/javascript:x"),
            "/relative/javascript:x"
        );
        assert_eq!(sanitize_url("www.example.com"), "www.example.com");
        assert_eq!(sanitize_url(""), "about:blank");
        assert_eq!(sanitize_url("&newline;"), "about:blank");
        assert_eq!(sanitize_url("mailto:a@b.c"), "mailto:a@b.c");
    }

    #[test]
    fn normalizes_links() {
        assert_eq!(normalize_link("  "), "");
        assert_eq!(
            normalize_link(" https://x.y/\"q\" "),
            "https://x.y/&quot;q&quot;"
        );
    }
}
