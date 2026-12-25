//! Binding a text element to a container and freeing it again. Port of
//! `actionBindText` / `bindTextToContainer` and `actionUnbindText` /
//! `unbindTextFromContainer` (`packages/excalidraw/actions/actionBoundText.tsx`).

use std::collections::{HashMap, HashSet};

use crate::env::Env;
use crate::fractional_index::sync_moved_indices;
use crate::geometry::type_checks::{
    get_bound_text_element, is_arrow_element, is_text_bindable_container, ElementsMap,
};
use crate::model::{BoundElement, BoundElementType, Element};
use crate::rough::shape::is_transparent;
use crate::text::element::DEFAULT_BOUND_TEXT_LABEL_POSITION;
use crate::text::sticky_note::normalize_sticky_note_font_size;
use crate::text::{compute_bound_text_position, redraw_text_bounding_box, TextMeasurer};

use super::sticky::{is_sticky_note, update_sticky_note_layout, StickyBindings};
use super::update::{bound_elements_json, mutate, set_bound_elements, Updates};

/// `originalContainerCache` (`packages/element/src/containerCache.ts`): the
/// height a container had before its text grew it, so that unbinding the
/// text can give it back. Upstream keeps it in a module-level object;
/// here the app owns it (one per scene).
///
/// DEVIATION: upstream's `redrawTextBoundingBox` records the grown height
/// and `handleBindTextResize` resets the entry; [`crate::text`] does not
/// see this cache, so only binding, unbinding and
/// [`super::text_edit::commit_text_edit`] maintain it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OriginalContainerCache {
    heights: HashMap<String, f64>,
}

impl OriginalContainerCache {
    /// `updateOriginalContainerCache(id, height)`.
    pub fn update(&mut self, id: &str, height: f64) {
        self.heights.insert(id.to_owned(), height);
    }

    /// `resetOriginalContainerCache(id)`.
    pub fn reset(&mut self, id: &str) {
        self.heights.remove(id);
    }

    /// `getOriginalContainerHeightFromCache(id)`.
    pub fn get(&self, id: &str) -> Option<f64> {
        self.heights.get(id).copied()
    }
}

fn selected_indices(elements: &[Element], selected_ids: &[String]) -> Vec<usize> {
    let wanted: HashSet<&str> = selected_ids.iter().map(String::as_str).collect();
    elements
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.is_deleted && wanted.contains(e.id.as_str()))
        .map(|(i, _)| i)
        .collect()
}

/// `unbindTextFromContainer(container, boundTextElement, app)`
/// (`actionBoundText.tsx`): frees the container's text as it rendered
/// (wrapped the same, at a fixed width); the container goes back to the
/// height it had without it.
pub fn unbind_text_from_container(
    elements: &mut [Element],
    container_id: &str,
    text_id: &str,
    cache: &mut OriginalContainerCache,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let map = ElementsMap::non_deleted(elements);
    let (Some(ci), Some(ti)) = (map.index_of(container_id), map.index_of(text_id)) else {
        return;
    };
    let original_container_height = cache.get(container_id);
    cache.reset(container_id);

    let (x, y) = compute_bound_text_position(&elements[ci], &elements[ti], elements);
    let updates = Updates::new()
        .null("containerId")
        .bool("autoResize", false)
        .null("baseFontSize")
        .num("x", x)
        .num("y", y)
        .null("labelPosition");
    mutate(&mut elements[ti], env, &updates);

    let list = elements[ci]
        .bound_elements
        .as_ref()
        .map(|l| l.iter().filter(|b| b.id != text_id).cloned().collect());
    set_bound_elements(&mut elements[ci], env, list);

    if is_sticky_note(&elements[ci]) {
        // an empty note sits at its base height; bound arrows follow
        update_sticky_note_layout(
            elements,
            container_id,
            &Default::default(),
            StickyBindings::Update(None),
            m,
            env,
        );
    } else if let Some(height) = original_container_height.filter(|h| *h != 0.0 && !h.is_nan()) {
        mutate(
            &mut elements[ci],
            env,
            &Updates::new().num("height", height),
        );
    }
}

/// `actionUnbindText.perform` (`actionBoundText.tsx`): frees the text of
/// every selected container. Returns the ids of the freed texts (upstream
/// selects them along with their former containers).
pub fn unbind_text(
    elements: &mut [Element],
    selected_ids: &[String],
    cache: &mut OriginalContainerCache,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Vec<String> {
    let mut freed = Vec::new();
    let containers: Vec<String> = selected_indices(elements, selected_ids)
        .into_iter()
        .map(|i| elements[i].id.clone())
        .collect();
    for container_id in containers {
        let map = ElementsMap::non_deleted(elements);
        let Some(container) = map.get(&container_id) else {
            continue;
        };
        let Some(text) = get_bound_text_element(container, map) else {
            continue;
        };
        let text_id = text.id.clone();
        unbind_text_from_container(elements, &container_id, &text_id, cache, m, env);
        freed.push(text_id);
    }
    freed
}

/// `actionBindText.predicate` + `perform` (`actionBoundText.tsx`): with a
/// text and a label-less container selected (in either order), binds the
/// text to the container. Returns whether it did.
pub fn bind_text(
    elements: &mut Vec<Element>,
    selected_ids: &[String],
    cache: &mut OriginalContainerCache,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> bool {
    let selected = selected_indices(elements, selected_ids);
    if selected.len() != 2 {
        return false;
    }
    let (a, b) = (&elements[selected[0]], &elements[selected[1]]);
    let has_text = a.text().is_some() || b.text().is_some();
    let container = if is_text_bindable_container(a, true) {
        Some(a)
    } else if is_text_bindable_container(b, true) {
        Some(b)
    } else {
        None
    };
    let map = ElementsMap::non_deleted(elements);
    let Some(container) = container else {
        return false;
    };
    if !has_text || get_bound_text_element(container, map).is_some() {
        return false;
    }

    let (text_id, container_id) = if a.text().is_some() && is_text_bindable_container(b, true) {
        (a.id.clone(), b.id.clone())
    } else {
        (b.id.clone(), a.id.clone())
    };
    bind_text_to_container(elements, &text_id, &container_id, cache, m, env);
    true
}

/// `getStickyNoteInk(textElement, container)` (`actionBoundText.tsx`): a
/// note and its label share one ink: the text's, unless it is transparent.
fn get_sticky_note_ink(text: &Element, container: &Element) -> Option<String> {
    if !is_sticky_note(container) {
        return None;
    }
    Some(if is_transparent(&text.stroke_color) {
        container.stroke_color.clone()
    } else {
        text.stroke_color.clone()
    })
}

/// `bindTextToContainer(elements, appState, textElement, container, app)`
/// (`actionBoundText.tsx`): makes the text the container's label (centered,
/// auto-sized, turned with the container), lays it out inside, and moves it
/// right above the container in z-order.
pub fn bind_text_to_container(
    elements: &mut Vec<Element>,
    text_id: &str,
    container_id: &str,
    cache: &mut OriginalContainerCache,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let map = ElementsMap::non_deleted(elements);
    let (Some(ti), Some(ci)) = (map.index_of(text_id), map.index_of(container_id)) else {
        return;
    };
    let (text, container) = (&elements[ti], &elements[ci]);
    let Some(t) = text.text() else { return };
    let sticky_ink = get_sticky_note_ink(text, container);
    let is_arrow = is_arrow_element(container);

    let mut updates = Updates::new()
        .str("containerId", container_id)
        .str("verticalAlign", "middle")
        .str("textAlign", "center")
        .bool("autoResize", true)
        .num("angle", if is_arrow { 0.0 } else { container.angle });
    updates = if is_arrow {
        updates.num("labelPosition", DEFAULT_BOUND_TEXT_LABEL_POSITION)
    } else {
        updates.null("labelPosition")
    };
    if let Some(ink) = &sticky_ink {
        updates = updates
            .num(
                "baseFontSize",
                normalize_sticky_note_font_size(t.base_font_size.unwrap_or(t.font_size)),
            )
            .str("strokeColor", ink);
    }
    mutate(&mut elements[ti], env, &updates);

    let mut list = elements[ci].bound_elements.clone().unwrap_or_default();
    list.push(BoundElement {
        id: text_id.to_owned(),
        kind: BoundElementType::Text,
    });
    let mut container_updates = Updates::new().set("boundElements", bound_elements_json(&list));
    if let Some(ink) = &sticky_ink {
        // the footer paints with the note's ink
        container_updates = container_updates.str("strokeColor", ink);
    }
    mutate(&mut elements[ci], env, &container_updates);

    let original_container_height = elements[ci].height;
    redraw_text_bounding_box(elements, text_id, Some(container_id), m, env);
    // overwritting the cache with original container height so
    // it can be restored when unbind
    cache.update(container_id, original_container_height);

    push_text_above_container(elements, container_id, text_id, env);
}

/// `pushTextAboveContainer(elements, container, textElement)`
/// (`actionBoundText.tsx`): moves the text right above the container and
/// gives both valid fractional indices.
pub fn push_text_above_container(
    elements: &mut Vec<Element>,
    container_id: &str,
    text_id: &str,
    env: &mut dyn Env,
) {
    // `findIndex`: the first element with the id
    let Some(text_index) = elements.iter().position(|e| e.id == text_id) else {
        return;
    };
    let text = elements.remove(text_index);
    let container_index = elements.iter().position(|e| e.id == container_id);
    // `splice(-1 + 1, 0, text)` when the container is missing
    let at = container_index.map_or(0, |i| i + 1);
    elements.insert(at, text);
    let moved: HashSet<&str> = [container_id, text_id].into_iter().collect();
    // DEVIATION: upstream throws on an invalid order; the elements are
    // left as reordered then
    let _ = sync_moved_indices(elements, &moved, env);
}
