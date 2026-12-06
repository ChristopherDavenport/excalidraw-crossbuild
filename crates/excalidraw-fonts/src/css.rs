//! The CSS `font` shorthand, as far as Excalidraw's font strings use it.

/// A parsed `font` shorthand: `"20px Excalifont, Xiaolai, sans-serif"`.
#[derive(Clone, Debug, PartialEq)]
pub struct FontSpec<'a> {
    /// Font size in CSS px.
    pub size_px: f64,
    /// The family list, unquoted, in order.
    pub families: Vec<&'a str>,
}

/// The canvas' default font, used when a font string does not parse (a
/// canvas ignores an invalid `font` assignment).
pub const DEFAULT_CANVAS_FONT: &str = "10px sans-serif";

const PREFIX_KEYWORDS: &[&str] = &[
    "normal",
    "italic",
    "oblique",
    "small-caps",
    "bold",
    "bolder",
    "lighter",
    "ultra-condensed",
    "extra-condensed",
    "condensed",
    "semi-condensed",
    "semi-expanded",
    "expanded",
    "extra-expanded",
    "ultra-expanded",
];

/// Parses `[style] [variant] [weight] [stretch] <size>[/<line-height>]
/// <family>[, <family>]*`. Sizes are accepted in `px` only (all Excalidraw
/// builds); style/weight keywords are skipped (the bundled families have a
/// single face per code point). Returns `None` where a canvas would reject
/// the string.
pub fn parse_font(font: &str) -> Option<FontSpec<'_>> {
    let mut rest = font.trim_start();
    let size_px = loop {
        let end = rest
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(rest.len());
        let token = &rest[..end];
        let size = token.split('/').next().unwrap_or(token);
        if let Some(num) = size.strip_suffix("px") {
            let v: f64 = num.parse().ok()?;
            rest = &rest[end..];
            break v;
        }
        let is_keyword = PREFIX_KEYWORDS
            .iter()
            .any(|k| k.eq_ignore_ascii_case(token))
            || (token.len() == 3 && token.bytes().all(|b| b.is_ascii_digit()));
        if !is_keyword || end == rest.len() {
            return None;
        }
        rest = rest[end..].trim_start();
    };
    if !size_px.is_finite() || size_px < 0.0 {
        return None;
    }
    let families: Vec<&str> = rest
        .split(',')
        .map(|f| {
            let f = f.trim();
            f.strip_prefix('"')
                .and_then(|f| f.strip_suffix('"'))
                .or_else(|| f.strip_prefix('\'').and_then(|f| f.strip_suffix('\'')))
                .unwrap_or(f)
        })
        .collect();
    if families.iter().any(|f| f.is_empty()) {
        return None;
    }
    Some(FontSpec { size_px, families })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_excalidraw_font_strings() {
        let s = parse_font("20px Excalifont, Xiaolai, sans-serif, Segoe UI Emoji").unwrap();
        assert_eq!(s.size_px, 20.0);
        assert_eq!(
            s.families,
            ["Excalifont", "Xiaolai", "sans-serif", "Segoe UI Emoji"]
        );
        let s = parse_font("27.5px \"Lilita One\", 'Segoe UI Emoji'").unwrap();
        assert_eq!(s.size_px, 27.5);
        assert_eq!(s.families, ["Lilita One", "Segoe UI Emoji"]);
        let s = parse_font("italic bold 1e1px/1.2 Virgil").unwrap();
        assert_eq!(s.size_px, 10.0);
        assert_eq!(s.families, ["Virgil"]);
    }

    #[test]
    fn rejects_what_a_canvas_rejects() {
        assert_eq!(parse_font("Excalifont"), None);
        assert_eq!(parse_font("20px"), None);
        assert_eq!(parse_font("20px Virgil,"), None);
        assert_eq!(parse_font("-1px Virgil"), None);
        assert_eq!(parse_font("20pt Virgil"), None);
    }
}
