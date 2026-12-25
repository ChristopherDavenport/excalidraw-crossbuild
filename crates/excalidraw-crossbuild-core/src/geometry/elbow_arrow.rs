//! Elbow-arrow routing. Port of `packages/element/src/elbowArrow.ts`.
//!
//! An elbow arrow's points are recomputed whenever its end points, bindings
//! or fixed segments change ([`update_elbow_arrow_points`]); upstream does it
//! inside `mutateElement` (see [`crate::mutate::mutate_element_json_with_map`]
//! and [`crate::mutate::scene_mutate_element`]).
//!
//! The route is found in order:
//! 1. a simple route with one or two corners between two bound elements
//!    ([`get_simple_route`]), if it fits;
//! 2. otherwise an A* search ([`astar`]) on a non-uniform grid built from the
//!    padded bounding boxes of the elements the arrow connects.
//!
//! Fixed segments (segments the user dragged) are kept: dragging an end
//! then only moves the segments next to it ([`handle_endpoint_drag`]).
//!
//! While an end is dragged ([`ElbowArrowOptions`]), the routing hit-tests
//! the scene for the element under it and snaps it to that element's
//! outline; otherwise ends are placed where their bindings say.
//!
//! DEVIATION: upstream's dev-mode invariants are not checked; where upstream
//! would throw on malformed input, the routing returns no update instead.

use super::binding::{
    bind_point_to_snap_to_element_outline, get_binding_gap,
    get_global_fixed_point_for_bindable_element, StartOrEnd, BASE_BINDING_GAP,
};
use super::bounds::{
    aabb_for_element, do_bounds_intersect, get_arrowhead_size, point_inside_bounds, Bounds,
};
use super::collision::get_hovered_element_for_binding;
use super::distance::distance_to_element;
use super::heading::{
    compare_heading, flip_heading, heading_for_point, heading_for_point_is_horizontal,
    heading_is_horizontal, vector_to_heading, Heading, HEADING_DOWN, HEADING_LEFT, HEADING_RIGHT,
    HEADING_UP,
};
use super::math::{
    clamp, js_max_n, js_min_n, point_distance, point_scale_from_origin, points_equal_default,
    vector, vector_cross, vector_from_point, Point, Vector,
};
use super::shape::ELBOW_ARROW_CORNER_RADIUS;
use super::type_checks::{is_bindable_element, ElementsMap};
use crate::model::{Arrowhead, BindMode, Binding, Element, Field, FixedSegment};
use crate::mutate::size_from_points;
use crate::rough::jsmath;

/// `DEFAULT_ZOOM.value`, which the routing uses (`mutateElement` passes no
/// zoom).
const DEFAULT_ZOOM: f64 = 1.0;
/// `DEDUP_TRESHOLD` (`elbowArrow.ts`).
const DEDUP_TRESHOLD: f64 = 1.0;
/// `BASE_PADDING` (`elbowArrow.ts`): padding the route keeps around the
/// elements it connects.
pub const BASE_PADDING: f64 = 40.0;
/// `MAX_POS` (`elbowArrow.ts`).
const MAX_POS: f64 = 1e6;

/// The `options` of `updateElbowArrowPoints` (and `mutateElement`), set
/// while an end is dragged.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ElbowArrowOptions {
    /// An end is being dragged: the element under it is looked up and the
    /// end snaps to its outline.
    pub is_dragging: bool,
    /// `None` is `undefined` (enabled).
    pub is_binding_enabled: Option<bool>,
    /// `None` is `undefined` (enabled).
    pub is_midpoint_snapping_enabled: Option<bool>,
    /// Whether the start binds inside the element it's dragged into,
    /// overriding the start binding's mode (written only on drop).
    pub start_inside: Option<bool>,
    /// The same for the end.
    pub end_inside: Option<bool>,
}

/// The `updates` of `updateElbowArrowPoints`: `None` is an absent key,
/// `Some(None)` a `null` value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ElbowArrowPointsUpdates {
    /// either every point, or only the new start and end points
    pub points: Option<Vec<Point>>,
    pub fixed_segments: Option<Option<Vec<FixedSegment>>>,
    pub start_binding: Option<Option<Binding>>,
    pub end_binding: Option<Option<Binding>>,
    /// Whether `start_binding` is the arrow's own binding object (upstream
    /// compares them by reference): a binding passed on unchanged.
    pub start_binding_is_arrows: bool,
    /// Whether `end_binding` is the arrow's own binding object.
    pub end_binding_is_arrows: bool,
    /// Whether the update has keys besides `startBinding` and `endBinding`
    /// other than `points` and `fixedSegments` (upstream's
    /// `restOfTheUpdates`, which `mutateElement` passes along whole).
    pub has_other_keys: bool,
}

/// The `ElementUpdate` the routing returns. `None` is an absent key (or an
/// `undefined` value, which every caller treats the same).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ElbowArrowUpdate {
    pub points: Option<Vec<Point>>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub width: Option<f64>,
    pub height: Option<f64>,
    /// `Some(None)` is `null`
    pub fixed_segments: Option<Option<Vec<FixedSegment>>>,
    /// `Some(None)` is `null`
    pub start_is_special: Option<Option<bool>>,
    /// `Some(None)` is `null`
    pub end_is_special: Option<Option<bool>>,
}

impl ElbowArrowUpdate {
    /// Whether the update has no keys (upstream's `{}`).
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// `{...element, ...update}` / `Object.assign(element, update)`: sets the
    /// fields without bumping the version.
    pub fn assign_to(&self, element: &mut Element) {
        if let Some(x) = self.x {
            element.x = x;
        }
        if let Some(y) = self.y {
            element.y = y;
        }
        if let Some(w) = self.width {
            element.width = w;
        }
        if let Some(h) = self.height {
            element.height = h;
        }
        if let Some(points) = &self.points {
            if let Some(p) = element.points_mut() {
                *p = points.clone();
            }
        }
        if let crate::model::ElementData::Arrow(a) = &mut element.data {
            if let Some(segs) = &self.fixed_segments {
                a.fixed_segments = Field::from_option(segs.clone());
            }
            if let Some(v) = self.start_is_special {
                a.start_is_special = Field::from_option(v);
            }
            if let Some(v) = self.end_is_special {
                a.end_is_special = Field::from_option(v);
            }
        }
    }

    /// Writes the update's keys into a JSON update (`{...updates, ...this}`).
    pub fn write_json(&self, m: &mut crate::model::JsonMap) {
        use crate::json::number;
        use serde_json::Value;
        let point = |p: &Point| Value::Array(vec![number(p[0]), number(p[1])]);
        if let Some(points) = &self.points {
            m.insert(
                "points".into(),
                Value::Array(points.iter().map(point).collect()),
            );
        }
        for (k, v) in [
            ("x", self.x),
            ("y", self.y),
            ("width", self.width),
            ("height", self.height),
        ] {
            if let Some(v) = v {
                m.insert(k.into(), number(v));
            }
        }
        if let Some(segs) = &self.fixed_segments {
            m.insert(
                "fixedSegments".into(),
                match segs {
                    None => Value::Null,
                    Some(segs) => fixed_segments_json(segs),
                },
            );
        }
        for (k, v) in [
            ("startIsSpecial", self.start_is_special),
            ("endIsSpecial", self.end_is_special),
        ] {
            if let Some(v) = v {
                m.insert(k.into(), v.map_or(Value::Null, Value::Bool));
            }
        }
    }
}

/// JSON of a `fixedSegments` array.
pub fn fixed_segments_json(segs: &[FixedSegment]) -> serde_json::Value {
    use crate::json::number;
    use serde_json::Value;
    Value::Array(
        segs.iter()
            .map(|s| {
                let mut m = crate::model::JsonMap::new();
                m.insert(
                    "start".into(),
                    Value::Array(vec![number(s.start[0]), number(s.start[1])]),
                );
                m.insert(
                    "end".into(),
                    Value::Array(vec![number(s.end[0]), number(s.end[1])]),
                );
                m.insert("index".into(), Value::from(s.index));
                Value::Object(m)
            })
            .collect(),
    )
}

/// A grid node of the A* search (`Node` in `elbowArrow.ts`). `parent` is an
/// index into the grid.
#[derive(Clone, Debug)]
struct Node {
    f: f64,
    g: f64,
    h: f64,
    closed: bool,
    visited: bool,
    parent: Option<usize>,
    pos: Point,
    /// `[col, row]`
    addr: [isize; 2],
}

/// `Grid` (`elbowArrow.ts`): `row * col` nodes, row-major.
struct Grid {
    row: isize,
    col: isize,
    data: Vec<Node>,
}

/// `ElbowArrowState` (`elbowArrow.ts`): what routing reads of the arrow.
#[derive(Clone, Copy)]
struct ElbowArrowState<'a> {
    x: f64,
    y: f64,
    start_binding: Option<&'a Binding>,
    end_binding: Option<&'a Binding>,
    start_arrowhead: Option<&'a Arrowhead>,
    end_arrowhead: Option<&'a Arrowhead>,
}

impl<'a> ElbowArrowState<'a> {
    fn of(arrow: &'a Element) -> Self {
        let l = arrow.linear();
        Self {
            x: arrow.x,
            y: arrow.y,
            start_binding: l.and_then(|l| l.start_binding.as_ref()),
            end_binding: l.and_then(|l| l.end_binding.as_ref()),
            start_arrowhead: l.and_then(|l| l.start_arrowhead.as_ref()),
            end_arrowhead: l.and_then(|l| l.end_arrowhead.as_ref()),
        }
    }
}

/// `ElbowArrowData` (`elbowArrow.ts`), as `getElbowArrowData` returns it.
struct ElbowArrowData<'a> {
    dynamic_aabbs: [Bounds; 2],
    start_dongle_position: Option<Point>,
    start_global_point: Point,
    start_heading: Heading,
    end_dongle_position: Option<Point>,
    end_global_point: Point,
    end_heading: Heading,
    common_bounds: Bounds,
    hovered_start_element: Option<&'a Element>,
    hovered_end_element: Option<&'a Element>,
}

/// The parts of an elbow arrow element the update handlers read.
struct Arrow<'a> {
    x: f64,
    y: f64,
    points: &'a [Point],
    fixed_segments: Option<&'a [FixedSegment]>,
    start_is_special: Option<Option<bool>>,
    end_is_special: Option<Option<bool>>,
    state: ElbowArrowState<'a>,
}

impl<'a> Arrow<'a> {
    fn of(arrow: &'a Element) -> Self {
        let a = arrow.arrow();
        let field = |f: Option<&Field<bool>>| match f {
            None | Some(Field::Absent) => None,
            Some(Field::Null) => Some(None),
            Some(Field::Set(v)) => Some(Some(*v)),
        };
        Self {
            x: arrow.x,
            y: arrow.y,
            points: arrow.points().unwrap_or(&[]),
            fixed_segments: a.and_then(|a| a.fixed_segments.as_option().map(Vec::as_slice)),
            start_is_special: field(a.map(|a| &a.start_is_special)),
            end_is_special: field(a.map(|a| &a.end_is_special)),
            state: ElbowArrowState::of(arrow),
        }
    }
}

/// JS `array.at(i)`.
fn at<T: Copy>(v: &[T], i: isize) -> Option<T> {
    let i = if i < 0 { v.len() as isize + i } else { i };
    usize::try_from(i).ok().and_then(|i| v.get(i).copied())
}

/// `arr.findIndex((segment) => segment.index === index)`.
fn find_segment(segments: &[FixedSegment], index: i64) -> Option<usize> {
    segments.iter().position(|s| s.index == index)
}

/// `handleSegmentRenormalization(arrow, elementsMap)` (`elbowArrow.ts`):
/// merges collinear segments and drops too short ones, keeping the fixed
/// segments' indices in step; with no fixed segments left, the arrow is
/// routed again.
fn handle_segment_renormalization(
    arrow: &Arrow<'_>,
    elements_map: ElementsMap<'_>,
) -> Option<ElbowArrowUpdate> {
    let Some(arrow_fixed_segments) = arrow.fixed_segments else {
        return Some(ElbowArrowUpdate {
            x: Some(arrow.x),
            y: Some(arrow.y),
            points: Some(arrow.points.to_vec()),
            // `arrow.fixedSegments` (null or undefined)
            fixed_segments: None,
            start_is_special: arrow.start_is_special,
            end_is_special: arrow.end_is_special,
            ..Default::default()
        });
    };
    let mut next_fixed_segments: Vec<FixedSegment> = arrow_fixed_segments.to_vec();

    let points: Vec<Point> = arrow
        .points
        .iter()
        .map(|p| [arrow.x + p[0], arrow.y + p[1]])
        .collect();
    let mut next_points_: Vec<Point> = Vec::new();
    for (i, &p) in points.iter().enumerate() {
        if i < 2 {
            next_points_.push(p);
            continue;
        }
        let current_segment_is_horizontal = heading_for_point(p, points[i - 1]);
        let prev_segment_is_horizontal = heading_for_point(points[i - 1], points[i - 2]);

        // Check if previous two points are on the same line
        if compare_heading(current_segment_is_horizontal, prev_segment_is_horizontal) {
            let i_ = i as i64;
            let prev_segment_idx = find_segment(&next_fixed_segments, i_ - 1);
            let segment_idx = find_segment(&next_fixed_segments, i_);

            // If the current segment is a fixed segment, update its start point
            if let Some(si) = segment_idx {
                next_fixed_segments[si].start =
                    [points[i - 2][0] - arrow.x, points[i - 2][1] - arrow.y];
            }

            // Remove the fixed segment status from the previous segment if it is
            // a fixed segment, because we are going to unify that segment with
            // the current one
            if let Some(pi) = prev_segment_idx {
                next_fixed_segments.remove(pi);
            }

            // Remove the duplicate point
            next_points_.pop();

            // Update fixed point indices
            for segment in &mut next_fixed_segments {
                if segment.index > i_ - 1 {
                    segment.index -= 1;
                }
            }
        }

        next_points_.push(p);
    }

    let mut next_points: Vec<Point> = Vec::new();
    let points = next_points_;
    for (i, &p) in points.iter().enumerate() {
        if i < 3 {
            next_points.push(p);
            continue;
        }

        // Remove segments that are too short
        if point_distance(points[i - 2], points[i - 1]) < DEDUP_TRESHOLD {
            let i_ = i as i64;
            let prev_prev_segment_idx = find_segment(&next_fixed_segments, i_ - 2);
            let prev_segment_idx = find_segment(&next_fixed_segments, i_ - 1);

            // Remove the previous fixed segment if it exists (i.e. the segment
            // which will be removed due to being parallel or too short)
            if let Some(pi) = prev_segment_idx {
                next_fixed_segments.remove(pi);
            }

            // Remove the fixed segment status from the segment 2 steps back
            // if it is a fixed segment, because we are going to unify that
            // segment with the current one
            // (upstream splices the index found before the removal above)
            if let Some(ppi) = prev_prev_segment_idx {
                if ppi < next_fixed_segments.len() {
                    next_fixed_segments.remove(ppi);
                }
            }

            let len = next_points.len();
            next_points.truncate(len.saturating_sub(2));

            // Since we have to remove two segments, update any fixed segment
            for segment in &mut next_fixed_segments {
                if segment.index > i_ - 2 {
                    segment.index -= 2;
                }
            }

            // Remove aligned segment points
            let is_horizontal = heading_for_point_is_horizontal(p, points[i - 1]);

            next_points.push([
                if !is_horizontal {
                    points[i - 2][0]
                } else {
                    p[0]
                },
                if is_horizontal {
                    points[i - 2][1]
                } else {
                    p[1]
                },
            ]);
            continue;
        }

        next_points.push(p);
    }

    let n = next_points.len() as i64;
    let filtered_next_fixed_segments: Vec<FixedSegment> = next_fixed_segments
        .into_iter()
        .filter(|segment| segment.index != 1 && segment.index != n - 1)
        .collect();
    if filtered_next_fixed_segments.is_empty() {
        let local: Vec<Point> = next_points
            .iter()
            .map(|p| [p[0] - arrow.x, p[1] - arrow.y])
            .collect();
        let data = get_elbow_arrow_data(&arrow.state, elements_map, &local, None);
        return normalize_arrow_element_update(
            &get_elbow_arrow_route(&arrow.state, &data, elements_map),
            Some(filtered_next_fixed_segments),
            Some(None),
            Some(None),
        );
    }

    normalize_arrow_element_update(
        &next_points,
        Some(filtered_next_fixed_segments),
        arrow.start_is_special,
        arrow.end_is_special,
    )
}

/// `handleSegmentRelease(arrow, fixedSegments, elementsMap)`
/// (`elbowArrow.ts`): a fixed segment was released, so the part of the
/// arrow between its neighbouring fixed segments is routed again.
fn handle_segment_release(
    arrow: &Arrow<'_>,
    fixed_segments: &[FixedSegment],
    elements_map: ElementsMap<'_>,
) -> Option<ElbowArrowUpdate> {
    let new_fixed_segment_indices: Vec<i64> = fixed_segments.iter().map(|s| s.index).collect();
    let arrow_fixed_segments = arrow.fixed_segments.unwrap_or(&[]);
    let deleted_segment_idx = arrow_fixed_segments
        .iter()
        .position(|s| !new_fixed_segment_indices.contains(&s.index));

    let Some(deleted_segment_idx) = deleted_segment_idx else {
        return Some(ElbowArrowUpdate {
            points: Some(arrow.points.to_vec()),
            ..Default::default()
        });
    };

    let deleted_idx = arrow_fixed_segments[deleted_segment_idx].index;

    // Find prev and next fixed segments
    let prev_segment = deleted_segment_idx
        .checked_sub(1)
        .and_then(|i| arrow_fixed_segments.get(i));
    let next_segment = arrow_fixed_segments.get(deleted_segment_idx + 1);

    let last = *arrow.points.last()?;
    // We need to render a sub-arrow path to restore deleted segments
    let x = arrow.x + prev_segment.map_or(0.0, |s| s.end[0]);
    let y = arrow.y + prev_segment.map_or(0.0, |s| s.end[1]);
    let sub_state = ElbowArrowState {
        x,
        y,
        start_binding: if prev_segment.is_some() {
            None
        } else {
            arrow.state.start_binding
        },
        end_binding: if next_segment.is_some() {
            None
        } else {
            arrow.state.end_binding
        },
        start_arrowhead: None,
        end_arrowhead: None,
    };
    let elbow_arrow_data = get_elbow_arrow_data(
        &sub_state,
        elements_map,
        &[
            [0.0, 0.0],
            [
                arrow.x + next_segment.map_or(last[0], |s| s.start[0]) - x,
                arrow.y + next_segment.map_or(last[1], |s| s.start[1]) - y,
            ],
        ],
        None,
    );

    let restored_points = normalize_arrow_element_update(
        &get_elbow_arrow_route(&arrow.state, &elbow_arrow_data, elements_map),
        Some(fixed_segments.to_vec()),
        Some(None),
        Some(None),
    )?
    .points?;

    if restored_points.len() < 2 {
        // upstream throws
        return None;
    }

    let mut next_points: Vec<Point> = Vec::new();

    // First part of the arrow are the old points
    if let Some(prev) = prev_segment {
        for i in 0..usize::try_from(prev.index).unwrap_or(0) {
            let p = arrow.points.get(i)?;
            next_points.push([arrow.x + p[0], arrow.y + p[1]]);
        }
    }

    for p in &restored_points {
        next_points.push([
            arrow.x + prev_segment.map_or(0.0, |s| s.end[0]) + p[0],
            arrow.y + prev_segment.map_or(0.0, |s| s.end[1]) + p[1],
        ]);
    }

    // Last part of the arrow are the old points too
    if let Some(next) = next_segment {
        for i in usize::try_from(next.index).unwrap_or(0)..arrow.points.len() {
            let p = arrow.points[i];
            next_points.push([arrow.x + p[0], arrow.y + p[1]]);
        }
    }

    // Update nextFixedSegments
    let original_segment_count_diff = next_segment.map_or(arrow.points.len() as i64, |s| s.index)
        - prev_segment.map_or(0, |s| s.index)
        - 1;

    let mut next_fixed_segments: Vec<FixedSegment> = fixed_segments
        .iter()
        .map(|segment| {
            if segment.index > deleted_idx {
                FixedSegment {
                    index: segment.index - original_segment_count_diff
                        + (restored_points.len() as i64 - 1),
                    ..segment.clone()
                }
            } else {
                segment.clone()
            }
        })
        .collect();

    let mut simplified_points: Vec<Point> = Vec::new();
    for (i, &p) in next_points.iter().enumerate() {
        let prev = i.checked_sub(1).and_then(|i| next_points.get(i));
        let next = next_points.get(i + 1);

        if let (Some(&prev), Some(&next)) = (prev, next) {
            let prev_heading = heading_for_point(p, prev);
            let next_heading = heading_for_point(next, p);

            if compare_heading(prev_heading, next_heading) {
                // Update subsequent fixed segment indices
                for segment in &mut next_fixed_segments {
                    if segment.index > i as i64 {
                        segment.index -= 1;
                    }
                }
                continue;
            } else if compare_heading(prev_heading, flip_heading(next_heading)) {
                // Update subsequent fixed segment indices
                for segment in &mut next_fixed_segments {
                    if segment.index > i as i64 {
                        segment.index += 1;
                    }
                }
                simplified_points.push(p);
                simplified_points.push(p);
                continue;
            }
        }

        simplified_points.push(p);
    }

    normalize_arrow_element_update(
        &simplified_points,
        Some(next_fixed_segments),
        Some(Some(false)),
        Some(Some(false)),
    )
}

/// `handleSegmentMove(arrow, fixedSegments, startHeading, endHeading,
/// hoveredStartElement, hoveredEndElement)` (`elbowArrow.ts`): a fixed
/// segment was dragged; its neighbours are stretched to stay attached.
fn handle_segment_move(
    arrow: &Arrow<'_>,
    fixed_segments: &[FixedSegment],
    start_heading: Heading,
    end_heading: Heading,
    hovered_start_element: Option<&Element>,
    hovered_end_element: Option<&Element>,
) -> Option<ElbowArrowUpdate> {
    let mut fixed_segments = fixed_segments.to_vec();
    let arrow_fixed_segments = arrow.fixed_segments;
    let actively_modified_segment_idx =
        fixed_segments.iter().enumerate().find_map(|(i, segment)| {
            let Some(old) = arrow_fixed_segments.and_then(|a| a.get(i)) else {
                return Some(i);
            };
            if old.index != segment.index {
                return Some(i);
            }
            let x_moved = segment.start[0] != old.start[0] && segment.end[0] != old.end[0];
            let y_moved = segment.start[1] != old.start[1] && segment.end[1] != old.end[1];
            (x_moved != y_moved).then_some(i)
        });

    let Some(active) = actively_modified_segment_idx else {
        return Some(ElbowArrowUpdate {
            points: Some(arrow.points.to_vec()),
            ..Default::default()
        });
    };

    let n = arrow.points.len() as i64;
    let first_segment_idx = arrow_fixed_segments.and_then(|a| find_segment(a, 1));
    let last_segment_idx = arrow_fixed_segments.and_then(|a| find_segment(a, n - 1));

    // Handle special case for first segment move
    let segment_length = point_distance(fixed_segments[active].start, fixed_segments[active].end);
    let segment_is_too_short = segment_length < BASE_PADDING + 5.0;
    let padding_for = |heading: Heading| {
        let horizontal = heading_is_horizontal(heading);
        let positive = if horizontal {
            compare_heading(heading, HEADING_RIGHT)
        } else {
            compare_heading(heading, HEADING_DOWN)
        };
        let padding = if positive {
            if segment_is_too_short {
                segment_length / 2.0
            } else {
                BASE_PADDING
            }
        } else if segment_is_too_short {
            -segment_length / 2.0
        } else {
            -BASE_PADDING
        };
        (horizontal, padding)
    };
    if first_segment_idx.is_none()
        && fixed_segments[active].index == 1
        && hovered_start_element.is_some()
    {
        let (start_is_horizontal, padding) = padding_for(start_heading);
        let s = fixed_segments[active].start;
        fixed_segments[active].start = [
            s[0] + if start_is_horizontal { padding } else { 0.0 },
            s[1] + if !start_is_horizontal { padding } else { 0.0 },
        ];
    }

    // Handle special case for last segment move
    if last_segment_idx.is_none()
        && fixed_segments[active].index == n - 1
        && hovered_end_element.is_some()
    {
        let (end_is_horizontal, padding) = padding_for(end_heading);
        let e = fixed_segments[active].end;
        fixed_segments[active].end = [
            e[0] + if end_is_horizontal { padding } else { 0.0 },
            e[1] + if !end_is_horizontal { padding } else { 0.0 },
        ];
    }

    // Translate all fixed segments to global coordinates
    let mut next_fixed_segments: Vec<FixedSegment> = fixed_segments
        .iter()
        .map(|segment| FixedSegment {
            start: [arrow.x + segment.start[0], arrow.y + segment.start[1]],
            end: [arrow.x + segment.end[0], arrow.y + segment.end[1]],
            index: segment.index,
        })
        .collect();

    // For start, clone old arrow points
    let mut new_points: Vec<Point> = arrow
        .points
        .iter()
        .map(|p| [arrow.x + p[0], arrow.y + p[1]])
        .collect();

    let start_idx = next_fixed_segments[active].index - 1;
    let end_idx = next_fixed_segments[active].index;
    let start = next_fixed_segments[active].start;
    let end = next_fixed_segments[active].end;
    let get = |pts: &[Point], i: i64| usize::try_from(i).ok().and_then(|i| pts.get(i).copied());
    let prev_segment_is_horizontal =
        match (get(&new_points, start_idx - 1), get(&new_points, start_idx)) {
            (Some(a), Some(b)) if !points_equal_default(b, a) => {
                Some(heading_for_point_is_horizontal(a, b))
            }
            _ => None,
        };
    let next_segment_is_horizontal =
        match (get(&new_points, end_idx + 1), get(&new_points, end_idx)) {
            (Some(a), Some(b)) if !points_equal_default(b, a) => {
                Some(heading_for_point_is_horizontal(a, b))
            }
            _ => None,
        };

    let set = |pts: &mut Vec<Point>, i: i64, p: Point| -> Option<()> {
        let i = usize::try_from(i).ok()?;
        if i >= pts.len() {
            // a JS array grows (with holes) when written past its end
            pts.resize(i + 1, [f64::NAN, f64::NAN]);
        }
        pts[i] = p;
        Some(())
    };

    // Override the segment points with the actively moved fixed segment
    if let Some(h) = prev_segment_is_horizontal {
        let dir = if h { 1 } else { 0 };
        let i = usize::try_from(start_idx - 1).ok()?;
        new_points[i][dir] = start[dir];
    }
    set(&mut new_points, start_idx, start)?;
    set(&mut new_points, end_idx, end)?;
    if let Some(h) = next_segment_is_horizontal {
        let dir = if h { 1 } else { 0 };
        let i = usize::try_from(end_idx + 1).ok()?;
        new_points[i][dir] = end[dir];
    }

    // Override neighboring fixedSegment start/end points, if any
    if let Some(pi) = find_segment(&next_fixed_segments, start_idx) {
        // Align the next segment points with the moved segment
        let dir = if heading_for_point_is_horizontal(
            next_fixed_segments[pi].end,
            next_fixed_segments[pi].start,
        ) {
            1
        } else {
            0
        };
        next_fixed_segments[pi].start[dir] = start[dir];
        next_fixed_segments[pi].end = start;
    }

    if let Some(ni) = find_segment(&next_fixed_segments, end_idx + 1) {
        // Align the next segment points with the moved segment
        let dir = if heading_for_point_is_horizontal(
            next_fixed_segments[ni].end,
            next_fixed_segments[ni].start,
        ) {
            1
        } else {
            0
        };
        next_fixed_segments[ni].end[dir] = end[dir];
        next_fixed_segments[ni].start = end;
    }

    let first = *arrow.points.first()?;
    let last = *arrow.points.last()?;

    // First segment move needs an additional segment
    if first_segment_idx.is_none() && start_idx == 0 {
        let start_is_horizontal = if hovered_start_element.is_some() {
            heading_is_horizontal(start_heading)
        } else {
            heading_for_point_is_horizontal(*new_points.get(1)?, new_points[0])
        };
        new_points.insert(
            0,
            [
                if start_is_horizontal {
                    start[0]
                } else {
                    arrow.x + first[0]
                },
                if !start_is_horizontal {
                    start[1]
                } else {
                    arrow.y + first[1]
                },
            ],
        );

        if hovered_start_element.is_some() {
            new_points.insert(0, [arrow.x + first[0], arrow.y + first[1]]);
        }

        for segment in &mut next_fixed_segments {
            segment.index += if hovered_start_element.is_some() {
                2
            } else {
                1
            };
        }
    }

    // Last segment move needs an additional segment
    if last_segment_idx.is_none() && end_idx == n - 1 {
        let end_is_horizontal = heading_is_horizontal(end_heading);
        new_points.push([
            if end_is_horizontal {
                end[0]
            } else {
                arrow.x + last[0]
            },
            if !end_is_horizontal {
                end[1]
            } else {
                arrow.y + last[1]
            },
        ]);
        if hovered_end_element.is_some() {
            new_points.push([arrow.x + last[0], arrow.y + last[1]]);
        }
    }

    normalize_arrow_element_update(
        &new_points,
        Some(
            next_fixed_segments
                .into_iter()
                .map(|segment| FixedSegment {
                    start: [segment.start[0] - arrow.x, segment.start[1] - arrow.y],
                    end: [segment.end[0] - arrow.x, segment.end[1] - arrow.y],
                    index: segment.index,
                })
                .collect(),
        ),
        // If you move a segment, there is no special point anymore
        Some(Some(false)),
        Some(Some(false)),
    )
}

/// `handleEndpointDrag(arrow, updatedPoints, fixedSegments, startHeading,
/// endHeading, startGlobalPoint, endGlobalPoint, hoveredStartElement,
/// hoveredEndElement)` (`elbowArrow.ts`): an end moved while segments are
/// fixed; only the segments next to the ends change.
#[allow(clippy::too_many_arguments)]
fn handle_endpoint_drag(
    arrow: &Arrow<'_>,
    updated_points: &[Point],
    fixed_segments: &[FixedSegment],
    start_heading: Heading,
    end_heading: Heading,
    start_global_point: Point,
    end_global_point: Point,
    hovered_start_element: Option<&Element>,
    hovered_end_element: Option<&Element>,
) -> Option<ElbowArrowUpdate> {
    // `arrow.startIsSpecial ?? null`
    let mut start_is_special: Option<bool> = arrow.start_is_special.flatten();
    let mut end_is_special: Option<bool> = arrow.end_is_special.flatten();
    let truthy = |v: Option<bool>| v.unwrap_or(false);
    let n = updated_points.len();
    let first_updated = *updated_points.first()?;
    let global_updated_points: Vec<Point> = updated_points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if i == 0 || i == n - 1 {
                Some([arrow.x + p[0], arrow.y + p[1]])
            } else {
                // DEVIATION: upstream reads `arrow.points[i]` even past its end
                // (and throws)
                arrow
                    .points
                    .get(i)
                    .map(|q| [arrow.x + q[0], arrow.y + q[1]])
            }
        })
        .collect::<Option<_>>()?;
    let mut next_fixed_segments: Vec<FixedSegment> = fixed_segments
        .iter()
        .map(|segment| FixedSegment {
            start: [
                arrow.x + (segment.start[0] - first_updated[0]),
                arrow.y + (segment.start[1] - first_updated[1]),
            ],
            end: [
                arrow.x + (segment.end[0] - first_updated[0]),
                arrow.y + (segment.end[1] - first_updated[1]),
            ],
            index: segment.index,
        })
        .collect();
    let mut new_points: Vec<Point> = Vec::new();

    // Add the inside points
    let offset = 2 + usize::from(truthy(start_is_special));
    let end_offset = 2 + usize::from(truthy(end_is_special));
    while ((new_points.len() + offset) as isize)
        < (global_updated_points.len() as isize - end_offset as isize)
    {
        new_points.push(global_updated_points[new_points.len() + offset]);
    }

    // Calculate the moving second point connection and add the start point
    {
        let special = truthy(start_is_special);
        let second_point = at(&global_updated_points, if special { 2 } else { 1 })?;
        let third_point = at(&global_updated_points, if special { 3 } else { 2 })?;

        let start_is_horizontal = heading_is_horizontal(start_heading);
        let second_is_horizontal = heading_is_horizontal(vector_to_heading(vector_from_point(
            second_point,
            third_point,
        )));

        if hovered_start_element.is_some() && start_is_horizontal == second_is_horizontal {
            let positive = if start_is_horizontal {
                compare_heading(start_heading, HEADING_RIGHT)
            } else {
                compare_heading(start_heading, HEADING_DOWN)
            };
            let pad = if positive {
                BASE_PADDING
            } else {
                -BASE_PADDING
            };
            new_points.insert(
                0,
                [
                    if !second_is_horizontal {
                        third_point[0]
                    } else {
                        start_global_point[0] + pad
                    },
                    if second_is_horizontal {
                        third_point[1]
                    } else {
                        start_global_point[1] + pad
                    },
                ],
            );
            new_points.insert(
                0,
                [
                    if start_is_horizontal {
                        start_global_point[0] + pad
                    } else {
                        start_global_point[0]
                    },
                    if !start_is_horizontal {
                        start_global_point[1] + pad
                    } else {
                        start_global_point[1]
                    },
                ],
            );
            if !truthy(start_is_special) {
                start_is_special = Some(true);
                for segment in &mut next_fixed_segments {
                    if segment.index > 1 {
                        segment.index += 1;
                    }
                }
            }
        } else {
            new_points.insert(
                0,
                [
                    if !second_is_horizontal {
                        second_point[0]
                    } else {
                        start_global_point[0]
                    },
                    if second_is_horizontal {
                        second_point[1]
                    } else {
                        start_global_point[1]
                    },
                ],
            );
            if truthy(start_is_special) {
                start_is_special = Some(false);
                for segment in &mut next_fixed_segments {
                    if segment.index > 1 {
                        segment.index -= 1;
                    }
                }
            }
        }
        new_points.insert(0, start_global_point);
    }

    // Calculate the moving second to last point connection
    {
        let special = truthy(end_is_special);
        let len = global_updated_points.len() as isize;
        let second_to_last_point = at(&global_updated_points, len - if special { 3 } else { 2 })?;
        let third_to_last_point = at(&global_updated_points, len - if special { 4 } else { 3 })?;

        let end_is_horizontal = heading_is_horizontal(end_heading);
        let second_is_horizontal =
            heading_for_point_is_horizontal(third_to_last_point, second_to_last_point);
        if hovered_end_element.is_some() && end_is_horizontal == second_is_horizontal {
            let positive = if end_is_horizontal {
                compare_heading(end_heading, HEADING_RIGHT)
            } else {
                compare_heading(end_heading, HEADING_DOWN)
            };
            let pad = if positive {
                BASE_PADDING
            } else {
                -BASE_PADDING
            };
            new_points.push([
                if !second_is_horizontal {
                    third_to_last_point[0]
                } else {
                    end_global_point[0] + pad
                },
                if second_is_horizontal {
                    third_to_last_point[1]
                } else {
                    end_global_point[1] + pad
                },
            ]);
            new_points.push([
                if end_is_horizontal {
                    end_global_point[0] + pad
                } else {
                    end_global_point[0]
                },
                if !end_is_horizontal {
                    end_global_point[1] + pad
                } else {
                    end_global_point[1]
                },
            ]);
            if !truthy(end_is_special) {
                end_is_special = Some(true);
            }
        } else {
            new_points.push([
                if !second_is_horizontal {
                    second_to_last_point[0]
                } else {
                    end_global_point[0]
                },
                if second_is_horizontal {
                    second_to_last_point[1]
                } else {
                    end_global_point[1]
                },
            ]);
            if truthy(end_is_special) {
                end_is_special = Some(false);
            }
        }
    }

    new_points.push(end_global_point);

    let segments = next_fixed_segments
        .iter()
        .map(|&FixedSegment { index, .. }| {
            let start = usize::try_from(index - 1)
                .ok()
                .and_then(|i| new_points.get(i))?;
            let end = usize::try_from(index)
                .ok()
                .and_then(|i| new_points.get(i))?;
            Some(FixedSegment {
                index,
                start: [
                    start[0] - start_global_point[0],
                    start[1] - start_global_point[1],
                ],
                end: [
                    end[0] - start_global_point[0],
                    end[1] - start_global_point[1],
                ],
            })
        })
        .collect::<Option<Vec<_>>>()?;

    normalize_arrow_element_update(
        &new_points,
        Some(segments),
        Some(start_is_special),
        Some(end_is_special),
    )
}

/// `updateElbowArrowPoints(arrow, elementsMap, updates, options)`
/// (`elbowArrow.ts`): the update that routes the elbow arrow for `updates`.
///
/// `arrow` is the arrow with `x`/`y` already updated (`mutateElement`
/// passes `{...element, x: updates.x ?? element.x, y: updates.y ??
/// element.y}`). `elements_map` is the scene's non-deleted elements.
pub fn update_elbow_arrow_points(
    arrow: &Element,
    elements_map: ElementsMap<'_>,
    updates: &ElbowArrowPointsUpdates,
) -> ElbowArrowUpdate {
    update_elbow_arrow_points_with_options(
        arrow,
        elements_map,
        updates,
        &ElbowArrowOptions::default(),
    )
}

/// [`update_elbow_arrow_points`] with upstream's `options`, for an end being
/// dragged.
pub fn update_elbow_arrow_points_with_options(
    arrow: &Element,
    elements_map: ElementsMap<'_>,
    updates: &ElbowArrowPointsUpdates,
    options: &ElbowArrowOptions,
) -> ElbowArrowUpdate {
    // DEVIATION: where upstream would throw, no update
    update_elbow_arrow_points_inner(arrow, elements_map, updates, options).unwrap_or_default()
}

fn update_elbow_arrow_points_inner(
    element: &Element,
    elements_map: ElementsMap<'_>,
    updates: &ElbowArrowPointsUpdates,
    options: &ElbowArrowOptions,
) -> Option<ElbowArrowUpdate> {
    let arrow = Arrow::of(element);
    if arrow.points.len() < 2 {
        return Some(ElbowArrowUpdate {
            points: Some(
                updates
                    .points
                    .clone()
                    .unwrap_or_else(|| arrow.points.to_vec()),
            ),
            ..Default::default()
        });
    }

    // `updates.fixedSegments ?? arrow.fixedSegments ?? []`
    let fixed_segments: Vec<FixedSegment> = match &updates.fixed_segments {
        Some(Some(s)) => s.clone(),
        _ => arrow.fixed_segments.map(<[_]>::to_vec).unwrap_or_default(),
    };

    let updated_points: Vec<Point> = match &updates.points {
        Some(up) if up.len() == 2 => {
            let last = arrow.points.len() - 1;
            arrow
                .points
                .iter()
                .enumerate()
                .map(|(idx, &p)| {
                    if idx == 0 {
                        up[0]
                    } else if idx == last {
                        up[1]
                    } else {
                        p
                    }
                })
                .collect()
        }
        Some(up) => up.clone(),
        None => arrow.points.to_vec(),
    };
    if updated_points.is_empty() {
        return None;
    }

    // During all element replacement in the scene, we just need to renormalize
    // the arrow
    // TODO (dwelle,mtolmacs): Remove this once Scene.getScene() is removed
    let rest_is_empty =
        updates.points.is_none() && updates.fixed_segments.is_none() && !updates.has_other_keys;
    let start_binding: Option<&Binding> = match &updates.start_binding {
        Some(b) => b.as_ref(),
        None => arrow.state.start_binding,
    };
    let end_binding: Option<&Binding> = match &updates.end_binding {
        Some(b) => b.as_ref(),
        None => arrow.state.end_binding,
    };
    let start_element =
        start_binding.and_then(|b| get_bindable_element_for_id(&b.element_id, elements_map));
    let end_element =
        end_binding.and_then(|b| get_bindable_element_for_id(&b.element_id, elements_map));
    let are_updated_points_valid = validate_elbow_points(&updated_points, DEDUP_TRESHOLD);
    let map_is_empty = elements_map.values().next().is_none();

    let to_global = |points: &[Point]| -> Vec<Point> {
        points
            .iter()
            .map(|p| [arrow.x + p[0], arrow.y + p[1]])
            .collect()
    };
    let arrow_fixed_segments_update = arrow.fixed_segments.map(<[_]>::to_vec);

    if (start_binding.is_some() && start_element.is_none() && are_updated_points_valid)
        || (end_binding.is_some() && end_element.is_none() && are_updated_points_valid)
        || (map_is_empty && are_updated_points_valid)
        || (rest_is_empty
            && (start_element.map(|e| &e.id) != start_binding.map(|b| &b.element_id)
                || end_element.map(|e| &e.id) != end_binding.map(|b| &b.element_id)))
    {
        return normalize_arrow_element_update(
            &to_global(&updated_points),
            arrow_fixed_segments_update,
            arrow.start_is_special,
            arrow.end_is_special,
        );
    }

    let data_state = ElbowArrowState {
        start_binding,
        end_binding,
        ..arrow.state
    };
    let elbow_arrow_data = get_elbow_arrow_data(
        &data_state,
        elements_map,
        &updated_points,
        Some((element, options)),
    );

    // 0. During all element replacement in the scene, we just need to renormalize
    // the arrow
    if map_is_empty && are_updated_points_valid {
        return normalize_arrow_element_update(
            &to_global(&updated_points),
            arrow_fixed_segments_update,
            arrow.start_is_special,
            arrow.end_is_special,
        );
    }

    ////
    // 1. Renormalize the arrow
    ////
    let truthy_fixed_segments_update = matches!(updates.fixed_segments, Some(Some(_)));
    if updates.points.is_none()
        && !truthy_fixed_segments_update
        && !matches!(updates.start_binding, Some(Some(_)))
        && !matches!(updates.end_binding, Some(Some(_)))
    {
        return handle_segment_renormalization(&arrow, elements_map);
    }

    // Short circuit on no-op to avoid huge performance hit
    // (`updates.startBinding === arrow.startBinding`: by reference, and an
    // absent update is `undefined`)
    let same_binding = |update: &Option<Option<Binding>>,
                        is_arrows: bool,
                        current: Option<&Binding>| match update {
        Some(None) => current.is_none(),
        Some(Some(_)) => is_arrows,
        None => false,
    };
    if same_binding(
        &updates.start_binding,
        updates.start_binding_is_arrows,
        arrow.state.start_binding,
    ) && same_binding(
        &updates.end_binding,
        updates.end_binding_is_arrows,
        arrow.state.end_binding,
    ) && updates
        .points
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .enumerate()
        .all(|(i, &p)| {
            points_equal_default(
                p,
                arrow
                    .points
                    .get(i)
                    .copied()
                    .unwrap_or([f64::INFINITY, f64::INFINITY]),
            )
        })
        && are_updated_points_valid
    {
        return Some(ElbowArrowUpdate::default());
    }

    ////
    // 2. Just normal elbow arrow things
    ////
    if fixed_segments.is_empty() {
        return normalize_arrow_element_update(
            &get_elbow_arrow_route(&arrow.state, &elbow_arrow_data, elements_map),
            Some(fixed_segments),
            Some(None),
            Some(None),
        );
    }

    ////
    // 3. Handle releasing a fixed segment
    if arrow.fixed_segments.map_or(0, <[_]>::len) > fixed_segments.len() {
        return handle_segment_release(&arrow, &fixed_segments, elements_map);
    }

    ////
    // 4. Handle manual segment move
    ////
    if updates.points.is_none() {
        return handle_segment_move(
            &arrow,
            &fixed_segments,
            elbow_arrow_data.start_heading,
            elbow_arrow_data.end_heading,
            elbow_arrow_data.hovered_start_element,
            elbow_arrow_data.hovered_end_element,
        );
    }

    ////
    // 5. Handle resize
    ////
    if let (Some(points), true) = (&updates.points, truthy_fixed_segments_update) {
        // `return updates` (the caller's own keys)
        return Some(ElbowArrowUpdate {
            points: Some(points.clone()),
            fixed_segments: updates.fixed_segments.clone(),
            ..Default::default()
        });
    }

    ////
    // 6. One or more segments are fixed and endpoints are moved
    //
    // The key insights are:
    // - When segments are fixed, the arrow will keep the exact amount of segments
    // - Fixed segments are "replacements" for exactly one segment in the old arrow
    ////
    handle_endpoint_drag(
        &arrow,
        &updated_points,
        &fixed_segments,
        elbow_arrow_data.start_heading,
        elbow_arrow_data.end_heading,
        elbow_arrow_data.start_global_point,
        elbow_arrow_data.end_global_point,
        elbow_arrow_data.hovered_start_element,
        elbow_arrow_data.hovered_end_element,
    )
}

/// `updateElbowArrowRoute(arrow, elementsMap)` (`elbowArrow.ts`): the update
/// routing an elbow arrow again where it is, e.g. once its arrowheads
/// change, as its route makes room for them.
pub fn update_elbow_arrow_route(
    arrow: &Element,
    elements_map: ElementsMap<'_>,
) -> ElbowArrowUpdate {
    let points = arrow.points().unwrap_or(&[]);
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
        return update_elbow_arrow_points(arrow, elements_map, &ElbowArrowPointsUpdates::default());
    };
    update_elbow_arrow_points(
        arrow,
        elements_map,
        &ElbowArrowPointsUpdates {
            points: Some(vec![first, last]),
            ..Default::default()
        },
    )
}

/// `getElbowArrowData(arrow, elementsMap, nextPoints, options)`
/// (`elbowArrow.ts`): where the ends are, which way they head, and the
/// padded boxes the route avoids.
///
/// `dragging` is the arrow (as the routing's caller has it) and the
/// options, when there are any; upstream's other callers pass none.
fn get_elbow_arrow_data<'a>(
    arrow: &ElbowArrowState<'_>,
    elements_map: ElementsMap<'a>,
    next_points: &[Point],
    dragging: Option<(&Element, &ElbowArrowOptions)>,
) -> ElbowArrowData<'a> {
    let options = dragging.map(|(_, o)| *o).unwrap_or_default();
    let first = next_points[0];
    let last = next_points[next_points.len() - 1];
    let orig_start_global_point: Point = [first[0] + arrow.x, first[1] + arrow.y];
    let orig_end_global_point: Point = [last[0] + arrow.x, last[1] + arrow.y];

    // NOTE: updates coming through `mutateElement` don't carry the zoom, so
    // those fall back to the zoom=1 binding distance
    let zoom = Some(DEFAULT_ZOOM);

    // Whether the ends bind inside, the dragged one's coming from the options
    let start_inside = options.start_inside.unwrap_or_else(|| {
        arrow
            .start_binding
            .is_some_and(|b| b.mode == BindMode::Inside)
    });
    let end_inside = options.end_inside.unwrap_or_else(|| {
        arrow
            .end_binding
            .is_some_and(|b| b.mode == BindMode::Inside)
    });
    // A non-dragged start reverting from inside to orbiting (while the end is
    // dragged) orbits the shape it's bound to, which it's also bound to on drop.
    // `pointDraggingUpdates` signals it by passing `startInside: false` along
    // with the dragged end's `endInside`.
    let start_reverts_to_orbit =
        options.start_inside == Some(false) && options.end_inside.is_some();

    let bound_start_element = arrow
        .start_binding
        .and_then(|b| get_bindable_element_for_id(&b.element_id, elements_map));
    let bound_end_element = arrow
        .end_binding
        .and_then(|b| get_bindable_element_for_id(&b.element_id, elements_map));

    let (mut hovered_start_element, mut hovered_end_element) =
        if options.is_dragging && options.is_binding_enabled != Some(false) {
            let hit_test =
                |point: Point| get_hovered_element_for_binding(point, elements_map, DEFAULT_ZOOM);
            (
                if start_inside {
                    None
                } else if start_reverts_to_orbit && arrow.start_binding.is_some() {
                    bound_start_element
                } else {
                    hit_test(orig_start_global_point)
                },
                if end_inside {
                    None
                } else {
                    hit_test(orig_end_global_point)
                },
            )
        } else {
            (bound_start_element, bound_end_element)
        };

    // A dragged inside end stays where it's dragged to instead of snapping to
    // the outline. A non-dragged inside-bound end (no override in the options)
    // stays pinned to its fixed point (so a new arrow's start restores to its
    // origin if the end re-enters the start shape after temporarily snapping to
    // its outline).
    let start_bound_inside_element = bound_start_element
        .filter(|_| start_inside && options.is_dragging && options.start_inside.is_none());
    let end_bound_inside_element = bound_end_element
        .filter(|_| end_inside && options.is_dragging && options.end_inside.is_none());
    // `{...arrow, angle: 0, type: "arrow", elbowed: true, points: nextPoints}`
    let dragged_arrow = dragging.map(|(element, _)| {
        let mut a = element.clone();
        a.x = arrow.x;
        a.y = arrow.y;
        a.angle = 0.0;
        if let Some(p) = a.points_mut() {
            *p = next_points.to_vec();
        }
        a
    });
    let global_point = |start_or_end: StartOrEnd,
                        bound_inside: Option<&Element>,
                        binding: Option<&Binding>,
                        initial_point: Point,
                        hovered: Option<&Element>,
                        is_binding_enabled: Option<bool>| {
        if let (Some(e), Some(b)) = (bound_inside, binding) {
            return get_global_fixed_point_for_bindable_element(b.fixed_point, e, elements_map);
        }
        if options.is_dragging {
            if is_binding_enabled != Some(false) {
                if let (Some(hovered), Some(dragged_arrow)) = (hovered, dragged_arrow.as_ref()) {
                    return bind_point_to_snap_to_element_outline(
                        dragged_arrow,
                        hovered,
                        start_or_end,
                        elements_map,
                        zoom,
                        None,
                        options.is_midpoint_snapping_enabled != Some(false),
                    );
                }
            }
            return initial_point;
        }
        get_global_point(
            binding.map(|b| b.fixed_point),
            initial_point,
            hovered,
            elements_map,
        )
    };
    let start_global_point = global_point(
        StartOrEnd::Start,
        start_bound_inside_element,
        arrow.start_binding,
        orig_start_global_point,
        hovered_start_element,
        // Ctrl disables binding for the dragged end; when dragging `end`,
        // a non-dragged start reverting to orbit still snaps to its outline.
        if start_reverts_to_orbit {
            Some(true)
        } else {
            options.is_binding_enabled
        },
    );
    let end_global_point = global_point(
        StartOrEnd::End,
        end_bound_inside_element,
        arrow.end_binding,
        orig_end_global_point,
        hovered_end_element,
        options.is_binding_enabled,
    );
    // Routes start right where inside ends are, so the elements they're in are
    // not routed around
    if start_inside {
        hovered_start_element = None;
    }
    if end_inside {
        hovered_end_element = None;
    }
    let start_heading = get_bind_point_heading(
        start_global_point,
        end_global_point,
        hovered_start_element,
        elements_map,
        zoom,
    );
    let end_heading = get_bind_point_heading(
        end_global_point,
        start_global_point,
        hovered_end_element,
        elements_map,
        zoom,
    );
    let start_point_bounds: Bounds = [
        start_global_point[0] - 2.0,
        start_global_point[1] - 2.0,
        start_global_point[0] + 2.0,
        start_global_point[1] + 2.0,
    ];
    let end_point_bounds: Bounds = [
        end_global_point[0] - 2.0,
        end_global_point[1] - 2.0,
        end_global_point[0] + 2.0,
        end_global_point[1] + 2.0,
    ];
    let arrowhead_gap = |element: &Element, arrowhead: Option<&Arrowhead>| {
        if arrowhead.is_some() {
            get_binding_gap(element) * 6.0
        } else {
            get_binding_gap(element) * 2.0
        }
    };
    let start_element_bounds = match hovered_start_element {
        Some(e) => aabb_for_element(
            e,
            elements_map,
            Some(offset_from_heading(
                start_heading,
                arrowhead_gap(e, arrow.start_arrowhead),
                1.0,
            )),
        ),
        None => start_point_bounds,
    };
    let end_element_bounds = match hovered_end_element {
        Some(e) => aabb_for_element(
            e,
            elements_map,
            Some(offset_from_heading(
                end_heading,
                arrowhead_gap(e, arrow.end_arrowhead),
                1.0,
            )),
        ),
        None => end_point_bounds,
    };
    let bounds_overlap = point_inside_bounds(
        start_global_point,
        match hovered_end_element {
            Some(e) => aabb_for_element(
                e,
                elements_map,
                Some(offset_from_heading(end_heading, BASE_PADDING, BASE_PADDING)),
            ),
            None => end_point_bounds,
        },
    ) || point_inside_bounds(
        end_global_point,
        match hovered_start_element {
            Some(e) => aabb_for_element(
                e,
                elements_map,
                Some(offset_from_heading(
                    start_heading,
                    BASE_PADDING,
                    BASE_PADDING,
                )),
            ),
            None => start_point_bounds,
        },
    );
    let common_bounds = common_aabb(&if bounds_overlap {
        [start_point_bounds, end_point_bounds]
    } else {
        [start_element_bounds, end_element_bounds]
    });
    let none_hovered = hovered_start_element.is_none() && hovered_end_element.is_none();
    let difference = |heading: Heading, arrowhead: Option<&Arrowhead>| {
        if bounds_overlap {
            offset_from_heading(heading, if none_hovered { 0.0 } else { BASE_PADDING }, 0.0)
        } else {
            offset_from_heading(
                heading,
                if none_hovered {
                    0.0
                } else {
                    BASE_PADDING
                        - if arrowhead.is_some() {
                            BASE_BINDING_GAP * 6.0
                        } else {
                            BASE_BINDING_GAP * 2.0
                        }
                },
                BASE_PADDING,
            )
        }
    };
    let dynamic_aabbs = generate_dynamic_aabbs(
        if bounds_overlap {
            start_point_bounds
        } else {
            start_element_bounds
        },
        if bounds_overlap {
            end_point_bounds
        } else {
            end_element_bounds
        },
        common_bounds,
        Some(difference(start_heading, arrow.start_arrowhead)),
        Some(difference(end_heading, arrow.end_arrowhead)),
        bounds_overlap,
        hovered_start_element.map(|e| aabb_for_element(e, elements_map, None)),
        hovered_end_element.map(|e| aabb_for_element(e, elements_map, None)),
    );
    let start_dongle_position =
        get_dongle_position(dynamic_aabbs[0], start_heading, start_global_point);
    let end_dongle_position = get_dongle_position(dynamic_aabbs[1], end_heading, end_global_point);

    ElbowArrowData {
        dynamic_aabbs,
        start_dongle_position: Some(start_dongle_position),
        start_global_point,
        start_heading,
        end_dongle_position: Some(end_dongle_position),
        end_global_point,
        end_heading,
        common_bounds,
        hovered_start_element,
        hovered_end_element,
    }
}

/// `segmentCrossesBounds(a, b, bounds)` (`elbowArrow.ts`): whether an
/// axis-aligned segment passes through `bounds`.
fn segment_crosses_bounds(a: Point, b: Point, bounds: Bounds) -> bool {
    do_bounds_intersect(
        [
            jsmath::min(a[0], b[0]),
            jsmath::min(a[1], b[1]),
            jsmath::max(a[0], b[0]),
            jsmath::max(a[1], b[1]),
        ],
        bounds,
    )
}

/// `getSimpleRoute(arrow, elbowArrowData, elementsMap)` (`elbowArrow.ts`):
/// the route between two bound elements with one corner (when the arrow
/// leaves one and enters the other at a right angle) or two (when it leaves
/// and enters them heading the same way), if it fits.
fn get_simple_route(
    arrow: &ElbowArrowState<'_>,
    data: &ElbowArrowData<'_>,
    elements_map: ElementsMap<'_>,
) -> Option<Vec<Point>> {
    let &ElbowArrowData {
        start_heading,
        end_heading,
        start_global_point,
        end_global_point,
        hovered_start_element,
        hovered_end_element,
        ..
    } = data;
    let one_corner = heading_is_horizontal(start_heading) != heading_is_horizontal(end_heading);
    let (hovered_start_element, hovered_end_element) =
        (hovered_start_element?, hovered_end_element?);
    if hovered_start_element.id == hovered_end_element.id
        || (!one_corner && !compare_heading(start_heading, flip_heading(end_heading)))
    {
        return None;
    }

    let h = |h: Heading| [f64::from(h[0]), f64::from(h[1])];
    let [sh0, sh1] = h(start_heading);
    let [eh0, eh1] = h(end_heading);

    // with one corner, the legs are as long as the end is ahead of the start
    // along the start's heading, and the start ahead of the end along the
    // end's (headings point away from their element), and with two, they
    // share the former
    let ahead = (end_global_point[0] - start_global_point[0]) * sh0
        + (end_global_point[1] - start_global_point[1]) * sh1;
    let first_leg: f64;
    let last_leg: f64;
    if one_corner {
        first_leg = ahead;
        last_leg = (start_global_point[0] - end_global_point[0]) * eh0
            + (start_global_point[1] - end_global_point[1]) * eh1;
    } else {
        // halfway, as the grid routing turns when there's room, unless that
        // leaves an arrowhead a shorter leg than the padding, and the other end,
        // without one, can spare some of its own (keeping enough to round its
        // corner)
        let mut leg = ahead / 2.0;
        if arrow.start_arrowhead.is_none() != arrow.end_arrowhead.is_none() {
            let arrowhead_leg = jsmath::max(
                ahead / 2.0,
                jsmath::min(BASE_PADDING, ahead - ELBOW_ARROW_CORNER_RADIUS * 2.0),
            );
            leg = if arrow.start_arrowhead.is_some() {
                arrowhead_leg
            } else {
                ahead - arrowhead_leg
            };
        }
        first_leg = leg;
        last_leg = ahead - first_leg;
    }

    // a leg is to keep its corner rounded (at least a quarter of the radius,
    // rather than a stub hugging the element), and one with an arrowhead to
    // fit it too (not to have it reach around the corner)
    if first_leg
        <= jsmath::max(
            ELBOW_ARROW_CORNER_RADIUS / 2.0,
            arrow.start_arrowhead.map_or(0.0, get_arrowhead_size),
        )
        || last_leg
            <= jsmath::max(
                ELBOW_ARROW_CORNER_RADIUS / 2.0,
                arrow.end_arrowhead.map_or(0.0, get_arrowhead_size),
            )
    {
        return None;
    }

    let first_turn = [
        start_global_point[0] + sh0 * first_leg,
        start_global_point[1] + sh1 * first_leg,
    ];
    let last_turn = [
        end_global_point[0] + eh0 * last_leg,
        end_global_point[1] + eh1 * last_leg,
    ];

    let padded = |element: &Element| {
        let gap = get_binding_gap(element);
        aabb_for_element(element, elements_map, Some([gap, gap, gap, gap]))
    };
    let start_bounds = padded(hovered_start_element);
    let end_bounds = padded(hovered_end_element);
    // (the first leg leaves the start, and the last enters the end)
    if segment_crosses_bounds(start_global_point, first_turn, end_bounds)
        || segment_crosses_bounds(first_turn, last_turn, start_bounds)
        || segment_crosses_bounds(first_turn, last_turn, end_bounds)
        || segment_crosses_bounds(last_turn, end_global_point, start_bounds)
    {
        return None;
    }

    // (with one corner, both turns are at it, and merged later)
    Some(vec![
        start_global_point,
        first_turn,
        last_turn,
        end_global_point,
    ])
}

/// `getElbowArrowRoute(arrow, elbowArrowData, elementsMap)`
/// (`elbowArrow.ts`): with one or two corners if that fits, or on the grid
/// otherwise, without short segments and the points between collinear ones.
fn get_elbow_arrow_route(
    arrow: &ElbowArrowState<'_>,
    data: &ElbowArrowData<'_>,
    elements_map: ElementsMap<'_>,
) -> Vec<Point> {
    get_elbow_arrow_corner_points(remove_elbow_arrow_short_segments(
        get_simple_route(arrow, data, elements_map)
            .or_else(|| get_elbow_arrow_grid_route(arrow, data))
            .unwrap_or_default(),
    ))
}

/// `getElbowArrowGridRoute(arrow, elbowArrowData)` (`elbowArrow.ts`): the
/// route on the grid, keeping a padding around the elements it connects.
fn get_elbow_arrow_grid_route(
    arrow: &ElbowArrowState<'_>,
    data: &ElbowArrowData<'_>,
) -> Option<Vec<Point>> {
    let ElbowArrowData {
        dynamic_aabbs,
        start_dongle_position,
        start_global_point,
        start_heading,
        end_dongle_position,
        end_global_point,
        end_heading,
        common_bounds,
        hovered_end_element,
        ..
    } = data;

    // Canculate Grid positions
    let mut grid = calculate_grid(
        dynamic_aabbs,
        start_dongle_position.unwrap_or(*start_global_point),
        *start_heading,
        end_dongle_position.unwrap_or(*end_global_point),
        *end_heading,
        *common_bounds,
    );

    let start_dongle = start_dongle_position.and_then(|p| point_to_grid_node(p, &grid));
    let end_dongle = end_dongle_position.and_then(|p| point_to_grid_node(p, &grid));

    // Do not allow stepping on the true end or true start points
    let end_node = point_to_grid_node(*end_global_point, &grid);
    if let (Some(n), Some(_)) = (end_node, hovered_end_element) {
        grid.data[n].closed = true;
    }
    let start_node = point_to_grid_node(*start_global_point, &grid);
    if let (Some(n), Some(_)) = (start_node, arrow.start_binding) {
        grid.data[n].closed = true;
    }
    let dongle_overlap = match (start_dongle, end_dongle) {
        (Some(s), Some(e)) => {
            point_inside_bounds(grid.data[s].pos, dynamic_aabbs[1])
                || point_inside_bounds(grid.data[e].pos, dynamic_aabbs[0])
        }
        _ => false,
    };

    // Create path to end dongle from start dongle
    let path = astar(
        start_dongle.or(start_node)?,
        end_dongle.or(end_node)?,
        &mut grid,
        *start_heading,
        *end_heading,
        if dongle_overlap {
            &[]
        } else {
            &dynamic_aabbs[..]
        },
    )?;

    let mut points: Vec<Point> = path.iter().map(|&n| grid.data[n].pos).collect();
    if start_dongle.is_some() {
        points.insert(0, *start_global_point);
    }
    if end_dongle.is_some() {
        points.push(*end_global_point);
    }
    Some(points)
}

/// `offsetFromHeading(heading, head, side)` (`elbowArrow.ts`): an
/// `[up, right, down, left]` offset, `head` in the heading's direction.
fn offset_from_heading(heading: Heading, head: f64, side: f64) -> [f64; 4] {
    match heading {
        HEADING_UP => [head, side, side, side],
        HEADING_RIGHT => [side, head, side, side],
        HEADING_DOWN => [side, side, head, side],
        _ => [side, side, side, head],
    }
}

/// `BinaryHeap` (`common/src/binary-heap.ts`) of grid node indices, scored by
/// their `f`. Ported as is: which of equally scored nodes comes first decides
/// the route.
struct BinaryHeap {
    content: Vec<usize>,
}

impl BinaryHeap {
    fn sink_down(&mut self, nodes: &[Node], mut idx: usize) {
        let node = self.content[idx];
        let node_score = nodes[node].f;
        while idx > 0 {
            let parent_n = ((idx + 1) >> 1) - 1;
            let parent = self.content[parent_n];
            if node_score < nodes[parent].f {
                self.content[idx] = parent;
                idx = parent_n;
            } else {
                break;
            }
        }
        self.content[idx] = node;
    }

    fn bubble_up(&mut self, nodes: &[Node], mut idx: usize) {
        let length = self.content.len();
        let node = self.content[idx];
        let score = nodes[node].f;

        loop {
            let child1_n = ((idx + 1) << 1) - 1;
            let child2_n = child1_n + 1;
            let mut smallest_idx = idx;
            let mut smallest_score = score;

            // Check left child
            if child1_n < length {
                let child1_score = nodes[self.content[child1_n]].f;
                if child1_score < smallest_score {
                    smallest_idx = child1_n;
                    smallest_score = child1_score;
                }
            }

            // Check right child
            if child2_n < length {
                let child2_score = nodes[self.content[child2_n]].f;
                if child2_score < smallest_score {
                    smallest_idx = child2_n;
                }
            }

            if smallest_idx == idx {
                break;
            }

            // Move the smaller child up, continue finding position for node
            self.content[idx] = self.content[smallest_idx];
            idx = smallest_idx;
        }

        // Place node in its final position
        self.content[idx] = node;
    }

    fn push(&mut self, nodes: &[Node], node: usize) {
        self.content.push(node);
        self.sink_down(nodes, self.content.len() - 1);
    }

    fn pop(&mut self, nodes: &[Node]) -> Option<usize> {
        if self.content.is_empty() {
            return None;
        }
        let result = self.content[0];
        let end = self.content.pop()?;
        if !self.content.is_empty() {
            self.content[0] = end;
            self.bubble_up(nodes, 0);
        }
        Some(result)
    }

    fn rescore_element(&mut self, nodes: &[Node], node: usize) {
        if let Some(i) = self.content.iter().position(|&n| n == node) {
            self.sink_down(nodes, i);
        }
    }
}

/// `astar(start, end, grid, startHeading, endHeading, aabbs)`
/// (`elbowArrow.ts`): A* on the grid, penalizing bends and never turning
/// back. Returns the node indices of the path.
fn astar(
    start: usize,
    end: usize,
    grid: &mut Grid,
    start_heading: Heading,
    end_heading: Heading,
    aabbs: &[Bounds],
) -> Option<Vec<usize>> {
    let bend_multiplier = m_dist(grid.data[start].pos, grid.data[end].pos);
    let mut open = BinaryHeap {
        content: Vec::new(),
    };

    open.push(&grid.data, start);

    while !open.content.is_empty() {
        // Grab the lowest f(x) to process next.  Heap keeps this sorted for us.
        let Some(current) = open.pop(&grid.data) else {
            continue;
        };
        if grid.data[current].closed {
            // Current is not passable, continue with next element
            continue;
        }

        // End case -- result has been found, return the traced path.
        if current == end {
            return Some(path_to(start, current, grid));
        }

        // Normal case -- move current from open to closed, process each of its neighbors.
        grid.data[current].closed = true;

        // Find all neighbors for the current node.
        let neighbors = get_neighbors(grid.data[current].addr, grid);

        for (i, neighbor) in neighbors.into_iter().enumerate() {
            let Some(neighbor) = neighbor else {
                continue;
            };
            if grid.data[neighbor].closed {
                // Not a valid node to process, skip to next neighbor.
                continue;
            }

            // Intersect
            let neighbor_half_point =
                point_scale_from_origin(grid.data[neighbor].pos, grid.data[current].pos, 0.5);
            if aabbs
                .iter()
                .any(|&aabb| point_inside_bounds(neighbor_half_point, aabb))
            {
                continue;
            }

            // The g score is the shortest distance from start to current node.
            // We need to check if the path we have arrived at this neighbor is the shortest one we have seen yet.
            let neighbor_heading = neighbor_index_to_heading(i);
            let previous_direction = match grid.data[current].parent {
                Some(parent) => vector_to_heading(vector_from_point(
                    grid.data[current].pos,
                    grid.data[parent].pos,
                )),
                None => start_heading,
            };

            // Do not allow going in reverse
            let reverse_heading = flip_heading(previous_direction);
            let neighbor_addr = grid.data[neighbor].addr;
            let neighbor_is_reverse_route = compare_heading(reverse_heading, neighbor_heading)
                || (grid.data[start].addr == neighbor_addr
                    && compare_heading(neighbor_heading, start_heading))
                || (grid.data[end].addr == neighbor_addr
                    && compare_heading(neighbor_heading, end_heading));
            if neighbor_is_reverse_route {
                continue;
            }

            let direction_change = previous_direction != neighbor_heading;
            let g_score = grid.data[current].g
                + m_dist(grid.data[neighbor].pos, grid.data[current].pos)
                + if direction_change {
                    jsmath::pow(bend_multiplier, 3.0)
                } else {
                    0.0
                };

            let been_visited = grid.data[neighbor].visited;

            if !been_visited || g_score < grid.data[neighbor].g {
                let est_bend_count = estimate_segment_count(
                    &grid.data[neighbor],
                    &grid.data[end],
                    neighbor_heading,
                    end_heading,
                );
                // Found an optimal (so far) path to this node.  Take score for node to see how good it is.
                let end_pos = grid.data[end].pos;
                let n = &mut grid.data[neighbor];
                n.visited = true;
                n.parent = Some(current);
                n.h = m_dist(end_pos, n.pos) + est_bend_count * jsmath::pow(bend_multiplier, 2.0);
                n.g = g_score;
                n.f = n.g + n.h;
                if !been_visited {
                    // Pushing to heap will put it in proper place based on the 'f' value.
                    open.push(&grid.data, neighbor);
                } else {
                    // Already seen the node, but since it has been rescored we need to reorder it in the heap
                    open.rescore_element(&grid.data, neighbor);
                }
            }
        }
    }

    None
}

/// `pathTo(start, node)` (`elbowArrow.ts`).
fn path_to(start: usize, node: usize, grid: &Grid) -> Vec<usize> {
    let mut curr = node;
    let mut path = Vec::new();
    while let Some(parent) = grid.data[curr].parent {
        path.push(curr);
        curr = parent;
    }
    path.push(start);
    path.reverse();
    path
}

/// `m_dist(a, b)` (`elbowArrow.ts`): Manhattan distance.
fn m_dist(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).abs() + (a[1] - b[1]).abs()
}

/// `generateDynamicAABBs(a, b, common, startDifference, endDifference,
/// disableSideHack, startElementBounds, endElementBounds)`
/// (`elbowArrow.ts`): dynamically resizing, always touching bounding boxes
/// having a minimum extent represented by the given static bounds.
#[allow(clippy::too_many_arguments)]
fn generate_dynamic_aabbs(
    a: Bounds,
    b: Bounds,
    common: Bounds,
    start_difference: Option<[f64; 4]>,
    end_difference: Option<[f64; 4]>,
    disable_side_hack: bool,
    start_element_bounds: Option<Bounds>,
    end_element_bounds: Option<Bounds>,
) -> [Bounds; 2] {
    use jsmath::{max, min};
    let start_el = start_element_bounds.unwrap_or(a);
    let end_el = end_element_bounds.unwrap_or(b);
    let [start_up, start_right, start_down, start_left] = start_difference.unwrap_or([0.0; 4]);
    let [end_up, end_right, end_down, end_left] = end_difference.unwrap_or([0.0; 4]);

    let first: Bounds = [
        if a[0] > b[2] {
            if a[1] > b[3] || a[3] < b[1] {
                min((start_el[0] + end_el[2]) / 2.0, a[0] - start_left)
            } else {
                (start_el[0] + end_el[2]) / 2.0
            }
        } else if a[0] > b[0] {
            a[0] - start_left
        } else {
            common[0] - start_left
        },
        if a[1] > b[3] {
            if a[0] > b[2] || a[2] < b[0] {
                min((start_el[1] + end_el[3]) / 2.0, a[1] - start_up)
            } else {
                (start_el[1] + end_el[3]) / 2.0
            }
        } else if a[1] > b[1] {
            a[1] - start_up
        } else {
            common[1] - start_up
        },
        if a[2] < b[0] {
            if a[1] > b[3] || a[3] < b[1] {
                max((start_el[2] + end_el[0]) / 2.0, a[2] + start_right)
            } else {
                (start_el[2] + end_el[0]) / 2.0
            }
        } else if a[2] < b[2] {
            a[2] + start_right
        } else {
            common[2] + start_right
        },
        if a[3] < b[1] {
            if a[0] > b[2] || a[2] < b[0] {
                max((start_el[3] + end_el[1]) / 2.0, a[3] + start_down)
            } else {
                (start_el[3] + end_el[1]) / 2.0
            }
        } else if a[3] < b[3] {
            a[3] + start_down
        } else {
            common[3] + start_down
        },
    ];
    let second: Bounds = [
        if b[0] > a[2] {
            if b[1] > a[3] || b[3] < a[1] {
                min((end_el[0] + start_el[2]) / 2.0, b[0] - end_left)
            } else {
                (end_el[0] + start_el[2]) / 2.0
            }
        } else if b[0] > a[0] {
            b[0] - end_left
        } else {
            common[0] - end_left
        },
        if b[1] > a[3] {
            if b[0] > a[2] || b[2] < a[0] {
                min((end_el[1] + start_el[3]) / 2.0, b[1] - end_up)
            } else {
                (end_el[1] + start_el[3]) / 2.0
            }
        } else if b[1] > a[1] {
            b[1] - end_up
        } else {
            common[1] - end_up
        },
        if b[2] < a[0] {
            if b[1] > a[3] || b[3] < a[1] {
                max((end_el[2] + start_el[0]) / 2.0, b[2] + end_right)
            } else {
                (end_el[2] + start_el[0]) / 2.0
            }
        } else if b[2] < a[2] {
            b[2] + end_right
        } else {
            common[2] + end_right
        },
        if b[3] < a[1] {
            if b[0] > a[2] || b[2] < a[0] {
                max((end_el[3] + start_el[1]) / 2.0, b[3] + end_down)
            } else {
                (end_el[3] + start_el[1]) / 2.0
            }
        } else if b[3] < a[3] {
            b[3] + end_down
        } else {
            common[3] + end_down
        },
    ];

    let c = common_aabb(&[first, second]);
    if !disable_side_hack
        && first[2] - first[0] + second[2] - second[0] > c[2] - c[0] + 0.00000000001
        && first[3] - first[1] + second[3] - second[1] > c[3] - c[1] + 0.00000000001
    {
        let [end_center_x, end_center_y] =
            [(second[0] + second[2]) / 2.0, (second[1] + second[3]) / 2.0];
        let cross = |p: Vector, q: Vector| vector_cross(p, q);
        let v = |x: f64, y: f64| vector(x, y, 0.0, 0.0);
        if b[0] > a[2] && a[1] > b[3] {
            // BOTTOM LEFT
            let c_x = first[2] + (second[0] - first[2]) / 2.0;
            let c_y = second[3] + (first[1] - second[3]) / 2.0;

            if cross(
                v(a[2] - end_center_x, a[1] - end_center_y),
                v(a[0] - end_center_x, a[3] - end_center_y),
            ) > 0.0
            {
                return [
                    [first[0], first[1], c_x, first[3]],
                    [c_x, second[1], second[2], second[3]],
                ];
            }

            return [
                [first[0], c_y, first[2], first[3]],
                [second[0], second[1], second[2], c_y],
            ];
        } else if a[2] < b[0] && a[3] < b[1] {
            // TOP LEFT
            let c_x = first[2] + (second[0] - first[2]) / 2.0;
            let c_y = first[3] + (second[1] - first[3]) / 2.0;

            if cross(
                v(a[0] - end_center_x, a[1] - end_center_y),
                v(a[2] - end_center_x, a[3] - end_center_y),
            ) > 0.0
            {
                return [
                    [first[0], first[1], first[2], c_y],
                    [second[0], c_y, second[2], second[3]],
                ];
            }

            return [
                [first[0], first[1], c_x, first[3]],
                [c_x, second[1], second[2], second[3]],
            ];
        } else if a[0] > b[2] && a[3] < b[1] {
            // TOP RIGHT
            let c_x = second[2] + (first[0] - second[2]) / 2.0;
            let c_y = first[3] + (second[1] - first[3]) / 2.0;

            if cross(
                v(a[2] - end_center_x, a[1] - end_center_y),
                v(a[0] - end_center_x, a[3] - end_center_y),
            ) > 0.0
            {
                return [
                    [c_x, first[1], first[2], first[3]],
                    [second[0], second[1], c_x, second[3]],
                ];
            }

            return [
                [first[0], first[1], first[2], c_y],
                [second[0], c_y, second[2], second[3]],
            ];
        } else if a[0] > b[2] && a[1] > b[3] {
            // BOTTOM RIGHT
            let c_x = second[2] + (first[0] - second[2]) / 2.0;
            let c_y = second[3] + (first[1] - second[3]) / 2.0;

            if cross(
                v(a[0] - end_center_x, a[1] - end_center_y),
                v(a[2] - end_center_x, a[3] - end_center_y),
            ) > 0.0
            {
                return [
                    [c_x, first[1], first[2], first[3]],
                    [second[0], second[1], c_x, second[3]],
                ];
            }

            return [
                [first[0], c_y, first[2], first[3]],
                [second[0], second[1], second[2], c_y],
            ];
        }
    }

    [first, second]
}

/// `calculateGrid(aabbs, start, startHeading, end, endHeading, common)`
/// (`elbowArrow.ts`): the (non-uniform) grid whose nodes are the
/// intersections of the bounding boxes' edges.
fn calculate_grid(
    aabbs: &[Bounds],
    start: Point,
    start_heading: Heading,
    end: Point,
    end_heading: Heading,
    common: Bounds,
) -> Grid {
    // `Set<number>`: insertion order, SameValueZero
    fn add(set: &mut Vec<f64>, v: f64) {
        if !set.iter().any(|&x| x == v || (x.is_nan() && v.is_nan())) {
            set.push(v);
        }
    }
    let mut horizontal: Vec<f64> = Vec::new();
    let mut vertical: Vec<f64> = Vec::new();

    if start_heading == HEADING_LEFT || start_heading == HEADING_RIGHT {
        add(&mut vertical, start[1]);
    } else {
        add(&mut horizontal, start[0]);
    }
    if end_heading == HEADING_LEFT || end_heading == HEADING_RIGHT {
        add(&mut vertical, end[1]);
    } else {
        add(&mut horizontal, end[0]);
    }

    for aabb in aabbs {
        add(&mut horizontal, aabb[0]);
        add(&mut horizontal, aabb[2]);
        add(&mut vertical, aabb[1]);
        add(&mut vertical, aabb[3]);
    }

    add(&mut horizontal, common[0]);
    add(&mut horizontal, common[2]);
    add(&mut vertical, common[1]);
    add(&mut vertical, common[3]);

    // `.sort((a, b) => a - b)` (stable)
    let by_value = |a: &f64, b: &f64| {
        (a - b)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    };
    vertical.sort_by(by_value);
    horizontal.sort_by(by_value);

    let mut data = Vec::with_capacity(vertical.len() * horizontal.len());
    for (row, &y) in vertical.iter().enumerate() {
        for (col, &x) in horizontal.iter().enumerate() {
            data.push(Node {
                f: 0.0,
                g: 0.0,
                h: 0.0,
                closed: false,
                visited: false,
                parent: None,
                addr: [col as isize, row as isize],
                pos: [x, y],
            });
        }
    }
    Grid {
        row: vertical.len() as isize,
        col: horizontal.len() as isize,
        data,
    }
}

/// `getDonglePosition(bounds, heading, p)` (`elbowArrow.ts`): where the
/// route leaves the padded box around an end.
fn get_dongle_position(bounds: Bounds, heading: Heading, p: Point) -> Point {
    match heading {
        HEADING_UP => [p[0], bounds[1]],
        HEADING_RIGHT => [bounds[2], p[1]],
        HEADING_DOWN => [p[0], bounds[3]],
        _ => [bounds[0], p[1]],
    }
}

/// `estimateSegmentCount(start, end, startHeading, endHeading)`
/// (`elbowArrow.ts`): the number of bends A* expects between two nodes.
fn estimate_segment_count(
    start: &Node,
    end: &Node,
    start_heading: Heading,
    end_heading: Heading,
) -> f64 {
    let (s, e) = (start.pos, end.pos);
    let n = match end_heading {
        HEADING_RIGHT => match start_heading {
            HEADING_RIGHT => {
                if s[0] >= e[0] {
                    4
                } else if s[1] == e[1] {
                    0
                } else {
                    2
                }
            }
            HEADING_UP => {
                if s[1] > e[1] && s[0] < e[0] {
                    1
                } else {
                    3
                }
            }
            HEADING_DOWN => {
                if s[1] < e[1] && s[0] < e[0] {
                    1
                } else {
                    3
                }
            }
            HEADING_LEFT => {
                if s[1] == e[1] {
                    4
                } else {
                    2
                }
            }
            _ => 0,
        },
        HEADING_LEFT => match start_heading {
            HEADING_RIGHT => {
                if s[1] == e[1] {
                    4
                } else {
                    2
                }
            }
            HEADING_UP => {
                if s[1] > e[1] && s[0] > e[0] {
                    1
                } else {
                    3
                }
            }
            HEADING_DOWN => {
                if s[1] < e[1] && s[0] > e[0] {
                    1
                } else {
                    3
                }
            }
            HEADING_LEFT => {
                if s[0] <= e[0] {
                    4
                } else if s[1] == e[1] {
                    0
                } else {
                    2
                }
            }
            _ => 0,
        },
        HEADING_UP => match start_heading {
            HEADING_RIGHT => {
                if s[1] > e[1] && s[0] < e[0] {
                    1
                } else {
                    3
                }
            }
            HEADING_UP => {
                if s[1] >= e[1] {
                    4
                } else if s[0] == e[0] {
                    0
                } else {
                    2
                }
            }
            HEADING_DOWN => {
                if s[0] == e[0] {
                    4
                } else {
                    2
                }
            }
            HEADING_LEFT => {
                if s[1] > e[1] && s[0] > e[0] {
                    1
                } else {
                    3
                }
            }
            _ => 0,
        },
        HEADING_DOWN => match start_heading {
            HEADING_RIGHT => {
                if s[1] < e[1] && s[0] < e[0] {
                    1
                } else {
                    3
                }
            }
            HEADING_UP => {
                if s[0] == e[0] {
                    4
                } else {
                    2
                }
            }
            HEADING_DOWN => {
                if s[1] <= e[1] {
                    4
                } else if s[0] == e[0] {
                    0
                } else {
                    2
                }
            }
            HEADING_LEFT => {
                if s[1] < e[1] && s[0] > e[0] {
                    1
                } else {
                    3
                }
            }
            _ => 0,
        },
        _ => 0,
    };
    f64::from(n)
}

/// `getNeighbors([col, row], grid)` (`elbowArrow.ts`): up, right, down, left.
fn get_neighbors([col, row]: [isize; 2], grid: &Grid) -> [Option<usize>; 4] {
    [
        grid_node_from_addr([col, row - 1], grid),
        grid_node_from_addr([col + 1, row], grid),
        grid_node_from_addr([col, row + 1], grid),
        grid_node_from_addr([col - 1, row], grid),
    ]
}

/// `gridNodeFromAddr([col, row], grid)` (`elbowArrow.ts`).
fn grid_node_from_addr([col, row]: [isize; 2], grid: &Grid) -> Option<usize> {
    if col < 0 || col >= grid.col || row < 0 || row >= grid.row {
        return None;
    }
    let i = (row * grid.col + col) as usize;
    (i < grid.data.len()).then_some(i)
}

/// `pointToGridNode(point, grid)` (`elbowArrow.ts`): the node exactly at
/// `point`, if any.
fn point_to_grid_node(point: Point, grid: &Grid) -> Option<usize> {
    for col in 0..grid.col {
        for row in 0..grid.row {
            if let Some(candidate) = grid_node_from_addr([col, row], grid) {
                let pos = grid.data[candidate].pos;
                if point[0] == pos[0] && point[1] == pos[1] {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// `commonAABB(aabbs)` (`elbowArrow.ts`).
fn common_aabb(aabbs: &[Bounds]) -> Bounds {
    [
        js_min_n(&aabbs.iter().map(|b| b[0]).collect::<Vec<_>>()),
        js_min_n(&aabbs.iter().map(|b| b[1]).collect::<Vec<_>>()),
        js_max_n(&aabbs.iter().map(|b| b[2]).collect::<Vec<_>>()),
        js_max_n(&aabbs.iter().map(|b| b[3]).collect::<Vec<_>>()),
    ]
}

/// `getBindableElementForId(id, elementsMap)` (`elbowArrow.ts`).
fn get_bindable_element_for_id<'a>(id: &str, elements_map: ElementsMap<'a>) -> Option<&'a Element> {
    elements_map
        .get(id)
        .filter(|e| is_bindable_element(e, true))
}

/// `normalizeArrowElementUpdate(global, nextFixedSegments, startIsSpecial,
/// endIsSpecial)` (`elbowArrow.ts`): the update putting the arrow at the
/// global points (`x`/`y` at the first), with its size.
///
/// `next_fixed_segments` of `None` is `null`/`undefined`; empty becomes
/// `null`. Returns `None` for no points (upstream throws).
fn normalize_arrow_element_update(
    global: &[Point],
    next_fixed_segments: Option<Vec<FixedSegment>>,
    start_is_special: Option<Option<bool>>,
    end_is_special: Option<Option<bool>>,
) -> Option<ElbowArrowUpdate> {
    let [offset_x, offset_y] = *global.first()?;
    // `pointTranslate(p, vectorScale(vectorFromPoint(global[0]), -1))`
    let points: Vec<Point> = global
        .iter()
        .map(|p| [p[0] + -(offset_x - 0.0), p[1] + -(offset_y - 0.0)])
        .collect();

    // NOTE (mtolmacs): upstream logs an error here when the normalization
    // creates an overly large arrow (beyond MAX_POS).

    let points: Vec<Point> = points
        .iter()
        .map(|&[x, y]| [clamp(x, -MAX_POS, MAX_POS), clamp(y, -MAX_POS, MAX_POS)])
        .collect();
    let (width, height) = size_from_points(&points);

    Some(ElbowArrowUpdate {
        x: Some(clamp(offset_x, -MAX_POS, MAX_POS)),
        y: Some(clamp(offset_y, -MAX_POS, MAX_POS)),
        fixed_segments: Some(next_fixed_segments.filter(|s| !s.is_empty())),
        width: Some(width),
        height: Some(height),
        points: Some(points),
        start_is_special,
        end_is_special,
    })
}

/// `getElbowArrowCornerPoints(points)` (`elbowArrow.ts`): drops the points
/// between collinear segments.
fn get_elbow_arrow_corner_points(points: Vec<Point>) -> Vec<Point> {
    if points.len() > 1 {
        let mut previous_horizontal =
            (points[0][1] - points[1][1]).abs() < (points[0][0] - points[1][0]).abs();
        let n = points.len();
        return points
            .iter()
            .enumerate()
            .filter(|&(idx, p)| {
                // The very first and last points are always kept
                if idx == 0 || idx == n - 1 {
                    return true;
                }
                let next = points[idx + 1];
                let next_horizontal = (p[1] - next[1]).abs() < (p[0] - next[0]).abs();
                if previous_horizontal == next_horizontal {
                    previous_horizontal = next_horizontal;
                    return false;
                }
                previous_horizontal = next_horizontal;
                true
            })
            .map(|(_, p)| *p)
            .collect();
    }
    points
}

/// `removeElbowArrowShortSegments(points)` (`elbowArrow.ts`).
fn remove_elbow_arrow_short_segments(points: Vec<Point>) -> Vec<Point> {
    if points.len() >= 4 {
        let n = points.len();
        return points
            .iter()
            .enumerate()
            .filter(|&(idx, &p)| {
                if idx == 0 || idx == n - 1 {
                    return true;
                }
                let prev = points[idx - 1];
                let prev_dist = point_distance(prev, p);
                prev_dist > DEDUP_TRESHOLD
            })
            .map(|(_, p)| *p)
            .collect();
    }
    points
}

/// `neighborIndexToHeading(idx)` (`elbowArrow.ts`).
fn neighbor_index_to_heading(idx: usize) -> Heading {
    match idx {
        0 => HEADING_UP,
        1 => HEADING_RIGHT,
        2 => HEADING_DOWN,
        _ => HEADING_LEFT,
    }
}

/// `getGlobalPoint(arrow, startOrEnd, fixedPointRatio, initialPoint, zoom,
/// element, elementsMap, isDragging)` (`elbowArrow.ts`), not dragging: the
/// bound end's fixed point, or where the end is.
fn get_global_point(
    fixed_point_ratio: Option<Point>,
    initial_point: Point,
    element: Option<&Element>,
    elements_map: ElementsMap<'_>,
) -> Point {
    match element {
        Some(element) => get_global_fixed_point_for_bindable_element(
            // `fixedPointRatio || [0, 0]`
            fixed_point_ratio.unwrap_or([0.0, 0.0]),
            element,
            elements_map,
        ),
        None => initial_point,
    }
}

/// `getBindPointHeading(p, otherPoint, hoveredElement, elementsMap, zoom)`
/// (`elbowArrow.ts`).
fn get_bind_point_heading(
    p: Point,
    other_point: Point,
    hovered_element: Option<&Element>,
    elements_map: ElementsMap<'_>,
    zoom: Option<f64>,
) -> Heading {
    super::binding::get_heading_for_elbow_arrow_snap(
        p,
        other_point,
        hovered_element,
        hovered_element.map(|e| {
            let d = distance_to_element(e, elements_map, p);
            aabb_for_element(e, elements_map, Some([d, d, d, d]))
        }),
        p,
        elements_map,
        zoom,
    )
}

/// `validateElbowPoints(points, tolerance)` (`elbowArrow.ts`): every segment
/// is (nearly) horizontal or vertical.
pub fn validate_elbow_points(points: &[Point], tolerance: f64) -> bool {
    points
        .windows(2)
        .all(|w| (w[1][0] - w[0][0]).abs() < tolerance || (w[1][1] - w[0][1]).abs() < tolerance)
}

/// [`validate_elbow_points`] with upstream's default tolerance.
pub fn validate_elbow_points_default(points: &[Point]) -> bool {
    validate_elbow_points(points, DEDUP_TRESHOLD)
}
