//! Lasso selection: `packages/excalidraw/lasso/utils.ts`
//! (`getLassoSelectedElementIds` and its helpers) and the selection logic of
//! `LassoTrail` (`packages/excalidraw/lasso/index.ts`), as `App.tsx` drives it.
//!
//! A [`LassoSession`] is one lasso gesture: [`LassoSession::start`] at
//! pointer down (upstream's `lassoTrail.startPath`), [`LassoSession::add_point`]
//! at each pointer move (`addPointToPath`), which recomputes and applies the
//! selection, and [`LassoSession::end`] at pointer up (`endPath`).
//! [`LassoSession::path`] is the trail's `originalPoints`, for an app to draw
//! the lasso; the animated drawing itself (`AnimatedTrail`) is UI and left out.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::frame::get_frame_children;
use super::selection::{select_groups_for_selected_elements, BoxSelectionMode};
use super::ElementsState;
use crate::geometry::bounds::{
    bounds_contain_bounds, do_bounds_intersect, get_element_bounds, point_inside_bounds_inclusive,
    Bounds,
};
use crate::geometry::collision::intersect_element_with_line_segment;
use crate::geometry::frame::{
    element_overlaps_with_frame, get_containing_frame, get_element_line_segments,
    is_frame_clippable,
};
use crate::geometry::linear_element_editor::LinearElementEditor;
use crate::geometry::math::{
    line_segment, point_on_line_segment, polygon_from_points, polygon_includes_point_non_zero,
    LineSegment, Point, PRECISION,
};
use crate::geometry::type_checks::{
    get_bound_text_element, is_bound_to_container, is_frame_like_element, is_linear_element,
    ElementIndex, ElementsMap,
};
use crate::model::Element;
use crate::rough::jsmath;
use crate::rough::points_on_curve::simplify;
use crate::text::element::compute_bound_text_position;

/// `ElementsSegmentsMap` (`math/src/types.ts`): element id to the segments
/// of its outline (`getElementLineSegments`).
pub type ElementsSegmentsMap = HashMap<String, Vec<LineSegment>>;

/// `getLassoSelectedElementIds(input)` (`lasso/utils.ts`): the ids of the
/// elements the lasso `lasso_path` selects. With `Contain` (upstream's
/// default), the elements it encloses without cutting through them, and only
/// whole (top-level) groups; with `Overlap`, those it intersects as well.
///
/// `elements` are the candidates (upstream passes `app.visibleElements`);
/// `elements_map` is the scene's non-deleted elements map.
/// `intersected_elements` and `enclosed_elements` are cleared and refilled,
/// as upstream does with the sets it is handed. A `simplify_distance` of
/// `None` or `0` leaves the path as it is.
#[allow(clippy::too_many_arguments)]
pub fn get_lasso_selected_element_ids(
    lasso_path: &[Point],
    elements: &[Element],
    elements_map: ElementsMap<'_>,
    elements_segments: &ElementsSegmentsMap,
    intersected_elements: &mut Vec<String>,
    enclosed_elements: &mut Vec<String>,
    simplify_distance: Option<f64>,
    mode: BoxSelectionMode,
) -> Vec<String> {
    if lasso_path.is_empty() {
        // DEVIATION: upstream would build a polygon from `undefined` points;
        // an empty path selects nothing here.
        intersected_elements.clear();
        enclosed_elements.clear();
        return Vec::new();
    }
    let contain = mode == BoxSelectionMode::Contain;
    // simplify the path to reduce the number of points
    let path: Vec<Point> = match simplify_distance {
        Some(d) if d != 0.0 && !d.is_nan() => simplify(lasso_path, d),
        _ => lasso_path.to_vec(),
    };
    // as the path might not enclose a shape anymore, clear before checking
    enclosed_elements.clear();
    intersected_elements.clear();
    let mut lasso_bounds: Bounds = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for p in lasso_path {
        lasso_bounds = [
            jsmath::min(lasso_bounds[0], p[0]),
            jsmath::min(lasso_bounds[1], p[1]),
            jsmath::max(lasso_bounds[2], p[0]),
            jsmath::max(lasso_bounds[3], p[1]),
        ];
    }
    let lasso_polygon = polygon_from_points(&path);
    let contain_bounds: Bounds = [
        lasso_bounds[0] - PRECISION,
        lasso_bounds[1] - PRECISION,
        lasso_bounds[2] + PRECISION,
        lasso_bounds[3] + PRECISION,
    ];

    // bound text is never selected on its own, it's covered by its container
    for element in elements
        .iter()
        .filter(|el| !el.locked && !is_bound_to_container(el))
    {
        // Only the visible (frame-clipped) portion of an element is relevant
        // for selection, so everything outside of its frame is disregarded
        let bounds = get_element_bounds(element, elements_map, false);
        let clip_bounds = get_frame_clip_bounds(element, bounds, elements_map);

        // First check if the lasso segment intersects the element's
        // axis-aligned bounding box as it is much faster than checking
        // intersection against the element's shape
        let element_bounds = clip_to_bounds(bounds, clip_bounds);

        if do_bounds_intersect(lasso_bounds, element_bounds)
            && !intersected_elements.contains(&element.id)
            && !enclosed_elements.contains(&element.id)
        {
            if contain && !bounds_contain_bounds(contain_bounds, element_bounds) {
                continue;
            }
            let segments =
                get_selection_segments(element, elements_map, elements_segments, clip_bounds);
            let enclosed = enclosure_test(&lasso_polygon, &segments, element_bounds, mode);
            if contain {
                if enclosed && !intersection_test(&path, element, elements_map, clip_bounds) {
                    enclosed_elements.push(element.id.clone());
                }
            } else if enclosed {
                enclosed_elements.push(element.id.clone());
            } else if intersection_test(&path, element, elements_map, clip_bounds) {
                intersected_elements.push(element.id.clone());
            }
        }
    }

    if contain {
        exclude_incomplete_groups(enclosed_elements.clone(), elements_map)
    } else {
        intersected_elements
            .iter()
            .chain(enclosed_elements.iter())
            .cloned()
            .collect()
    }
}

/// `getFrameClipBounds(element, elementBounds, elementsMap)` (`lasso/utils.ts`):
/// the bounds an element is clipped to by the frame containing it, or `None`
/// when the element isn't clipped at all.
fn get_frame_clip_bounds(
    element: &Element,
    element_bounds: Bounds,
    elements_map: ElementsMap<'_>,
) -> Option<Bounds> {
    let frame = get_containing_frame(element, elements_map)?;
    if !is_frame_clippable(element, elements_map) {
        return None;
    }
    let frame_bounds = get_element_bounds(frame, elements_map, false);
    // nothing is clipped away from an element fitting inside its frame
    if bounds_contain_bounds(frame_bounds, element_bounds) {
        return None;
    }
    element_overlaps_with_frame(element, frame, elements_map).then_some(frame_bounds)
}

/// `clipToBounds(bounds, clipBounds)` (`lasso/utils.ts`).
fn clip_to_bounds(bounds: Bounds, clip_bounds: Option<Bounds>) -> Bounds {
    match clip_bounds {
        Some(c) => [
            jsmath::max(bounds[0], c[0]),
            jsmath::max(bounds[1], c[1]),
            jsmath::min(bounds[2], c[2]),
            jsmath::min(bounds[3], c[3]),
        ],
        None => bounds,
    }
}

/// `getSelectionSegments(element, elementsMap, elementsSegments, clipBounds)`
/// (`lasso/utils.ts`): the segments taking part in the selection tests: the
/// element's own outline together with its label's, clipped to the element's
/// containing frame.
fn get_selection_segments(
    element: &Element,
    elements_map: ElementsMap<'_>,
    elements_segments: &ElementsSegmentsMap,
    clip_bounds: Option<Bounds>,
) -> Vec<LineSegment> {
    let mut segments = elements_segments
        .get(&element.id)
        .cloned()
        .unwrap_or_default();
    if let Some(bound_text) = get_bound_text_element(element, elements_map) {
        if let Some(text_segments) = elements_segments.get(&bound_text.id) {
            segments.extend_from_slice(text_segments);
        }
    }
    match clip_bounds {
        Some(b) => clip_segments_to_bounds(&segments, b),
        None => segments,
    }
}

/// `clipSegmentsToBounds(segments, bounds)` (`lasso/utils.ts`), a
/// Liang–Barsky clip of each segment.
fn clip_segments_to_bounds(segments: &[LineSegment], bounds: Bounds) -> Vec<LineSegment> {
    let [min_x, min_y, max_x, max_y] = bounds;
    let mut clipped = Vec::new();
    for &[[x1, y1], [x2, y2]] in segments {
        let dx = x2 - x1;
        let dy = y2 - y1;
        let mut t0 = 0.0;
        let mut t1 = 1.0;
        let mut inside = true;
        // clip the segment against each of the four edges in turn, narrowing
        // down the [t0, t1] portion of it which lies inside the bounds
        for (p, q) in [
            (-dx, x1 - min_x),
            (dx, max_x - x1),
            (-dy, y1 - min_y),
            (dy, max_y - y1),
        ] {
            if p == 0.0 {
                // parallel to this edge: either entirely inside or outside
                if q < 0.0 {
                    inside = false;
                    break;
                }
                continue;
            }
            let t = q / p;
            if p < 0.0 {
                if t > t1 {
                    inside = false;
                    break;
                }
                t0 = jsmath::max(t0, t);
            } else {
                if t < t0 {
                    inside = false;
                    break;
                }
                t1 = jsmath::min(t1, t);
            }
        }
        if inside {
            clipped.push(line_segment(
                [x1 + t0 * dx, y1 + t0 * dy],
                [x1 + t1 * dx, y1 + t1 * dy],
            ));
        }
    }
    clipped
}

/// `excludeIncompleteGroups(selectedElementIds, elementsMap)`
/// (`lasso/utils.ts`): in `Contain` mode a group is only selected if every
/// one of its members is, mirroring marquee selection. Only top-level groups
/// are handled, as upstream.
fn exclude_incomplete_groups(
    selected_element_ids: Vec<String>,
    elements_map: ElementsMap<'_>,
) -> Vec<String> {
    let in_group = |id: &String| {
        elements_map
            .get(id)
            .is_some_and(|e| !e.group_ids.is_empty())
    };
    if !selected_element_ids.iter().any(in_group) {
        return selected_element_ids;
    }
    let mut groups: HashMap<&str, Vec<&str>> = HashMap::new();
    for element in elements_map.values() {
        // ignored elements such as bound text and locked elements must not
        // affect group selection
        let Some(group_id) = element.group_ids.last() else {
            continue;
        };
        if element.locked || is_bound_to_container(element) {
            continue;
        }
        groups
            .entry(group_id.as_str())
            .or_default()
            .push(element.id.as_str());
    }
    if groups.is_empty() {
        return selected_element_ids;
    }
    let selected: HashSet<&str> = selected_element_ids.iter().map(String::as_str).collect();
    selected_element_ids
        .iter()
        .filter(|id| {
            let group = elements_map
                .get(id)
                .and_then(|e| e.group_ids.last())
                .and_then(|g| groups.get(g.as_str()));
            match group {
                Some(members) => members.iter().all(|m| selected.contains(m)),
                None => true,
            }
        })
        .cloned()
        .collect()
}

/// `enclosureTest(lassoPolygon, segments, elementBounds, mode)`
/// (`lasso/utils.ts`): in `Contain` mode every point of the outline must be
/// inside (or on) the lasso, in `Overlap` mode some.
fn enclosure_test(
    lasso_polygon: &[Point],
    segments: &[LineSegment],
    element_bounds: Bounds,
    mode: BoxSelectionMode,
) -> bool {
    let contain = mode == BoxSelectionMode::Contain;
    let includes_point = |point: &Point| {
        polygon_includes_point_non_zero(*point, lasso_polygon)
            || (contain && is_point_on_polygon(*point, lasso_polygon))
    };
    // NOTE: elements without an outline (e.g. a single point freedraw dot)
    // are tested by the corners of their bounding box instead
    if segments.is_empty() {
        let corners = bounds_corners(element_bounds);
        return if contain {
            corners.iter().all(includes_point)
        } else {
            corners.iter().any(includes_point)
        };
    }
    if contain {
        segments.iter().all(|s| s.iter().all(includes_point))
    } else {
        segments.iter().any(|s| s.iter().any(includes_point))
    }
}

/// `boundsCorners(bounds)` (`lasso/utils.ts`).
fn bounds_corners([min_x, min_y, max_x, max_y]: Bounds) -> [Point; 4] {
    [
        [min_x, min_y],
        [max_x, min_y],
        [max_x, max_y],
        [min_x, max_y],
    ]
}

/// `isPointOnPolygon(point, polygon)` (`lasso/utils.ts`).
fn is_point_on_polygon(point: Point, polygon: &[Point]) -> bool {
    polygon
        .windows(2)
        .any(|w| point_on_line_segment(point, line_segment(w[0], w[1]), None))
}

/// `intersectionTest(lassoPath, element, elementsMap, clipBounds)`
/// (`lasso/utils.ts`): whether the closed lasso path crosses the element's
/// outline or its label's, hits clipped away by its frame not counting.
fn intersection_test(
    lasso_path: &[Point],
    element: &Element,
    elements_map: ElementsMap<'_>,
    clip_bounds: Option<Bounds>,
) -> bool {
    let mut lasso_segments: Vec<LineSegment> = lasso_path
        .windows(2)
        .map(|w| line_segment(w[0], w[1]))
        .collect();
    lasso_segments.push(line_segment(
        lasso_path[lasso_path.len() - 1],
        lasso_path[0],
    ));

    // the label positioned in its container, as upstream spreads
    // `computeBoundTextPosition` over it
    let bound_text = get_bound_text_element(element, elements_map).map(|text| {
        let (x, y) = compute_bound_text_position(element, text, elements_map.elements());
        // a throwaway copy for the hit test, never persisted
        let mut positioned = text.clone();
        positioned.x = x;
        positioned.y = y;
        positioned
    });

    // hits on the part of the element clipped away by its frame are
    // invisible, hence they do not count as an intersection
    let intersects = |target: &Element, lasso_segment: LineSegment| {
        let hits = intersect_element_with_line_segment(
            target,
            elements_map,
            lasso_segment,
            0.0,
            clip_bounds.is_none(),
        );
        match clip_bounds {
            Some(c) => hits.iter().any(|&h| point_inside_bounds_inclusive(h, c)),
            None => !hits.is_empty(),
        }
    };

    lasso_segments
        .iter()
        .any(|&s| intersects(element, s) || bound_text.as_ref().is_some_and(|t| intersects(t, s)))
}

/// One lasso gesture: upstream's `LassoTrail` without the animated drawing.
///
/// ```text
/// pointer down  -> LassoSession::start(origin, shift, state)
/// pointer move  -> session.add_point(pointer, shift, ...)   (selection updated)
/// pointer up    -> session.end()
/// ```
#[derive(Clone, Debug, Default)]
pub struct LassoSession {
    /// The trail's `originalPoints`: the points the pointer went through,
    /// consecutive duplicates dropped (as `LaserPointer.addPoint`).
    path: Vec<Point>,
    intersected_elements: Vec<String>,
    enclosed_elements: Vec<String>,
    /// Outline segments of the candidate elements, computed once per
    /// gesture (upstream recomputes them when the viewport changes; call
    /// [`LassoSession::invalidate_segments`] then).
    elements_segments: Option<ElementsSegmentsMap>,
    keep_previous_selection: bool,
}

impl LassoSession {
    /// `LassoTrail.startPath(x, y, keepPreviousSelection)`: starts the path at
    /// `origin` (scene coordinates). Without `keep_previous_selection` (Shift
    /// upstream), the selection is cleared (`selectedElementIds`,
    /// `selectedGroupIds`, `selectedLinearElement`).
    pub fn start(origin: Point, keep_previous_selection: bool, state: &mut ElementsState) -> Self {
        if !keep_previous_selection {
            state.selected_element_ids.clear();
            state.selected_group_ids.clear();
            state.selected_linear_element = None;
        }
        Self {
            path: vec![origin],
            keep_previous_selection,
            ..Self::default()
        }
    }

    /// The lasso path so far, in scene coordinates, for drawing the trail.
    pub fn path(&self) -> &[Point] {
        &self.path
    }

    /// Drops the cached outline segments (upstream: on a scroll or zoom
    /// change during the gesture).
    pub fn invalidate_segments(&mut self) {
        self.elements_segments = None;
    }

    /// `LassoTrail.addPointToPath(x, y, keepPreviousSelection)` and its
    /// `updateSelection`: extends the path to `point` and selects what the
    /// lasso selects ([`get_lasso_selected_element_ids`] then
    /// [`select_elements_from_ids`]). Returns the ids the lasso itself
    /// selected, before the previous selection, frames and groups are
    /// accounted for; `state` holds the resulting selection.
    ///
    /// `elements` are the candidates (upstream's `app.visibleElements`; the
    /// non-deleted scene elements will do), `scene_elements` the scene (deleted
    /// ones included or not), `zoom` the zoom value (the path is simplified
    /// to `5 / zoom`).
    #[allow(clippy::too_many_arguments)]
    pub fn add_point(
        &mut self,
        point: Point,
        keep_previous_selection: bool,
        elements: &[Element],
        scene_elements: &[Element],
        zoom: f64,
        mode: BoxSelectionMode,
        state: &mut ElementsState,
    ) -> Vec<String> {
        if self.path.last() != Some(&point) {
            self.path.push(point);
        }
        self.keep_previous_selection = keep_previous_selection;
        self.update_selection(elements, scene_elements, Some(5.0 / zoom), mode, state)
    }

    /// `LassoTrail.updateSelection`, with the simplification distance given.
    fn update_selection(
        &mut self,
        elements: &[Element],
        scene_elements: &[Element],
        simplify_distance: Option<f64>,
        mode: BoxSelectionMode,
        state: &mut ElementsState,
    ) -> Vec<String> {
        let segments = self.elements_segments.get_or_insert_with(|| {
            let visible = ElementIndex::new(elements);
            elements
                .iter()
                .map(|e| (e.id.clone(), get_element_line_segments(e, visible.map())))
                .collect()
        });
        let index = ElementIndex::non_deleted(scene_elements);
        let ids = get_lasso_selected_element_ids(
            &self.path,
            elements,
            index.map(),
            segments,
            &mut self.intersected_elements,
            &mut self.enclosed_elements,
            simplify_distance,
            mode,
        );
        select_elements_from_ids(&ids, self.keep_previous_selection, scene_elements, state);
        ids
    }

    /// `LassoTrail.endPath()`: ends the gesture. The selection stays.
    pub fn end(self) {}
}

/// `LassoTrail.selectElementsFromIds(ids)` (`lasso/index.ts`): selects
/// `ids` (with the previous selection when `keep_previous_selection`), drops
/// the children of selected frames, selects whole groups, and opens the line
/// editor on a lone linear element.
pub fn select_elements_from_ids(
    ids: &[String],
    keep_previous_selection: bool,
    scene_elements: &[Element],
    state: &mut ElementsState,
) {
    let non_deleted: Vec<Element> = scene_elements
        .iter()
        .filter(|e| !e.is_deleted)
        .cloned()
        .collect();
    let index = ElementIndex::new(&non_deleted);
    let map = index.map();

    let mut next_selected_element_ids: BTreeSet<String> = ids.iter().cloned().collect();
    if keep_previous_selection {
        next_selected_element_ids.extend(state.selected_element_ids.iter().cloned());
    }
    // remove all children of selected frames
    let frames: Vec<String> = next_selected_element_ids
        .iter()
        .filter(|id| map.get(id).is_some_and(is_frame_like_element))
        .cloned()
        .collect();
    for frame_id in frames {
        for i in get_frame_children(&non_deleted, &frame_id) {
            next_selected_element_ids.remove(&non_deleted[i].id);
        }
    }

    let next = select_groups_for_selected_elements(
        &ElementsState {
            selected_element_ids: next_selected_element_ids,
            selected_group_ids: Default::default(),
            editing_group_id: state.editing_group_id.clone(),
            selected_linear_element: None,
        },
        &non_deleted,
    );

    let selected_linear_element =
        if next.selected_element_ids.len() == 1 && next.selected_group_ids.is_empty() {
            next.selected_element_ids
                .iter()
                .next()
                .and_then(|id| map.get(id))
                .filter(|e| is_linear_element(e))
                .map(|e| LinearElementEditor::new(e, false))
        } else {
            None
        };
    state.selected_element_ids = next.selected_element_ids;
    state.selected_group_ids = next.selected_group_ids;
    state.selected_linear_element = selected_linear_element;
}

#[cfg(test)]
#[path = "lasso_tests.rs"]
mod tests;
