//! Image crop editing math. Port of `packages/element/src/cropElement.ts`.
//!
//! The functions compute the mutations of a crop (upstream returns a partial
//! element for `mutateElement`); [`apply_crop_mutations`] applies them.
//! Upstream reads the image's natural size from the loaded `HTMLImageElement`
//! (`imageCache`); here the caller passes it.

use crate::env::Env;
use crate::geometry::bounds::{element_center_point, get_element_absolute_coords, Bounds};
use crate::geometry::math::{
    clamp, is_close_to, point_from, point_from_vector, point_rotate_rads, vector_add, vector_dot,
    vector_from_point, vector_normalize, vector_scale, vector_subtract, PRECISION,
};
use crate::geometry::ElementsMap;
use crate::model::{Element, ElementData, ImageCrop, Point};
use crate::mutate::{bump_version, mutate_element};
use crate::rough::jsmath;
use crate::transform::resize::get_next_single_width_and_height_from_pointer;
use crate::transform::TransformHandleDirection;

/// `MINIMAL_CROP_SIZE` (`cropElement.ts`).
pub const MINIMAL_CROP_SIZE: f64 = 10.0;

/// The partial element `cropElement` and friends return (`cropElement.ts`):
/// the element's new box and crop (`None` = upstream's `crop: null`, the
/// whole image).
#[derive(Clone, Debug, PartialEq)]
pub struct CropMutations {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub crop: Option<ImageCrop>,
}

/// The options of `cropElement` (`cropElement.ts`); both default to false.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CropOptions {
    pub should_maintain_aspect_ratio: bool,
    pub should_resize_from_center: bool,
}

fn image_crop(element: &Element) -> Option<&ImageCrop> {
    match &element.data {
        ElementData::Image(i) => i.crop.as_ref(),
        _ => None,
    }
}

fn image_scale(element: &Element) -> Point {
    match &element.data {
        ElementData::Image(i) => i.scale,
        _ => [1.0, 1.0],
    }
}

/// `cropElement(element, elementsMap, transformHandle, naturalWidth,
/// naturalHeight, pointerX, pointerY, {shouldMaintainAspectRatio,
/// shouldResizeFromCenter})` (`cropElement.ts`): crops the image (as it was
/// at the drag's start) as resizing it would resize it, as far as the image
/// reaches.
///
/// `pointer` is the scene pointer as resizing takes it (App subtracts the
/// handle's offset from the corner, `resizeOffsetXY`, first).
#[allow(clippy::too_many_arguments)]
pub fn crop_element(
    element: &Element,
    elements_map: ElementsMap<'_>,
    transform_handle: TransformHandleDirection,
    natural_width: f64,
    natural_height: f64,
    pointer: Point,
    options: CropOptions,
) -> CropMutations {
    let CropOptions {
        should_maintain_aspect_ratio,
        should_resize_from_center,
    } = options;
    let (width, height) = (element.width, element.height);
    let (uncropped_width, uncropped_height) = get_uncropped_width_and_height(element);
    let [left, top] = get_flip_adjusted_crop_position(element, false).unwrap_or([0.0, 0.0]);

    let (mut next_width, mut next_height) = get_next_single_width_and_height_from_pointer(
        element,
        element,
        transform_handle,
        pointer,
        false,
        should_resize_from_center,
    );

    let h = transform_handle;
    // what stays put, as a fraction of the size: the opposite side (0 or 1),
    // or the center (also of a side handle's other axis, which keeping the
    // aspect ratio changes)
    let anchor_x = if should_resize_from_center || !(h.has('e') || h.has('w')) {
        0.5
    } else if h.has('w') {
        1.0
    } else {
        0.0
    };
    let anchor_y = if should_resize_from_center || !(h.has('n') || h.has('s')) {
        0.5
    } else if h.has('n') {
        1.0
    } else {
        0.0
    };
    // as far as the image reaches from what stays put
    let get_max_size = |anchor: f64, offset: f64, size: f64, uncropped_size: f64| {
        let before = offset + anchor * size;
        let after = uncropped_size - before;
        if anchor == 0.0 {
            after
        } else if anchor == 1.0 {
            before
        } else {
            jsmath::min(before, after) * 2.0
        }
    };
    let max_width = get_max_size(anchor_x, left, width, uncropped_width);
    let max_height = get_max_size(anchor_y, top, height, uncropped_height);
    // (an image already smaller than the minimal size crops no smaller)
    let min_width = jsmath::min(MINIMAL_CROP_SIZE, width);
    let min_height = jsmath::min(MINIMAL_CROP_SIZE, height);

    if should_maintain_aspect_ratio {
        let ratio = width / height;
        use TransformHandleDirection as D;
        // as resizing, by a side handle's axis, or the one a corner grows most —
        // but an axis dragged past what stays put has no size (rather than flips)
        next_width = clamp(
            match h {
                D::N | D::S => next_height * ratio,
                D::E | D::W => next_width,
                _ => jsmath::max(next_width, next_height * ratio),
            },
            jsmath::max(min_width, min_height * ratio),
            jsmath::min(max_width, max_height * ratio),
        );
        next_height = next_width / ratio;
    } else {
        next_width = clamp(next_width, min_width, max_width);
        next_height = clamp(next_height, min_height, max_height);
    }

    let x1 = anchor_x * (width - next_width);
    let y1 = anchor_y * (height - next_height);

    crop_element_to_bounds(
        element,
        elements_map,
        natural_width,
        natural_height,
        [x1, y1, x1 + next_width, y1 + next_height],
    )
}

/// `cropElementToBounds(element, elementsMap, naturalWidth, naturalHeight,
/// bounds)` (`cropElement.ts`): crops the image to `bounds`, relative to
/// the element as shown (flipped).
fn crop_element_to_bounds(
    element: &Element,
    elements_map: ElementsMap<'_>,
    natural_width: f64,
    natural_height: f64,
    [x1, y1, x2, y2]: Bounds,
) -> CropMutations {
    let crop = image_crop(element);
    let scale = image_scale(element);
    // the image's natural pixels per element unit
    let scale_x = crop.map_or(natural_width, |c| c.width) / element.width;
    let scale_y = crop.map_or(natural_height, |c| c.height) / element.height;
    let width = x2 - x1;
    let height = y2 - y1;
    let [center_x, center_y] = point_rotate_rads(
        point_from(element.x + (x1 + x2) / 2.0, element.y + (y1 + y2) / 2.0),
        element_center_point(element, elements_map, 0.0, 0.0),
        element.angle,
    );
    let next = ImageCrop {
        x: crop.map_or(0.0, |c| c.x)
            + (if scale[0] == -1.0 {
                element.width - x2
            } else {
                x1
            }) * scale_x,
        y: crop.map_or(0.0, |c| c.y)
            + (if scale[1] == -1.0 {
                element.height - y2
            } else {
                y1
            }) * scale_y,
        width: width * scale_x,
        height: height * scale_y,
        natural_width,
        natural_height,
    };

    // reset crop to null if we're back to orig size
    let back_to_original = is_close_to(next.width, natural_width, PRECISION)
        && is_close_to(next.height, natural_height, PRECISION);
    CropMutations {
        x: center_x - width / 2.0,
        y: center_y - height / 2.0,
        width,
        height,
        crop: if back_to_original { None } else { Some(next) },
    }
}

/// `uncropElementSides(element, elementsMap, handle, mirrored)`
/// (`cropElement.ts`): uncrops the image on the handle's side (a corner's
/// two); mirrored, on the opposite side(s) too. `None` for an uncropped
/// image.
pub fn uncrop_element_sides(
    element: &Element,
    elements_map: ElementsMap<'_>,
    handle: TransformHandleDirection,
    mirrored: bool,
) -> Option<CropMutations> {
    let crop = image_crop(element)?;
    let (width, height) = get_uncropped_width_and_height(element);
    let [left, top] = get_flip_adjusted_crop_position(element, false)?;
    let uncrops =
        |side: char, opposite: char| handle.has(side) || (mirrored && handle.has(opposite));

    Some(crop_element_to_bounds(
        element,
        elements_map,
        crop.natural_width,
        crop.natural_height,
        [
            if uncrops('w', 'e') { -left } else { 0.0 },
            if uncrops('n', 's') { -top } else { 0.0 },
            if uncrops('e', 'w') {
                width - left
            } else {
                element.width
            },
            if uncrops('s', 'n') {
                height - top
            } else {
                element.height
            },
        ],
    ))
}

/// `getUncroppedImageElement(element, elementsMap)` (`cropElement.ts`): the
/// element showing the whole image, placed where the crop shows its part.
/// A transient copy as upstream's spread is: not version-bumped. Refer to
/// <https://link.excalidraw.com/l/6rfy1007QOo/6stx5PmRn0k>.
pub fn get_uncropped_image_element(element: &Element, elements_map: ElementsMap<'_>) -> Element {
    let Some(crop) = image_crop(element) else {
        return element.clone();
    };
    let (width, height) = get_uncropped_width_and_height(element);

    let [x1, y1, x2, y2, cx, cy] = get_element_absolute_coords(element, elements_map, false);
    let origin = [0.0, 0.0];
    let c = point_from(cx, cy);

    let top_left_vector = vector_from_point(
        point_rotate_rads(point_from(x1, y1), c, element.angle),
        origin,
    );
    let top_right_vector = vector_from_point(
        point_rotate_rads(point_from(x2, y1), c, element.angle),
        origin,
    );
    let top_edge_normalized = vector_normalize(vector_subtract(top_right_vector, top_left_vector));
    let bottom_left_vector = vector_from_point(
        point_rotate_rads(point_from(x1, y2), c, element.angle),
        origin,
    );
    let left_edge_vector = vector_subtract(bottom_left_vector, top_left_vector);
    let left_edge_normalized = vector_normalize(left_edge_vector);

    let [crop_x, crop_y] = adjust_crop_position(crop, image_scale(element));

    let rotated_top_left = vector_add(
        vector_add(
            top_left_vector,
            vector_scale(top_edge_normalized, (-crop_x * width) / crop.natural_width),
        ),
        vector_scale(
            left_edge_normalized,
            (-crop_y * height) / crop.natural_height,
        ),
    );

    let center = point_from_vector(
        vector_add(
            vector_add(
                rotated_top_left,
                vector_scale(top_edge_normalized, width / 2.0),
            ),
            vector_scale(left_edge_normalized, height / 2.0),
        ),
        origin,
    );

    let unrotated_top_left = point_rotate_rads(
        point_from_vector(rotated_top_left, origin),
        center,
        -element.angle,
    );

    let mut uncropped = element.clone();
    uncropped.x = unrotated_top_left[0];
    uncropped.y = unrotated_top_left[1];
    uncropped.width = width;
    uncropped.height = height;
    if let ElementData::Image(i) = &mut uncropped.data {
        i.crop = None;
    }
    uncropped
}

/// `getUncroppedWidthAndHeight(element)` (`cropElement.ts`): the size the
/// whole image is shown at, at the crop's scale.
pub fn get_uncropped_width_and_height(element: &Element) -> (f64, f64) {
    if let Some(crop) = image_crop(element) {
        let width = element.width / (crop.width / crop.natural_width);
        let height = element.height / (crop.height / crop.natural_height);
        return (width, height);
    }
    (element.width, element.height)
}

/// `adjustCropPosition(crop, scale)` (`cropElement.ts`).
fn adjust_crop_position(crop: &ImageCrop, scale: Point) -> [f64; 2] {
    let mut crop_x = crop.x;
    let mut crop_y = crop.y;

    let flip_x = scale[0] == -1.0;
    let flip_y = scale[1] == -1.0;

    if flip_x {
        crop_x = crop.natural_width - crop_x.abs() - crop.width;
    }
    if flip_y {
        crop_y = crop.natural_height - crop_y.abs() - crop.height;
    }
    [crop_x, crop_y]
}

/// `getFlipAdjustedCropPosition(element, natural)` (`cropElement.ts`): the
/// crop's top-left as shown (flipped), in natural pixels when `natural`,
/// else in element units. `None` for an uncropped image.
pub fn get_flip_adjusted_crop_position(element: &Element, natural: bool) -> Option<[f64; 2]> {
    let crop = image_crop(element)?;
    let scale = image_scale(element);

    let is_flipped_by_x = scale[0] == -1.0;
    let is_flipped_by_y = scale[1] == -1.0;

    let mut crop_x = crop.x;
    let mut crop_y = crop.y;

    if is_flipped_by_x {
        crop_x = crop.natural_width - crop.width - crop.x;
    }
    if is_flipped_by_y {
        crop_y = crop.natural_height - crop.height - crop.y;
    }

    if natural {
        return Some([crop_x, crop_y]);
    }

    let (width, height) = get_uncropped_width_and_height(element);
    Some([
        crop_x / (crop.natural_width / width),
        crop_y / (crop.natural_height / height),
    ])
}

/// `Math.sign`.
fn math_sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        v
    }
}

/// The crop editor's drag of the image inside its crop ("move crop region"
/// in `AppSelectionTool.handleSelectionDragOnPointerMove`,
/// `packages/excalidraw/components/App.selectionTool.ts`): the crop moves
/// against what the drag moved since the previous pointer move
/// (`drag_offset - last_offset`, already axis-locked by the caller), scaled
/// to natural pixels, decomposed along the (rotated) element's edges and
/// clamped to the image. `None` for an uncropped image (upstream doesn't
/// move it). The caller sets `last_offset = drag_offset` after.
pub fn move_crop_region(
    element: &Element,
    elements_map: ElementsMap<'_>,
    natural_width: f64,
    natural_height: f64,
    drag_offset: Point,
    last_offset: Point,
) -> Option<ImageCrop> {
    let crop = image_crop(element)?;
    let (uncropped_width, uncropped_height) = get_uncropped_width_and_height(element);
    let mut instant_drag_offset = [
        drag_offset[0] - last_offset[0],
        drag_offset[1] - last_offset[1],
    ];
    // to reduce cursor:image drift, we need to take into account the canvas
    // image element scaling so we can accurately track the pixels on movement
    instant_drag_offset[0] *= natural_width / uncropped_width;
    instant_drag_offset[1] *= natural_height / uncropped_height;

    let [x1, y1, x2, y2, cx, cy] = get_element_absolute_coords(element, elements_map, false);
    let center = point_from(cx, cy);
    let corner = |x: f64, y: f64| {
        vector_from_point(
            point_rotate_rads(point_from(x, y), center, element.angle),
            point_from(0.0, 0.0),
        )
    };
    let top_left = corner(x1, y1);
    let top_right = corner(x2, y1);
    let bottom_left = corner(x1, y2);
    let top_edge = vector_normalize(vector_subtract(top_right, top_left));
    let left_edge = vector_normalize(vector_subtract(bottom_left, top_left));

    // project instantDrafOffset onto leftEdge and topEdge to decompose
    let offset_vector = [
        vector_dot(instant_drag_offset, top_edge),
        vector_dot(instant_drag_offset, left_edge),
    ];
    let scale = image_scale(element);
    Some(ImageCrop {
        x: clamp(
            crop.x - offset_vector[0] * math_sign(scale[0]),
            0.0,
            natural_width - crop.width,
        ),
        y: clamp(
            crop.y - offset_vector[1] * math_sign(scale[1]),
            0.0,
            natural_height - crop.height,
        ),
        ..crop.clone()
    })
}

/// `mutateElement(element, elementsMap, mutations)` with what the functions
/// above return. As upstream, which counts any object update as a change,
/// a new crop object bumps the version even when equal.
pub fn apply_crop_mutations(element: &mut Element, env: &mut dyn Env, mutations: &CropMutations) {
    let changed = mutate_element(element, env, |e| {
        e.x = mutations.x;
        e.y = mutations.y;
        e.width = mutations.width;
        e.height = mutations.height;
        if let ElementData::Image(i) = &mut e.data {
            i.crop = mutations.crop.clone();
        }
    });
    if !changed && mutations.crop.is_some() {
        bump_version(element, env, None);
    }
}

#[cfg(test)]
mod tests {
    //! Ports of `packages/excalidraw/tests/element/cropElement.test.tsx`
    //! (the math: `UI.crop`, and the crop-editor drags of handles, which
    //! call `cropElement` / `uncropElementSides`). The editor's
    //! enter/leave, image dragging, history, flipping and export cases need
    //! the App and are not ported here.

    use super::*;
    use crate::actions::new_element::{new_image_element, ElementOpts, ImageOpts};
    use crate::env::DeterministicEnv;
    use crate::geometry::transform_handles::{get_transform_handles, OmitSides, PointerType};
    use crate::transform::TransformHandleType;
    use TransformHandleDirection as D;

    // upstream draws a random scale in [1, 6); fixed here
    const NATURAL_SCALE: f64 = 3.7;

    fn image(env: &mut DeterministicEnv, x: f64, y: f64, w: f64, h: f64) -> Element {
        new_image_element(
            &ElementOpts {
                x,
                y,
                width: w,
                height: h,
                ..Default::default()
            },
            &ImageOpts {
                file_id: Some("file".into()),
                ..Default::default()
            },
            env,
        )
    }

    fn crop_of(e: &Element) -> Option<ImageCrop> {
        image_crop(e).cloned()
    }

    /// `UI.crop(element, handle, naturalWidth, naturalHeight, mouseMove,
    /// keepAspectRatio)` (`tests/helpers/ui.ts`): the pointer at the
    /// handle's center plus the move.
    fn ui_crop(
        e: &mut Element,
        env: &mut DeterministicEnv,
        handle: D,
        natural: (f64, f64),
        mouse_move: [f64; 2],
        keep_aspect_ratio: bool,
    ) {
        let snapshot = [e.clone()];
        let map = ElementsMap::new(&snapshot);
        let [hx, hy, hw, hh] =
            get_transform_handles(e, 1.0, map, PointerType::Mouse, &OmitSides::NONE)
                .get(TransformHandleType::Resize(handle))
                .unwrap();
        let m = crop_element(
            e,
            map,
            handle,
            natural.0,
            natural.1,
            [hx + hw / 2.0 + mouse_move[0], hy + hh / 2.0 + mouse_move[1]],
            CropOptions {
                should_maintain_aspect_ratio: keep_aspect_ratio,
                ..Default::default()
            },
        );
        apply_crop_mutations(e, env, &m);
    }

    /// A drag of the handle by `delta` in the crop editor: the pointer as
    /// resizing takes it (the corner/side plus the move).
    fn drag(
        e: &mut Element,
        env: &mut DeterministicEnv,
        handle: D,
        natural: (f64, f64),
        delta: [f64; 2],
        options: CropOptions,
    ) {
        let x = if handle.has('w') {
            e.x
        } else if handle.has('e') {
            e.x + e.width
        } else {
            e.x + e.width / 2.0
        };
        let y = if handle.has('n') {
            e.y
        } else if handle.has('s') {
            e.y + e.height
        } else {
            e.y + e.height / 2.0
        };
        let snapshot = [e.clone()];
        let m = crop_element(
            e,
            ElementsMap::new(&snapshot),
            handle,
            natural.0,
            natural.1,
            [x + delta[0], y + delta[1]],
            options,
        );
        apply_crop_mutations(e, env, &m);
    }

    fn natural(e: &Element) -> (f64, f64) {
        (e.width * NATURAL_SCALE, e.height * NATURAL_SCALE)
    }

    fn close(a: f64, b: f64) -> bool {
        // toBeCloseTo: 2 digits
        (a - b).abs() < 0.005
    }

    fn compare_crops(a: &ImageCrop, b: &ImageCrop) {
        for (x, y) in [
            (a.x, b.x),
            (a.y, b.y),
            (a.width, b.width),
            (a.height, b.height),
            (a.natural_width, b.natural_width),
            (a.natural_height, b.natural_height),
        ] {
            assert!(close(x, y), "{a:?} != {b:?}");
        }
    }

    #[test]
    fn cropping_changes_the_dimension() {
        let mut env = DeterministicEnv::new(1);
        let mut e = image(&mut env, 0.0, 0.0, 200.0, 100.0);
        let n = natural(&e);
        ui_crop(&mut e, &mut env, D::W, n, [100.0, 0.0], false);
        assert!(e.width < 200.0);
        ui_crop(&mut e, &mut env, D::N, n, [0.0, 50.0], false);
        assert!(e.height < 100.0);
    }

    #[test]
    fn dragging_a_handle_crops_the_image() {
        let mut env = DeterministicEnv::new(1);
        let mut e = image(&mut env, 0.0, 0.0, 200.0, 100.0);
        drag(
            &mut e,
            &mut env,
            D::Nw,
            (400.0, 200.0),
            [50.0, 25.0],
            CropOptions::default(),
        );
        assert_eq!((e.x, e.y, e.width), (50.0, 25.0, 150.0));
        let c = crop_of(&e).unwrap();
        assert_eq!((c.x, c.y), (100.0, 50.0));
    }

    #[test]
    fn alt_dragging_a_handle_crops_from_its_center() {
        let mut env = DeterministicEnv::new(1);
        let natural = (400.0, 200.0);
        let center = CropOptions {
            should_resize_from_center: true,
            ..Default::default()
        };
        let base = image(&mut env, 0.0, 0.0, 200.0, 100.0);

        // as resizing: from the opposite side, then about the center
        let mut e = base.clone();
        drag(
            &mut e,
            &mut env,
            D::E,
            natural,
            [-30.0, 0.0],
            CropOptions::default(),
        );
        assert_eq!((e.x, e.width), (0.0, 170.0));

        let mut e = base.clone();
        drag(&mut e, &mut env, D::E, natural, [-30.0, 0.0], center);
        assert_eq!((e.x, e.width), (30.0, 140.0));
        // 30px off each side = 60px of the file, at twice the element's size
        let c = crop_of(&e).unwrap();
        assert_eq!((c.x, c.width), (60.0, 280.0));

        // keeping the aspect ratio too
        drag(
            &mut e,
            &mut env,
            D::E,
            natural,
            [-35.0, 0.0],
            CropOptions {
                should_maintain_aspect_ratio: true,
                should_resize_from_center: true,
            },
        );
        assert_eq!((e.x, e.y, e.width, e.height), (65.0, 25.0, 70.0, 50.0));
    }

    #[test]
    fn uncrop_sides_mirrored_with_alt() {
        let mut env = DeterministicEnv::new(1);
        // the middle of an image twice the element's size, at (0, 0)
        let mut base = image(&mut env, 50.0, 25.0, 100.0, 50.0);
        if let ElementData::Image(i) = &mut base.data {
            i.crop = Some(ImageCrop {
                x: 100.0,
                y: 50.0,
                width: 200.0,
                height: 100.0,
                natural_width: 400.0,
                natural_height: 200.0,
            });
        }
        let snapshot = [base.clone()];
        let map = ElementsMap::new(&snapshot);

        // the north-east handle
        let m = uncrop_element_sides(&base, map, D::Ne, false).unwrap();
        assert_eq!((m.x, m.y, m.width, m.height), (50.0, 0.0, 150.0, 75.0));
        let c = m.crop.unwrap();
        assert_eq!((c.y, c.width), (0.0, 300.0));

        // the west handle, and so the east one
        let m = uncrop_element_sides(&base, map, D::W, true).unwrap();
        assert_eq!((m.x, m.y, m.width, m.height), (0.0, 25.0, 200.0, 50.0));
        let c = m.crop.unwrap();
        assert_eq!((c.x, c.width), (0.0, 400.0));

        // an uncropped image has nothing to uncrop
        let mut e = base.clone();
        apply_crop_mutations(&mut e, &mut env, &CropMutations { crop: None, ..m });
        assert!(uncrop_element_sides(&e, ElementsMap::new(&[]), D::W, true).is_none());
    }

    #[test]
    fn cropping_has_minimal_sizes() {
        let mut env = DeterministicEnv::new(1);
        let mut e = image(&mut env, 0.0, 0.0, 200.0, 100.0);
        let n = natural(&e);
        ui_crop(&mut e, &mut env, D::W, n, [200.0, 0.0], false);
        assert!(e.width < 200.0);
        assert!(e.width > 0.0);
        ui_crop(&mut e, &mut env, D::W, n, [-200.0, 0.0], false);
        ui_crop(&mut e, &mut env, D::N, n, [0.0, 100.0], false);
        assert!(e.height < 100.0);
        assert!(e.height > 0.0);
    }

    #[test]
    fn preserve_aspect_ratio() {
        let mut env = DeterministicEnv::new(1);
        let (initial_width, initial_height) = (200.0, 100.0);
        let mut e = image(&mut env, 0.0, 0.0, initial_width, initial_height);
        let n = natural(&e);

        ui_crop(&mut e, &mut env, D::W, n, [initial_width / 3.0, 0.0], false);
        let (resized_width, resized_height) = (e.width, e.height);

        // max height, cropping should not change anything
        ui_crop(&mut e, &mut env, D::W, n, [-initial_width / 3.0, 0.0], true);
        assert!((e.width - resized_width).abs() < 5e-11);
        assert!((e.height - resized_height).abs() < 5e-11);

        // re-crop to initial state
        ui_crop(
            &mut e,
            &mut env,
            D::W,
            n,
            [-initial_width / 3.0, 0.0],
            false,
        );
        // change crop height and width
        ui_crop(
            &mut e,
            &mut env,
            D::S,
            n,
            [0.0, -initial_height / 2.0],
            false,
        );
        ui_crop(
            &mut e,
            &mut env,
            D::E,
            n,
            [-initial_width / 3.0, 0.0],
            false,
        );
        let (resized_width, resized_height) = (e.width, e.height);

        // test corner handle aspect ratio preserving
        ui_crop(&mut e, &mut env, D::Se, n, [initial_width, 0.0], true);
        assert_eq!(e.width / e.height, resized_width / resized_height);
        assert!(e.width <= initial_width + 0.0001);
        assert!(e.height <= initial_height + 0.0001);

        // reset
        let mut e = image(&mut env, 0.0, 0.0, initial_width, initial_height);
        // 50 x 50 square
        ui_crop(&mut e, &mut env, D::Nw, n, [150.0, 50.0], false);
        ui_crop(&mut e, &mut env, D::N, n, [0.0, -100.0], true);
        assert!(close(e.width, e.height));
        // image is at the corner, not space to its right to expand, should not be able to resize
        assert!(close(e.height, 50.0));

        ui_crop(&mut e, &mut env, D::Nw, n, [-150.0, -100.0], true);
        assert!(close(e.width, e.height));
        // max height should be reached
        assert!(close(e.height, initial_height));
        assert!(close(e.width, initial_height));
    }

    #[test]
    fn cropping_works_independently_of_duplication() {
        let mut env = DeterministicEnv::new(1);
        let (initial_width, initial_height) = (200.0, 100.0);
        let mut e = image(&mut env, 0.0, 0.0, initial_width, initial_height);
        let n = natural(&e);

        ui_crop(
            &mut e,
            &mut env,
            D::Nw,
            n,
            [initial_width / 2.0, initial_height / 2.0],
            false,
        );
        let mut dup = e.clone();
        assert_eq!((dup.width, dup.height), (e.width, e.height));

        ui_crop(
            &mut dup,
            &mut env,
            D::Nw,
            n,
            [-initial_width / 2.0, -initial_height / 2.0],
            false,
        );
        assert_eq!((dup.width, dup.height), (initial_width, initial_height));
        // back to the whole image
        assert!(crop_of(&dup).is_none());
        let (resized_width, resized_height) = (e.width, e.height);
        assert_ne!(e.width, dup.width);
        assert_ne!(e.height, dup.height);

        ui_crop(
            &mut dup,
            &mut env,
            D::Se,
            n,
            [-initial_width / 1.5, -initial_height / 1.5],
            false,
        );
        assert_ne!(dup.width, initial_width);
        assert_eq!(e.width, resized_width);
        assert_ne!(dup.height, initial_height);
        assert_eq!(e.height, resized_height);
    }

    /// The cropping part of "Resizing should not affect crop": dragging a
    /// handle past the image's edge leaves the crop as it was.
    #[test]
    fn cropping_past_the_image_keeps_the_crop() {
        let mut env = DeterministicEnv::new(1);
        let mut e = image(&mut env, 0.0, 0.0, 200.0, 100.0);
        let n = natural(&e);
        ui_crop(&mut e, &mut env, D::Nw, n, [100.0, 50.0], false);
        let before = crop_of(&e).expect("cropped");
        ui_crop(&mut e, &mut env, D::E, n, [200.0, 0.0], false);
        compare_crops(&before, &crop_of(&e).unwrap());
    }

    #[test]
    fn flipped_crop_position_and_uncropped_element() {
        let mut env = DeterministicEnv::new(1);
        let mut e = image(&mut env, 50.0, 25.0, 100.0, 50.0);
        if let ElementData::Image(i) = &mut e.data {
            i.crop = Some(ImageCrop {
                x: 40.0,
                y: 20.0,
                width: 200.0,
                height: 100.0,
                natural_width: 400.0,
                natural_height: 200.0,
            });
        }
        assert_eq!(get_uncropped_width_and_height(&e), (200.0, 100.0));
        assert_eq!(
            get_flip_adjusted_crop_position(&e, false),
            Some([20.0, 10.0])
        );
        let u = get_uncropped_image_element(&e, ElementsMap::new(&[]));
        assert_eq!((u.x, u.y, u.width, u.height), (30.0, 15.0, 200.0, 100.0));
        assert!(crop_of(&u).is_none());
        assert_eq!(u.version, e.version);

        // flipped horizontally: the crop is mirrored
        if let ElementData::Image(i) = &mut e.data {
            i.scale = [-1.0, 1.0];
        }
        assert_eq!(
            get_flip_adjusted_crop_position(&e, true),
            Some([160.0, 20.0])
        );
        assert_eq!(
            get_flip_adjusted_crop_position(&e, false),
            Some([80.0, 10.0])
        );
        let u = get_uncropped_image_element(&e, ElementsMap::new(&[]));
        assert_eq!((u.x, u.y), (-30.0, 15.0));
    }
}
