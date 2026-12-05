//! Element lookups and the type predicates of
//! `packages/element/src/typeChecks.ts` (plus `hasBackground` from
//! `comparisons.ts`) that the geometry needs.

use crate::model::{BoundElementType, Element, ElementData};

/// Upstream's `ElementsMap` (`Map<id, element>`) as a view over a slice of
/// elements.
///
/// Like a `Map` built by iterating the elements in order, the *last*
/// element with a given id wins. [`ElementsMap::non_deleted`] is the
/// equivalent of `scene.getNonDeletedElementsMap()`.
#[derive(Clone, Copy, Debug)]
pub struct ElementsMap<'a> {
    elements: &'a [Element],
    non_deleted: bool,
}

impl<'a> ElementsMap<'a> {
    /// Every element (`arrayToMap(elements)`).
    pub fn new(elements: &'a [Element]) -> Self {
        Self {
            elements,
            non_deleted: false,
        }
    }

    /// Only the non-deleted elements (`scene.getNonDeletedElementsMap()`).
    pub fn non_deleted(elements: &'a [Element]) -> Self {
        Self {
            elements,
            non_deleted: true,
        }
    }

    /// `elementsMap.get(id)`.
    pub fn get(&self, id: &str) -> Option<&'a Element> {
        self.index_of(id).map(|i| &self.elements[i])
    }

    /// Index in the underlying slice of the element `get(id)` returns.
    pub fn index_of(&self, id: &str) -> Option<usize> {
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
