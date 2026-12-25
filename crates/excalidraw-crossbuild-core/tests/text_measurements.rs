//! Port of the measurement tests in
//! `packages/excalidraw/tests/element/textElement.test.ts` and
//! `packages/element/tests/renderEnvironmentCaches.test.ts`, plus checks of
//! `textMeasurements.ts` behaviour under the test measurer.

use excalidraw_crossbuild_core::model::{font_family, FontFamily};
use excalidraw_crossbuild_core::text::measurements::{
    char_width, detect_line_height, get_max_char_width, get_min_char_width,
    get_min_text_element_width, is_measure_text_supported,
};
use excalidraw_crossbuild_core::text::{
    get_approx_min_line_height, get_approx_min_line_width, get_font_string, get_line_height,
    get_line_height_in_px, get_text_height, get_text_width, measure_text, normalize_eol,
    normalize_text, split_into_lines, TestMeasurer, TextMetrics,
};
use excalidraw_crossbuild_core::Element;
use serde_json::json;

fn text_element(text: &str, font_size: f64, height: f64) -> Element {
    Element::from_json(json!({
        "id": "t", "type": "text", "x": 0, "y": 0, "width": 100, "height": height, "angle": 0,
        "strokeColor": "#1e1e1e", "backgroundColor": "transparent", "fillStyle": "solid",
        "strokeWidth": 2, "strokeStyle": "solid", "roughness": 1, "opacity": 100, "groupIds": [],
        "frameId": null, "index": null, "roundness": null, "seed": 1, "version": 1, "versionNonce": 0,
        "isDeleted": false, "boundElements": null, "updated": 1, "link": null, "locked": false,
        "fontSize": font_size, "fontFamily": 1, "text": text, "textAlign": "left",
        "verticalAlign": "top", "containerId": null, "originalText": text, "autoResize": true,
        "lineHeight": 1.25
    }))
    .unwrap()
}

const FONT: &str = "20px Excalifont";

#[test]
fn detect_line_height_returns_correct_line_height() {
    let el = text_element(
        "Excalidraw is a\nvirtual \nopensource \nwhiteboard for \nsketching \nhand-drawn like\ndiagrams",
        20.0,
        175.0,
    );
    assert_eq!(detect_line_height(&el), Some(1.25));
}

#[test]
fn get_line_height_in_px_returns_correct_line_height() {
    assert_eq!(get_line_height_in_px(20.0, 1.25), 25.0);
}

#[test]
fn default_line_height() {
    // the default family's for an unknown id
    assert_eq!(get_line_height(&FontFamily::Id(42)), 1.25);
    assert_eq!(
        get_line_height(&FontFamily::Id(font_family::EXCALIFONT)),
        1.25
    );
    assert_eq!(get_line_height(&FontFamily::Id(font_family::CASCADIA)), 1.2);
    // a custom font which isn't resolved yet
    assert_eq!(
        get_line_height(&FontFamily::Name("google:Unresolved".into())),
        1.25
    );
}

#[test]
fn measure_text_counts_empty_lines() {
    let m = TestMeasurer::new();
    assert_eq!(
        measure_text("Hello\n\nWorld!", FONT, 1.25, &m),
        TextMetrics {
            width: 60.0,
            height: 75.0
        }
    );
    // an empty text is measured as one space
    assert_eq!(
        measure_text("", FONT, 1.25, &m),
        TextMetrics {
            width: 10.0,
            height: 25.0
        }
    );
    // the font size is parsed from the font string
    assert_eq!(
        measure_text("a\nb", "36px Virgil", 1.2, &m).height,
        36.0 * 1.2 * 2.0
    );
}

#[test]
fn text_width_expands_tabs_and_counts_utf16_units() {
    let m = TestMeasurer::new();
    assert_eq!(get_text_width("\tA", FONT, &m), 90.0);
    assert_eq!(get_text_width("😀\nab", FONT, &m), 20.0);
    assert_eq!(get_text_height("a\r\nb\rc", 20.0, 1.25), 75.0);
}

#[test]
fn normalizes_text() {
    assert_eq!(normalize_eol("a\r\nb\rc\nd"), "a\nb\nc\nd");
    assert_eq!(normalize_text("a\tb"), "a        b");
    assert_eq!(
        split_into_lines("a\r\n\tb"),
        vec!["a".to_owned(), "        b".to_owned()]
    );
}

#[test]
fn approx_min_sizes() {
    let m = TestMeasurer::new();
    // nothing measured yet: widest of the dummy text's characters
    assert_eq!(get_approx_min_line_width(FONT, 1.25, &m), 20.0);
    char_width("😀", FONT, &m);
    assert_eq!(get_approx_min_line_width(FONT, 1.25, &m), 30.0);
    assert_eq!(get_approx_min_line_height(20.0, 1.25), 35.0);
    assert_eq!(get_min_text_element_width(FONT, 1.25, &m), 20.0);
    assert!(is_measure_text_supported(&m));
}

/// `renderEnvironmentCaches.test.ts`: "never serves one environment's char
/// widths to another". Each measurer owns its cache.
#[test]
fn never_serves_one_measurers_char_widths_to_another() {
    let wide = TestMeasurer::with_unit_width(30.0);
    let default = TestMeasurer::new();

    assert_eq!(char_width("A", FONT, &wide), 30.0);
    assert_eq!(char_width("A", FONT, &default), 10.0);
    // cached while the measurer stays put
    assert_eq!(char_width("A", FONT, &wide), 30.0);
    let cache = wide.char_width_cache_ref();
    assert_eq!(
        cache.get_cache(FONT).unwrap().get(&(b'A' as u16)),
        Some(&30.0)
    );

    // clearing a font drops the entry, so the approximations fall back to measuring
    cache.clear_cache(FONT);
    assert!(cache.get_cache(FONT).is_none());
    assert_eq!(get_max_char_width(FONT, &wide), 0.0);

    char_width("A", FONT, &wide);
    assert_eq!(get_max_char_width(FONT, &wide), 30.0);
    assert_eq!(get_min_char_width(FONT, &wide), 30.0);
    // ...and a measurer that measured nothing reports "unmeasured"
    assert_eq!(get_max_char_width(FONT, &TestMeasurer::new()), 0.0);
}

#[test]
fn char_width_cache_is_keyed_by_first_utf16_unit() {
    // as upstream (`char.charCodeAt(0)`): astral characters sharing a high
    // surrogate share a slot
    let m = TestMeasurer::new();
    assert_eq!(char_width("😀", FONT, &m), 20.0);
    assert_eq!(m.char_width_cache_ref().get_cache(FONT).unwrap().len(), 1);
    char_width("😃", FONT, &m);
    assert_eq!(m.char_width_cache_ref().get_cache(FONT).unwrap().len(), 1);
}

#[test]
fn font_string_is_built_like_get_font_string() {
    assert_eq!(
        get_font_string(20.0, &FontFamily::Id(font_family::VIRGIL)),
        "20px Virgil, sans-serif, Segoe UI Emoji"
    );
    assert_eq!(
        get_font_string(16.0, &FontFamily::Id(font_family::COMIC_SHANNS)),
        "16px Comic Shanns, monospace, Segoe UI Emoji"
    );
}

trait CacheRef {
    fn char_width_cache_ref(&self) -> &excalidraw_crossbuild_core::text::CharWidthCache;
}

impl CacheRef for TestMeasurer {
    fn char_width_cache_ref(&self) -> &excalidraw_crossbuild_core::text::CharWidthCache {
        use excalidraw_crossbuild_core::text::TextMeasurer;
        self.char_width_cache().expect("TestMeasurer caches")
    }
}
