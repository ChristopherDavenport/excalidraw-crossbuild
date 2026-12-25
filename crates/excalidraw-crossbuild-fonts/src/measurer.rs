//! [`FontMeasurer`]: canvas `measureText(text).width`, computed from the
//! bundled fonts the way a browser lays out a line.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, RwLock};

use excalidraw_crossbuild_core::text::{CharWidthCache, TextMeasurer};
use rustybuzz::{ttf_parser, UnicodeBuffer};
use unicode_normalization::UnicodeNormalization;
use unicode_script::{Script, UnicodeScript};

use crate::css::{parse_font, DEFAULT_CANVAS_FONT};
use crate::faces::{in_ranges, Family};

/// Whose `measureText` to reproduce. The engines shape with HarfBuzz (or,
/// on Apple platforms, CoreText) and agree on glyphs and kerning; they
/// differ in how they cut a line before shaping, in a few fallback rules and
/// in the precision advances are kept at. Each was verified against the
/// browser on Linux; see the crate README.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Engine {
    /// Blink (Chrome, Edge; the desktop web app): the font is built at the
    /// size truncated to hundredths of a pixel; the line is shaped as a
    /// whole (kerning across spaces); advances are FreeType's 16.16 linear
    /// advances plus HarfBuzz-scaled kerning; each word's and each space's
    /// width is converted to single precision and those are summed in single
    /// precision, unless the primary font kerns or ligates the space, when
    /// each shaped run's width is. A no-break space takes the face whose `unicode-range` has
    /// U+00A0 and draws its space. A base and combining marks no
    /// single face has, but whose composed form one has, take that face.
    #[default]
    Chromium,
    /// WebKit (Safari, every iOS browser): each word is shaped with the
    /// space after it, further spaces on their own (so no kerning between a
    /// space and the next word); a no-break space as in Chromium; a base and
    /// its combining marks take the first face whose `unicode-range` has the
    /// base and whose font has glyphs for all of them (the marks' ranges are
    /// not checked). Advances as Chromium's, each added to a single-precision
    /// total.
    WebKit,
    /// Gecko (Firefox): the font size rounded to 7 significant bits, then
    /// to app units (1/60 px); each word and each space shaped on its own;
    /// a no-break space is a space before faces are picked; advances
    /// rounded per glyph to app units.
    Firefox,
    /// Shaped as Chromium, without quantization: the exact sum of the
    /// scaled advances, in f64.
    Exact,
}

/// The layout rules of an [`Engine`].
#[derive(Clone, Copy)]
struct Rules {
    /// Replace U+00A0 with U+0020 before picking fonts (Gecko). Blink and
    /// WebKit pick the face by U+00A0 (its `unicode-range` and the face's
    /// space glyph) and draw a space.
    nbsp_is_space: bool,
    /// A cluster a face lacks a mark of still takes that face when the face
    /// has the cluster's NFC composition (HarfBuzz normalization in Blink's
    /// fallback shaping).
    compose_in_fallback: bool,
    /// A combining mark takes its base's face if the face's font has a glyph
    /// for it, whatever the face's `unicode-range` (WebKit's
    /// `fontForCombiningCharacterSequence`).
    marks_by_cmap: bool,
    /// How a line is cut into pieces shaped on their own.
    pieces: Pieces,
    /// Skip a face whose `unicode-range` holds none of the characters left
    /// to draw, before shaping (Blink's fallback "hint" characters); a face
    /// that is tried then checks a no-break space's range as a space's.
    nbsp_range_as_space: bool,
}

/// How an engine cuts a line before shaping: what it does not cut, it
/// shapes with context (kerning between a letter and a space, ligatures).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pieces {
    /// The whole line (Blink with `optimizeLegibility`).
    Line,
    /// Each word with the space after it; further spaces on their own
    /// (WebKit).
    WordsWithSpace,
    /// Each word and each space on its own (Gecko's word cache).
    WordsAndSpaces,
}

impl Engine {
    fn rules(self) -> Rules {
        match self {
            Engine::Chromium | Engine::Exact => Rules {
                nbsp_is_space: false,
                compose_in_fallback: true,
                marks_by_cmap: false,
                pieces: Pieces::Line,
                nbsp_range_as_space: true,
            },
            Engine::Firefox => Rules {
                nbsp_is_space: true,
                compose_in_fallback: true,
                marks_by_cmap: false,
                pieces: Pieces::WordsAndSpaces,
                nbsp_range_as_space: true,
            },
            Engine::WebKit => Rules {
                nbsp_is_space: false,
                compose_in_fallback: false,
                marks_by_cmap: true,
                pieces: Pieces::WordsWithSpace,
                nbsp_range_as_space: false,
            },
        }
    }

    /// The size the engine actually builds the font at for a CSS `size`.
    /// Sizes like 100/7 px, common with zoomed or scaled text, are not
    /// used as given:
    ///
    /// - Chromium keys its font data on the size truncated to hundredths
    ///   of a pixel (Blink's `FontCacheKey`, `unsigned(size * 100)` in
    ///   single precision) and builds the font at that size: 14.285714px
    ///   draws as 14.28px. FreeType then truncates it to 26.6.
    /// - Firefox (measured, Gecko 141 on Linux) rounds the size to 7
    ///   significant bits (1/8 px between 8 and 16 px, 1/4 px up to 32,
    ///   1/2 px up to 64) and then to app units (1/60 px): 13.37px draws
    ///   as 13.383333px. FreeType gets that rounded to 26.6.
    /// - WebKit uses the size as given (truncated to 26.6 by FreeType).
    fn font_size(self, size: f64) -> f64 {
        match self {
            Engine::Chromium => {
                let key = ((size as f32) * 100.0) as u32;
                f64::from(key as f32 / 100.0)
            }
            Engine::Firefox if size > 0.0 && size.is_finite() => {
                let step = 2f64.powi(size.log2().floor() as i32 - 6);
                let quantized = (size / step).round_ties_even() * step;
                (quantized * 60.0).round() / 60.0
            }
            Engine::Firefox | Engine::WebKit | Engine::Exact => size,
        }
    }
}

self_cell::self_cell!(
    struct OwnedFace {
        owner: Vec<u8>,
        #[covariant]
        dependent: ShaperFace,
    }
);

type ShaperFace<'a> = rustybuzz::Face<'a>;

/// A font registered at runtime with [`FontMeasurer::register_font`].
struct CustomFace {
    face: OwnedFace,
    ranges: Vec<(u32, u32)>,
    space_in_layout: bool,
}

/// Measures the width of text in the bundled Excalidraw fonts (plus any
/// registered with [`FontMeasurer::register_font`]), the way a browser's
/// canvas `measureText` does with `textRendering = "optimizeLegibility"`:
///
/// - the font string's family list is walked per character: a character is
///   drawn with the first family that has a face whose `unicode-range` holds
///   it and whose font has a glyph for it (CSS font matching; within a
///   family, the last-declared face is tried first);
/// - the line is split into script runs, and each run into runs of a single
///   face, each shaped with HarfBuzz's default features (kerning, ligatures,
///   contextual alternates);
/// - advances are summed at [`Engine`]'s precision.
///
/// Generic and system families resolve to bundled ones: `Helvetica` and
/// `sans-serif` to Liberation Sans (metric-compatible with Arial and
/// Helvetica), `monospace` to Cascadia. Characters no family covers (emoji,
/// most scripts but Latin, Greek, Cyrillic and Hebrew, CJK without the
/// `cjk` feature) go to the [`FallbackMeasurer`], if one is set, else to a
/// fixed estimate (see [`estimate_width`]).
///
/// `Send + Sync`. Implements [`TextMeasurer`] with a character width cache.
pub struct FontMeasurer {
    engine: Engine,
    cache: CharWidthCache,
    seen_fonts: Mutex<HashSet<String>>,
    custom: RwLock<HashMap<String, Vec<Arc<CustomFace>>>>,
    fallback: Option<Box<dyn FallbackMeasurer>>,
    sans_serif: Option<Family>,
    monospace: Option<Family>,
}

/// Measures what the bundled fonts cannot draw, i.e. through the platform's
/// text APIs and system fonts.
pub trait FallbackMeasurer: Send + Sync {
    /// The advance width, in px, of `text` (one run of characters no
    /// bundled or registered family has glyphs for) at `size_px`.
    fn measure(&self, text: &str, size_px: f64) -> f64;
}

impl<F: Fn(&str, f64) -> f64 + Send + Sync> FallbackMeasurer for F {
    fn measure(&self, text: &str, size_px: f64) -> f64 {
        self(text, size_px)
    }
}

/// Error of [`FontMeasurer::register_font`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisterError {
    /// The bytes are not a TrueType/OpenType font (WOFF/WOFF2 must be
    /// decoded first).
    InvalidFont,
    /// The `unicode-range` does not parse.
    InvalidUnicodeRange(String),
}

impl std::fmt::Display for RegisterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RegisterError::InvalidFont => f.write_str("not a TrueType/OpenType font"),
            RegisterError::InvalidUnicodeRange(r) => write!(f, "invalid unicode-range {r:?}"),
        }
    }
}

impl std::error::Error for RegisterError {}

impl Default for FontMeasurer {
    fn default() -> Self {
        Self::new()
    }
}

/// One face in a font string's fallback list.
#[derive(Clone, Copy)]
struct Candidate<'a> {
    face: &'a rustybuzz::Face<'a>,
    ranges: &'a [(u32, u32)],
    /// Stands in for a generic or system family.
    generic: bool,
    /// The space glyph takes part in a GSUB or GPOS lookup.
    space_in_layout: bool,
}

impl Candidate<'_> {
    /// Whether the face draws `c` (a no-break space as a space, its range
    /// checked as `range_char`).
    fn covers(&self, c: char, range_char: char) -> bool {
        let glyph = if c == '\u{a0}' { ' ' } else { c };
        in_ranges(self.ranges, range_char) && self.face.glyph_index(glyph).is_some()
    }
}

impl FontMeasurer {
    /// A measurer matching Chromium.
    pub fn new() -> Self {
        Self::with_engine(Engine::default())
    }

    /// A measurer matching `engine`.
    pub fn with_engine(engine: Engine) -> Self {
        FontMeasurer {
            engine,
            cache: CharWidthCache::new(),
            seen_fonts: Mutex::default(),
            custom: RwLock::default(),
            fallback: None,
            sans_serif: Some(Family::LiberationSans),
            monospace: Some(Family::Cascadia),
        }
    }

    /// The engine this measurer reproduces.
    pub fn engine(&self) -> Engine {
        self.engine
    }

    /// Measures uncovered characters with `fallback` instead of the built-in
    /// estimate.
    pub fn with_fallback(mut self, fallback: impl FallbackMeasurer + 'static) -> Self {
        self.fallback = Some(Box::new(fallback));
        self
    }

    /// The bundled families `sans-serif` and `monospace` (and `Helvetica`,
    /// which follows `sans-serif`) stand for; `None` drops the generic from
    /// the fallback list, leaving its characters to the fallback measurer.
    pub fn with_generic_families(
        mut self,
        sans_serif: Option<Family>,
        monospace: Option<Family>,
    ) -> Self {
        self.sans_serif = sans_serif;
        self.monospace = monospace;
        self
    }

    /// Registers a font under a CSS family name, like an `@font-face`:
    /// custom fonts (under their [`get_custom_font_css_family`] name), or
    /// Xiaolai faces downloaded at runtime when the `cjk` feature is off.
    /// `data` is TrueType/OpenType (not WOFF). `unicode_range` is the CSS
    /// descriptor (`"U+0-ff,U+131"`), `None` for all of Unicode. Faces
    /// registered later take precedence, as in CSS. A registered family
    /// shadows a bundled one of the same name.
    ///
    /// [`get_custom_font_css_family`]: excalidraw_crossbuild_core::text::get_custom_font_css_family
    pub fn register_font(
        &self,
        css_family: &str,
        data: Vec<u8>,
        unicode_range: Option<&str>,
    ) -> Result<(), RegisterError> {
        let ranges = match unicode_range {
            Some(r) => parse_unicode_range(r)
                .ok_or_else(|| RegisterError::InvalidUnicodeRange(r.to_owned()))?,
            None => Vec::new(),
        };
        let face = OwnedFace::try_new(data, |d| {
            rustybuzz::Face::from_slice(d, 0).ok_or(RegisterError::InvalidFont)
        })?;
        let space_in_layout = space_in_layout(face.borrow_dependent());
        let face = Arc::new(CustomFace {
            face,
            ranges,
            space_in_layout,
        });
        if let Ok(mut map) = self.custom.write() {
            map.entry(css_family.to_ascii_lowercase())
                .or_default()
                .push(face);
        }
        self.clear_caches();
        Ok(())
    }

    /// Drops the cached character widths of every font string measured so
    /// far (the fonts behind them may have changed), as upstream clears
    /// `charWidth` when a font face loads.
    fn clear_caches(&self) {
        if let Ok(seen) = self.seen_fonts.lock() {
            for font in seen.iter() {
                self.cache.clear_cache(font);
            }
        }
    }

    /// `measureText(text).width` for a single line `text` in `font` (a CSS
    /// font shorthand as built by `getFontString`). A font string that does
    /// not parse measures in the canvas default, `10px sans-serif`.
    pub fn measure(&self, text: &str, font: &str) -> f64 {
        let spec = parse_font(font)
            .or_else(|| parse_font(DEFAULT_CANVAS_FONT))
            .expect("default font parses");
        let size = self.engine.font_size(spec.size_px);
        let rules = self.engine.rules();
        let text: Cow<str> = if rules.nbsp_is_space && text.contains('\u{a0}') {
            Cow::Owned(text.replace('\u{a0}', " "))
        } else {
            Cow::Borrowed(text)
        };
        self.with_candidates(&spec.families, |candidates| {
            let mut acc = Accumulator::new(self.engine);
            // Blink's Font::CanShapeWordByWord: when the primary font (the
            // first that draws a space) kerns or ligates the space, the
            // text is shaped as a whole and its width is not a sum of
            // separately rounded words
            acc.whole_line = self.engine == Engine::Chromium
                && candidates
                    .iter()
                    .find(|c| c.covers(' ', ' '))
                    .is_some_and(|c| c.space_in_layout);
            let mut shape = |piece: &str| {
                for (run, script) in script_runs(piece) {
                    self.shape_with_fallback(run, script, candidates, size, rules, &mut acc);
                }
            };
            match rules.pieces {
                Pieces::Line => shape(&text),
                Pieces::WordsWithSpace => words(&text, true).for_each(&mut shape),
                Pieces::WordsAndSpaces => words(&text, false).for_each(&mut shape),
            }
            acc.finish()
        })
    }

    /// Whether every character of `text` is drawn with a font the font
    /// string names (bundled or registered), so that the width does not
    /// depend on a generic family's stand-in or on the fallback measurer.
    /// `false` for a font string that does not parse.
    pub fn covers(&self, text: &str, font: &str) -> bool {
        let Some(spec) = parse_font(font) else {
            return false;
        };
        let rules = self.engine.rules();
        self.with_candidates(&spec.families, |candidates| {
            let named: Vec<Candidate> = candidates.iter().filter(|c| !c.generic).copied().collect();
            coverage_resolves(text, &named, rules)
        })
    }

    /// The faces of `families`, in fallback order.
    fn with_candidates<R>(&self, families: &[&str], f: impl FnOnce(&[Candidate]) -> R) -> R {
        let custom = self.custom.read().ok();
        let mut candidates: Vec<Candidate> = Vec::new();
        for name in families {
            if let Some(faces) = custom
                .as_ref()
                .and_then(|m| m.get(&name.to_ascii_lowercase()))
            {
                candidates.extend(faces.iter().rev().map(|f| Candidate {
                    face: f.face.borrow_dependent(),
                    ranges: &f.ranges,
                    generic: false,
                    space_in_layout: f.space_in_layout,
                }));
                continue;
            }
            let named = Family::from_css_name(name);
            if let Some(family) = named.or_else(|| self.resolve_generic(name)) {
                candidates.extend(family.faces().rev().map(|f| Candidate {
                    face: f.shaper(),
                    ranges: f.unicode_ranges(),
                    generic: named.is_none(),
                    space_in_layout: f.space_in_layout(),
                }));
            }
        }
        f(&candidates)
    }

    /// The bundled family standing in for a generic or system family.
    fn resolve_generic(&self, name: &str) -> Option<Family> {
        if name.eq_ignore_ascii_case("sans-serif") || name.eq_ignore_ascii_case("Helvetica") {
            // DEVIATION: browsers draw these with a system font (Helvetica
            // on Apple platforms, Arial on Windows, Roboto/DejaVu
            // elsewhere); Liberation Sans is Arial's metric-compatible
            // substitute, which upstream itself uses for server-side export
            return self.sans_serif;
        }
        if name.eq_ignore_ascii_case("monospace") {
            // DEVIATION: system monospace (Courier New, Menlo, DejaVu Sans
            // Mono) in browsers
            return self.monospace;
        }
        None
    }

    /// Shapes `text` with the first candidate, and what it has no glyphs
    /// for with the next ones (Blink's `HarfBuzzShaper::ShapeSegment`).
    fn shape_with_fallback(
        &self,
        text: &str,
        script: Option<rustybuzz::Script>,
        candidates: &[Candidate],
        size: f64,
        rules: Rules,
        acc: &mut Accumulator,
    ) {
        let Some((cand, rest)) = candidates.split_first() else {
            let w = match &self.fallback {
                Some(f) => f.measure(text, size),
                None => estimate_width(text, size),
            };
            acc.add_px(w);
            return;
        };
        if rules.nbsp_range_as_space && !text.chars().any(|c| in_ranges(cand.ranges, c)) {
            return self.shape_with_fallback(text, script, rest, size, rules, acc);
        }
        for (piece, covered) in coverage_runs(text, cand, rules) {
            if covered {
                shape_run(cand.face, piece, script, size, acc);
            } else {
                self.shape_with_fallback(piece, script, rest, size, rules, acc);
            }
        }
    }
}

impl TextMeasurer for FontMeasurer {
    fn line_width(&self, text: &str, font: &str) -> f64 {
        if let Ok(mut seen) = self.seen_fonts.lock() {
            if !seen.contains(font) {
                seen.insert(font.to_owned());
            }
        }
        self.measure(text, font)
    }

    fn char_width_cache(&self) -> Option<&CharWidthCache> {
        Some(&self.cache)
    }
}

/// Whether every cluster of `text` is drawn by one of `candidates`.
fn coverage_resolves(text: &str, candidates: &[Candidate], rules: Rules) -> bool {
    let Some((cand, rest)) = candidates.split_first() else {
        return text.chars().all(is_default_ignorable);
    };
    if rules.nbsp_range_as_space && !text.chars().any(|c| in_ranges(cand.ranges, c)) {
        return coverage_resolves(text, rest, rules);
    }
    coverage_runs(text, cand, rules)
        .into_iter()
        .all(|(piece, covered)| covered || coverage_resolves(piece, rest, rules))
}

/// Splits `text` into maximal runs that `cand` draws all or none of. A
/// combining mark (script Inherited) stays in its base's cluster, and a
/// cluster is the face's only if it has all its characters (or, with
/// `compose_in_fallback`, its composed form), so that a face lacking the
/// mark leaves the whole cluster to the next one, as HarfBuzz's `.notdef`
/// clusters do in a browser. Default-ignorable characters (joiners,
/// variation selectors, soft hyphen) never break coverage: a shaper hides
/// them when the font has no glyph.
fn coverage_runs<'t>(text: &'t str, cand: &Candidate, rules: Rules) -> Vec<(&'t str, bool)> {
    // Blink shapes a no-break space as a space, range included; WebKit
    // checks U+00A0 against the range
    let covers = |c: char| {
        let range_char = if c == '\u{a0}' && rules.nbsp_range_as_space {
            ' '
        } else {
            c
        };
        cand.covers(c, range_char) || is_default_ignorable(c)
    };
    // clusters: (start byte, end byte)
    let mut clusters: Vec<(usize, usize)> = Vec::new();
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        let joins = c.script() == Script::Inherited || is_default_ignorable(c);
        match clusters.last_mut() {
            Some(last) if joins => last.1 = end,
            _ => clusters.push((i, end)),
        }
    }
    let covered: Vec<bool> = clusters
        .iter()
        .map(|&(s, e)| {
            let cluster = &text[s..e];
            if rules.marks_by_cmap {
                // WebKit checks the unicode-range for the base only, and the
                // marks against the font's cmap
                let mut chars = cluster.chars();
                return chars.next().is_some_and(covers)
                    && chars
                        .all(|c| is_default_ignorable(c) || cand.face.glyph_index(c).is_some());
            }
            cluster.chars().all(covers)
                || (rules.compose_in_fallback
                    && cluster.chars().nth(1).is_some()
                    && cluster.nfc().all(covers))
        })
        .collect();
    let mut runs: Vec<(&str, bool)> = Vec::new();
    let mut start = 0;
    for (k, &(_, e)) in clusters.iter().enumerate() {
        if covered.get(k + 1) != Some(&covered[k]) {
            runs.push((&text[start..e], covered[k]));
            start = e;
        }
    }
    runs
}

fn is_default_ignorable(c: char) -> bool {
    matches!(c as u32,
        0x00AD | 0x034F | 0x061C | 0x115F..=0x1160 | 0x17B4..=0x17B5 | 0x180B..=0x180F
        | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0x3164 | 0xFE00..=0xFE0F
        | 0xFEFF | 0xFFA0 | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0000..=0xE0FFF)
}

/// Splits a line into words and spaces: each space on its own, or, with
/// `trailing_space`, the first space after a word with the word.
fn words(text: &str, trailing_space: bool) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let end = if rest.starts_with(' ') {
            1
        } else {
            rest.find(' ')
                .map_or(rest.len(), |i| i + usize::from(trailing_space))
        };
        let (piece, tail) = rest.split_at(end);
        rest = tail;
        Some(piece)
    })
}

/// Splits a line into script runs, as browsers itemize text before shaping:
/// Common and Inherited characters (spaces, punctuation, digits, marks) join
/// the run before them, or the first real script after them at the start.
/// A closing bracket takes the script of its opening bracket (Blink's
/// `ScriptRunIterator`, Gecko's `gfxScriptItemizer`), so the `)` of
/// `Version (бета)` is Latin.
fn script_runs(text: &str) -> Vec<(&str, Option<rustybuzz::Script>)> {
    let mut runs: Vec<(usize, usize, Option<Script>)> = Vec::new();
    // open brackets: the closing character and the script at the opening
    // (`None` until the run it is in gets a script)
    let mut brackets: Vec<(char, Option<Script>)> = Vec::new();
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        let mut s = match c.script() {
            Script::Common | Script::Inherited | Script::Unknown => None,
            s => Some(s),
        };
        if let Some(close) = closing_bracket(c) {
            brackets.push((close, runs.last().and_then(|r| r.2)));
        } else if let Some(at) = brackets.iter().rposition(|b| b.0 == c) {
            s = brackets[at].1;
            brackets.truncate(at);
        }
        match runs.last_mut() {
            Some(last) if s.is_none() || last.2.is_none() || last.2 == s => {
                last.1 = end;
                if last.2.is_none() && s.is_some() {
                    last.2 = s;
                    for b in brackets.iter_mut().filter(|b| b.1.is_none()) {
                        b.1 = s;
                    }
                }
            }
            _ => runs.push((i, end, s)),
        }
    }
    runs.into_iter()
        .map(|(a, b, s)| (&text[a..b], s.and_then(to_hb_script)))
        .collect()
}

/// The closing bracket paired with `c` if `c` opens a pair (the common
/// pairs of Unicode's BidiBrackets.txt).
fn closing_bracket(c: char) -> Option<char> {
    const PAIRS: &[(char, char)] = &[
        ('(', ')'),
        ('[', ']'),
        ('{', '}'),
        ('\u{f3a}', '\u{f3b}'),
        ('\u{f3c}', '\u{f3d}'),
        ('\u{169b}', '\u{169c}'),
        ('\u{2045}', '\u{2046}'),
        ('\u{207d}', '\u{207e}'),
        ('\u{208d}', '\u{208e}'),
        ('\u{2308}', '\u{2309}'),
        ('\u{230a}', '\u{230b}'),
        ('\u{2329}', '\u{232a}'),
        ('\u{2768}', '\u{2769}'),
        ('\u{276a}', '\u{276b}'),
        ('\u{276c}', '\u{276d}'),
        ('\u{276e}', '\u{276f}'),
        ('\u{2770}', '\u{2771}'),
        ('\u{2772}', '\u{2773}'),
        ('\u{2774}', '\u{2775}'),
        ('\u{27c5}', '\u{27c6}'),
        ('\u{27e6}', '\u{27e7}'),
        ('\u{27e8}', '\u{27e9}'),
        ('\u{27ea}', '\u{27eb}'),
        ('\u{27ec}', '\u{27ed}'),
        ('\u{27ee}', '\u{27ef}'),
        ('\u{2983}', '\u{2984}'),
        ('\u{2985}', '\u{2986}'),
        ('\u{2987}', '\u{2988}'),
        ('\u{2989}', '\u{298a}'),
        ('\u{298b}', '\u{298c}'),
        ('\u{298d}', '\u{2990}'),
        ('\u{298f}', '\u{298e}'),
        ('\u{2991}', '\u{2992}'),
        ('\u{2993}', '\u{2994}'),
        ('\u{2995}', '\u{2996}'),
        ('\u{2997}', '\u{2998}'),
        ('\u{29d8}', '\u{29d9}'),
        ('\u{29da}', '\u{29db}'),
        ('\u{29fc}', '\u{29fd}'),
        ('\u{2e22}', '\u{2e23}'),
        ('\u{2e24}', '\u{2e25}'),
        ('\u{2e26}', '\u{2e27}'),
        ('\u{2e28}', '\u{2e29}'),
        ('\u{3008}', '\u{3009}'),
        ('\u{300a}', '\u{300b}'),
        ('\u{300c}', '\u{300d}'),
        ('\u{300e}', '\u{300f}'),
        ('\u{3010}', '\u{3011}'),
        ('\u{3014}', '\u{3015}'),
        ('\u{3016}', '\u{3017}'),
        ('\u{3018}', '\u{3019}'),
        ('\u{301a}', '\u{301b}'),
        ('\u{fe59}', '\u{fe5a}'),
        ('\u{fe5b}', '\u{fe5c}'),
        ('\u{fe5d}', '\u{fe5e}'),
        ('\u{ff08}', '\u{ff09}'),
        ('\u{ff3b}', '\u{ff3d}'),
        ('\u{ff5b}', '\u{ff5d}'),
        ('\u{ff5f}', '\u{ff60}'),
        ('\u{ff62}', '\u{ff63}'),
    ];
    PAIRS.iter().find(|p| p.0 == c).map(|p| p.1)
}

fn to_hb_script(s: Script) -> Option<rustybuzz::Script> {
    let name = s.short_name().as_bytes();
    let tag: [u8; 4] = name.try_into().ok()?;
    rustybuzz::Script::from_iso15924_tag(ttf_parser::Tag::from_bytes(&tag))
}

/// Shapes one run with one face and adds its advances.
fn shape_run(
    face: &rustybuzz::Face,
    text: &str,
    script: Option<rustybuzz::Script>,
    size: f64,
    acc: &mut Accumulator,
) {
    // a no-break space is drawn as a space
    let text: Cow<str> = if text.contains('\u{a0}') {
        Cow::Owned(text.replace('\u{a0}', " "))
    } else {
        Cow::Borrowed(text)
    };
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(&text);
    if let Some(script) = script {
        buffer.set_script(script);
    }
    buffer.guess_segment_properties();
    let glyphs = rustybuzz::shape(face, &[], buffer);
    let upem = u16::try_from(face.units_per_em()).unwrap_or(1000);
    for (info, pos) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
        let nominal = u16::try_from(info.glyph_id)
            .ok()
            .and_then(|g| face.glyph_hor_advance(ttf_parser::GlyphId(g)))
            .map_or(pos.x_advance, i32::from);
        let is_space = text.as_bytes().get(info.cluster as usize) == Some(&b' ');
        acc.add_glyph(nominal, pos.x_advance, upem, size, is_space);
    }
    if acc.whole_line {
        // each shaped run keeps its own width (Blink's RunInfo)
        acc.end_word();
    }
}

/// Sums advances at an engine's precision.
struct Accumulator {
    engine: Engine,
    /// Exact: the sum
    exact: f64,
    /// Chromium, WebKit: the current word's advances, 16.16
    word: i64,
    in_word: bool,
    /// Chromium: spaces do not end a word (the text is not shaped word
    /// by word)
    whole_line: bool,
    /// Chromium, WebKit: the sum of the words and spaces, single precision
    total: f32,
    /// Firefox: the sum in app units
    app_units: i64,
}

impl Accumulator {
    fn new(engine: Engine) -> Self {
        Accumulator {
            engine,
            exact: 0.0,
            word: 0,
            in_word: false,
            whole_line: false,
            total: 0.0,
            app_units: 0,
        }
    }

    /// Adds a shaped glyph: `nominal` is its `hmtx` advance, `advance` the
    /// shaped one (kerning applied), both in font units.
    fn add_glyph(&mut self, nominal: i32, advance: i32, upem: u16, size: f64, is_space: bool) {
        match self.engine {
            Engine::Chromium | Engine::WebKit => {
                // FreeType's linear advance (16.16) for the nominal part,
                // HarfBuzz's scaling for the GPOS adjustment
                let delta = i64::from(advance - nominal);
                let fixed = if advance == 0 {
                    0
                } else {
                    ft_mul_div(i64::from(nominal), ft_x_scale(size, upem), 64)
                        + hb_em_scalef(delta, size, upem)
                };
                if (is_space && !self.whole_line) || self.engine == Engine::WebKit {
                    // WebKit adds every advance to a single-precision total
                    self.end_word();
                    self.total += fixed_to_f32(fixed);
                } else {
                    self.word += fixed;
                    self.in_word = true;
                }
            }
            Engine::Firefox => {
                // the same 16.16 advances, rounded per glyph to app units
                // FreeType's size is the font size rounded to 26.6
                let ft_size = (size * 64.0).round() / 64.0;
                let fixed = ft_mul_div(i64::from(nominal), ft_x_scale(ft_size, upem), 64)
                    + hb_em_scalef(i64::from(advance - nominal), size, upem);
                let fixed = if advance == 0 { 0 } else { fixed };
                self.app_units += (fixed as f64 * 60.0 / 65536.0).round() as i64;
            }
            Engine::Exact => self.exact += f64::from(advance) * size / f64::from(upem),
        }
    }

    /// Adds a width measured elsewhere (the fallback measurer).
    fn add_px(&mut self, px: f64) {
        match self.engine {
            Engine::Chromium | Engine::WebKit => {
                self.end_word();
                self.total += px as f32;
            }
            Engine::Firefox => self.app_units += (px * 60.0).round() as i64,
            Engine::Exact => self.exact += px,
        }
    }

    fn end_word(&mut self) {
        if self.in_word {
            self.total += fixed_to_f32(self.word);
        }
        self.word = 0;
        self.in_word = false;
    }

    fn finish(mut self) -> f64 {
        match self.engine {
            Engine::Chromium | Engine::WebKit => {
                self.end_word();
                f64::from(self.total)
            }
            Engine::Firefox => f64::from((self.app_units as f64 / 60.0) as f32),
            Engine::Exact => self.exact,
        }
    }
}

/// Whether a GSUB or GPOS lookup covers the space glyph, as a lookup's
/// coverage, a pair's second glyph or a ligature component (Blink's
/// `HarfBuzzFace::HasSpaceInLigaturesOrKerning`, which collects each
/// lookup's input glyphs).
pub(crate) fn space_in_layout(face: &rustybuzz::ttf_parser::Face) -> bool {
    use rustybuzz::ttf_parser::{
        gpos::{PairAdjustment, PositioningSubtable},
        gsub::SubstitutionSubtable,
    };
    let Some(space) = face.glyph_index(' ') else {
        return false;
    };
    let tables = face.tables();
    let in_gpos = tables.gpos.is_some_and(|t| {
        t.lookups.into_iter().any(|l| {
            l.subtables
                .into_iter::<PositioningSubtable>()
                .any(|st| match st {
                    PositioningSubtable::Pair(PairAdjustment::Format1 { coverage, sets }) => {
                        coverage.contains(space)
                            || (0..sets.len())
                                .any(|i| sets.get(i).is_some_and(|set| set.get(space).is_some()))
                    }
                    PositioningSubtable::Pair(PairAdjustment::Format2 {
                        coverage,
                        classes,
                        ..
                    }) => coverage.contains(space) || classes.1.get(space) != 0,
                    other => other.coverage().contains(space),
                })
        })
    });
    let in_gsub = tables.gsub.is_some_and(|t| {
        t.lookups.into_iter().any(|l| {
            l.subtables
                .into_iter::<SubstitutionSubtable>()
                .any(|st| match st {
                    SubstitutionSubtable::Ligature(lig) => {
                        lig.coverage.contains(space)
                            || lig.ligature_sets.into_iter().any(|set| {
                                set.into_iter()
                                    .any(|l| l.components.into_iter().any(|g| g == space))
                            })
                    }
                    other => other.coverage().contains(space),
                })
        })
    });
    in_gpos || in_gsub
}

/// A 16.16 fixed-point value as `f32`, rounded once.
fn fixed_to_f32(fixed: i64) -> f32 {
    (fixed as f64 / 65536.0) as f32
}

/// FreeType's `x_scale` (16.16) for a char size set as Skia does
/// (`FT_Set_Char_Size` with the size in 26.6, truncated).
fn ft_x_scale(size: f64, upem: u16) -> i64 {
    let size_26_6 = ((size as f32) * 64.0) as i64;
    ft_div_fix(size_26_6, i64::from(upem))
}

/// `FT_DivFix`: `a * 65536 / b`, rounded half away from zero.
fn ft_div_fix(a: i64, b: i64) -> i64 {
    let negative = (a < 0) != (b < 0);
    let (a, b) = (a.abs(), b.abs());
    let q = if b > 0 {
        ((a << 16) + (b >> 1)) / b
    } else {
        0x7FFF_FFFF
    };
    if negative {
        -q
    } else {
        q
    }
}

/// `FT_MulDiv`: `a * b / c`, rounded half away from zero.
fn ft_mul_div(a: i64, b: i64, c: i64) -> i64 {
    let negative = (a < 0) != (b < 0);
    let (a, b) = (a.abs(), b.abs());
    let d = if c > 0 {
        (a * b + (c >> 1)) / c
    } else {
        0x7FFF_FFFF
    };
    if negative {
        -d
    } else {
        d
    }
}

/// The HarfBuzz scale (16.16) of a font at `size` (Blink's
/// `SkiaScalarToHarfBuzzPosition(size)`, truncating).
fn hb_scale(size: f64) -> i64 {
    ((size as f32) * 65536.0) as i64
}

/// A GPOS value scaled to 16.16 the way the browsers' HarfBuzz builds do:
/// `x_multf = x_scale / upem` in single precision, the product rounded
/// half away from zero. HarfBuzz's fixed-point `em_mult` (what rustybuzz
/// does) differs from this by 1/65536 px now and then; every engine's
/// measurements match this one.
fn hb_em_scalef(v: i64, size: f64, upem: u16) -> i64 {
    let multf = hb_scale(size) as f32 / f32::from(upem);
    (v as f64 * f64::from(multf)).round() as i64
}

/// The width given to text no font covers when no [`FallbackMeasurer`] is
/// set: per character, 0 for combining marks and default-ignorables, 1em
/// for East Asian wide characters, 1.25em for emoji (a ZWJ sequence or flag
/// counts once), 0.6em otherwise.
pub fn estimate_width(text: &str, size: f64) -> f64 {
    let mut em = 0.0;
    let mut prev_emoji = false;
    let mut after_zwj = false;
    let mut regional = 0;
    for c in text.chars() {
        let u = c as u32;
        if u == 0x200D {
            after_zwj = true;
            continue;
        }
        if is_default_ignorable(c) || c.script() == Script::Inherited {
            continue;
        }
        if (0x1F3FB..=0x1F3FF).contains(&u) {
            // skin tone modifier
            continue;
        }
        let emoji = is_emoji(u);
        if emoji && after_zwj && prev_emoji {
            after_zwj = false;
            continue;
        }
        after_zwj = false;
        if (0x1F1E6..=0x1F1FF).contains(&u) {
            regional += 1;
            if regional % 2 == 0 {
                continue;
            }
        } else {
            regional = 0;
        }
        prev_emoji = emoji;
        em += if emoji {
            1.25
        } else if is_wide(u) {
            1.0
        } else {
            0.6
        };
    }
    em * size
}

fn is_emoji(u: u32) -> bool {
    matches!(u, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF)
}

fn is_wide(u: u32) -> bool {
    matches!(u,
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF | 0xA000..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x20000..=0x3FFFD)
}

/// Parses a CSS `unicode-range` descriptor (`U+0-7F, U+4??, U+20AC`).
pub fn parse_unicode_range(s: &str) -> Option<Vec<(u32, u32)>> {
    let mut out = Vec::new();
    for part in s.split(',') {
        let p = part.trim();
        let p = p.strip_prefix("U+").or_else(|| p.strip_prefix("u+"))?;
        let hex = |x: &str| u32::from_str_radix(x, 16).ok();
        let range = if let Some((a, b)) = p.split_once('-') {
            (hex(a)?, hex(b)?)
        } else if p.contains('?') {
            (hex(&p.replace('?', "0"))?, hex(&p.replace('?', "F"))?)
        } else {
            let v = hex(p)?;
            (v, v)
        };
        if range.0 > range.1 {
            return None;
        }
        out.push(range);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use excalidraw_crossbuild_core::model::FontFamily;
    use excalidraw_crossbuild_core::text::font::get_font_string;
    use excalidraw_crossbuild_core::text::measurements::{char_width, get_max_char_width};
    use excalidraw_crossbuild_core::text::wrap_text;

    const EXCALIFONT_20: &str = "20px Excalifont, Xiaolai, sans-serif, Segoe UI Emoji";

    #[test]
    fn measures_like_chromium() {
        // from tests/data/chromium.json
        let m = FontMeasurer::new();
        assert_eq!(
            m.measure("Hello, world!", EXCALIFONT_20),
            113.31991577148438
        );
        assert_eq!(m.measure("A", EXCALIFONT_20), 13.519989013671875);
        assert_eq!(m.measure("", EXCALIFONT_20), 0.0);
        assert_eq!(m.line_width("AV", EXCALIFONT_20), 25.3599853515625);
    }

    #[test]
    fn fractional_sizes_like_chromium() {
        // canvas measureText in Chrome (Playwright chromium-1234, Linux)
        let m = FontMeasurer::new();
        assert_eq!(
            m.measure(
                "IFrame element",
                "14.285714285714286px Helvetica, sans-serif, Segoe UI Emoji"
            ),
            99.894287109375
        );
        assert_eq!(
            m.measure(
                "with its",
                "26.407766990291265px Excalifont, Xiaolai, sans-serif, Segoe UI Emoji"
            ),
            100.20494079589844
        );
        assert_eq!(
            m.measure(
                "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
                "9.333333333333334px Helvetica"
            ),
            214.37850952148438
        );
    }

    #[test]
    fn font_sizes_per_engine() {
        assert_eq!(
            Engine::Chromium.font_size(14.285714285714286),
            14.28f32 as f64
        );
        // 9.36 * 100 is 935.99994 in single precision
        assert_eq!(Engine::Chromium.font_size(9.36), 9.35f32 as f64);
        assert_eq!(Engine::Chromium.font_size(20.0), 20.0);
        assert_eq!(Engine::Firefox.font_size(17.123456789), 17.0);
        assert_eq!(Engine::Firefox.font_size(33.33), 33.5);
        assert_eq!(Engine::Firefox.font_size(13.37), 803.0 / 60.0);
        assert_eq!(Engine::WebKit.font_size(13.37), 13.37);
    }

    #[test]
    fn space_in_layout() {
        // Liberation Sans kerns the space ("A ", " Y"), Excalifont does not
        let space = |family: Family| super::space_in_layout(family.face_for(' ').unwrap().shaper());
        assert!(space(Family::LiberationSans));
        assert!(!space(Family::Excalifont));
    }

    #[test]
    fn closing_bracket_takes_the_opening_script() {
        let runs: Vec<&str> = script_runs("Version (бета) x")
            .into_iter()
            .map(|r| r.0)
            .collect();
        assert_eq!(runs, ["Version (", "бета", ") x"]);
    }

    #[test]
    fn engines_differ_where_browsers_do() {
        let font = "36px Liberation Sans";
        // Blink kerns "A" with the spaces around it, WebKit and Gecko don't
        let blink = FontMeasurer::with_engine(Engine::Chromium).measure("A V A T A R", font);
        let webkit = FontMeasurer::with_engine(Engine::WebKit).measure("A V A T A R", font);
        let gecko = FontMeasurer::with_engine(Engine::Firefox).measure("A V A T A R", font);
        assert_eq!(blink, 182.8125);
        assert_eq!(webkit, 187.435546875);
        assert_eq!(gecko, 194.0500030517578);
        let exact = FontMeasurer::with_engine(Engine::Exact).measure("A V A T A R", font);
        assert!((exact - blink).abs() < 0.01);
    }

    #[test]
    fn helvetica_and_sans_serif_are_liberation_sans() {
        let m = FontMeasurer::new();
        let w = m.measure("Hello", "20px Liberation Sans");
        assert_eq!(
            m.measure("Hello", &get_font_string(20.0, &FontFamily::Id(2))),
            w
        );
        assert_eq!(m.measure("Hello", "20px sans-serif"), w);
        // an unparsable font string measures in "10px sans-serif"
        assert_eq!(
            m.measure("Hello", "Excalifont"),
            m.measure("Hello", "10px Liberation Sans")
        );
        // other families fall back per character
        let numero_in_virgil = m.measure("№", "20px Virgil, sans-serif");
        assert_eq!(numero_in_virgil, m.measure("№", "20px Liberation Sans"));
    }

    #[test]
    fn covers_only_named_fonts() {
        let m = FontMeasurer::new();
        assert!(m.covers("Hello Привет Γειά", EXCALIFONT_20));
        assert!(!m.covers("שלום", EXCALIFONT_20));
        assert!(m.covers("שלום", "20px Assistant"));
        assert!(!m.covers("😀", EXCALIFONT_20));
        assert!(!m.covers("№", "20px Virgil, sans-serif"));
        assert!(m.covers("№", "20px Virgil, Liberation Sans"));
        assert_eq!(m.covers("你好", EXCALIFONT_20), cfg!(feature = "cjk"));
        assert!(!m.covers("a", "nonsense"));
    }

    #[test]
    fn fallback_measurer_gets_what_no_font_covers() {
        let m = FontMeasurer::new().with_fallback(|text: &str, size: f64| {
            assert_eq!(text, "😀");
            size * 2.0
        });
        let a = FontMeasurer::new().measure("a", EXCALIFONT_20);
        assert_eq!(m.measure("a😀", EXCALIFONT_20), a + 40.0);
        // the default estimate
        let d = FontMeasurer::new();
        assert_eq!(d.measure("😀", EXCALIFONT_20), 25.0);
        assert_eq!(estimate_width("👍🏽", 20.0), 25.0);
        assert_eq!(estimate_width("👨\u{200d}👩\u{200d}👧", 20.0), 25.0);
        assert_eq!(estimate_width("🇫🇷🇩🇪", 20.0), 50.0);
        assert_eq!(estimate_width("한국", 20.0), 40.0);
    }

    #[test]
    fn registered_fonts() {
        let m = FontMeasurer::new();
        let latin = Family::Excalifont.face_for('A').unwrap();
        let custom = "xf-my-font-12345678";
        let font = format!("20px {custom}, sans-serif");
        let before = m.measure("AV", &font);
        m.register_font(custom, latin.data().to_vec(), Some("U+0-7f"))
            .unwrap();
        assert!(m.covers("AV", &font));
        assert_ne!(m.measure("AV", &font), before);
        assert_eq!(m.measure("AV", &font), m.measure("AV", EXCALIFONT_20));
        assert_eq!(
            m.register_font("x", vec![1, 2, 3], None),
            Err(RegisterError::InvalidFont)
        );
        assert!(matches!(
            m.register_font("x", latin.data().to_vec(), Some("U+zz")),
            Err(RegisterError::InvalidUnicodeRange(_))
        ));
    }

    #[test]
    fn registering_clears_char_widths() {
        let m = FontMeasurer::new();
        let font = "20px xf-later, sans-serif";
        let w = char_width("W", font, &m);
        assert_eq!(get_max_char_width(font, &m), w);
        let latin = Family::Excalifont.face_for('W').unwrap();
        m.register_font("xf-later", latin.data().to_vec(), None)
            .unwrap();
        assert_eq!(get_max_char_width(font, &m), 0.0);
        assert_ne!(char_width("W", font, &m), w);
    }

    #[test]
    fn drives_upstreams_wrapping() {
        let m = FontMeasurer::new();
        let text = "The quick brown fox jumps over the lazy dog";
        let wrapped = wrap_text(text, EXCALIFONT_20, 150.0, &m);
        let lines: Vec<&str> = wrapped.split('\n').collect();
        assert!(lines.len() > 1);
        for line in &lines {
            assert!(m.measure(line, EXCALIFONT_20) <= 150.0, "{line:?}");
        }
    }

    #[test]
    fn script_and_word_segmentation() {
        let runs: Vec<_> = script_runs("Hi Привет, 3 Γ")
            .into_iter()
            .map(|r| r.0)
            .collect();
        assert_eq!(runs, ["Hi ", "Привет, 3 ", "Γ"]);
        assert_eq!(
            words("A V  A", true).collect::<Vec<_>>(),
            ["A ", "V ", " ", "A"]
        );
        assert_eq!(
            words("A V  A", false).collect::<Vec<_>>(),
            ["A", " ", "V", " ", " ", "A"]
        );
    }

    #[test]
    fn unicode_ranges() {
        assert_eq!(
            parse_unicode_range("U+0-7F, u+4??, U+20AC"),
            Some(vec![(0, 0x7f), (0x400, 0x4ff), (0x20ac, 0x20ac)])
        );
        assert_eq!(parse_unicode_range("U+7f-0"), None);
        assert_eq!(parse_unicode_range("0-7f"), None);
    }

    #[test]
    fn is_send_and_sync() {
        fn check<T: Send + Sync>() {}
        check::<FontMeasurer>();
    }
}
