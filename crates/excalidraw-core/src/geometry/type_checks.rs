//! Element lookups and the type predicates of
//! `packages/element/src/typeChecks.ts` (plus `hasBackground` from
//! `comparisons.ts`) that the geometry needs.

use std::collections::HashMap;

use crate::model::{BoundElementType, Element, ElementData};

/// Upstream's `ElementsMap` (`Map<id, element>`) as a view over a slice of
/// elements.
///
/// Like a `Map` built by iterating the elements in order, the *last*
/// element with a given id wins. [`ElementsMap::non_deleted`] is the
/// equivalent of `scene.getNonDeletedElementsMap()`.
///
/// A lookup scans the slice, unless the map comes from an [`ElementIndex`]
/// (as upstream's `Map`, a hash lookup). Code that looks up many ids in one
/// pass builds an index first.
#[derive(Clone, Copy, Debug)]
pub struct ElementsMap<'a> {
    elements: &'a [Element],
    non_deleted: bool,
    index: Option<&'a HashMap<&'a str, usize>>,
}

/// An id index over a slice of elements, for an [`ElementsMap`] with
/// constant-time lookups: [`ElementIndex::map`]. The slice is borrowed, so it
/// can't change while the index lives.
#[derive(Debug)]
pub struct ElementIndex<'a> {
    elements: &'a [Element],
    non_deleted: bool,
    positions: HashMap<&'a str, usize>,
}

impl<'a> ElementIndex<'a> {
    /// The index of [`ElementsMap::new`]: every element.
    pub fn new(elements: &'a [Element]) -> Self {
        Self::build(elements, false)
    }

    /// The index of [`ElementsMap::non_deleted`].
    pub fn non_deleted(elements: &'a [Element]) -> Self {
        Self::build(elements, true)
    }

    fn build(elements: &'a [Element], non_deleted: bool) -> Self {
        let mut positions = HashMap::with_capacity(elements.len());
        for (i, e) in elements.iter().enumerate() {
            if !(non_deleted && e.is_deleted) {
                // the last element with an id wins, as in a `Map`
                positions.insert(e.id.as_str(), i);
            }
        }
        Self {
            elements,
            non_deleted,
            positions,
        }
    }

    /// The map, looking ids up in the index.
    pub fn map(&self) -> ElementsMap<'_> {
        ElementsMap {
            elements: self.elements,
            non_deleted: self.non_deleted,
            index: Some(&self.positions),
        }
    }
}

impl<'a> ElementsMap<'a> {
    /// Every element (`arrayToMap(elements)`).
    pub fn new(elements: &'a [Element]) -> Self {
        Self {
            elements,
            non_deleted: false,
            index: None,
        }
    }

    /// Only the non-deleted elements (`scene.getNonDeletedElementsMap()`).
    pub fn non_deleted(elements: &'a [Element]) -> Self {
        Self {
            elements,
            non_deleted: true,
            index: None,
        }
    }

    /// `elementsMap.get(id)`.
    pub fn get(&self, id: &str) -> Option<&'a Element> {
        self.index_of(id).map(|i| &self.elements[i])
    }

    /// Index in the underlying slice of the element `get(id)` returns.
    pub fn index_of(&self, id: &str) -> Option<usize> {
        if let Some(index) = self.index {
            return index.get(id).copied();
        }
        self.elements
            .iter()
            .rposition(|e| e.id == id && !(self.non_deleted && e.is_deleted))
    }

    /// The elements in the map, in order (duplicates included).
    pub fn values(&self) -> impl Iterator<Item = &'a Element> + 'a {
        let non_deleted = self.non_deleted;
        self.elements
            .iter()
            .filter(move |e| !(non_deleted && e.is_deleted))
    }

    /// The underlying slice.
    pub fn elements(&self) -> &'a [Element] {
        self.elements
    }
}

impl<'a> From<&'a [Element]> for ElementsMap<'a> {
    fn from(elements: &'a [Element]) -> Self {
        Self::new(elements)
    }
}

impl<'a> From<&'a Vec<Element>> for ElementsMap<'a> {
    fn from(elements: &'a Vec<Element>) -> Self {
        Self::new(elements)
    }
}

/// `isBindableElement(element, includeLocked)` (`typeChecks.ts`).
pub fn is_bindable_element(element: &Element, include_locked: bool) -> bool {
    (!element.locked || include_locked)
        && match &element.data {
            ElementData::Rectangle
            | ElementData::StickyNote { .. }
            | ElementData::Diamond
            | ElementData::Ellipse
            | ElementData::Image(_)
            | ElementData::Iframe
            | ElementData::Embeddable
            | ElementData::Frame { .. }
            | ElementData::MagicFrame { .. } => true,
            ElementData::Text(t) => t.container_id.as_deref().map_or(true, str::is_empty),
            _ => false,
        }
}

/// `isRectanguloidElement` (`typeChecks.ts`).
pub fn is_rectanguloid_element(element: &Element) -> bool {
    match &element.data {
        ElementData::Rectangle
        | ElementData::StickyNote { .. }
        | ElementData::Diamond
        | ElementData::Image(_)
        | ElementData::Iframe
        | ElementData::Embeddable
        | ElementData::Frame { .. }
        | ElementData::MagicFrame { .. } => true,
        ElementData::Text(t) => t.container_id.as_deref().map_or(true, str::is_empty),
        _ => false,
    }
}

/// `isRectangularElement` (`typeChecks.ts`).
pub fn is_rectangular_element(element: &Element) -> bool {
    matches!(
        element.data,
        ElementData::Rectangle
            | ElementData::StickyNote { .. }
            | ElementData::Image(_)
            | ElementData::Text(_)
            | ElementData::Iframe
            | ElementData::Embeddable
            | ElementData::Frame { .. }
            | ElementData::MagicFrame { .. }
            | ElementData::Freedraw(_)
    )
}

/// `isTextBindableContainer(element, includeLocked)` (`typeChecks.ts`).
pub fn is_text_bindable_container(element: &Element, include_locked: bool) -> bool {
    (!element.locked || include_locked)
        && matches!(
            element.data,
            ElementData::Rectangle
                | ElementData::StickyNote { .. }
                | ElementData::Diamond
                | ElementData::Ellipse
                | ElementData::Arrow(_)
        )
}

/// `hasBoundTextElement` (`typeChecks.ts`).
pub fn has_bound_text_element(element: &Element) -> bool {
    is_text_bindable_container(element, true)
        && element
            .bound_elements
            .as_ref()
            .is_some_and(|b| b.iter().any(|b| b.kind == BoundElementType::Text))
}

/// `isBoundToContainer` (`typeChecks.ts`): a text with a `containerId`.
pub fn is_bound_to_container(element: &Element) -> bool {
    element.text().is_some_and(|t| t.container_id.is_some())
}

/// `isArrowElement` (`typeChecks.ts`).
pub fn is_arrow_element(element: &Element) -> bool {
    matches!(element.data, ElementData::Arrow(_))
}

/// `isLinearElement` (`typeChecks.ts`).
pub fn is_linear_element(element: &Element) -> bool {
    element.is_linear()
}

/// `isLineElement` (`typeChecks.ts`).
pub fn is_line_element(element: &Element) -> bool {
    matches!(element.data, ElementData::Line { .. })
}

/// `isElbowArrow` (`typeChecks.ts`).
pub fn is_elbow_arrow(element: &Element) -> bool {
    element.is_elbow_arrow()
}

/// `isFreeDrawElement` (`typeChecks.ts`).
pub fn is_free_draw_element(element: &Element) -> bool {
    matches!(element.data, ElementData::Freedraw(_))
}

/// `isTextElement` (`typeChecks.ts`).
pub fn is_text_element(element: &Element) -> bool {
    matches!(element.data, ElementData::Text(_))
}

/// `isFrameLikeElement` (`typeChecks.ts`).
pub fn is_frame_like_element(element: &Element) -> bool {
    matches!(
        element.data,
        ElementData::Frame { .. } | ElementData::MagicFrame { .. }
    )
}

/// `isIframeLikeElement` (`typeChecks.ts`).
pub fn is_iframe_like_element(element: &Element) -> bool {
    matches!(element.data, ElementData::Iframe | ElementData::Embeddable)
}

/// `isImageElement` (`typeChecks.ts`).
pub fn is_image_element(element: &Element) -> bool {
    matches!(element.data, ElementData::Image(_))
}

/// `hasBackground(type)` (`comparisons.ts`).
pub fn has_background(type_name: &str) -> bool {
    matches!(
        type_name,
        "rectangle"
            | "stickynote"
            | "iframe"
            | "embeddable"
            | "ellipse"
            | "diamond"
            | "line"
            | "freedraw"
    )
}

/// `getBoundTextElementId` (`boundText.ts`).
pub fn get_bound_text_element_id(container: &Element) -> Option<&str> {
    container.bound_text_id().filter(|id| !id.is_empty())
}

/// `getBoundTextElement(element, elementsMap)` (`boundText.ts`).
pub fn get_bound_text_element<'a>(
    element: &Element,
    elements_map: ElementsMap<'a>,
) -> Option<&'a Element> {
    elements_map.get(get_bound_text_element_id(element)?)
}

/// `getContainerElement(element, elementsMap)` (`boundText.ts`).
pub fn get_container_element<'a>(
    element: &Element,
    elements_map: ElementsMap<'a>,
) -> Option<&'a Element> {
    let id = element
        .text()?
        .container_id
        .as_deref()
        .filter(|id| !id.is_empty())?;
    elements_map.get(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_index_finds_what_a_scan_finds() {
        let el = |id: &str, deleted: bool, x: f64| {
            Element::from_json(json!({"id": id, "type": "rectangle", "x": x, "isDeleted": deleted}))
                .unwrap()
        };
        // a duplicate id (the last wins) and a deleted last copy
        let elements = vec![
            el("a", false, 1.0),
            el("b", false, 2.0),
            el("a", false, 3.0),
            el("c", false, 4.0),
            el("c", true, 5.0),
        ];
        for non_deleted in [false, true] {
            let index = if non_deleted {
                ElementIndex::non_deleted(&elements)
            } else {
                ElementIndex::new(&elements)
            };
            let scan = if non_deleted {
                ElementsMap::non_deleted(&elements)
            } else {
                ElementsMap::new(&elements)
            };
            for id in ["a", "b", "c", "missing"] {
                assert_eq!(index.map().index_of(id), scan.index_of(id), "{id}");
            }
        }
        assert_eq!(ElementIndex::new(&elements).map().index_of("c"), Some(4));
        assert_eq!(
            ElementIndex::non_deleted(&elements).map().index_of("c"),
            Some(3)
        );
    }
}
