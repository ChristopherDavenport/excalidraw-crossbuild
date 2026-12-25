//! Binding repair after restore: the `repairBindings` pass of
//! `restoreElements` (`packages/excalidraw/data/restore.ts`) and its helpers
//! `repairContainerElement`, `repairBoundElement`, `repairFrameMembership`,
//! `restoreStickyNotes` and `repairBoundTextElementOrder`.
//!
//! Upstream mutates the restored element objects in place here, without
//! bumping versions; so do we (except where upstream calls
//! `syncMovedIndices`, which goes through `mutateElement`).

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::element::normalize_sticky_note_stroke_color;
use crate::env::Env;
use crate::fractional_index::sync_moved_indices;
use crate::geometry::elbow_arrow::{
    update_elbow_arrow_points, validate_elbow_points_default, ElbowArrowPointsUpdates,
};
use crate::geometry::ElementsMap;
use crate::model::{BoundElement, BoundElementType, Element, ElementData};
use crate::rough::shape::is_transparent;
use crate::text::element::{get_bound_text_element_id, refresh_text_dimensions};
use crate::text::measurements::TextMeasurer;
use crate::text::sticky_note::{
    get_sticky_note_layout, normalize_sticky_note_font_size, StickyNoteLayoutOpts,
};

/// `arrayToMap` over positions: id -> index of the last element with that id.
pub(crate) fn index_map(elements: &[Element]) -> HashMap<String, usize> {
    elements
        .iter()
        .enumerate()
        .map(|(i, e)| (e.id.clone(), i))
        .collect()
}

/// Sets a known property through the element's JSON, so that a value equal
/// to the decode fallback (`null`) replaces a malformed original (see
/// [`crate::model::Shadow`]) instead of letting it be written back.
pub(crate) fn set_json_field(element: &mut Element, key: &str, value: Value) {
    let mut v = element.to_json();
    v[key] = value;
    if let Ok(e) = Element::from_json(v) {
        *element = e;
    }
}

/// Whether a known property that could not be decoded (see
/// [`crate::model::Shadow`]) holds a truthy value in the input.
fn shadowed_truthy(element: &Element, key: &str) -> bool {
    element.shadow.keys().any(|k| k == key) && super::js::truthy(element.to_json().get(key))
}

fn is_text(e: &Element) -> bool {
    matches!(e.data, ElementData::Text(_))
}

fn container_id(e: &Element) -> Option<&str> {
    e.text()
        .and_then(|t| t.container_id.as_deref())
        .filter(|id| !id.is_empty())
}

/// `repairFrameMembership`: drop a `frameId` whose frame doesn't exist.
fn repair_frame_membership(elements: &mut [Element], i: usize, map: &HashMap<String, usize>) {
    let missing = match elements[i].frame_id.as_deref() {
        Some(f) => !f.is_empty() && !map.contains_key(f),
        // a malformed (non-string) frameId never names an element
        None => shadowed_truthy(&elements[i], "frameId"),
    };
    if missing {
        set_json_field(&mut elements[i], "frameId", Value::Null);
    }
}

/// `repairContainerElement`: dedupes the container's `boundElements`, drops
/// entries of missing or deleted elements, and sets a missing `containerId`
/// on bound text.
fn repair_container_element(elements: &mut [Element], ci: usize, map: &HashMap<String, usize>) {
    let Some(bound_elements) = elements[ci].bound_elements.clone() else {
        return;
    };
    let container = elements[ci].id.clone();
    let mut bound_ids = HashSet::new();
    let mut next = Vec::with_capacity(bound_elements.len());
    for binding in bound_elements {
        let Some(&bi) = map.get(&binding.id) else {
            continue;
        };
        if !bound_ids.insert(binding.id.clone()) {
            continue;
        }
        if elements[bi].is_deleted {
            continue;
        }
        next.push(binding);
        // being slightly conservative here, preserving existing containerId
        // if defined, lest boundElements is stale
        if is_text(&elements[bi]) && container_id(&elements[bi]).is_none() {
            if let Some(t) = elements[bi].text_mut() {
                t.container_id = Some(container.clone());
            }
        }
    }
    elements[ci].bound_elements = Some(next);
}

/// `repairBoundElement`: aligns bound text's angle with its container's,
/// and either lists it in the container's `boundElements` or, if the
/// container doesn't exist, unbinds it.
fn repair_bound_element(elements: &mut [Element], ti: usize, map: &HashMap<String, usize>) {
    let container = container_id(&elements[ti])
        .and_then(|id| map.get(id))
        .copied();
    let angle = match container.map(|c| &elements[c]) {
        Some(c) if matches!(c.data, ElementData::Arrow(_)) => 0.0,
        Some(c) => c.angle,
        None => 0.0,
    };
    elements[ti].angle = angle;

    let Some(ci) = container else {
        set_json_field(&mut elements[ti], "containerId", Value::Null);
        return;
    };
    if elements[ti].is_deleted {
        return;
    }
    let text_id = elements[ti].id.clone();
    if let Some(bound) = &mut elements[ci].bound_elements {
        if !bound.iter().any(|b| b.id == text_id) {
            bound.push(BoundElement {
                id: text_id,
                kind: BoundElementType::Text,
            });
        }
    }
}

fn is_sticky_note_bound_text(elements: &[Element], i: usize, map: &HashMap<String, usize>) -> bool {
    container_id(&elements[i])
        .and_then(|id| map.get(id))
        .is_some_and(|&c| matches!(elements[c].data, ElementData::StickyNote { .. }))
}

/// The repair loop of `restoreElements` (`opts.repairBindings`).
pub(crate) fn repair_bindings(
    elements: &mut Vec<Element>,
    refresh_dimensions: bool,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) {
    let map = index_map(elements);
    for i in 0..elements.len() {
        repair_frame_membership(elements, i, &map);

        if is_text(&elements[i])
            && (container_id(&elements[i]).is_some()
                || shadowed_truthy(&elements[i], "containerId"))
        {
            repair_bound_element(elements, i, &map);
        } else if elements[i].bound_elements.is_some() {
            repair_container_element(elements, i, &map);
        }

        if refresh_dimensions
            && is_text(&elements[i])
            && !is_sticky_note_bound_text(elements, i, &map)
        {
            let container = container_id(&elements[i])
                .and_then(|id| map.get(id))
                .map(|&c| &elements[c]);
            if let Some(update) =
                refresh_text_dimensions(&elements[i], container, elements, None, None, m)
            {
                let e = &mut elements[i];
                e.x = update.x;
                e.y = update.y;
                e.width = update.width;
                e.height = update.height;
                if let Some(t) = e.text_mut() {
                    t.text = update.text;
                }
            }
        }

        let is_arrow = matches!(elements[i].data, ElementData::Arrow(_));
        if let Some(linear) = elements[i].linear() {
            let drop_start = linear
                .start_binding
                .as_ref()
                .is_some_and(|b| !map.contains_key(&b.element_id) || !is_arrow);
            let drop_end = linear
                .end_binding
                .as_ref()
                .is_some_and(|b| !map.contains_key(&b.element_id) || !is_arrow);
            if drop_start {
                set_json_field(&mut elements[i], "startBinding", Value::Null);
            }
            if drop_end {
                set_json_field(&mut elements[i], "endBinding", Value::Null);
            }
        }
    }

    restore_sticky_notes(elements, &map, refresh_dimensions, m);

    repair_bound_text_element_order(elements, env);

    repair_elbow_arrows(elements);
}

/// `restoreStickyNotes` (`restore.ts`): sticky note invariants that need
/// both the note and its label.
fn restore_sticky_notes(
    elements: &mut [Element],
    map: &HashMap<String, usize>,
    refresh_dimensions: bool,
    m: &dyn TextMeasurer,
) {
    for i in 0..elements.len() {
        if !is_text(&elements[i]) || elements[i].is_deleted {
            continue;
        }
        if is_sticky_note_bound_text(elements, i, map) {
            let ci = container_id(&elements[i])
                .and_then(|id| map.get(id))
                .copied();
            // one ink per note: a transparent label takes the note's color;
            // otherwise the label wins over a note that drifted
            let stroke_color = if is_transparent(&elements[i].stroke_color) {
                normalize_sticky_note_stroke_color(ci.map(|c| elements[c].stroke_color.as_str()))
            } else {
                normalize_sticky_note_stroke_color(Some(&elements[i].stroke_color))
            };
            let e = &mut elements[i];
            if let Some(t) = e.text_mut() {
                t.base_font_size = Some(normalize_sticky_note_font_size(
                    t.base_font_size.unwrap_or(t.font_size),
                ));
            }
            e.stroke_color = stroke_color.clone();
            if let Some(ci) = ci {
                if elements[ci].stroke_color != stroke_color {
                    elements[ci].stroke_color = stroke_color;
                }
            }
        } else if elements[i]
            .text()
            .is_some_and(|t| t.base_font_size.is_some())
        {
            if let Some(t) = elements[i].text_mut() {
                t.base_font_size = None;
            }
        }
    }

    if refresh_dimensions {
        for i in 0..elements.len() {
            if !matches!(elements[i].data, ElementData::StickyNote { .. }) || elements[i].is_deleted
            {
                continue;
            }
            let ti = get_bound_text_element_id(&elements[i])
                .and_then(|id| map.get(id))
                .copied();
            let layout = get_sticky_note_layout(
                &elements[i],
                ti.map(|t| &elements[t]),
                &StickyNoteLayoutOpts::default(),
                m,
            );
            let c = &layout.container;
            let e = &mut elements[i];
            e.x = c.x;
            e.y = c.y;
            e.width = c.width;
            e.height = c.height;
            e.data = ElementData::StickyNote {
                base_height: c.base_height,
            };
            if let (Some(ti), Some(t)) = (ti, layout.text) {
                let te = &mut elements[ti];
                te.x = t.x;
                te.y = t.y;
                te.width = t.width;
                te.height = t.height;
                te.angle = t.angle;
                if let Some(td) = te.text_mut() {
                    td.text = t.text;
                    td.font_size = t.font_size;
                    td.base_font_size = Some(t.base_font_size);
                }
            }
        }
    }
}

/// `normalizeBoundElementsOrder` (`element/src/sortElements.ts`): puts bound
/// text right after its container. Returns the new order as positions, or
/// `None` to keep the original order.
fn normalize_bound_elements_order(elements: &[Element]) -> Vec<usize> {
    let map = index_map(elements);
    let mut sorted: Vec<usize> = Vec::with_capacity(elements.len());
    let mut seen = vec![false; elements.len()];
    let add = |i: usize, sorted: &mut Vec<usize>, seen: &mut Vec<bool>| {
        if !seen[i] {
            seen[i] = true;
            sorted.push(i);
        }
    };

    for (i, element) in elements.iter().enumerate() {
        if seen[i] {
            continue;
        }
        if element
            .bound_elements
            .as_ref()
            .is_some_and(|b| !b.is_empty())
        {
            add(i, &mut sorted, &mut seen);
            for bound in element.bound_elements.iter().flatten() {
                if let Some(&child) = map.get(&bound.id) {
                    if bound.kind == BoundElementType::Text {
                        add(child, &mut sorted, &mut seen);
                    }
                }
            }
            continue;
        }
        // if element has a container and container lists it, skip this
        // element as it'll be taken care of by the container
        if let Some(cid) = container_id(element) {
            let listed = map
                .get(cid)
                .and_then(|&c| elements[c].bound_elements.as_ref())
                .is_some_and(|b| b.iter().any(|b| b.id == element.id));
            if listed {
                continue;
            }
        }
        add(i, &mut sorted, &mut seen);
    }

    // if there's a bug which resulted in losing some of the elements, return
    // original instead as that's better than losing data
    if sorted.len() != elements.len() {
        return (0..elements.len()).collect();
    }
    sorted
}

/// `repairBoundTextElementOrder` (`restore.ts`): places bound text directly
/// after its container and re-indexes the moved text (`syncMovedIndices`).
fn repair_bound_text_element_order(elements: &mut Vec<Element>, env: &mut dyn Env) {
    let order = normalize_bound_elements_order(elements);
    if order.iter().enumerate().all(|(new, &old)| new == old) {
        return;
    }
    let reordered: HashSet<String> = order
        .iter()
        .enumerate()
        .filter(|&(new, &old)| {
            new != old && container_id(&elements[old]).is_some() && is_text(&elements[old])
        })
        .map(|(_, &old)| elements[old].id.clone())
        .collect();
    let mut slots: Vec<Option<Element>> = std::mem::take(elements).into_iter().map(Some).collect();
    *elements = order
        .iter()
        .map(|&i| slots[i].take().expect("permutation"))
        .collect();
    if !reordered.is_empty() {
        // DEVIATION: upstream would throw if no valid key can be generated;
        // we keep the indices as they are.
        let _ = sync_moved_indices(elements, &reordered, env);
    }
}

/// The final pass of `restoreElements`: temporary fixes for invalid and
/// self-bound elbow arrows. Upstream replaces the elements by spread copies,
/// without bumping their versions.
fn repair_elbow_arrows(elements: &mut [Element]) {
    let map = index_map(elements);
    for i in 0..elements.len() {
        let Some(arrow) = elements[i].arrow() else {
            continue;
        };
        if !arrow.elbowed {
            continue;
        }
        let linear = &arrow.linear;
        let bound = linear.start_binding.is_some() || linear.end_binding.is_some();
        if !bound && !validate_elbow_points_default(&linear.points) {
            let last = linear.points.last().copied().unwrap_or([0.0, 0.0]);
            let update = update_elbow_arrow_points(
                &elements[i],
                ElementsMap::new(elements),
                &ElbowArrowPointsUpdates {
                    points: Some(vec![[0.0, 0.0], last]),
                    ..Default::default()
                },
            );
            // `{...element, ...update, index: element.index}`
            update.assign_to(&mut elements[i]);
            continue;
        }
        let self_bound = match (&linear.start_binding, &linear.end_binding) {
            (Some(s), Some(e)) => s.element_id == e.element_id,
            _ => false,
        };
        if self_bound
            && linear.points.len() > 1
            && linear
                .points
                .iter()
                .any(|p| p[0].abs() > 1e6 || p[1].abs() > 1e6)
        {
            let target = linear
                .start_binding
                .as_ref()
                .map(|b| b.element_id.clone())
                .unwrap_or_default();
            let Some(&bi) = map.get(&target) else {
                continue;
            };
            let (bx, by, bw, bh) = (
                elements[bi].x,
                elements[bi].y,
                elements[bi].width,
                elements[bi].height,
            );
            let e = &mut elements[i];
            e.x = bx + bw / 2.0;
            e.y = by - 5.0;
            e.width = bw;
            e.height = bh;
            if let Some(points) = e.points_mut() {
                *points = vec![
                    [0.0, 0.0],
                    [0.0, -10.0],
                    [bw / 2.0 + 5.0, -10.0],
                    [bw / 2.0 + 5.0, bh / 2.0 + 5.0],
                ];
            }
        }
    }
}
