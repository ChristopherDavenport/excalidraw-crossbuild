//! The sticky-note parts of `packages/element/src/stickyNote.ts` that the
//! transforms need beyond [`crate::text::sticky_note`].

use std::collections::HashSet;

use crate::env::Env;
use crate::geometry::type_checks::{get_bound_text_element, ElementsMap};
use crate::geometry::update_bound_elements;
use crate::model::{Element, ElementData};
use crate::mutate::mutate_element;
use crate::text::element::VerticalResizeAnchor;
use crate::text::sticky_note::{get_sticky_note_layout, StickyNoteLayoutOpts};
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

/// The `bindings` option of `updateStickyNoteLayout`.
pub(crate) enum StickyBindings<'a> {
    /// `bindings: false`: the caller runs the bound-arrow pass itself.
    Skip,
    /// `bindings: { simultaneouslyUpdated }` (or omitted).
    Update(Option<&'a HashSet<String>>),
}

/// `updateStickyNoteLayout(container, scene, {bindings, ...layoutOpts})`
/// (`stickyNote.ts`), with its `bindings` option (which
/// [`crate::text::sticky_note::update_sticky_note_layout`] lacks).
pub(crate) fn update_sticky_note_layout(
    elements: &mut [Element],
    container_id: &str,
    opts: &StickyNoteLayoutOpts,
    bindings: StickyBindings<'_>,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let map = ElementsMap::non_deleted(elements);
    let Some(ci) = map.index_of(container_id) else {
        return;
    };
    let ti = get_bound_text_element(&elements[ci], map).and_then(|t| map.index_of(&t.id));
    let layout = get_sticky_note_layout(&elements[ci], ti.map(|i| &elements[i]), opts, m);

    let c = &layout.container;
    mutate_element(&mut elements[ci], env, |e| {
        e.x = c.x;
        e.y = c.y;
        e.width = c.width;
        e.height = c.height;
        if let ElementData::StickyNote { base_height } = &mut e.data {
            *base_height = c.base_height;
        }
    });
    if let (Some(ti), Some(t)) = (ti, &layout.text) {
        mutate_element(&mut elements[ti], env, |e| {
            e.width = t.width;
            e.height = t.height;
            e.x = t.x;
            e.y = t.y;
            e.angle = t.angle;
            if let Some(td) = e.text_mut() {
                td.text = t.text.clone();
                td.font_size = t.font_size;
                td.base_font_size = Some(t.base_font_size);
            }
        });
    }
    if let StickyBindings::Update(simultaneously_updated) = bindings {
        if !elements[ci].is_deleted {
            update_bound_elements(elements, container_id, simultaneously_updated, m, env);
        }
    }
}
