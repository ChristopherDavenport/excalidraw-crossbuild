//! PNG export: what upstream's `exportToCanvas` draws, for the app to paint
//! into a bitmap and encode, and the scene `exportToBlob` embeds in the PNG
//! (`packages/excalidraw/scene/export.ts`).

use excalidraw_core::model::Element;
use excalidraw_core::render::export::{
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
