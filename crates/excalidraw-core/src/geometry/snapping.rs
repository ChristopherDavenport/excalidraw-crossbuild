//! Object snapping while dragging elements (`packages/excalidraw/snapping.ts`).
//!
//! Stage 1: the parts `snapDraggedElements` needs — reference snap points,
//! visible gaps, point and gap snaps, and the snap lines to draw. Resizing
//! (`snapResizingElements`), new-element (`snapNewElement`) and pointer
//! (`getSnapLinesAtPointer`) snapping are not ported yet.
//!
//! Upstream reads app state and keeps a static `SnapCache`; here the inputs
//! are parameters ([`SnappingState`], the viewport rectangle, the zoom) and
//! the cache is a value ([`SnapCache`]) the host keeps for one drag.

use std::collections::HashMap;

use crate::actions::groups::get_maximum_groups;
use crate::geometry::bounds::{get_common_bounds_of, get_element_absolute_coords, Bounds};
use crate::geometry::math::point::point_rotate_rads;
use crate::geometry::type_checks::{is_bound_to_container, ElementsMap};
use crate::geometry::viewport::is_element_in_viewport;
use crate::model::Element;
use crate::rough::jsmath;

/// A scene point, `GlobalPoint`.
pub type Point = [f64; 2];

/// `SNAP_DISTANCE` (`snapping.ts`), in screen pixels.
pub const SNAP_DISTANCE: f64 = 8.0;

/// `VISIBLE_GAPS_LIMIT_PER_AXIS` (`snapping.ts`).
const VISIBLE_GAPS_LIMIT_PER_AXIS: usize = 99999;

/// `getSnapDistance(zoomValue)` (`snapping.ts`): the snap distance in scene
/// units at this zoom.
pub fn get_snap_distance(zoom_value: f64) -> f64 {
    SNAP_DISTANCE / zoom_value
}

/// `InclusiveRange` (`@excalidraw/math`).
pub type InclusiveRange = [f64; 2];

/// `rangesOverlap` (`packages/math/src/range.ts`).
fn ranges_overlap([a0, a1]: InclusiveRange, [b0, b1]: InclusiveRange) -> bool {
    if a0 <= b0 {
        return a1 >= b0;
    }
    if a0 >= b0 {
        return b1 >= a0;
    }
    false
}

/// `rangeIntersection` (`packages/math/src/range.ts`).
fn range_intersection(
    [a0, a1]: InclusiveRange,
    [b0, b1]: InclusiveRange,
) -> Option<InclusiveRange> {
    let range_start = jsmath::max(a0, b0);
    let range_end = jsmath::min(a1, b1);
    if range_start <= range_end {
        Some([range_start, range_end])
    } else {
        None
    }
}

/// `PointSnap` (`snapping.ts`).
#[derive(Clone, Debug, PartialEq)]
pub struct PointSnap {
    pub points: [Point; 2],
    pub offset: f64,
}

/// `Gap` (`snapping.ts`): the empty space between two reference bounds
/// that overlap on the other axis.
#[derive(Clone, Debug, PartialEq)]
pub struct Gap {
    pub start_bounds: Bounds,
    pub end_bounds: Bounds,
    pub start_side: [Point; 2],
    pub end_side: [Point; 2],
    pub overlap: InclusiveRange,
    pub length: f64,
}

/// `GapSnap["direction"]` (`snapping.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GapSnapDirection {
    CenterHorizontal,
    CenterVertical,
    SideLeft,
    SideRight,
    SideTop,
    SideBottom,
}

/// `GapSnap` (`snapping.ts`).
#[derive(Clone, Debug, PartialEq)]
pub struct GapSnap {
    pub direction: GapSnapDirection,
    pub gap: Gap,
    pub offset: f64,
}

/// `Snap` (`snapping.ts`).
#[derive(Clone, Debug, PartialEq)]
pub enum Snap {
    Point(PointSnap),
    Gap(GapSnap),
}

impl Snap {
    fn offset(&self) -> f64 {
        match self {
            Snap::Point(s) => s.offset,
            Snap::Gap(s) => s.offset,
        }
    }
}

/// Direction of a gap or pointer snap line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapLineDirection {
    Horizontal,
    Vertical,
}

/// `SnapLine` (`snapping.ts`): what the renderer draws
/// (`renderSnaps` in `renderer/renderSnaps.ts`).
#[derive(Clone, Debug, PartialEq)]
pub enum SnapLine {
    /// `PointSnapLine`: points on one vertical or horizontal line, each
    /// drawn as a cross, joined by a line.
    Points { points: Vec<Point> },
    /// `GapSnapLine`: one gap's length, drawn with end ticks.
    Gap {
        direction: SnapLineDirection,
        points: [Point; 2],
    },
    /// `PointerSnapLine` (not produced by drag snapping).
    Pointer {
        direction: SnapLineDirection,
        points: [Point; 2],
    },
}

/// `SnapCache` (`snapping.ts`), as a value: upstream keeps it static and
/// fills it lazily at the start of a drag
/// (`App.maybeCacheReferenceSnapPoints` / `maybeCacheVisibleGaps`), and
/// clears it on pointer up (`SnapCache.setReferenceSnapPoints(null)`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SnapCache {
    pub reference_snap_points: Option<Vec<Point>>,
    pub visible_gaps: Option<VisibleGaps>,
}

/// The result of [`get_visible_gaps`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisibleGaps {
    pub horizontal_gaps: Vec<Gap>,
    pub vertical_gaps: Vec<Gap>,
}

/// The app state and keyboard modifiers [`is_snapping_enabled`] reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnappingState {
    /// `appState.objectsSnapModeEnabled`.
    pub objects_snap_mode_enabled: bool,
    /// `props.gridModeEnabled ?? appState.gridModeEnabled`
    /// (`isGridModeEnabled`).
    pub grid_mode_enabled: bool,
    /// `appState.activeTool.type === "lasso"`.
    pub active_tool_is_lasso: bool,
    /// `appState.selectedElementsAreBeingDragged`.
    pub selected_elements_are_being_dragged: bool,
}

/// `isSnappingEnabled({ event, app, selectedElements })` (`snapping.ts`).
/// `ctrl_or_cmd` is `Some(event[KEYS.CTRL_OR_CMD])` when there is a
/// pointer/keyboard event and `None` when upstream passes none.
pub fn is_snapping_enabled(
    state: &SnappingState,
    ctrl_or_cmd: Option<bool>,
    selected_elements: &[&Element],
) -> bool {
    if let Some(ctrl_or_cmd) = ctrl_or_cmd {
        // Allow snapping for lasso tool when dragging selected elements
        // but not during lasso selection phase
        let is_lasso_dragging =
            state.active_tool_is_lasso && state.selected_elements_are_being_dragged;
        return (!state.active_tool_is_lasso || is_lasso_dragging)
            && ((state.objects_snap_mode_enabled && !ctrl_or_cmd)
                || (!state.objects_snap_mode_enabled && ctrl_or_cmd && !state.grid_mode_enabled));
    }
    // do not suggest snaps for an arrow to give way to binding
    if selected_elements.len() == 1 && selected_elements[0].type_name() == "arrow" {
        return false;
    }
    state.objects_snap_mode_enabled
}

/// `areRoughlyEqual(a, b, precision = 0.01)` (`snapping.ts`).
pub fn are_roughly_equal(a: f64, b: f64, precision: f64) -> bool {
    (a - b).abs() <= precision
}

/// `round(x)` (`snapping.ts`): to 6 decimal places.
fn round(x: f64) -> f64 {
    jsmath::round(x * 1_000_000.0) / 1_000_000.0
}

/// The options of [`get_elements_corners`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CornersOpts {
    pub omit_center: bool,
    pub bounding_box_corners: bool,
    pub drag_offset: Option<Point>,
}

/// `getCommonBounds(elements)` + offset, i.e. `getDraggedElementsBounds`
/// (`packages/element/src/bounds.ts`) over element references.
// DEVIATION: upstream measures with `arrayToMap(elements)`; we look bound
// text containers up in the scene's map, which holds the same elements.
fn dragged_elements_bounds(
    elements: &[&Element],
    elements_map: ElementsMap<'_>,
    drag_offset: Point,
) -> Bounds {
    let [min_x, min_y, max_x, max_y] = get_common_bounds_of(elements.iter().copied(), elements_map);
    [
        min_x + drag_offset[0],
        min_y + drag_offset[1],
        max_x + drag_offset[0],
        max_y + drag_offset[1],
    ]
}

/// `getElementsCorners(elements, elementsMap, opts)` (`snapping.ts`): the
/// snap points of one element (rotated corners, or side midpoints of a
/// diamond or ellipse, and the center) or of the common bounds of several.
pub fn get_elements_corners(
    elements: &[&Element],
    elements_map: ElementsMap<'_>,
    opts: CornersOpts,
) -> Vec<Point> {
    let mut result: Vec<Point> = Vec::new();
    if elements.len() == 1 {
        let element = elements[0];
        let [mut x1, mut y1, mut x2, mut y2, mut cx, mut cy] =
            get_element_absolute_coords(element, elements_map, false);
        if let Some(drag_offset) = opts.drag_offset {
            x1 += drag_offset[0];
            x2 += drag_offset[0];
            cx += drag_offset[0];
            y1 += drag_offset[1];
            y2 += drag_offset[1];
            cy += drag_offset[1];
        }
        let half_width = (x2 - x1) / 2.0;
        let half_height = (y2 - y1) / 2.0;
        let c = [cx, cy];
        let angle = element.angle;
        let center: Point = [cx, cy];
        let kind = element.type_name();
        let mut points = if (kind == "diamond" || kind == "ellipse") && !opts.bounding_box_corners {
            let left_mid = point_rotate_rads([x1, y1 + half_height], c, angle);
            let top_mid = point_rotate_rads([x1 + half_width, y1], c, angle);
            let right_mid = point_rotate_rads([x2, y1 + half_height], c, angle);
            let bottom_mid = point_rotate_rads([x1 + half_width, y2], c, angle);
            vec![left_mid, top_mid, right_mid, bottom_mid]
        } else {
            let top_left = point_rotate_rads([x1, y1], c, angle);
            let top_right = point_rotate_rads([x2, y1], c, angle);
            let bottom_left = point_rotate_rads([x1, y2], c, angle);
            let bottom_right = point_rotate_rads([x2, y2], c, angle);
            vec![top_left, top_right, bottom_left, bottom_right]
        };
        if !opts.omit_center {
            points.push(center);
        }
        result = points;
    } else if elements.len() > 1 {
        let [min_x, min_y, max_x, max_y] = dragged_elements_bounds(
            elements,
            elements_map,
            opts.drag_offset.unwrap_or([0.0, 0.0]),
        );
        let width = max_x - min_x;
        let height = max_y - min_y;
        result = vec![
            [min_x, min_y],
            [max_x, min_y],
            [min_x, max_y],
            [max_x, max_y],
        ];
        if !opts.omit_center {
            result.push([min_x + width / 2.0, min_y + height / 2.0]);
        }
    }
    result
        .into_iter()
        .map(|p| [round(p[0]), round(p[1])])
        .collect()
}

/// `getReferenceElements` = `getVisibleAndNonSelectedElements`
/// (`snapping.ts`, `packages/element/src/selection.ts`): the elements not
/// selected that intersect `viewport` (scene `[x1, y1, x2, y2]`, see
/// [`is_element_in_viewport`]).
fn get_reference_elements<'a>(
    elements: &'a [Element],
    selected_elements: &[&Element],
    viewport: [f64; 4],
    elements_map: ElementsMap<'_>,
) -> Vec<&'a Element> {
    elements
        .iter()
        .filter(|e| !e.is_deleted)
        .filter(|e| {
            let is_visible = is_element_in_viewport(e, viewport, elements_map);
            !selected_elements.iter().any(|s| s.id == e.id) && is_visible
        })
        .collect()
}

/// The reference groups of [`get_visible_gaps`] and
/// [`get_reference_snap_points`]: maximum groups, without lone bound texts.
fn reference_groups<'a>(
    reference_elements: &[&'a Element],
    elements_map: ElementsMap<'a>,
) -> Vec<Vec<&'a Element>> {
    get_maximum_groups(reference_elements, elements_map)
        .into_iter()
        .filter(|group| !(group.len() == 1 && is_bound_to_container(group[0])))
        .collect()
}

/// `getVisibleGaps(elements, selectedElements, appState, elementsMap)`
/// (`snapping.ts`): gaps between visible, unselected element groups.
/// `elements` are the scene's (deleted ones are skipped).
pub fn get_visible_gaps<'a>(
    elements: &'a [Element],
    selected_elements: &[&Element],
    viewport: [f64; 4],
    elements_map: ElementsMap<'a>,
) -> VisibleGaps {
    let reference_elements =
        get_reference_elements(elements, selected_elements, viewport, elements_map);
    let mut reference_bounds: Vec<Bounds> = reference_groups(&reference_elements, elements_map)
        .iter()
        .map(|group| get_common_bounds_of(group.iter().copied(), elements_map).map(round))
        .collect();

    let cmp = |a: f64, b: f64| {
        (a - b)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    };

    reference_bounds.sort_by(|a, b| cmp(a[0], b[0]));
    let mut horizontal_gaps = Vec::new();
    let mut c = 0;
    'horizontal: for i in 0..reference_bounds.len() {
        let start_bounds = reference_bounds[i];
        for &end_bounds in &reference_bounds[i + 1..] {
            c += 1;
            if c > VISIBLE_GAPS_LIMIT_PER_AXIS {
                break 'horizontal;
            }
            let [_, start_min_y, start_max_x, start_max_y] = start_bounds;
            let [end_min_x, end_min_y, _, end_max_y] = end_bounds;
            let a = [start_min_y, start_max_y];
            let b = [end_min_y, end_max_y];
            if start_max_x < end_min_x && ranges_overlap(a, b) {
                horizontal_gaps.push(Gap {
                    start_bounds,
                    end_bounds,
                    start_side: [[start_max_x, start_min_y], [start_max_x, start_max_y]],
                    end_side: [[end_min_x, end_min_y], [end_min_x, end_max_y]],
                    length: end_min_x - start_max_x,
                    overlap: range_intersection(a, b).expect("ranges overlap"),
                });
            }
        }
    }

    // Upstream sorts the same (already horizontally sorted) array again.
    reference_bounds.sort_by(|a, b| cmp(a[1], b[1]));
    let mut vertical_gaps = Vec::new();
    c = 0;
    'vertical: for i in 0..reference_bounds.len() {
        let start_bounds = reference_bounds[i];
        for &end_bounds in &reference_bounds[i + 1..] {
            c += 1;
            if c > VISIBLE_GAPS_LIMIT_PER_AXIS {
                break 'vertical;
            }
            let [start_min_x, _, start_max_x, start_max_y] = start_bounds;
            let [end_min_x, end_min_y, end_max_x, _] = end_bounds;
            let a = [start_min_x, start_max_x];
            let b = [end_min_x, end_max_x];
            if start_max_y < end_min_y && ranges_overlap(a, b) {
                vertical_gaps.push(Gap {
                    start_bounds,
                    end_bounds,
                    start_side: [[start_min_x, start_max_y], [start_max_x, start_max_y]],
                    end_side: [[end_min_x, end_min_y], [end_max_x, end_min_y]],
                    length: end_min_y - start_max_y,
                    overlap: range_intersection(a, b).expect("ranges overlap"),
                });
            }
        }
    }

    VisibleGaps {
        horizontal_gaps,
        vertical_gaps,
    }
}

/// `getReferenceSnapPoints(elements, selectedElements, appState,
/// elementsMap)` (`snapping.ts`): the corners (and centers) of visible,
/// unselected element groups.
pub fn get_reference_snap_points<'a>(
    elements: &'a [Element],
    selected_elements: &[&Element],
    viewport: [f64; 4],
    elements_map: ElementsMap<'a>,
) -> Vec<Point> {
    let reference_elements =
        get_reference_elements(elements, selected_elements, viewport, elements_map);
    reference_groups(&reference_elements, elements_map)
        .iter()
        .flat_map(|group| get_elements_corners(group, elements_map, CornersOpts::default()))
        .collect()
}

/// Pushes `snap` if `|offset|` is within `min_offset`, clearing farther
/// ones — the shared step of `getPointSnaps` and `getGapSnaps`.
fn consider(nearest: &mut Vec<Snap>, min_offset: &mut f64, snap: Snap) -> bool {
    let abs = snap.offset().abs();
    if abs <= *min_offset {
        if abs < *min_offset {
            nearest.clear();
        }
        *min_offset = abs;
        nearest.push(snap);
        true
    } else {
        false
    }
}

/// `getGapSnaps` (`snapping.ts`), after its `isSnappingEnabled` check.
fn get_gap_snaps(
    selected_elements: &[&Element],
    drag_offset: Point,
    visible_gaps: Option<&VisibleGaps>,
    elements_map: ElementsMap<'_>,
    nearest_snaps_x: &mut Vec<Snap>,
    nearest_snaps_y: &mut Vec<Snap>,
    min_offset: &mut Point,
) {
    if selected_elements.is_empty() {
        return;
    }
    let Some(visible_gaps) = visible_gaps else {
        return;
    };
    let [min_x, min_y, max_x, max_y] =
        dragged_elements_bounds(selected_elements, elements_map, drag_offset).map(round);
    let center_x = (min_x + max_x) / 2.0;
    let center_y = (min_y + max_y) / 2.0;

    for gap in &visible_gaps.horizontal_gaps {
        if !ranges_overlap([min_y, max_y], gap.overlap) {
            continue;
        }
        // center gap
        let gap_mid_x = gap.start_side[0][0] + gap.length / 2.0;
        let center_offset = round(gap_mid_x - center_x);
        let gap_is_larger_than_selection = gap.length > max_x - min_x;
        let snap = |direction, offset| {
            Snap::Gap(GapSnap {
                direction,
                gap: gap.clone(),
                offset,
            })
        };
        if gap_is_larger_than_selection
            && center_offset.abs() <= min_offset[0]
            && consider(
                nearest_snaps_x,
                &mut min_offset[0],
                snap(GapSnapDirection::CenterHorizontal, center_offset),
            )
        {
            continue;
        }
        // side gap, from the right
        let [_, _, end_max_x, _] = gap.end_bounds;
        let distance_to_end_element_x = min_x - end_max_x;
        let side_offset_right = round(gap.length - distance_to_end_element_x);
        if consider(
            nearest_snaps_x,
            &mut min_offset[0],
            snap(GapSnapDirection::SideRight, side_offset_right),
        ) {
            continue;
        }
        // side gap, from the left
        let [start_min_x, _, _, _] = gap.start_bounds;
        let distance_to_start_element_x = start_min_x - max_x;
        let side_offset_left = round(distance_to_start_element_x - gap.length);
        consider(
            nearest_snaps_x,
            &mut min_offset[0],
            snap(GapSnapDirection::SideLeft, side_offset_left),
        );
    }

    for gap in &visible_gaps.vertical_gaps {
        if !ranges_overlap([min_x, max_x], gap.overlap) {
            continue;
        }
        // center gap
        let gap_mid_y = gap.start_side[0][1] + gap.length / 2.0;
        let center_offset = round(gap_mid_y - center_y);
        let gap_is_larger_than_selection = gap.length > max_y - min_y;
        let snap = |direction, offset| {
            Snap::Gap(GapSnap {
                direction,
                gap: gap.clone(),
                offset,
            })
        };
        if gap_is_larger_than_selection
            && center_offset.abs() <= min_offset[1]
            && consider(
                nearest_snaps_y,
                &mut min_offset[1],
                snap(GapSnapDirection::CenterVertical, center_offset),
            )
        {
            continue;
        }
        // side gap, from the top
        let [_, start_min_y, _, _] = gap.start_bounds;
        let distance_to_start_element_y = start_min_y - max_y;
        let side_offset_top = round(distance_to_start_element_y - gap.length);
        if consider(
            nearest_snaps_y,
            &mut min_offset[1],
            snap(GapSnapDirection::SideTop, side_offset_top),
        ) {
            continue;
        }
        // side gap, from the bottom (upstream rounds the distance, not the
        // offset, here)
        let [_, _, _, end_max_y] = gap.end_bounds;
        let distance_to_end_element_y = round(min_y - end_max_y);
        let side_offset_bottom = gap.length - distance_to_end_element_y;
        consider(
            nearest_snaps_y,
            &mut min_offset[1],
            snap(GapSnapDirection::SideBottom, side_offset_bottom),
        );
    }
}

/// `getPointSnaps` (`snapping.ts`), after its `isSnappingEnabled` check.
fn get_point_snaps(
    selected_elements: &[&Element],
    selection_snap_points: &[Point],
    reference_snap_points: Option<&[Point]>,
    nearest_snaps_x: &mut Vec<Snap>,
    nearest_snaps_y: &mut Vec<Snap>,
    min_offset: &mut Point,
) {
    if selected_elements.is_empty() && selection_snap_points.is_empty() {
        return;
    }
    let Some(reference_snap_points) = reference_snap_points else {
        return;
    };
    for &this_snap_point in selection_snap_points {
        for &other_snap_point in reference_snap_points {
            let offset_x = other_snap_point[0] - this_snap_point[0];
            let offset_y = other_snap_point[1] - this_snap_point[1];
            consider(
                nearest_snaps_x,
                &mut min_offset[0],
                Snap::Point(PointSnap {
                    points: [this_snap_point, other_snap_point],
                    offset: offset_x,
                }),
            );
            consider(
                nearest_snaps_y,
                &mut min_offset[1],
                Snap::Point(PointSnap {
                    points: [this_snap_point, other_snap_point],
                    offset: offset_y,
                }),
            );
        }
    }
}

/// What [`snap_dragged_elements`] returns.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SnapResult {
    /// Added to the drag offset by `dragSelectedElements`.
    pub snap_offset: Point,
    /// `appState.snapLines`, to draw.
    pub snap_lines: Vec<SnapLine>,
}

/// `snapDraggedElements(elements, dragOffset, app, event, elementsMap)`
/// (`snapping.ts`): how far to shift `selected_elements` (at their
/// pre-drag positions, moved by `drag_offset`) so they snap to the cached
/// reference points and gaps, and the lines showing the snaps.
///
/// Upstream selects from `elements` with `getSelectedElements(elements,
/// appState)`; the caller passes that selection. `snapping_enabled` is
/// [`is_snapping_enabled`] with the pointer event's modifiers, and `zoom`
/// is `appState.zoom.value`. `drag_offset` is rounded in place, as
/// upstream mutates its argument.
pub fn snap_dragged_elements(
    selected_elements: &[&Element],
    drag_offset: &mut Point,
    cache: &SnapCache,
    snapping_enabled: bool,
    zoom: f64,
    elements_map: ElementsMap<'_>,
) -> SnapResult {
    if !snapping_enabled || selected_elements.is_empty() {
        return SnapResult::default();
    }
    drag_offset[0] = round(drag_offset[0]);
    drag_offset[1] = round(drag_offset[1]);
    let mut nearest_snaps_x: Vec<Snap> = Vec::new();
    let mut nearest_snaps_y: Vec<Snap> = Vec::new();
    let snap_distance = get_snap_distance(zoom);
    let mut min_offset = [snap_distance, snap_distance];
    let reference = cache.reference_snap_points.as_deref();
    let gaps = cache.visible_gaps.as_ref();

    let selection_points = get_elements_corners(
        selected_elements,
        elements_map,
        CornersOpts {
            drag_offset: Some(*drag_offset),
            ..Default::default()
        },
    );

    // get the nearest horizontal and vertical point and gap snaps
    get_point_snaps(
        selected_elements,
        &selection_points,
        reference,
        &mut nearest_snaps_x,
        &mut nearest_snaps_y,
        &mut min_offset,
    );
    get_gap_snaps(
        selected_elements,
        *drag_offset,
        gaps,
        elements_map,
        &mut nearest_snaps_x,
        &mut nearest_snaps_y,
        &mut min_offset,
    );

    // using the nearest snaps to figure out how much the elements need to
    // be offset to be snapped to some reference elements
    let snap_offset = [
        nearest_snaps_x.first().map_or(0.0, Snap::offset),
        nearest_snaps_y.first().map_or(0.0, Snap::offset),
    ];

    // once the elements are snapped and moved to the snapped position we
    // want to use the element's snapped position to update nearest snaps
    // so that we can create point and gap snap lines correctly without any
    // shifting
    min_offset = [0.0, 0.0];
    nearest_snaps_x.clear();
    nearest_snaps_y.clear();
    let new_drag_offset = [
        round(drag_offset[0] + snap_offset[0]),
        round(drag_offset[1] + snap_offset[1]),
    ];
    get_point_snaps(
        selected_elements,
        &get_elements_corners(
            selected_elements,
            elements_map,
            CornersOpts {
                drag_offset: Some(new_drag_offset),
                ..Default::default()
            },
        ),
        reference,
        &mut nearest_snaps_x,
        &mut nearest_snaps_y,
        &mut min_offset,
    );
    get_gap_snaps(
        selected_elements,
        new_drag_offset,
        gaps,
        elements_map,
        &mut nearest_snaps_x,
        &mut nearest_snaps_y,
        &mut min_offset,
    );

    let mut snap_lines = create_point_snap_lines(&nearest_snaps_x, &nearest_snaps_y);
    let gap_snaps: Vec<&GapSnap> = nearest_snaps_x
        .iter()
        .chain(nearest_snaps_y.iter())
        .filter_map(|s| match s {
            Snap::Gap(g) => Some(g),
            Snap::Point(_) => None,
        })
        .collect();
    snap_lines.extend(create_gap_snap_lines(
        selected_elements,
        new_drag_offset,
        &gap_snaps,
        elements_map,
    ));
    SnapResult {
        snap_offset,
        snap_lines,
    }
}

/// A JS `Map` key for a number (`String(n)` identifies the same numbers
/// except that `-0` and `0` share `"0"`).
fn num_key(x: f64) -> u64 {
    (x + 0.0).to_bits()
}

/// `dedupePoints(points)` (`snapping.ts`).
fn dedupe_points(points: Vec<Point>) -> Vec<Point> {
    let mut seen = std::collections::HashSet::new();
    points
        .into_iter()
        .filter(|p| seen.insert((num_key(p[0]), num_key(p[1]))))
        .collect()
}

/// Whether `String(key)` is an array index, which JS objects enumerate
/// first, in ascending order.
fn is_array_index(key: f64) -> bool {
    key >= 0.0 && key.fract() == 0.0 && key < 4_294_967_295.0
}

/// Groups points by key the way a JS object literal enumerates them:
/// array-index keys ascending, then the rest in insertion order.
fn js_object_groups(entries: impl IntoIterator<Item = (f64, Point)>) -> Vec<(f64, Vec<Point>)> {
    let mut groups: Vec<(f64, Vec<Point>)> = Vec::new();
    let mut index: HashMap<u64, usize> = HashMap::new();
    for (key, point) in entries {
        let slot = *index.entry(num_key(key)).or_insert_with(|| {
            groups.push((key + 0.0, Vec::new()));
            groups.len() - 1
        });
        groups[slot].1.push(point);
    }
    let (mut indices, others): (Vec<_>, Vec<_>) =
        groups.into_iter().partition(|(k, _)| is_array_index(*k));
    indices.sort_by(|a, b| a.0.total_cmp(&b.0));
    indices.extend(others);
    indices
}

/// `createPointSnapLines(nearestSnapsX, nearestSnapsY)` (`snapping.ts`).
fn create_point_snap_lines(nearest_snaps_x: &[Snap], nearest_snaps_y: &[Snap]) -> Vec<SnapLine> {
    let rounded = |p: &Point| [round(p[0]), round(p[1])];
    let snaps_x = js_object_groups(nearest_snaps_x.iter().flat_map(|snap| match snap {
        // key = thisPoint.x
        Snap::Point(s) => {
            let key = round(s.points[0][0]);
            s.points
                .iter()
                .map(|p| (key, rounded(p)))
                .collect::<Vec<_>>()
        }
        Snap::Gap(_) => Vec::new(),
    }));
    let snaps_y = js_object_groups(nearest_snaps_y.iter().flat_map(|snap| match snap {
        // key = thisPoint.y
        Snap::Point(s) => {
            let key = round(s.points[0][1]);
            s.points
                .iter()
                .map(|p| (key, rounded(p)))
                .collect::<Vec<_>>()
        }
        Snap::Gap(_) => Vec::new(),
    }));
    let cmp = |a: f64, b: f64| {
        (a - b)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    };
    snaps_x
        .into_iter()
        .map(|(key, points)| {
            let mut points: Vec<Point> = points.into_iter().map(|p| [key, p[1]]).collect();
            points.sort_by(|a, b| cmp(a[1], b[1]));
            SnapLine::Points {
                points: dedupe_points(points),
            }
        })
        .chain(snaps_y.into_iter().map(|(key, points)| {
            let mut points: Vec<Point> = points.into_iter().map(|p| [p[0], key]).collect();
            points.sort_by(|a, b| cmp(a[0], b[0]));
            SnapLine::Points {
                points: dedupe_points(points),
            }
        }))
        .collect()
}

/// `createGapSnapLines(selectedElements, dragOffset, gapSnaps)`
/// (`snapping.ts`), including `dedupeGapSnapLines`.
fn create_gap_snap_lines(
    selected_elements: &[&Element],
    drag_offset: Point,
    gap_snaps: &[&GapSnap],
    elements_map: ElementsMap<'_>,
) -> Vec<SnapLine> {
    use SnapLineDirection::{Horizontal, Vertical};
    let [min_x, min_y, max_x, max_y] =
        dragged_elements_bounds(selected_elements, elements_map, drag_offset);
    let mut lines: Vec<(SnapLineDirection, [Point; 2])> = Vec::new();

    for gap_snap in gap_snaps {
        let gap = &gap_snap.gap;
        let [start_min_x, start_min_y, start_max_x, start_max_y] = gap.start_bounds;
        let [end_min_x, end_min_y, end_max_x, end_max_y] = gap.end_bounds;
        let vertical_intersection = range_intersection([min_y, max_y], gap.overlap);
        let horizontal_gap_intersection = range_intersection([min_x, max_x], gap.overlap);
        let mid = |r: InclusiveRange| (r[0] + r[1]) / 2.0;

        match gap_snap.direction {
            GapSnapDirection::CenterHorizontal => {
                if let Some(r) = vertical_intersection {
                    let y = mid(r);
                    lines.push((Horizontal, [[gap.start_side[0][0], y], [min_x, y]]));
                    lines.push((Horizontal, [[max_x, y], [gap.end_side[0][0], y]]));
                }
            }
            GapSnapDirection::CenterVertical => {
                if let Some(r) = horizontal_gap_intersection {
                    let x = mid(r);
                    lines.push((Vertical, [[x, gap.start_side[0][1]], [x, min_y]]));
                    lines.push((Vertical, [[x, max_y], [x, gap.end_side[0][1]]]));
                }
            }
            GapSnapDirection::SideRight => {
                if let Some(r) = vertical_intersection {
                    let y = mid(r);
                    lines.push((Horizontal, [[start_max_x, y], [end_min_x, y]]));
                    lines.push((Horizontal, [[end_max_x, y], [min_x, y]]));
                }
            }
            GapSnapDirection::SideLeft => {
                if let Some(r) = vertical_intersection {
                    let y = mid(r);
                    lines.push((Horizontal, [[max_x, y], [start_min_x, y]]));
                    lines.push((Horizontal, [[start_max_x, y], [end_min_x, y]]));
                }
            }
            GapSnapDirection::SideTop => {
                if let Some(r) = horizontal_gap_intersection {
                    let x = mid(r);
                    lines.push((Vertical, [[x, max_y], [x, start_min_y]]));
                    lines.push((Vertical, [[x, start_max_y], [x, end_min_y]]));
                }
            }
            GapSnapDirection::SideBottom => {
                if let Some(r) = horizontal_gap_intersection {
                    let x = mid(r);
                    lines.push((Vertical, [[x, start_max_y], [x, end_min_y]]));
                    lines.push((Vertical, [[x, end_max_y], [x, min_y]]));
                }
            }
        }
    }

    // dedupeGapSnapLines: keyed by the rounded coordinates only
    let mut seen = std::collections::HashSet::new();
    lines
        .into_iter()
        .map(|(direction, points)| (direction, points.map(|p| [round(p[0]), round(p[1])])))
        .filter(|(_, points)| {
            seen.insert(points.map(|p| [num_key(round(p[0])), num_key(round(p[1]))]))
        })
        .map(|(direction, points)| SnapLine::Gap { direction, points })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rect(id: &str, x: f64, y: f64, w: f64, h: f64) -> Element {
        Element::from_json(json!({
            "id": id, "type": "rectangle", "x": x, "y": y, "width": w, "height": h,
        }))
        .unwrap()
    }

    const VIEWPORT: [f64; 4] = [-10000.0, -10000.0, 10000.0, 10000.0];

    fn cache_for(elements: &[Element], selected: &[&Element]) -> SnapCache {
        let map = ElementsMap::new(elements);
        SnapCache {
            reference_snap_points: Some(get_reference_snap_points(
                elements, selected, VIEWPORT, map,
            )),
            visible_gaps: Some(get_visible_gaps(elements, selected, VIEWPORT, map)),
        }
    }

    #[test]
    fn snap_distance_scales_with_zoom() {
        assert_eq!(get_snap_distance(1.0), 8.0);
        assert_eq!(get_snap_distance(2.0), 4.0);
    }

    #[test]
    fn snapping_enabled_follows_toggle_and_ctrl() {
        let on = SnappingState {
            objects_snap_mode_enabled: true,
            ..Default::default()
        };
        let off = SnappingState::default();
        assert!(is_snapping_enabled(&on, Some(false), &[]));
        assert!(!is_snapping_enabled(&on, Some(true), &[]));
        assert!(is_snapping_enabled(&off, Some(true), &[]));
        let grid = SnappingState {
            grid_mode_enabled: true,
            ..off
        };
        assert!(!is_snapping_enabled(&grid, Some(true), &[]));
        let lasso = SnappingState {
            active_tool_is_lasso: true,
            ..on
        };
        assert!(!is_snapping_enabled(&lasso, Some(false), &[]));
        let arrow = Element::from_json(json!({"id": "a", "type": "arrow"})).unwrap();
        assert!(!is_snapping_enabled(&on, None, &[&arrow]));
        assert!(is_snapping_enabled(&on, None, &[]));
    }

    #[test]
    fn corners_of_rectangle_and_diamond() {
        let elements = [rect("r", 0.0, 0.0, 100.0, 50.0)];
        let map = ElementsMap::new(&elements);
        let corners = get_elements_corners(&[&elements[0]], map, CornersOpts::default());
        assert_eq!(
            corners,
            vec![
                [0.0, 0.0],
                [100.0, 0.0],
                [0.0, 50.0],
                [100.0, 50.0],
                [50.0, 25.0]
            ]
        );
        let diamond = Element::from_json(json!({
            "id": "d", "type": "diamond", "x": 0, "y": 0, "width": 100, "height": 50,
        }))
        .unwrap();
        let elements = [diamond];
        let map = ElementsMap::new(&elements);
        let corners = get_elements_corners(
            &[&elements[0]],
            map,
            CornersOpts {
                omit_center: true,
                drag_offset: Some([10.0, 0.0]),
                ..Default::default()
            },
        );
        assert_eq!(
            corners,
            vec![[10.0, 25.0], [60.0, 0.0], [110.0, 25.0], [60.0, 50.0]]
        );
    }

    #[test]
    fn point_snap_aligns_left_edges() {
        let elements = [
            rect("ref", 0.0, 0.0, 100.0, 100.0),
            rect("sel", 3.0, 300.0, 50.0, 50.0),
        ];
        let map = ElementsMap::new(&elements);
        let selected = [&elements[1]];
        let cache = cache_for(&elements, &selected);
        let mut drag = [0.0, 0.0];
        let result = snap_dragged_elements(&selected, &mut drag, &cache, true, 1.0, map);
        assert_eq!(result.snap_offset, [-3.0, 0.0]);
        assert_eq!(
            result.snap_lines,
            vec![
                SnapLine::Points {
                    points: vec![[0.0, 0.0], [0.0, 100.0], [0.0, 300.0], [0.0, 350.0]]
                },
                // the selection's right edge meets the reference's center
                SnapLine::Points {
                    points: vec![[50.0, 50.0], [50.0, 300.0], [50.0, 350.0]]
                },
            ]
        );
        // disabled: no snapping at all
        let result = snap_dragged_elements(&selected, &mut drag, &cache, false, 1.0, map);
        assert_eq!(result, SnapResult::default());
        // beyond the snap distance at a higher zoom
        let result = snap_dragged_elements(&selected, &mut drag, &cache, true, 4.0, map);
        assert_eq!(result.snap_offset, [0.0, 0.0]);
    }

    #[test]
    fn gap_snap_centers_between_two_elements() {
        // a gap of 200 between x=100 and x=300; a 50-wide element centered
        // at 205 snaps by -5 to the gap's middle (200)
        let elements = [
            rect("a", 0.0, 0.0, 100.0, 100.0),
            rect("b", 300.0, 0.0, 100.0, 100.0),
            rect("sel", 180.0, 10.0, 50.0, 20.0),
        ];
        let map = ElementsMap::new(&elements);
        let selected = [&elements[2]];
        let cache = cache_for(&elements, &selected);
        let gaps = cache.visible_gaps.as_ref().unwrap();
        assert_eq!(gaps.horizontal_gaps.len(), 1);
        assert_eq!(gaps.horizontal_gaps[0].length, 200.0);
        assert!(gaps.vertical_gaps.is_empty());
        let mut drag = [0.0, 0.0];
        let result = snap_dragged_elements(&selected, &mut drag, &cache, true, 1.0, map);
        assert_eq!(result.snap_offset[0], -5.0);
        assert_eq!(
            result.snap_lines,
            vec![
                SnapLine::Gap {
                    direction: SnapLineDirection::Horizontal,
                    points: [[100.0, 20.0], [175.0, 20.0]]
                },
                SnapLine::Gap {
                    direction: SnapLineDirection::Horizontal,
                    points: [[225.0, 20.0], [300.0, 20.0]]
                },
            ]
        );
    }

    #[test]
    fn gap_snap_side_right_repeats_gap() {
        // a gap of 50 between a (0..100) and b (150..250); a selection at
        // x = 303 snaps left by 3 to repeat it after b
        let elements = [
            rect("a", 0.0, 0.0, 100.0, 100.0),
            rect("b", 150.0, 0.0, 100.0, 100.0),
            rect("sel", 303.0, 500.0, 40.0, 40.0),
        ];
        let map = ElementsMap::new(&elements);
        let selected = [&elements[2]];
        let cache = cache_for(&elements, &selected);
        let mut drag = [0.0, -480.0];
        let result = snap_dragged_elements(&selected, &mut drag, &cache, true, 1.0, map);
        assert_eq!(result.snap_offset[0], -3.0);
        assert!(result.snap_lines.contains(&SnapLine::Gap {
            direction: SnapLineDirection::Horizontal,
            points: [[250.0, 40.0], [300.0, 40.0]]
        }));
    }

    #[test]
    fn js_object_key_order() {
        let groups = js_object_groups([
            (5.5, [0.0, 0.0]),
            (10.0, [0.0, 0.0]),
            (-1.0, [0.0, 0.0]),
            (2.0, [0.0, 0.0]),
        ]);
        let keys: Vec<f64> = groups.iter().map(|g| g.0).collect();
        assert_eq!(keys, vec![2.0, 10.0, 5.5, -1.0]);
    }
}
