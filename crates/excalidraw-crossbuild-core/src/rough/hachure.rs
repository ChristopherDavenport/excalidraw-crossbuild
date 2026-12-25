//! Port of `packages/sloppy/src/hachure.ts` (the `hachure-fill` package):
//! scan-line hachure lines for a set of polygons.
//!
//! Ported from hachure-fill@0.5.2 (src/hachure.ts): https://github.com/pshihn/hachure-fill/blob/80e47ba/src/hachure.ts
//! MIT License, Copyright (c) 2023 Preet Shihn. See LICENSE.

use std::cmp::Ordering;
use std::f64::consts::PI;

use super::core::Point;
use super::geometry::Line;
use super::jsmath;

#[derive(Clone, Copy, Debug)]
struct EdgeEntry {
    ymin: f64,
    ymax: f64,
    x: f64,
    islope: f64,
}

/// `rotatePoints` in `hachure.ts`: rotates in place.
fn rotate_points<'a>(points: impl Iterator<Item = &'a mut Point>, center: Point, degrees: f64) {
    let [cx, cy] = center;
    let angle = (PI / 180.0) * degrees;
    let cos = jsmath::cos(angle);
    let sin = jsmath::sin(angle);
    for p in points {
        let [x, y] = *p;
        p[0] = (x - cx) * cos - (y - cy) * sin + cx;
        p[1] = (x - cx) * sin + (y - cy) * cos + cy;
    }
}

/// `rotateLines` in `hachure.ts`.
fn rotate_lines(lines: &mut [Line], center: Point, degrees: f64) {
    rotate_points(lines.iter_mut().flat_map(|l| l.iter_mut()), center, degrees);
}

fn are_same_points(p1: Point, p2: Point) -> bool {
    p1[0] == p2[0] && p1[1] == p2[1]
}

/// A stable merge sort that, unlike `slice::sort_by`, never panics on a
/// comparator that is not a total order (upstream's comparators are not,
/// for NaN coordinates). For a consistent comparator any stable sort gives
/// the same result as V8's `Array.prototype.sort`.
pub(crate) fn stable_sort<T: Clone>(v: &mut Vec<T>, cmp: &impl Fn(&T, &T) -> Ordering) {
    if v.len() < 2 {
        return;
    }
    let mut right = v.split_off(v.len() / 2);
    stable_sort(v, cmp);
    stable_sort(&mut right, cmp);
    let left = std::mem::take(v);
    v.reserve(left.len() + right.len());
    let (mut i, mut j) = (0, 0);
    while i < left.len() && j < right.len() {
        if cmp(&right[j], &left[i]) == Ordering::Less {
            v.push(right[j].clone());
            j += 1;
        } else {
            v.push(left[i].clone());
            i += 1;
        }
    }
    v.extend_from_slice(&left[i..]);
    v.extend_from_slice(&right[j..]);
}

fn ordering(r: f64) -> Ordering {
    if r < 0.0 {
        Ordering::Less
    } else if r > 0.0 {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

/// `hachureLines` in `hachure.ts`, for a list of polygons. Like upstream it
/// rotates the polygons' points in place and back, leaving float drift.
pub fn hachure_lines(
    polygon_list: &mut [Vec<Point>],
    hachure_gap: f64,
    hachure_angle: f64,
    hachure_step_offset: f64,
) -> Vec<Line> {
    let angle = hachure_angle;
    let gap = jsmath::max(hachure_gap, 0.1);
    let rotation_center: Point = [0.0, 0.0];
    let rotate = angle != 0.0 && !angle.is_nan();
    if rotate {
        for polygon in polygon_list.iter_mut() {
            rotate_points(polygon.iter_mut(), rotation_center, angle);
        }
    }
    let mut lines = straight_hachure_lines(polygon_list, gap, hachure_step_offset);
    if rotate {
        for polygon in polygon_list.iter_mut() {
            rotate_points(polygon.iter_mut(), rotation_center, -angle);
        }
        rotate_lines(&mut lines, rotation_center, -angle);
    }
    lines
}

/// `straightHachureLines` in `hachure.ts`.
fn straight_hachure_lines(
    polygons: &[Vec<Point>],
    gap: f64,
    hachure_step_offset: f64,
) -> Vec<Line> {
    let mut vertex_array: Vec<Vec<Point>> = Vec::new();
    for polygon in polygons {
        // DEVIATION: upstream throws on an empty polygon (`vertices[0][0]`)
        if polygon.is_empty() {
            continue;
        }
        let mut vertices = polygon.clone();
        if !are_same_points(vertices[0], vertices[vertices.len() - 1]) {
            vertices.push([vertices[0][0], vertices[0][1]]);
        }
        if vertices.len() > 2 {
            vertex_array.push(vertices);
        }
    }

    let mut lines: Vec<Line> = Vec::new();
    let gap = jsmath::max(gap, 0.1);

    let mut edges: Vec<EdgeEntry> = Vec::new();
    for vertices in &vertex_array {
        for i in 0..vertices.len() - 1 {
            let p1 = vertices[i];
            let p2 = vertices[i + 1];
            if p1[1] != p2[1] {
                let ymin = jsmath::min(p1[1], p2[1]);
                edges.push(EdgeEntry {
                    ymin,
                    ymax: jsmath::max(p1[1], p2[1]),
                    x: if ymin == p1[1] { p1[0] } else { p2[0] },
                    islope: (p2[0] - p1[0]) / (p2[1] - p1[1]),
                });
            }
        }
    }

    stable_sort(&mut edges, &|e1: &EdgeEntry, e2: &EdgeEntry| {
        if e1.ymin < e2.ymin {
            return Ordering::Less;
        }
        if e1.ymin > e2.ymin {
            return Ordering::Greater;
        }
        if e1.x < e2.x {
            return Ordering::Less;
        }
        if e1.x > e2.x {
            return Ordering::Greater;
        }
        if e1.ymax == e2.ymax {
            return Ordering::Equal;
        }
        ordering((e1.ymax - e2.ymax) / (e1.ymax - e2.ymax).abs())
    });
    if edges.is_empty() {
        return lines;
    }

    // `ActiveEdgeEntry.s` is never read, so only the edges are kept
    let mut active_edges: Vec<EdgeEntry> = Vec::new();
    let mut y = edges[0].ymin;
    let mut iteration = 0.0f64;
    while !active_edges.is_empty() || !edges.is_empty() {
        if !edges.is_empty() {
            let mut ix: isize = -1;
            for (i, e) in edges.iter().enumerate() {
                if e.ymin > y {
                    break;
                }
                ix = i as isize;
            }
            let removed: Vec<EdgeEntry> = edges.drain(0..(ix + 1) as usize).collect();
            active_edges.extend(removed);
        }
        // `!(a <= b)` keeps edges with a NaN ymax, as upstream's filter does
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        active_edges.retain(|ae| !(ae.ymax <= y));
        stable_sort(&mut active_edges, &|a1: &EdgeEntry, a2: &EdgeEntry| {
            if a1.x == a2.x {
                return Ordering::Equal;
            }
            ordering((a1.x - a2.x) / (a1.x - a2.x).abs())
        });

        // fill between the edges
        if (hachure_step_offset != 1.0 || iteration % gap == 0.0) && active_edges.len() > 1 {
            let mut i = 0;
            while i < active_edges.len() {
                let nexti = i + 1;
                if nexti >= active_edges.len() {
                    break;
                }
                let ce = active_edges[i];
                let ne = active_edges[nexti];
                lines.push([[jsmath::round(ce.x), y], [jsmath::round(ne.x), y]]);
                i += 2;
            }
        }
        y += hachure_step_offset;
        for ae in active_edges.iter_mut() {
            ae.x += hachure_step_offset * ae.islope;
        }
        iteration += 1.0;
    }
    lines
}
