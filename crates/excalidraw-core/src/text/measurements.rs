//! Text measurement. Port of `packages/element/src/textMeasurements.ts`.
//!
//! Upstream measures on a canvas, behind the `TextMetricsProvider` interface
//! (`getLineWidth(text, fontString)`), resolved per `RenderEnvironment`. Here
//! that interface is the [`TextMeasurer`] trait, passed explicitly; the
//! platform implements it (through FFI) and tests use [`TestMeasurer`].

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use super::font::{get_font_string, DEFAULT_FONT_FAMILY, DEFAULT_FONT_SIZE};
use super::unicode::utf16_len;
use crate::model::{Element, FontFamily, TextData};

/// `BOUND_TEXT_PADDING` (`constants.ts`).
pub const BOUND_TEXT_PADDING: f64 = 5.0;

/// Measures text. Port of upstream's `TextMetricsProvider`.
///
/// `font` is a CSS font shorthand as built by [`super::get_font_string`],
/// e.g. `"20px Excalifont, Xiaolai, sans-serif, Segoe UI Emoji"`: size in
/// px, then the family list (custom families appear under their generated
/// CSS name, see [`super::get_custom_font_css_family`]).
///
/// Object-safe so that a platform can implement it over FFI.
pub trait TextMeasurer {
    /// `getLineWidth`: the advance width, in CSS px, of a single line of text
    /// (`text` contains no `\n`) as the canvas' `measureText(text).width`
    /// reports it with `textRendering = "optimizeLegibility"`.
    fn line_width(&self, text: &str, font: &str) -> f64;

    /// The per-character width cache upstream keeps per environment
    /// (`charWidth`). `None` (the default) measures every character anew and
    /// makes [`get_max_char_width`] / [`get_min_char_width`] report
    /// "unmeasured" (0).
    fn char_width_cache(&self) -> Option<&CharWidthCache> {
        None
    }
}

/// `charWidth`'s cache (`textMeasurements.ts`): single-character widths by
/// font string, keyed (as upstream) by the character's *first UTF-16 code
/// unit*.
#[derive(Debug, Default)]
pub struct CharWidthCache {
    by_font: Mutex<HashMap<String, BTreeMap<u16, f64>>>,
}

impl CharWidthCache {
    pub fn new() -> Self {
        Self::default()
    }

    fn get(&self, font: &str, unit: u16) -> Option<f64> {
        let map = self.by_font.lock().ok()?;
        map.get(font)?.get(&unit).copied()
    }

    fn insert(&self, font: &str, unit: u16, width: f64) {
        if let Ok(mut map) = self.by_font.lock() {
            map.entry(font.to_owned()).or_default().insert(unit, width);
        }
    }

    /// `charWidth.getCache`: the cached widths of a font, if any.
    pub fn get_cache(&self, font: &str) -> Option<BTreeMap<u16, f64>> {
        self.by_font.lock().ok()?.get(font).cloned()
    }

    /// `charWidth.clearCache`: drops (rather than empties) a font's widths,
    /// so that the approximation helpers fall back to measuring.
    pub fn clear_cache(&self, font: &str) {
        if let Ok(mut map) = self.by_font.lock() {
            map.remove(font);
        }
    }

    /// Drops every font's widths. Not upstream: the FFI calls it after the
    /// app's measurer failed, so widths measured as a fallback during that
    /// call aren't kept.
    pub fn clear(&self) {
        if let Ok(mut map) = self.by_font.lock() {
            map.clear();
        }
    }
}

/// Reproduces upstream's test environment: `jest-canvas-mock` reports
/// `measureText(text).width` as `text.length` (UTF-16 code units), which the
/// test branch of `CanvasTextMetricsProvider.getLineWidth` multiplies by 10.
/// The font is ignored.
#[derive(Debug)]
pub struct TestMeasurer {
    /// Width per UTF-16 code unit; 10 in upstream's test env.
    pub unit_width: f64,
    cache: CharWidthCache,
}

impl TestMeasurer {
    pub fn new() -> Self {
        Self::with_unit_width(10.0)
    }

    /// A measurer reporting `unit_width` per UTF-16 code unit, like the
    /// custom render environments upstream's tests build.
    pub fn with_unit_width(unit_width: f64) -> Self {
        Self {
            unit_width,
            cache: CharWidthCache::new(),
        }
    }
}

impl Default for TestMeasurer {
    fn default() -> Self {
        Self::new()
    }
}

impl TextMeasurer for TestMeasurer {
    fn line_width(&self, text: &str, _font: &str) -> f64 {
        utf16_len(text) as f64 * self.unit_width
    }

    fn char_width_cache(&self) -> Option<&CharWidthCache> {
        Some(&self.cache)
    }
}

/// Width and height of a block of text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextMetrics {
    pub width: f64,
    pub height: f64,
}

/// `parseFloat` applied to a font string: the leading decimal literal.
pub(crate) fn parse_float_prefix(s: &str) -> f64 {
    let s = s.trim_start_matches(super::unicode::is_js_whitespace);
    let b = s.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    if s[i..].starts_with("Infinity") {
        return if b.first() == Some(&b'-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let digits_start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut mantissa_digits = i - digits_start;
    if i < b.len() && b[i] == b'.' {
        let frac_start = i + 1;
        let mut j = frac_start;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        mantissa_digits += j - frac_start;
        if mantissa_digits > 0 {
            i = j;
        }
    }
    if mantissa_digits == 0 {
        return f64::NAN;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    s[..i].parse().unwrap_or(f64::NAN)
}

/// `Math.max(a, b)`: NaN wins.
pub(crate) fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

/// `Math.min(a, b)`: NaN wins.
pub(crate) fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

/// `measureText` (`textMeasurements.ts`). Empty lines count as one space so
/// that leading/trailing empty lines take up height.
pub fn measure_text(text: &str, font: &str, line_height: f64, m: &dyn TextMeasurer) -> TextMetrics {
    let text = text
        .split('\n')
        .map(|x| if x.is_empty() { " " } else { x })
        .collect::<Vec<_>>()
        .join("\n");
    let font_size = parse_float_prefix(font);
    let height = get_text_height(&text, font_size, line_height);
    let width = get_text_width(&text, font, m);
    TextMetrics { width, height }
}

/// `DUMMY_TEXT` (`textMeasurements.ts`).
const DUMMY_TEXT: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

/// `getApproxMinLineWidth` (`textMeasurements.ts`): the widest character
/// measured so far in this font plus padding; if none were, the widest of
/// `DUMMY_TEXT`'s.
pub fn get_approx_min_line_width(font: &str, line_height: f64, m: &dyn TextMeasurer) -> f64 {
    let max_char_width = get_max_char_width(font, m);
    if max_char_width == 0.0 {
        let one_per_line = DUMMY_TEXT
            .chars()
            .map(String::from)
            .collect::<Vec<_>>()
            .join("\n");
        return measure_text(&one_per_line, font, line_height, m).width + BOUND_TEXT_PADDING * 2.0;
    }
    max_char_width + BOUND_TEXT_PADDING * 2.0
}

/// `getMinTextElementWidth` (`textMeasurements.ts`).
pub fn get_min_text_element_width(font: &str, line_height: f64, m: &dyn TextMeasurer) -> f64 {
    measure_text("", font, line_height, m).width + BOUND_TEXT_PADDING * 2.0
}

/// `isMeasureTextSupported` (`textMeasurements.ts`).
pub fn is_measure_text_supported(m: &dyn TextMeasurer) -> bool {
    let font = get_font_string(DEFAULT_FONT_SIZE, &FontFamily::Id(DEFAULT_FONT_FAMILY));
    get_text_width(DUMMY_TEXT, &font, m) > 0.0
}

/// `normalizeEOL` (`common/src/utils.ts`): `\r\n` and `\r` become `\n`.
pub fn normalize_eol(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// `normalizeText` (`textMeasurements.ts`): normalized line endings, tabs
/// replaced by 8 spaces.
pub fn normalize_text(text: &str) -> String {
    normalize_eol(text).replace('\t', "        ")
}

/// `splitIntoLines` (`textMeasurements.ts`).
pub fn split_into_lines(text: &str) -> Vec<String> {
    normalize_text(text)
        .split('\n')
        .map(str::to_owned)
        .collect()
}

/// `detectLineHeight` (`textMeasurements.ts`): unitless line height derived
/// from a text element's height, for legacy elements without one.
pub fn detect_line_height(text_element: &Element) -> Option<f64> {
    let t: &TextData = text_element.text()?;
    let line_count = split_into_lines(&t.text).len() as f64;
    Some(text_element.height / line_count / t.font_size)
}

/// `getLineHeightInPx` (`textMeasurements.ts`).
pub fn get_line_height_in_px(font_size: f64, line_height: f64) -> f64 {
    font_size * line_height
}

/// `getApproxMinLineHeight` (`textMeasurements.ts`).
pub fn get_approx_min_line_height(font_size: f64, line_height: f64) -> f64 {
    get_line_height_in_px(font_size, line_height) + BOUND_TEXT_PADDING * 2.0
}

/// `getLineWidth` (`textMeasurements.ts`).
pub fn get_line_width(text: &str, font: &str, m: &dyn TextMeasurer) -> f64 {
    m.line_width(text, font)
}

/// `getTextWidth` (`textMeasurements.ts`): width of the widest line.
pub fn get_text_width(text: &str, font: &str, m: &dyn TextMeasurer) -> f64 {
    split_into_lines(text).iter().fold(0.0, |width, line| {
        js_max(width, get_line_width(line, font, m))
    })
}

/// `getTextHeight` (`textMeasurements.ts`).
pub fn get_text_height(text: &str, font_size: f64, line_height: f64) -> f64 {
    let line_count = split_into_lines(text).len() as f64;
    get_line_height_in_px(font_size, line_height) * line_count
}

/// `charWidth.calculate` (`textMeasurements.ts`): width of a single
/// character, cached per font by its first UTF-16 code unit.
pub fn char_width(c: &str, font: &str, m: &dyn TextMeasurer) -> f64 {
    let Some(cache) = m.char_width_cache() else {
        return get_line_width(c, font, m);
    };
    // `char.charCodeAt(0)`; NaN (empty string) keys the same slot in JS's
    // array as... nothing sensible, so measure it uncached
    let Some(unit) = c.encode_utf16().next() else {
        return get_line_width(c, font, m);
    };
    if let Some(w) = cache.get(font, unit) {
        return w;
    }
    let w = get_line_width(c, font, m);
    cache.insert(font, unit, w);
    w
}

/// `getMinCharWidth` (`textMeasurements.ts`): 0 when nothing is cached.
pub fn get_min_char_width(font: &str, m: &dyn TextMeasurer) -> f64 {
    match m.char_width_cache().and_then(|c| c.get_cache(font)) {
        // Math.min(...[]) is Infinity
        Some(widths) => widths.values().fold(f64::INFINITY, |a, &b| js_min(a, b)),
        None => 0.0,
    }
}

/// `getMaxCharWidth` (`textMeasurements.ts`): 0 when nothing is cached.
pub fn get_max_char_width(font: &str, m: &dyn TextMeasurer) -> f64 {
    match m.char_width_cache().and_then(|c| c.get_cache(font)) {
        // Math.max(...[]) is -Infinity
        Some(widths) => widths
            .values()
            .fold(f64::NEG_INFINITY, |a, &b| js_max(a, b)),
        None => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_float_like_js() {
        assert_eq!(parse_float_prefix("20px Virgil"), 20.0);
        assert_eq!(parse_float_prefix("27.5px x"), 27.5);
        assert_eq!(parse_float_prefix("1e+21px x"), 1e21);
        assert_eq!(parse_float_prefix("  -.5e1px"), -5.0);
        assert_eq!(parse_float_prefix("Infinitypx"), f64::INFINITY);
        assert_eq!(parse_float_prefix("5.px"), 5.0);
        assert_eq!(parse_float_prefix("2epx"), 2.0);
        assert!(parse_float_prefix("NaNpx").is_nan());
        assert!(parse_float_prefix(".px").is_nan());
    }
}
