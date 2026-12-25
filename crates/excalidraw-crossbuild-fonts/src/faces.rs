//! The bundled font files: one [`FontFace`] per upstream `@font-face`
//! (`packages/excalidraw/fonts/<Family>/index.ts`), grouped by [`Family`].

use std::sync::OnceLock;

use rustybuzz::ttf_parser;

/// One `@font-face` of a bundled family: a TrueType font (decoded at build
/// time from upstream's WOFF2) and the `unicode-range` it is declared with.
///
/// Upstream splits most families into unicode-range subsets; the browser
/// treats each subset as a font of its own (no kerning or ligatures across
/// two subsets), and so does [`crate::FontMeasurer`].
#[derive(Debug)]
pub struct FontFace {
    family: &'static str,
    file: &'static str,
    ranges: &'static [(u32, u32)],
    data: &'static [u8],
}

// `FaceDef { .. }` is what build.rs writes
use FontFace as FaceDef;

static FACES: &[FontFace] = include!(concat!(env!("OUT_DIR"), "/faces.rs"));

impl FontFace {
    /// CSS family name, e.g. `"Excalifont"`.
    pub fn family_name(&self) -> &'static str {
        self.family
    }

    /// The file name, without the `.woff2`/`.ttf` extension.
    pub fn file_stem(&self) -> &'static str {
        self.file
    }

    /// The face's `unicode-range`, as inclusive code point ranges; empty
    /// means all of Unicode (no descriptor).
    pub fn unicode_ranges(&self) -> &'static [(u32, u32)] {
        self.ranges
    }

    /// The face's `unicode-range` descriptor as CSS (`"U+20-7e,U+a0-a3"`);
    /// empty when it has none.
    pub fn unicode_range_css(&self) -> String {
        self.ranges
            .iter()
            .map(|&(a, b)| {
                if a == b {
                    format!("U+{a:x}")
                } else {
                    format!("U+{a:x}-{b:x}")
                }
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    /// Whether `c` is in the face's `unicode-range`.
    pub fn in_range(&self, c: char) -> bool {
        in_ranges(self.ranges, c)
    }

    /// The TrueType (`glyf`) font bytes, to register with a platform text
    /// renderer (`Typeface`, `CTFontManagerCreateFontDescriptorFromData`).
    pub fn data(&self) -> &'static [u8] {
        self.data
    }

    /// The face, parsed for shaping. Parsed once, on first use.
    pub(crate) fn shaper(&self) -> &'static rustybuzz::Face<'static> {
        static PARSED: OnceLock<Vec<OnceLock<rustybuzz::Face<'static>>>> = OnceLock::new();
        let slots = PARSED.get_or_init(|| FACES.iter().map(|_| OnceLock::new()).collect());
        let index = self.index();
        slots[index].get_or_init(|| {
            rustybuzz::Face::from_slice(self.data, 0)
                .unwrap_or_else(|| panic!("bundled font {} does not parse", self.file))
        })
    }

    /// Whether the face's GSUB or GPOS uses the space glyph. Computed once.
    pub(crate) fn space_in_layout(&self) -> bool {
        static FLAGS: OnceLock<Vec<OnceLock<bool>>> = OnceLock::new();
        let slots = FLAGS.get_or_init(|| FACES.iter().map(|_| OnceLock::new()).collect());
        *slots[self.index()].get_or_init(|| crate::measurer::space_in_layout(self.shaper()))
    }

    fn index(&self) -> usize {
        // FACES is a static slice and `self` always points into it
        (self as *const FontFace as usize - FACES.as_ptr() as usize)
            / std::mem::size_of::<FontFace>()
    }
}

pub(crate) fn in_ranges(ranges: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    ranges.is_empty() || ranges.iter().any(|&(a, b)| a <= c && c <= b)
}

/// A bundled font family. `css_name` is the family name Excalidraw's font
/// strings use; see [`Family::from_css_name`] for the aliases.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Excalifont,
    Virgil,
    Nunito,
    LilitaOne,
    ComicShanns,
    /// Liberation Sans 2.1.5, the official OFL release.
    // DEVIATION: upstream ships Liberation Sans 1.05 (not OFL). 2.1.5 has
    // the same advances and kerning for Latin, Greek and Cyrillic except
    // U+00B7 MIDDLE DOT (569 -> 682 units, +0.055em), and covers ~1,600 more
    // characters (Latin Extended-B, IPA, ...) that 1.05 left to fallback
    // fonts. See the README for the measured impact.
    LiberationSans,
    Cascadia,
    /// UI font; only the regular weight is bundled.
    Assistant,
    /// CJK fallback of Excalifont. Only has faces with the `cjk` feature.
    Xiaolai,
}

/// Vertical metrics of a font file, in font units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileMetrics {
    pub units_per_em: u16,
    /// `hhea.ascender` (what browsers use on macOS/Linux unless
    /// `USE_TYPO_METRICS` is set; Excalidraw's `font-metadata.ts` hard-codes
    /// these per family).
    pub ascender: i16,
    pub descender: i16,
    pub line_gap: i16,
}

/// License of a bundled family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct License {
    /// SPDX id: `"OFL-1.1"` or `"MIT"`.
    pub spdx: &'static str,
    /// File under the crate's `LICENSES/` holding the full text.
    pub file: &'static str,
    /// Copyright notice.
    pub copyright: &'static str,
}

impl Family {
    pub const ALL: [Family; 9] = [
        Family::Excalifont,
        Family::Virgil,
        Family::Nunito,
        Family::LilitaOne,
        Family::ComicShanns,
        Family::LiberationSans,
        Family::Cascadia,
        Family::Assistant,
        Family::Xiaolai,
    ];

    /// The CSS family name (`FONT_FAMILY` key in `constants.ts`).
    pub fn css_name(self) -> &'static str {
        match self {
            Family::Excalifont => "Excalifont",
            Family::Virgil => "Virgil",
            Family::Nunito => "Nunito",
            Family::LilitaOne => "Lilita One",
            Family::ComicShanns => "Comic Shanns",
            Family::LiberationSans => "Liberation Sans",
            Family::Cascadia => "Cascadia",
            Family::Assistant => "Assistant",
            Family::Xiaolai => "Xiaolai",
        }
    }

    /// The family of an exact CSS family name (case-insensitive, as CSS).
    /// Does not resolve aliases such as `Helvetica`; [`crate::FontMeasurer`]
    /// does that.
    pub fn from_css_name(name: &str) -> Option<Family> {
        Family::ALL
            .into_iter()
            .find(|f| f.css_name().eq_ignore_ascii_case(name))
    }

    /// The family drawn for an element's `fontFamily` id (`FONT_FAMILY` in
    /// `constants.ts`). Helvetica (2) is a system font upstream; it maps to
    /// Liberation Sans, its metric-compatible substitute that upstream uses
    /// for server-side export. Unknown ids give `None`.
    pub fn from_id(id: i64) -> Option<Family> {
        use excalidraw_crossbuild_core::model::font_family as ff;
        Some(match id {
            ff::VIRGIL => Family::Virgil,
            ff::HELVETICA | ff::LIBERATION_SANS => Family::LiberationSans,
            ff::CASCADIA => Family::Cascadia,
            ff::EXCALIFONT => Family::Excalifont,
            ff::NUNITO => Family::Nunito,
            ff::LILITA_ONE => Family::LilitaOne,
            ff::COMIC_SHANNS => Family::ComicShanns,
            ff::ASSISTANT => Family::Assistant,
            excalidraw_crossbuild_core::text::font::font_family_fallbacks::XIAOLAI => {
                Family::Xiaolai
            }
            _ => return None,
        })
    }

    /// The family's faces in upstream's declaration order. Empty for
    /// [`Family::Xiaolai`] without the `cjk` feature.
    pub fn faces(self) -> impl DoubleEndedIterator<Item = &'static FontFace> + Clone {
        let name = self.css_name();
        FACES.iter().filter(move |f| f.family == name)
    }

    /// Whether the family's fonts are compiled in.
    pub fn is_available(self) -> bool {
        self.faces().next().is_some()
    }

    /// The face that draws `c`, as the browser picks it: the last-declared
    /// face whose `unicode-range` holds `c` and whose font has a glyph for
    /// it.
    pub fn face_for(self, c: char) -> Option<&'static FontFace> {
        self.faces()
            .rev()
            .find(|f| f.in_range(c) && f.shaper().glyph_index(c).is_some())
    }

    /// Vertical metrics, read from the family's first face (all faces of a
    /// family share them).
    pub fn file_metrics(self) -> Option<FileMetrics> {
        let face = self.faces().next()?.shaper();
        let raw: &ttf_parser::Face = face;
        Some(FileMetrics {
            units_per_em: raw.units_per_em(),
            ascender: raw.tables().hhea.ascender,
            descender: raw.tables().hhea.descender,
            line_gap: raw.tables().hhea.line_gap,
        })
    }

    /// Excalidraw's own metadata for the family (`FONT_METADATA` in
    /// `font-metadata.ts`): the metrics layout uses.
    pub fn metadata(self) -> excalidraw_crossbuild_core::text::font::FontMetadata {
        use excalidraw_crossbuild_core::text::font::{font_family_fallbacks, get_font_metadata};
        use excalidraw_crossbuild_core::{model::font_family as ff, model::FontFamily};
        let id = match self {
            Family::Excalifont => ff::EXCALIFONT,
            Family::Virgil => ff::VIRGIL,
            Family::Nunito => ff::NUNITO,
            Family::LilitaOne => ff::LILITA_ONE,
            Family::ComicShanns => ff::COMIC_SHANNS,
            Family::LiberationSans => ff::LIBERATION_SANS,
            Family::Cascadia => ff::CASCADIA,
            Family::Assistant => ff::ASSISTANT,
            Family::Xiaolai => font_family_fallbacks::XIAOLAI,
        };
        get_font_metadata(&FontFamily::Id(id))
    }

    /// The family's license and copyright notice (from the font's `name`
    /// table, or its upstream project where the table has none). Apps that
    /// ship the fonts must reproduce these (OFL 1.1 condition 2, MIT).
    pub fn license(self) -> License {
        let ofl = |copyright| License {
            spdx: "OFL-1.1",
            file: "LICENSES/OFL-1.1.txt",
            copyright,
        };
        match self {
            Family::Excalifont => ofl("Copyright (c) 2024 by Excalidraw. All rights reserved."),
            Family::Virgil => ofl("Copyright (c) 2011 by Your Own Font Foundry. All rights reserved."),
            Family::Nunito => ofl(
                "Copyright 2014 The Nunito Project Authors (https://github.com/googlefonts/nunito)",
            ),
            Family::LilitaOne => ofl(
                "Copyright (c) 2011 Juan Montoreano (juan@remolacha.biz), with Reserved Font Names \"Lilita One\"",
            ),
            Family::ComicShanns => License {
                spdx: "MIT",
                file: "LICENSES/MIT-ComicShanns.txt",
                copyright: "Copyright (c) 2018 Shannon Miwa, Copyright (c) 2023 Jesus Gonzalez, \
                    Copyright (c) 2023 Rodrigo Batista de Moraes, Copyright (c) 2024 Fini Jastrow, \
                    Copyright (c) 2024 Kyle Beechly",
            },
            Family::LiberationSans => ofl(
                "Digitized data copyright (c) 2010 Google Corporation with Reserved Font Arimo, \
                 Tinos and Cousine. Copyright (c) 2012 Red Hat, Inc. with Reserved Font Name Liberation.",
            ),
            Family::Cascadia => ofl(
                "Copyright (c) 2019 - Present, Microsoft Corporation, with Reserved Font Name Cascadia Code.",
            ),
            Family::Assistant => ofl(
                "Copyright 2020 The Assistant Project Authors (https://github.com/hafontia/Assistant). \
                 Copyright 2010 The Source Sans Pro Authors (https://github.com/adobe-fonts/source-sans-pro), \
                 with Reserved Font Name 'Source'.",
            ),
            Family::Xiaolai => ofl("Copyright (c) 2020 LXGW"),
        }
    }
}

/// Every bundled face, in manifest order.
pub fn all_faces() -> &'static [FontFace] {
    FACES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_face_parses_and_has_its_range() {
        for face in all_faces() {
            let f = face.shaper();
            assert!(f.number_of_glyphs() > 1, "{}", face.file_stem());
            // a subset's font has glyphs for (some of) its range
            if let Some(&(a, _)) = face.unicode_ranges().first() {
                let has_any = face.unicode_ranges().iter().any(|&(a, b)| {
                    (a..=b.min(a + 0x200))
                        .filter_map(char::from_u32)
                        .any(|c| f.glyph_index(c).is_some())
                });
                assert!(has_any, "{} has nothing in U+{a:x}..", face.file_stem());
            }
        }
    }

    #[test]
    fn families() {
        for family in Family::ALL {
            assert_eq!(Family::from_css_name(family.css_name()), Some(family));
            if family != Family::Xiaolai {
                assert!(family.is_available(), "{family:?}");
            }
        }
        assert_eq!(Family::Xiaolai.is_available(), cfg!(feature = "cjk"));
        assert_eq!(
            Family::from_css_name("excalifont"),
            Some(Family::Excalifont)
        );
        assert_eq!(Family::from_css_name("Helvetica"), None);
        assert_eq!(Family::from_id(2), Some(Family::LiberationSans));
        assert_eq!(Family::from_id(5), Some(Family::Excalifont));
        assert_eq!(Family::from_id(4), None);
        assert_eq!(Family::Excalifont.faces().count(), 7);
        assert_eq!(Family::Nunito.faces().count(), 5);
    }

    #[test]
    fn face_for_follows_css_order() {
        let latin = Family::Excalifont.face_for('A').unwrap();
        assert_eq!(
            latin.file_stem(),
            "Excalifont-Regular-a88b72a24fb54c9f94e3b5fdaa7481c9"
        );
        let cyrillic = Family::Excalifont.face_for('Ж').unwrap();
        assert!(cyrillic.in_range('Ж') && !cyrillic.in_range('A'));
        // U+0304 is in both Nunito's latin and latin-ext ranges: the latin
        // face, declared last, wins if it has the glyph
        let f = Family::Nunito.face_for('\u{304}').unwrap();
        assert!(f.in_range('\u{304}'));
        assert!(Family::Virgil.face_for('№').is_none());
        assert_eq!(latin.unicode_range_css().split(',').next(), Some("U+20-7e"));
    }

    #[test]
    fn file_metrics_match_upstreams_metadata() {
        for family in Family::ALL.into_iter().filter(|f| f.is_available()) {
            let file = family.file_metrics().unwrap();
            let meta = family.metadata().metrics;
            assert_eq!(f64::from(file.ascender), meta.ascender, "{family:?}");
            assert_eq!(f64::from(file.descender), meta.descender, "{family:?}");
            if family == Family::Assistant {
                // upstream's FONT_METADATA says 2048, the file says 1000
                assert_eq!(file.units_per_em, 1000);
            } else {
                assert_eq!(
                    f64::from(file.units_per_em),
                    meta.units_per_em,
                    "{family:?}"
                );
            }
        }
    }

    #[test]
    fn licenses_exist() {
        for family in Family::ALL {
            let l = family.license();
            let path = format!("{}/{}", env!("CARGO_MANIFEST_DIR"), l.file);
            assert!(std::path::Path::new(&path).exists(), "{path}");
            assert!(!l.copyright.is_empty());
        }
    }
}
