//! Fonts as far as layout needs them: font strings, fallbacks and metrics.
//!
//! Ports `packages/common/src/font-metadata.ts` and the font helpers of
//! `packages/common/src/constants.ts` / `utils.ts`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{OnceLock, RwLock};

use crate::model::{font_family, FontFamily};

/// `DEFAULT_FONT_SIZE` (`constants.ts`).
pub const DEFAULT_FONT_SIZE: f64 = 20.0;
/// `DEFAULT_FONT_FAMILY` (`constants.ts`): Excalifont.
pub const DEFAULT_FONT_FAMILY: i64 = font_family::EXCALIFONT;

/// `FONT_FAMILY` (`constants.ts`): CSS family name of each built-in id, in
/// declaration order (which `getFontFamilyString` iterates).
pub const FONT_FAMILY: &[(&str, i64)] = &[
    ("Virgil", font_family::VIRGIL),
    ("Helvetica", font_family::HELVETICA),
    ("Cascadia", font_family::CASCADIA),
    ("Excalifont", font_family::EXCALIFONT),
    ("Nunito", font_family::NUNITO),
    ("Lilita One", font_family::LILITA_ONE),
    ("Comic Shanns", font_family::COMIC_SHANNS),
    ("Liberation Sans", font_family::LIBERATION_SANS),
    ("Assistant", font_family::ASSISTANT),
];

/// `CJK_HAND_DRAWN_FALLBACK_FONT`.
pub const CJK_HAND_DRAWN_FALLBACK_FONT: &str = "Xiaolai";
/// `WINDOWS_EMOJI_FALLBACK_FONT`.
pub const WINDOWS_EMOJI_FALLBACK_FONT: &str = "Segoe UI Emoji";
/// `SANS_SERIF_GENERIC_FONT`.
pub const SANS_SERIF_GENERIC_FONT: &str = "sans-serif";
/// `MONOSPACE_GENERIC_FONT`.
pub const MONOSPACE_GENERIC_FONT: &str = "monospace";

/// `FONT_FAMILY_FALLBACKS` ids (`constants.ts`), keys of [`FONT_METADATA`].
pub mod font_family_fallbacks {
    pub const XIAOLAI: i64 = 100;
    pub const SANS_SERIF: i64 = 998;
    pub const MONOSPACE: i64 = 999;
    pub const SEGOE_UI_EMOJI: i64 = 1000;
}

/// `FONT_PROVIDER_SEPARATOR` (`constants.ts`).
pub const FONT_PROVIDER_SEPARATOR: char = ':';

/// `FontMetadata.metrics` (`font-metadata.ts`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontMetrics {
    pub units_per_em: f64,
    pub ascender: f64,
    pub descender: f64,
    /// Hard-coded unitless line height.
    pub line_height: f64,
}

/// `FontMetadata` (`font-metadata.ts`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontMetadata {
    pub metrics: FontMetrics,
    pub deprecated: bool,
    pub private: bool,
    pub local: bool,
    pub fallback: bool,
}

const fn meta(units_per_em: f64, ascender: f64, descender: f64, line_height: f64) -> FontMetadata {
    FontMetadata {
        metrics: FontMetrics {
            units_per_em,
            ascender,
            descender,
            line_height,
        },
        deprecated: false,
        private: false,
        local: false,
        fallback: false,
    }
}

const EXCALIFONT_METADATA: FontMetadata = meta(1000.0, 886.0, -374.0, 1.25);

/// `FONT_METADATA` (`font-metadata.ts`): built-in metadata by family id.
pub fn font_metadata(id: i64) -> Option<FontMetadata> {
    use font_family::*;
    Some(match id {
        EXCALIFONT => EXCALIFONT_METADATA,
        NUNITO => meta(1000.0, 1011.0, -353.0, 1.25),
        LILITA_ONE => meta(1000.0, 923.0, -220.0, 1.15),
        COMIC_SHANNS => meta(1000.0, 750.0, -250.0, 1.25),
        VIRGIL => FontMetadata {
            deprecated: true,
            ..meta(1000.0, 886.0, -374.0, 1.25)
        },
        HELVETICA => FontMetadata {
            deprecated: true,
            local: true,
            ..meta(2048.0, 1577.0, -471.0, 1.15)
        },
        CASCADIA => FontMetadata {
            deprecated: true,
            ..meta(2048.0, 1900.0, -480.0, 1.2)
        },
        LIBERATION_SANS => FontMetadata {
            private: true,
            ..meta(2048.0, 1854.0, -434.0, 1.15)
        },
        ASSISTANT => FontMetadata {
            private: true,
            ..meta(2048.0, 1021.0, -287.0, 1.25)
        },
        font_family_fallbacks::XIAOLAI => FontMetadata {
            fallback: true,
            ..meta(1000.0, 880.0, -144.0, 1.25)
        },
        font_family_fallbacks::SEGOE_UI_EMOJI => FontMetadata {
            local: true,
            fallback: true,
            ..EXCALIFONT_METADATA
        },
        _ => return None,
    })
}

static CUSTOM_FONT_METADATA_GENERATION: AtomicU64 = AtomicU64::new(0);

fn custom_font_metadata() -> &'static RwLock<HashMap<String, FontMetadata>> {
    static REGISTRY: OnceLock<RwLock<HashMap<String, FontMetadata>>> = OnceLock::new();
    REGISTRY.get_or_init(Default::default)
}

/// `setCustomFontMetadata` (`font-metadata.ts`). Process-global, as upstream's
/// registry is page-global: a qualified family names exactly one font.
pub fn set_custom_font_metadata(family: &str, metadata: FontMetadata) {
    if let Ok(mut map) = custom_font_metadata().write() {
        map.insert(family.to_owned(), metadata);
    }
    // Bumped after the write, so a reader that sees the new generation sees the new metadata.
    CUSTOM_FONT_METADATA_GENERATION.fetch_add(1, Ordering::SeqCst);
}

/// Bumped by every [`set_custom_font_metadata`]. Anything computed from custom
/// font metadata (vertical text offsets) is stale once it changes; the display
/// list cache keys on it.
pub fn custom_font_metadata_generation() -> u64 {
    CUSTOM_FONT_METADATA_GENERATION.load(Ordering::SeqCst)
}

/// `getFontMetadata` (`font-metadata.ts`): falls back to the default
/// family's metadata for unknown ids and unresolved custom families.
pub fn get_font_metadata(family: &FontFamily) -> FontMetadata {
    let found = match family {
        FontFamily::Name(name) => custom_font_metadata()
            .read()
            .ok()
            .and_then(|m| m.get(name).copied()),
        FontFamily::Id(id) => font_metadata(*id),
    };
    found.unwrap_or_else(|| font_metadata(DEFAULT_FONT_FAMILY).unwrap_or(EXCALIFONT_METADATA))
}

/// `isFontMetadataAvailable` (`font-metadata.ts`).
pub fn is_font_metadata_available(family: &FontFamily) -> bool {
    match family {
        FontFamily::Id(_) => true,
        FontFamily::Name(name) => custom_font_metadata()
            .read()
            .map(|m| m.contains_key(name))
            .unwrap_or(false),
    }
}

/// `getLineHeight` (`font-metadata.ts`): the unitless line height of a family.
pub fn get_line_height(family: &FontFamily) -> f64 {
    get_font_metadata(family).metrics.line_height
}

/// `reconcileLineHeight` (`font-metadata.ts`): the corrected `lineHeight`
/// for a custom family whose metrics have arrived, or `None` to keep the
/// stored value.
pub fn reconcile_line_height(family: &FontFamily, line_height: f64) -> Option<f64> {
    if !matches!(family, FontFamily::Name(_)) || !is_font_metadata_available(family) {
        return None;
    }
    let next = get_line_height(family);
    (line_height != next).then_some(next)
}

/// `getVerticalOffset` (`font-metadata.ts`): baseline offset for a line.
pub fn get_vertical_offset(family: &FontFamily, font_size: f64, line_height_px: f64) -> f64 {
    let FontMetrics {
        units_per_em,
        ascender,
        descender,
        ..
    } = get_font_metadata(family).metrics;
    let font_size_em = font_size / units_per_em;
    let line_gap = (line_height_px - font_size_em * ascender + font_size_em * descender) / 2.0;
    font_size_em * ascender + line_gap
}

/// `getGenericFontFamilyFallback` (`constants.ts`).
pub fn get_generic_font_family_fallback(family: &FontFamily) -> &'static str {
    match family {
        FontFamily::Id(font_family::CASCADIA) | FontFamily::Id(font_family::COMIC_SHANNS) => {
            MONOSPACE_GENERIC_FONT
        }
        _ => SANS_SERIF_GENERIC_FONT,
    }
}

/// `getFontFamilyFallbacks` (`constants.ts`).
pub fn get_font_family_fallbacks(family: &FontFamily) -> Vec<&'static str> {
    let generic = get_generic_font_family_fallback(family);
    match family {
        FontFamily::Id(font_family::EXCALIFONT) => {
            vec![
                CJK_HAND_DRAWN_FALLBACK_FONT,
                generic,
                WINDOWS_EMOJI_FALLBACK_FONT,
            ]
        }
        _ => vec![generic, WINDOWS_EMOJI_FALLBACK_FONT],
    }
}

/// `parseProviderFontFamily` (`constants.ts`): `(provider_id, family_name)`
/// of `"provider:Name"`, or `None` when the separator is missing, leading or
/// trailing.
pub fn parse_provider_font_family(family: &str) -> Option<(&str, &str)> {
    let i = family.find(FONT_PROVIDER_SEPARATOR)?;
    if i == 0 || i + 1 == family.len() {
        return None;
    }
    Some((&family[..i], &family[i + 1..]))
}

/// `hashFontFamily` (`constants.ts`): 32-bit FNV-1a over UTF-16 code units.
fn hash_font_family(family: &str) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for unit in family.encode_utf16() {
        hash ^= u32::from(unit);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("{hash:08x}")
}

const CSS_FONT_FAMILY_PREFIX: &str = "xf-";
const CSS_FONT_FAMILY_SLUG_LENGTH: usize = 40;

/// `getCustomFontCSSFamily` (`constants.ts`): the CSS family name a custom
/// font is registered under, i.e. `"google:Press Start 2P"` ->
/// `"xf-press-start-2p-b5b3c1d0"`.
pub fn get_custom_font_css_family(family: &str) -> String {
    let family_name = parse_provider_font_family(family).map_or(family, |(_, name)| name);
    // .toLowerCase().replace(/[^a-z0-9]+/g, "-")
    let mut slug = String::new();
    let mut in_run = false;
    for c in family_name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
            in_run = false;
        } else if !in_run {
            slug.push('-');
            in_run = true;
        }
    }
    // .slice(0, 40) (ASCII by now) .replace(/^-+|-+$/g, "")
    slug.truncate(CSS_FONT_FAMILY_SLUG_LENGTH);
    let slug = slug.trim_matches('-');
    let slug_part = if slug.is_empty() {
        String::new()
    } else {
        format!("{slug}-")
    };
    format!(
        "{CSS_FONT_FAMILY_PREFIX}{slug_part}{}",
        hash_font_family(family)
    )
}

/// `getFontFamilyString` (`utils.ts`): CSS family list with fallbacks.
pub fn get_font_family_string(family: &FontFamily) -> String {
    let with_fallbacks = |name: &str| {
        let mut s = name.to_owned();
        for f in get_font_family_fallbacks(family) {
            s.push_str(", ");
            s.push_str(f);
        }
        s
    };
    match family {
        FontFamily::Name(name) => with_fallbacks(&get_custom_font_css_family(name)),
        FontFamily::Id(id) => FONT_FAMILY
            .iter()
            .find(|(_, fid)| fid == id)
            .map(|(name, _)| with_fallbacks(name))
            .unwrap_or_else(|| WINDOWS_EMOJI_FALLBACK_FONT.to_owned()),
    }
}

/// `getFontString` (`utils.ts`): `"<fontSize>px <families>"`, the `FontString`
/// that measurement is keyed by. The size is formatted as JS would.
pub fn get_font_string(font_size: f64, family: &FontFamily) -> String {
    let mut buf = ryu_js::Buffer::new();
    format!(
        "{}px {}",
        buf.format(font_size),
        get_font_family_string(family)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_strings() {
        assert_eq!(
            get_font_string(20.0, &FontFamily::Id(5)),
            "20px Excalifont, Xiaolai, sans-serif, Segoe UI Emoji"
        );
        assert_eq!(
            get_font_string(27.5, &FontFamily::Id(3)),
            "27.5px Cascadia, monospace, Segoe UI Emoji"
        );
        assert_eq!(
            get_font_string(10.0, &FontFamily::Id(4)),
            "10px Segoe UI Emoji"
        );
    }

    #[test]
    fn custom_css_family() {
        // hashes computed with upstream's `hashFontFamily` in node
        assert_eq!(
            get_custom_font_css_family("google:Press Start 2P"),
            "xf-press-start-2p-8b472093"
        );
        assert_eq!(
            get_custom_font_css_family("google:Ünïcode Ñame 😀"),
            "xf-n-code-ame-5639ea5f"
        );
        assert!(get_custom_font_css_family(":::").starts_with("xf-"));
    }
}
