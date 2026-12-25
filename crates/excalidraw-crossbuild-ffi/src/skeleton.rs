//! The skeleton API: building elements from loose descriptions
//! (`convertToExcalidrawElements`, `packages/element/src/transform.ts`) and
//! inserting them into a document as the web app inserts generated
//! diagrams (`insertToEditor`, `components/TTDDialog/common.ts`). See
//! `excalidraw_crossbuild_core::skeleton`.

use std::sync::Arc;

use excalidraw_crossbuild_core::actions::insert::{paste_elements_with_context, PasteOptions};
use excalidraw_crossbuild_core::env::SystemEnv;
use excalidraw_crossbuild_core::history::CaptureUpdateAction;
use excalidraw_crossbuild_core::json::stringify;
use excalidraw_crossbuild_core::skeleton::{
    convert_to_excalidraw_elements as convert, ConvertOptions,
};
use serde_json::Value;

use crate::{
    failed, parse_array, Capture, ExcalidrawDocument, ExcalidrawError, Inner, Measurer,
    TextMeasurer,
};

/// Build full elements from element skeletons, a JSON array, as upstream's
/// `convertToExcalidrawElements(skeleton, {regenerateIds})` does: shapes
/// with `label`s (bound text), arrows whose `start`/`end` bind to an
/// existing skeleton by `id` or to a new shape or text (`{"type":
/// "ellipse"}`), and frames with their `children` ids. Missing properties
/// take the editor's defaults. Returns the elements as a JSON array, with
/// fractional indices. With `regenerate_ids` (the default) every element
/// gets a new id, and the ids skeletons refer to are mapped. Text is
/// measured with the bundled fonts unless `measurer` is given.
#[uniffi::export(default(regenerate_ids = true, measurer = None))]
pub fn convert_to_excalidraw_elements(
    skeleton_json: String,
    regenerate_ids: bool,
    measurer: Option<Arc<dyn TextMeasurer>>,
) -> Result<String, ExcalidrawError> {
    let skeleton = parse_array(&skeleton_json)?;
    let m = Measurer::new(measurer);
    let mut env = SystemEnv::default();
    let elements = m.run(|| {
        convert(&skeleton, ConvertOptions { regenerate_ids }, &m, &mut env).map_err(failed)
    })?;
    Ok(stringify(
        &Value::Array(elements.iter().map(|e| e.to_json()).collect()),
        0,
    ))
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// Insert the elements that skeletons describe (see
    /// [`convert_to_excalidraw_elements`]) as the web app inserts a
    /// generated diagram (`insertToEditor`): converted, then added as a
    /// paste centred on scene coordinates (x, y) (the app passes the
    /// viewport's centre) with new ids, joining the frame under that
    /// point. One undo step. The inserted elements become the selection
    /// (frames' children excepted) and the selection tool becomes active.
    /// Upstream also zooms out so the diagram fits (`fit: "scale-down"`);
    /// the viewport is the app's. Returns the new ids.
    pub fn insert_skeleton(
        &self,
        skeleton_json: String,
        x: f64,
        y: f64,
    ) -> Result<Vec<String>, ExcalidrawError> {
        let skeleton = parse_array(&skeleton_json)?;
        // `insertToEditor` returns early when there is nothing to insert
        if skeleton.is_empty() {
            return Ok(Vec::new());
        }
        let mut guard = self.edit_measuring(Capture::Now(CaptureUpdateAction::Immediately));
        let grid_size = guard.effective_grid_size();
        let ctx = guard.hit_test_context();
        let new_ids = {
            let Inner { scene, env, .. } = &mut *guard;
            let converted = convert(
                &skeleton,
                ConvertOptions::default(),
                &self.measurer,
                env.as_mut(),
            )
            .map_err(failed)?;
            let pasted: Vec<Value> = converted.iter().map(|e| e.to_json()).collect();
            // `addElementsFromPasteOrLibrary({elements, files, position:
            // "center", fit: "scale-down"})`: no `retainSeed`
            paste_elements_with_context(
                &mut scene.elements,
                &pasted,
                x,
                y,
                PasteOptions {
                    grid_size,
                    retain_seed: false,
                    preserve_frame_children_order: false,
                },
                &ctx,
                &self.measurer,
                env.as_mut(),
            )
            .map_err(failed)?
        };
        guard.check_measure()?;
        guard.finish_insert(&new_ids);
        Ok(new_ids)
    }
}
