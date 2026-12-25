//! PNG export: what upstream's `exportToCanvas` draws, for the app to paint
//! into a bitmap and encode, and the scene `exportToBlob` embeds in the PNG
//! (`packages/excalidraw/scene/export.ts`).

use excalidraw_crossbuild_core::model::Element;
use excalidraw_crossbuild_core::render::export::{
    embed_scene_in_exported_png, export_to_canvas, CanvasExport as CoreCanvasExport, ExportConfig,
};
use serde_json::Value;

use crate::render::{ClipRect, DisplayList};
use crate::{parse_object, ExcalidrawDocument, Inner};

/// A scene to paint into a `width` × `height` pixel bitmap, as excalidraw.com's
/// "Export image" → PNG draws it (`exportToCanvas`).
///
/// To paint: scale the canvas by `scale`; fill `(0, 0, width / scale,
/// height / scale)` with `background` unless it is `None` (a transparent
/// export); translate by `(scrollX, scrollY)` so that scene point `p` lands
/// on pixel `(p + scroll) * scale`; clip to `clip` if set; then replay
/// `displayList.items` as on screen (its `backgroundColor` is not painted:
/// `background` replaces it).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CanvasExport {
    /// Bitmap width in pixels (at least 1).
    pub width: u32,
    /// Bitmap height in pixels (at least 1).
    pub height: u32,
    /// Pixels per scene unit.
    pub scale: f64,
    pub scroll_x: f64,
    pub scroll_y: f64,
    /// The background to fill (dark-mode filtered), or `None` for none.
    pub background: Option<String>,
    /// When exporting a single frame: the frame's rectangle in scene
    /// coordinates, to clip everything to.
    pub clip: Option<ClipRect>,
    /// The elements to draw, in scene coordinates.
    pub display_list: DisplayList,
}

impl From<CoreCanvasExport> for CanvasExport {
    fn from(c: CoreCanvasExport) -> Self {
        Self {
            width: c.width,
            height: c.height,
            scale: c.scale,
            scroll_x: c.scroll_x,
            scroll_y: c.scroll_y,
            background: c.background,
            clip: c.clip.map(|[x, y, width, height]| ClipRect {
                x,
                y,
                width,
                height,
            }),
            display_list: c.display_list.into(),
        }
    }
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// The scene as a bitmap to paint, as excalidraw.com's "Export image" →
    /// PNG draws it (`exportToCanvas`). `config_json` takes the same
    /// options as [`ExcalidrawDocument::export_svg`] (`embedScene` is
    /// ignored here: pass the encoded PNG to
    /// [`ExcalidrawDocument::embed_scene_in_png`]).
    ///
    /// Sticky-note date footers use the document's clock in UTC.
    #[uniffi::method(default(config_json = None))]
    pub fn export_canvas(
        &self,
        config_json: Option<String>,
    ) -> Result<CanvasExport, crate::ExcalidrawError> {
        let mut config = ExportConfig::default();
        if let Some(json) = config_json.as_deref().filter(|j| !j.trim().is_empty()) {
            config.apply_json(&parse_object(json)?);
        }
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
        config.now_ms = env.now_ms() as f64;
        let elements: Vec<Value> = scene.visible().map(Element::to_json).collect();
        self.measurer.run(|| {
            Ok(export_to_canvas(
                &elements,
                &scene.app_state,
                &config,
                &self.measurer,
                env.as_mut(),
            )
            .into())
        })
    }

    /// Embed the scene in `png` (the app's encoding of
    /// [`ExcalidrawDocument::export_canvas`]), as excalidraw.com's PNG
    /// export with "Embed scene" does (`exportToBlob` with `embedScene`): the
    /// result is an `.excalidraw.png` that [`ExcalidrawDocument::open`]
    /// reads back. The scene's non-deleted elements, its saved app state
    /// and the files they use are embedded.
    pub fn embed_scene_in_png(&self, png: Vec<u8>) -> Result<Vec<u8>, crate::ExcalidrawError> {
        let mut guard = self.lock();
        let Inner { scene, env, .. } = &mut *guard;
        let elements: Vec<Value> = scene.visible().map(Element::to_json).collect();
        self.measurer.run(|| {
            embed_scene_in_exported_png(
                &png,
                &elements,
                &scene.app_state,
                &scene.files,
                scene.source.clone(),
                &self.measurer,
                env.as_mut(),
            )
            .map_err(|e| crate::ExcalidrawError::InvalidFile {
                reason: e.to_string(),
            })
        })
    }
}

/// The `@font-face` declarations an SVG export inlines
/// (`Fonts.generateFontFaceDeclarations` in `packages/excalidraw/fonts/Fonts.ts`):
/// for each bundled family the text elements use, in order of first use,
/// each face whose `unicode-range` covers one of the characters of that
/// family's `originalText`s (`ExcalidrawFontFace.toCSS`). Excalifont text
/// with CJK characters also gets the Xiaolai faces covering them, declared
/// first. Local (Helvetica) and custom families have no bundled faces and
/// are left out, as upstream does for local and unresolvable ones.
///
/// DEVIATION: upstream subsets each face to the characters used (HarfBuzz)
/// and inlines it as WOFF2; we inline each needed face whole, as the
/// TrueType file `excalidraw-crossbuild-fonts` bundles (`data:font/ttf`): bigger output,
/// same rendering. The `unicode-range` is written from the parsed ranges
/// (`U+100-2af`), which may differ in spelling from upstream's
/// (`U+0100-02af`) but not in meaning.
pub(crate) fn font_face_declarations(elements: &[Element]) -> Vec<String> {
    use base64::Engine;
    use excalidraw_crossbuild_core::model::FontFamily;
    use excalidraw_crossbuild_core::text::font::{
        get_font_family_fallbacks, get_font_metadata, CJK_HAND_DRAWN_FALLBACK_FONT,
    };
    use excalidraw_crossbuild_core::text::wrapping::contains_cjk;
    use excalidraw_crossbuild_fonts::Family;

    // getUniqueFamilies + getCharsPerFamily
    let mut families: Vec<(FontFamily, Vec<char>)> = Vec::new();
    for t in elements.iter().filter_map(Element::text) {
        let i = match families.iter().position(|(f, _)| *f == t.font_family) {
            Some(i) => i,
            None => {
                families.push((t.font_family.clone(), Vec::new()));
                families.len() - 1
            }
        };
        let chars = &mut families[i].1;
        for c in t.original_text.chars() {
            if !chars.contains(&c) {
                chars.push(c);
            }
        }
    }

    // the CJK hand-drawn fallback, for the (one) family that has it
    let mut ordered: Vec<(Option<Family>, &[char])> = Vec::new();
    if let Some((_, chars)) = families
        .iter()
        .find(|(f, _)| get_font_family_fallbacks(f).contains(&CJK_HAND_DRAWN_FALLBACK_FONT))
    {
        if contains_cjk(&chars.iter().collect::<String>()) {
            ordered.push((Some(Family::Xiaolai), chars));
        }
    }
    for (family, chars) in &families {
        // `metadata.local`: don't inline local fonts (Helvetica)
        let bundled = match family {
            FontFamily::Id(id) if !get_font_metadata(family).local => Family::from_id(*id),
            _ => None,
        };
        ordered.push((bundled, chars));
    }

    let mut out: Vec<String> = Vec::new();
    for (family, chars) in ordered {
        let Some(family) = family else { continue };
        for face in family.faces() {
            if !chars.iter().any(|&c| face.in_range(c)) {
                continue;
            }
            let ranges = face.unicode_range_css();
            let descriptors = if ranges.is_empty() {
                String::new()
            } else {
                format!(" unicode-range: {ranges};")
            };
            let css = format!(
                "@font-face {{ font-family: {}; src: url(data:font/ttf;base64,{});{descriptors} }}",
                Value::String(face.family_name().to_owned()),
                base64::engine::general_purpose::STANDARD.encode(face.data()),
            );
            if !out.contains(&css) {
                out.push(css);
            }
        }
    }
    out
}
