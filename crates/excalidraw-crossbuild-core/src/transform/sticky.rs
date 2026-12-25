//! The sticky-note parts of `packages/element/src/stickyNote.ts` that the
//! transforms need beyond [`crate::text::sticky_note`].

use crate::env::Env;
use crate::geometry::type_checks::{get_bound_text_element, ElementsMap};
use crate::model::{Element, ElementData};
use crate::text::element::VerticalResizeAnchor;
use crate::text::sticky_note::StickyNoteLayoutOpts;
use crate::text::TextMeasurer;

use super::TransformHandleDirection;

pub(crate) fn is_sticky_note(element: &Element) -> bool {
    matches!(element.data, ElementData::StickyNote { .. })
}

fn base_height_of(element: &Element) -> f64 {
    match element.data {
        ElementData::StickyNote { base_height } => base_height,
        _ => f64::NAN,
    }
}

/// `getStickyNoteResizeIntent(container, originalElementsMap,
/// handleDirection, {proportional, fromCenter, flip})` (`stickyNote.ts`):
/// what a resize asks of the note's layout. `container` already has the
/// requested geometry.
pub fn get_sticky_note_resize_intent(
    container: &Element,
    original_elements_map: ElementsMap<'_>,
    handle_direction: TransformHandleDirection,
    proportional: bool,
    from_center: bool,
    flip: bool,
) -> StickyNoteLayoutOpts {
    let orig_sticky = original_elements_map
        .get(&container.id)
        .filter(|e| is_sticky_note(e))
        .unwrap_or(container);
    let orig_text = get_bound_text_element(orig_sticky, original_elements_map);
    let ceiling = orig_text
        .and_then(Element::text)
        .map(|t| t.base_font_size.unwrap_or(t.font_size));

    if flip {
        return StickyNoteLayoutOpts {
            base_height: Some(base_height_of(orig_sticky)),
            base_font_size: ceiling,
            ..Default::default()
        };
    }

    let changes_height = proportional || handle_direction.has('n') || handle_direction.has('s');
    let scale = if proportional && orig_sticky.width != 0.0 && !orig_sticky.width.is_nan() {
        container.width / orig_sticky.width
    } else {
        1.0
    };
    let is_side_handle = !handle_direction.is_corner();

    StickyNoteLayoutOpts {
        base_height: Some(if changes_height {
            container.height
        } else {
            base_height_of(orig_sticky)
        }),
        base_font_size: ceiling.map(|c| c * scale),
        anchor: if from_center {
            VerticalResizeAnchor::Center
        } else if handle_direction.has('n') {
            VerticalResizeAnchor::Bottom
        } else if proportional
            && is_side_handle
            && matches!(
                handle_direction,
                TransformHandleDirection::E | TransformHandleDirection::W
            )
        {
            // Shift+E/W holds the opposite side's midpoint, i.e. the vertical center
            VerticalResizeAnchor::Center
        } else {
            VerticalResizeAnchor::Top
        },
        ..Default::default()
    }
}

pub(crate) use crate::text::sticky_note::StickyBindings;

/// `updateStickyNoteLayout(container, scene, {bindings, ...layoutOpts})`
/// (`stickyNote.ts`) for a note in the scene; a deleted or missing note is
/// left alone.
pub(crate) fn update_sticky_note_layout(
    elements: &mut [Element],
    container_id: &str,
    opts: &StickyNoteLayoutOpts,
    bindings: StickyBindings<'_>,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let map = ElementsMap::non_deleted(elements);
    if map.index_of(container_id).is_none() {
        return;
    }
    let text_id = map
        .get(container_id)
        .and_then(|c| get_bound_text_element(c, map))
        .map(|t| t.id.clone());
    crate::text::sticky_note::update_sticky_note_layout(
        elements,
        container_id,
        text_id.as_deref(),
        opts,
        bindings,
        m,
        env,
    );
}
