//! The crop editor of images: `App.startImageCropping` /
//! `App.finishImageCropping` (`components/App.tsx`) and its drags,
//! `AppSelectionTool.maybeHandleCrop`, `maybeUncropSides` and the "move
//! crop region" part of `handleSelectionDragOnPointerMove`
//! (`components/App.selectionTool.ts`). The math is
//! `excalidraw_crossbuild_core::geometry::crop_element`.

use excalidraw_crossbuild_core::files::{data_url_to_bytes, BinaryFileData as CoreFile};
use excalidraw_crossbuild_core::geometry::binding::update_bound_elements;
use excalidraw_crossbuild_core::geometry::crop_element::{
    apply_crop_mutations, crop_element, move_crop_region, uncrop_element_sides, CropOptions,
};
use excalidraw_crossbuild_core::geometry::type_checks::{is_image_element, ElementsMap};
use excalidraw_crossbuild_core::history::CaptureUpdateAction;
use excalidraw_crossbuild_core::image_size::get_image_natural_size;
use excalidraw_crossbuild_core::model::{Element, ElementData};
use excalidraw_crossbuild_core::transform::TransformHandleType;

use crate::selection::{PointerKind, PointerModifiers};
use crate::{Capture, EditGuard, ExcalidrawDocument, Inner};

/// The crop editor's state (`appState.croppingElementId`,
/// `appState.isCropping`) and the in-crop drag's
/// `pointerDownState.drag.lastOffset`.
#[derive(Debug, Default)]
pub(crate) struct CropState {
    pub(crate) element_id: Option<String>,
    pub(crate) is_cropping: bool,
    pub(crate) last_offset: [f64; 2],
}

impl Inner {
    /// The natural size of an image element's file (upstream reads it from
    /// the loaded image, `imageCache`); `None` without a decodable file.
    pub(crate) fn image_natural_size(&self, element: &Element) -> Option<(f64, f64)> {
        let ElementData::Image(image) = &element.data else {
            return None;
        };
        let id = image.file_id.as_ref()?;
        let file = CoreFile::from_json(id, self.scene.files.get(id)?)?;
        let bytes = data_url_to_bytes(&file.data_url)?;
        let size = get_image_natural_size(&file.mime_type, &bytes).ok()?;
        Some((size.width, size.height))
    }

    /// The image being cropped, if it still is a non-deleted image.
    fn cropping_element(&self) -> Option<&Element> {
        let id = self.crop.element_id.as_deref()?;
        self.scene
            .elements
            .iter()
            .find(|e| e.id == id && !e.is_deleted && is_image_element(e))
    }
}

/// `App.startImageCropping(image)`: `store.scheduleCapture()`, then
/// `croppingElementId = image.id`.
pub(crate) fn start_image_cropping(guard: &mut EditGuard<'_>, id: String) {
    guard.capture = Some(Capture::Now(CaptureUpdateAction::Immediately));
    guard.crop.element_id = Some(id);
}

/// `App.finishImageCropping()`: when cropping, `store.scheduleCapture()`
/// and `croppingElementId = null`.
pub(crate) fn finish_image_cropping(guard: &mut EditGuard<'_>) {
    if guard.crop.element_id.is_some() {
        guard.capture = Some(Capture::Now(CaptureUpdateAction::Immediately));
        guard.crop.element_id = None;
    }
}

/// `AppSelectionTool.maybeUncropSides(image, sceneX, sceneY, mirrored)`:
/// in the crop editor, a double-click on a handle of the image uncrops its
/// side (a corner's two), and mirrored (Alt), the opposite side(s) too.
/// Returns whether the double-click has been handled.
pub(crate) fn maybe_uncrop_sides(
    guard: &mut EditGuard<'_>,
    image_id: &str,
    x: f64,
    y: f64,
    mirrored: bool,
    measurer: &crate::Measurer,
) -> bool {
    if guard.crop.element_id.as_deref() != Some(image_id) {
        return false;
    }
    // DEVIATION: upstream tests the handles of the image alone with the
    // last pointer's type; here the selection's (the image alone, as
    // double clicking it needs) with a mouse's.
    let handle = match guard.transform_handle_at(x, y, PointerKind::Mouse) {
        Some(TransformHandleType::Resize(d)) => d,
        _ => return false,
    };
    let Some(index) = guard.scene.elements.iter().position(|e| e.id == image_id) else {
        return false;
    };
    let updates = {
        let map = ElementsMap::non_deleted(&guard.scene.elements);
        uncrop_element_sides(&guard.scene.elements[index], map, handle, mirrored)
    };
    if let Some(updates) = updates {
        guard.capture = Some(Capture::Now(CaptureUpdateAction::Immediately));
        let Inner { scene, env, .. } = &mut **guard;
        apply_crop_mutations(&mut scene.elements[index], env.as_mut(), &updates);
        update_bound_elements(&mut scene.elements, image_id, None, measurer, env.as_mut());
    }
    true
}

/// `AppSelectionTool.maybeHandleCrop` on a pointer move: a crop handle's
/// drag crops the image as it was at the pointer down. `resize_pointer` is
/// the pointer less the handle's offset, grid-snapped (the caller's
/// `maybeHandleResize` part). Returns false when not cropping (the drag
/// resizes).
///
/// DEVIATION: the handles don't snap to other elements
/// (`snapResizingElements`).
pub(crate) fn maybe_handle_crop(
    inner: &mut Inner,
    handle: TransformHandleType,
    resize_pointer: [f64; 2],
    modifiers: PointerModifiers,
    measurer: &crate::Measurer,
) -> bool {
    let Some(id) = inner.crop.element_id.clone() else {
        return false;
    };
    let TransformHandleType::Resize(direction) = handle else {
        return true;
    };
    let Some(element) = inner.cropping_element() else {
        return true;
    };
    let Some((natural_width, natural_height)) = inner.image_natural_size(element) else {
        return true;
    };
    let Some(at_start) = inner
        .gesture
        .as_ref()
        .and_then(|g| g.originals.iter().find(|e| e.id == id))
    else {
        return true;
    };
    let mutations = crop_element(
        at_start,
        ElementsMap::non_deleted(&inner.scene.elements),
        direction,
        natural_width,
        natural_height,
        resize_pointer,
        CropOptions {
            // `shouldMaintainAspectRatio(event)`, `shouldResizeFromCenter`
            should_maintain_aspect_ratio: modifiers.shift,
            should_resize_from_center: modifiers.alt,
        },
    );
    let Inner { scene, env, .. } = inner;
    if let Some(e) = scene.elements.iter_mut().find(|e| e.id == id) {
        apply_crop_mutations(e, env.as_mut(), &mutations);
    }
    update_bound_elements(&mut scene.elements, &id, None, measurer, env.as_mut());
    inner.crop.is_cropping = true;
    true
}

/// The "move crop region" part of
/// `AppSelectionTool.handleSelectionDragOnPointerMove`: dragging the image
/// being cropped (when it is cropped and was hit at the pointer down) pans
/// the image inside its crop. `drag_offset` is the drag (axis-locked with
/// Shift). Returns false when it doesn't apply (the selection drags).
pub(crate) fn maybe_move_crop_region(
    inner: &mut Inner,
    hit_element: Option<&str>,
    drag_offset: [f64; 2],
) -> bool {
    let Some(element) = inner.cropping_element() else {
        return false;
    };
    if hit_element != Some(element.id.as_str()) {
        return false;
    }
    let ElementData::Image(image) = &element.data else {
        return false;
    };
    if image.crop.is_none() {
        return false;
    }
    let Some((natural_width, natural_height)) = inner.image_natural_size(element) else {
        return false;
    };
    let id = element.id.clone();
    let next = move_crop_region(
        element,
        ElementsMap::non_deleted(&inner.scene.elements),
        natural_width,
        natural_height,
        drag_offset,
        inner.crop.last_offset,
    );
    inner.crop.last_offset = drag_offset;
    let Inner { scene, env, .. } = inner;
    if let (Some(crop), Some(e)) = (next, scene.elements.iter_mut().find(|e| e.id == id)) {
        excalidraw_crossbuild_core::mutate::mutate_element(e, env.as_mut(), |e| {
            if let ElementData::Image(i) = &mut e.data {
                i.crop = Some(crop);
            }
        });
    }
    true
}

#[uniffi::export]
impl ExcalidrawDocument {
    /// Open the crop editor on an image (`App.startImageCropping`, an undo
    /// boundary): the image `id`, or with `None` the lone selected image
    /// (as Enter does on the web). Returns false, changing nothing, when
    /// there is no such image. While it is open, the selection's resize
    /// handles crop the image (Shift keeps the aspect ratio, Alt crops
    /// from the center; no rotation handle), dragging the cropped image
    /// pans it inside its crop, and a double tap on a handle uncrops that
    /// side ([`Self::double_tap`]). A tap elsewhere closes it.
    pub fn start_image_cropping(&self, id: Option<String>) -> bool {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        let id = match id {
            Some(id) => Some(id),
            None => match guard.selected_ids().as_slice() {
                [one] => Some(one.clone()),
                _ => None,
            },
        };
        let Some(id) = id else {
            return false;
        };
        let is_image = guard
            .scene
            .elements
            .iter()
            .any(|e| e.id == id && !e.is_deleted && is_image_element(e));
        if !is_image {
            return false;
        }
        start_image_cropping(&mut guard, id);
        true
    }

    /// Close the crop editor (`App.finishImageCropping`, an undo boundary;
    /// Enter or Escape on the web). Nothing when it isn't open.
    pub fn finish_image_cropping(&self) {
        let mut guard = self.edit(Capture::Now(CaptureUpdateAction::Eventually));
        finish_image_cropping(&mut guard);
    }

    /// The image the crop editor is open on (`appState.croppingElementId`).
    ///
    /// For renderers, upstream draws while it is open: the selection
    /// border with no padding and no transform handles
    /// (`renderer/interactiveScene.ts`); unless a crop handle is being
    /// dragged ([`Self::is_cropping`]), `renderCropHandles`: an "L" mark at
    /// each corner of the cropped box, rotated with the element; and for a
    /// cropped image, the whole image (`getUncroppedImageElement`) drawn
    /// at `globalAlpha = 0.1` under the crop (`renderElement.ts`).
    pub fn cropping_element_id(&self) -> Option<String> {
        self.lock().crop.element_id.clone()
    }

    /// Whether a crop handle is being dragged (`appState.isCropping`).
    pub fn is_cropping(&self) -> bool {
        self.lock().crop.is_cropping
    }
}
