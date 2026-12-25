//! Dark-mode colors: `applyDarkModeFilter` / `removeDarkModeFilter` and
//! `rgbToHex` (`packages/common/src/colors.ts`), on top of the parts of
//! tinycolor2 1.6.0 they use (`tinycolor(color).getAlpha()` / `.toRgb()`).
//!
//! tinycolor2 1.6.0, Copyright (c) Brian Grinstead, MIT License.

use crate::geometry::math::clamp;
use crate::rough::jsmath;

/// `DARK_THEME_FILTER` (`constants.ts`): the CSS filter dark mode applies
/// to SVG images.
pub const DARK_THEME_FILTER: &str = "invert(93%) hue-rotate(180deg)";

const DARK_MODE_FILTER_INVERT_PERCENT: f64 = 93.0;
const DARK_MODE_FILTER_HUE_ROTATE_DEGREES: f64 = 180.0;

/// A parsed tinycolor: `toRgb()` (rounded channels) and the alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
    /// `isValid()`.
    pub ok: bool,
}

/// `\s` in a JS regular expression.
fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// Length of a tinycolor `CSS_UNIT` at the start of `s`
/// (`[-+]?\d*\.\d+%?` or `[-+]?\d+%?`).
// DUP(tinycolor): same matcher as the private one in `rough::shape`.
fn css_unit_len(s: &[char]) -> Option<usize> {
    let mut i = 0;
    if i < s.len() && (s[i] == '-' || s[i] == '+') {
        i += 1;
    }
    let digits = |from: usize| s[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let int = digits(i);
    let mut end = None;
    if i + int < s.len() && s[i + int] == '.' {
        let frac = digits(i + int + 1);
        if frac > 0 {
            end = Some(i + int + 1 + frac);
        }
    }
    if end.is_none() && int > 0 {
        end = Some(i + int);
    }
    let mut e = end?;
    if e < s.len() && s[e] == '%' {
        e += 1;
    }
    Some(e)
}

/// `new RegExp(prefix + PERMISSIVE_MATCH{n}).exec(color)`: the captured
/// units.
// DUP(tinycolor): same matcher as the private one in `rough::shape`.
fn match_permissive(color: &str, prefix: &str, n: usize) -> Option<Vec<String>> {
    let chars: Vec<char> = color.chars().collect();
    let pre: Vec<char> = prefix.chars().collect();
    'start: for start in 0..chars.len() {
        if !chars[start..].starts_with(&pre) {
            continue;
        }
        let mut i = start + pre.len();
        let mut units = Vec::with_capacity(n);
        for k in 0..n {
            let sep_ok = |c: char| {
                if k == 0 {
                    is_js_whitespace(c) || c == '|' || c == '('
                } else {
                    is_js_whitespace(c) || c == '|' || c == ','
                }
            };
            let seps = chars[i..].iter().take_while(|c| sep_ok(**c)).count();
            if seps == 0 {
                continue 'start;
            }
            i += seps;
            let Some(len) = css_unit_len(&chars[i..]) else {
                continue 'start;
            };
            units.push(chars[i..i + len].iter().collect());
            i += len;
        }
        return Some(units);
    }
    None
}

/// A value of tinycolor's intermediate object: a captured string or a number.
#[derive(Clone, Debug)]
enum Unit {
    Str(String),
    Num(f64),
}

/// JS `parseFloat` of a CSS unit (or a number).
fn parse_float(u: &Unit) -> f64 {
    match u {
        Unit::Num(n) => *n,
        Unit::Str(s) => {
            let t = s.trim_end_matches('%');
            let t = t.strip_prefix('+').unwrap_or(t);
            let t = if let Some(rest) = t.strip_prefix("-.") {
                format!("-0.{rest}")
            } else if let Some(rest) = t.strip_prefix('.') {
                format!("0.{rest}")
            } else {
                t.to_owned()
            };
            t.parse().unwrap_or(f64::NAN)
        }
    }
}

/// `bound01(n, max)`.
fn bound01(n: &Unit, max: f64) -> f64 {
    let one_point_zero = matches!(n, Unit::Str(s) if s.contains('.') && parse_float(n) == 1.0);
    let n = if one_point_zero {
        Unit::Str("100%".into())
    } else {
        n.clone()
    };
    let process_percent = matches!(&n, Unit::Str(s) if s.contains('%'));
    let mut v = jsmath::min(max, jsmath::max(0.0, parse_float(&n)));
    if process_percent {
        // parseInt(n * max, 10): truncation of a value in [0, max * max]
        v = (v * max).trunc() / 100.0;
    }
    if (v - max).abs() < 0.000001 {
        return 1.0;
    }
    (v % max) / max
}

/// `boundAlpha(a)`.
fn bound_alpha(a: f64) -> f64 {
    if a.is_nan() || !(0.0..=1.0).contains(&a) {
        1.0
    } else {
        a
    }
}

/// `convertToPercentage(n)`.
fn convert_to_percentage(n: &Unit) -> Unit {
    // `n <= 1` converts the string with `Number()`: "50%" is NaN
    let v = match n {
        Unit::Str(s) if s.contains('%') => f64::NAN,
        _ => parse_float(n),
    };
    if v <= 1.0 {
        Unit::Str(format!("{}%", jsmath::number_to_string(v * 100.0)))
    } else {
        n.clone()
    }
}

fn hsl_to_rgb(h: &Unit, s: &Unit, l: &Unit) -> [f64; 3] {
    let h = bound01(h, 360.0);
    let s = bound01(s, 100.0);
    let l = bound01(l, 100.0);
    let hue2rgb = |p: f64, q: f64, mut t: f64| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            return p + (q - p) * 6.0 * t;
        }
        if t < 1.0 / 2.0 {
            return q;
        }
        if t < 2.0 / 3.0 {
            return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
        }
        p
    };
    let (r, g, b);
    if s == 0.0 {
        r = l;
        g = l;
        b = l;
    } else {
        let q = if l < 0.5 {
            l * (1.0 + s)
        } else {
            l + s - l * s
        };
        let p = 2.0 * l - q;
        r = hue2rgb(p, q, h + 1.0 / 3.0);
        g = hue2rgb(p, q, h);
        b = hue2rgb(p, q, h - 1.0 / 3.0);
    }
    [r * 255.0, g * 255.0, b * 255.0]
}

fn hsv_to_rgb(h: &Unit, s: &Unit, v: &Unit) -> [f64; 3] {
    let h = bound01(h, 360.0) * 6.0;
    let s = bound01(s, 100.0);
    let v = bound01(v, 100.0);
    let i = h.floor();
    let f = h - i;
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    let m = (i % 6.0) as usize;
    let r = [v, q, p, p, t, v][m];
    let g = [t, v, v, q, p, p][m];
    let b = [p, p, t, v, v, q][m];
    [r * 255.0, g * 255.0, b * 255.0]
}

enum Parsed {
    Rgb([Unit; 3], Option<Unit>),
    Hsl([Unit; 3], Option<Unit>),
    Hsv([Unit; 3], Option<Unit>),
    Invalid,
}

fn hex_pairs(s: &str, n: usize, doubled: bool) -> Option<Vec<f64>> {
    let s = s.strip_prefix('#').unwrap_or(s);
    if s.len() != if doubled { n } else { n * 2 } || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(
        (0..n)
            .map(|i| {
                let part = if doubled {
                    s[i..=i].repeat(2)
                } else {
                    s[i * 2..i * 2 + 2].to_owned()
                };
                u8::from_str_radix(&part, 16).map_or(f64::NAN, f64::from)
            })
            .collect(),
    )
}

/// `stringInputToObject(color)`.
fn string_input_to_object(color: &str) -> Parsed {
    let mut color = color.trim_matches(is_js_whitespace).to_lowercase();
    if let Ok(i) = NAMES.binary_search_by(|(k, _)| k.cmp(&color.as_str())) {
        color = NAMES[i].1.to_owned();
    } else if color == "transparent" {
        return Parsed::Rgb(
            [Unit::Num(0.0), Unit::Num(0.0), Unit::Num(0.0)],
            Some(Unit::Num(0.0)),
        );
    }
    let three = |u: Vec<String>| -> [Unit; 3] {
        let mut it = u.into_iter().map(Unit::Str);
        [it.next().unwrap(), it.next().unwrap(), it.next().unwrap()]
    };
    let four = |mut u: Vec<String>| -> ([Unit; 3], Option<Unit>) {
        let a = u.pop().map(Unit::Str);
        (three(u), a)
    };
    if let Some(u) = match_permissive(&color, "rgb", 3) {
        return Parsed::Rgb(three(u), None);
    }
    if let Some(u) = match_permissive(&color, "rgba", 4) {
        let (c, a) = four(u);
        return Parsed::Rgb(c, a);
    }
    if let Some(u) = match_permissive(&color, "hsl", 3) {
        return Parsed::Hsl(three(u), None);
    }
    if let Some(u) = match_permissive(&color, "hsla", 4) {
        let (c, a) = four(u);
        return Parsed::Hsl(c, a);
    }
    if let Some(u) = match_permissive(&color, "hsv", 3) {
        return Parsed::Hsv(three(u), None);
    }
    if let Some(u) = match_permissive(&color, "hsva", 4) {
        let (c, a) = four(u);
        return Parsed::Hsv(c, a);
    }
    let rgb = |v: &[f64]| [Unit::Num(v[0]), Unit::Num(v[1]), Unit::Num(v[2])];
    if let Some(v) = hex_pairs(&color, 4, false) {
        return Parsed::Rgb(rgb(&v), Some(Unit::Num(v[3] / 255.0)));
    }
    if let Some(v) = hex_pairs(&color, 3, false) {
        return Parsed::Rgb(rgb(&v), None);
    }
    if let Some(v) = hex_pairs(&color, 4, true) {
        return Parsed::Rgb(rgb(&v), Some(Unit::Num(v[3] / 255.0)));
    }
    if let Some(v) = hex_pairs(&color, 3, true) {
        return Parsed::Rgb(rgb(&v), None);
    }
    Parsed::Invalid
}

/// `tinycolor(color)`: `toRgb()` and `getAlpha()`.
pub fn tinycolor(color: &str) -> Rgba {
    let (rgb, a, ok) = match string_input_to_object(color) {
        Parsed::Rgb([r, g, b], a) => (
            [
                bound01(&r, 255.0) * 255.0,
                bound01(&g, 255.0) * 255.0,
                bound01(&b, 255.0) * 255.0,
            ],
            a,
            true,
        ),
        Parsed::Hsv([h, s, v], a) => (
            hsv_to_rgb(&h, &convert_to_percentage(&s), &convert_to_percentage(&v)),
            a,
            true,
        ),
        Parsed::Hsl([h, s, l], a) => (
            hsl_to_rgb(&h, &convert_to_percentage(&s), &convert_to_percentage(&l)),
            a,
            true,
        ),
        Parsed::Invalid => ([0.0; 3], None, false),
    };
    let a = bound_alpha(a.map_or(1.0, |a| parse_float(&a)));
    let ch = |v: f64| {
        let v = jsmath::min(255.0, jsmath::max(v, 0.0));
        // the constructor rounds values below 1, `toRgb` all of them
        jsmath::round(v)
    };
    Rgba {
        r: ch(rgb[0]),
        g: ch(rgb[1]),
        b: ch(rgb[2]),
        a,
        ok,
    }
}

fn css_hue_rotate(red: f64, green: f64, blue: f64, degrees: f64) -> [f64; 3] {
    let r = red / 255.0;
    let g = green / 255.0;
    let b = blue / 255.0;
    let a = (degrees * std::f64::consts::PI) / 180.0;
    let c = jsmath::cos(a);
    let s = jsmath::sin(a);
    let matrix = [
        0.213 + c * 0.787 - s * 0.213,
        0.715 - c * 0.715 - s * 0.715,
        0.072 - c * 0.072 + s * 0.928,
        0.213 - c * 0.213 + s * 0.143,
        0.715 + c * 0.285 + s * 0.14,
        0.072 - c * 0.072 - s * 0.283,
        0.213 - c * 0.213 - s * 0.787,
        0.715 - c * 0.715 + s * 0.715,
        0.072 + c * 0.928 + s * 0.072,
    ];
    let new_r = r * matrix[0] + g * matrix[1] + b * matrix[2];
    let new_g = r * matrix[3] + g * matrix[4] + b * matrix[5];
    let new_b = r * matrix[6] + g * matrix[7] + b * matrix[8];
    let f = |v: f64| jsmath::round(jsmath::max(0.0, jsmath::min(1.0, v)) * 255.0);
    [f(new_r), f(new_g), f(new_b)]
}

fn css_invert(r: f64, g: f64, b: f64, percent: f64) -> [f64; 3] {
    let p = clamp(percent, 0.0, 100.0) / 100.0;
    let inv = |color: f64| {
        let inverted = color * (1.0 - p) + (255.0 - color) * p;
        jsmath::round(clamp(inverted, 0.0, 255.0))
    };
    [inv(r), inv(g), inv(b)]
}

/// `rgbToHex(r, g, b, a)` (`colors.ts`).
pub fn rgb_to_hex(r: f64, g: f64, b: f64, a: Option<f64>) -> String {
    let v = (1i64 << 24) + ((r as i64) << 16) + ((g as i64) << 8) + b as i64;
    let hex6 = format!("#{}", &format!("{v:x}")[1..]);
    match a {
        Some(a) if a < 1.0 => format!("{hex6}{:02x}", jsmath::round(a * 255.0) as i64),
        _ => hex6,
    }
}

/// `applyDarkModeFilter(color, enable)` (`colors.ts`).
pub fn apply_dark_mode_filter(color: &str, enable: bool) -> String {
    if !enable {
        return color.to_owned();
    }
    let tc = tinycolor(color);
    let [ir, ig, ib] = css_invert(tc.r, tc.g, tc.b, DARK_MODE_FILTER_INVERT_PERCENT);
    let [r, g, b] = css_hue_rotate(ir, ig, ib, DARK_MODE_FILTER_HUE_ROTATE_DEGREES);
    rgb_to_hex(r, g, b, Some(tc.a))
}

/// `removeDarkModeFilter(color)` (`colors.ts`).
pub fn remove_dark_mode_filter(color: &str) -> String {
    let tc = tinycolor(color);
    let [r, g, b] = css_hue_rotate(tc.r, tc.g, tc.b, DARK_MODE_FILTER_HUE_ROTATE_DEGREES);
    let p = DARK_MODE_FILTER_INVERT_PERCENT / 100.0;
    let denominator = 1.0 - 2.0 * p;
    let restore = |c: f64| jsmath::round(clamp((c - 255.0 * p) / denominator, 0.0, 255.0));
    rgb_to_hex(restore(r), restore(g), restore(b), Some(tc.a))
}

/// `tinycolor.names`, sorted for binary search.
const NAMES: &[(&str, &str)] = &[
    ("aliceblue", "f0f8ff"),
    ("antiquewhite", "faebd7"),
    ("aqua", "0ff"),
    ("aquamarine", "7fffd4"),
    ("azure", "f0ffff"),
    ("beige", "f5f5dc"),
    ("bisque", "ffe4c4"),
    ("black", "000"),
    ("blanchedalmond", "ffebcd"),
    ("blue", "00f"),
    ("blueviolet", "8a2be2"),
    ("brown", "a52a2a"),
    ("burlywood", "deb887"),
    ("burntsienna", "ea7e5d"),
    ("cadetblue", "5f9ea0"),
    ("chartreuse", "7fff00"),
    ("chocolate", "d2691e"),
    ("coral", "ff7f50"),
    ("cornflowerblue", "6495ed"),
    ("cornsilk", "fff8dc"),
    ("crimson", "dc143c"),
    ("cyan", "0ff"),
    ("darkblue", "00008b"),
    ("darkcyan", "008b8b"),
    ("darkgoldenrod", "b8860b"),
    ("darkgray", "a9a9a9"),
    ("darkgreen", "006400"),
    ("darkgrey", "a9a9a9"),
    ("darkkhaki", "bdb76b"),
    ("darkmagenta", "8b008b"),
    ("darkolivegreen", "556b2f"),
    ("darkorange", "ff8c00"),
    ("darkorchid", "9932cc"),
    ("darkred", "8b0000"),
    ("darksalmon", "e9967a"),
    ("darkseagreen", "8fbc8f"),
    ("darkslateblue", "483d8b"),
    ("darkslategray", "2f4f4f"),
    ("darkslategrey", "2f4f4f"),
    ("darkturquoise", "00ced1"),
    ("darkviolet", "9400d3"),
    ("deeppink", "ff1493"),
    ("deepskyblue", "00bfff"),
    ("dimgray", "696969"),
    ("dimgrey", "696969"),
    ("dodgerblue", "1e90ff"),
    ("firebrick", "b22222"),
    ("floralwhite", "fffaf0"),
    ("forestgreen", "228b22"),
    ("fuchsia", "f0f"),
    ("gainsboro", "dcdcdc"),
    ("ghostwhite", "f8f8ff"),
    ("gold", "ffd700"),
    ("goldenrod", "daa520"),
    ("gray", "808080"),
    ("green", "008000"),
    ("greenyellow", "adff2f"),
    ("grey", "808080"),
    ("honeydew", "f0fff0"),
    ("hotpink", "ff69b4"),
    ("indianred", "cd5c5c"),
    ("indigo", "4b0082"),
    ("ivory", "fffff0"),
    ("khaki", "f0e68c"),
    ("lavender", "e6e6fa"),
    ("lavenderblush", "fff0f5"),
    ("lawngreen", "7cfc00"),
    ("lemonchiffon", "fffacd"),
    ("lightblue", "add8e6"),
    ("lightcoral", "f08080"),
    ("lightcyan", "e0ffff"),
    ("lightgoldenrodyellow", "fafad2"),
    ("lightgray", "d3d3d3"),
    ("lightgreen", "90ee90"),
    ("lightgrey", "d3d3d3"),
    ("lightpink", "ffb6c1"),
    ("lightsalmon", "ffa07a"),
    ("lightseagreen", "20b2aa"),
    ("lightskyblue", "87cefa"),
    ("lightslategray", "789"),
    ("lightslategrey", "789"),
    ("lightsteelblue", "b0c4de"),
    ("lightyellow", "ffffe0"),
    ("lime", "0f0"),
    ("limegreen", "32cd32"),
    ("linen", "faf0e6"),
    ("magenta", "f0f"),
    ("maroon", "800000"),
    ("mediumaquamarine", "66cdaa"),
    ("mediumblue", "0000cd"),
    ("mediumorchid", "ba55d3"),
    ("mediumpurple", "9370db"),
    ("mediumseagreen", "3cb371"),
    ("mediumslateblue", "7b68ee"),
    ("mediumspringgreen", "00fa9a"),
    ("mediumturquoise", "48d1cc"),
    ("mediumvioletred", "c71585"),
    ("midnightblue", "191970"),
    ("mintcream", "f5fffa"),
    ("mistyrose", "ffe4e1"),
    ("moccasin", "ffe4b5"),
    ("navajowhite", "ffdead"),
    ("navy", "000080"),
    ("oldlace", "fdf5e6"),
    ("olive", "808000"),
    ("olivedrab", "6b8e23"),
    ("orange", "ffa500"),
    ("orangered", "ff4500"),
    ("orchid", "da70d6"),
    ("palegoldenrod", "eee8aa"),
    ("palegreen", "98fb98"),
    ("paleturquoise", "afeeee"),
    ("palevioletred", "db7093"),
    ("papayawhip", "ffefd5"),
    ("peachpuff", "ffdab9"),
    ("peru", "cd853f"),
    ("pink", "ffc0cb"),
    ("plum", "dda0dd"),
    ("powderblue", "b0e0e6"),
    ("purple", "800080"),
    ("rebeccapurple", "663399"),
    ("red", "f00"),
    ("rosybrown", "bc8f8f"),
    ("royalblue", "4169e1"),
    ("saddlebrown", "8b4513"),
    ("salmon", "fa8072"),
    ("sandybrown", "f4a460"),
    ("seagreen", "2e8b57"),
    ("seashell", "fff5ee"),
    ("sienna", "a0522d"),
    ("silver", "c0c0c0"),
    ("skyblue", "87ceeb"),
    ("slateblue", "6a5acd"),
    ("slategray", "708090"),
    ("slategrey", "708090"),
    ("snow", "fffafa"),
    ("springgreen", "00ff7f"),
    ("steelblue", "4682b4"),
    ("tan", "d2b48c"),
    ("teal", "008080"),
    ("thistle", "d8bfd8"),
    ("tomato", "ff6347"),
    ("turquoise", "40e0d0"),
    ("violet", "ee82ee"),
    ("wheat", "f5deb3"),
    ("white", "fff"),
    ("whitesmoke", "f5f5f5"),
    ("yellow", "ff0"),
    ("yellowgreen", "9acd32"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_mode() {
        // dark colors are covered by the render-* golden cases
        assert_eq!(apply_dark_mode_filter("#1e1e1e", false), "#1e1e1e");
    }
}
