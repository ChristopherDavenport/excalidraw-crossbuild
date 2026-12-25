//! The edit primitive. Port of `packages/element/src/mutateElement.ts`.
//!
//! Every change to an element goes through [`mutate_element`] (in place) or
//! [`bump_version`]; together they keep `version`, `versionNonce` and
//! `updated` behaving as upstream does, which is what collaboration and
//! [`crate::reconcile`] depend on.

use serde_json::Value;

use crate::env::Env;
use crate::geometry::elbow_arrow::{
    update_elbow_arrow_points_with_options, ElbowArrowOptions, ElbowArrowPointsUpdates,
};
use crate::geometry::ElementsMap;
use crate::json::number;
use crate::model::{
    parse_binding, parse_fixed_segments, parse_point, DecodeError, Element, JsonMap, Point,
};

/// Apply `f` to `element`. If anything changed, bump `version`, draw a new
/// `versionNonce` and set `updated`; returns whether it changed.
///
/// Like upstream, when `points` change the element's `width`/`height` are
/// recomputed from them (`getSizeFromPoints`).
///
/// Change detection is structural, which differs from upstream in one way:
/// upstream counts any object/array update (e.g. `boundElements`, bindings)
/// as a change even if equal, and bumps the version. When porting a call
/// site that passes such a value and the golden tests show a missing bump,
/// use [`mutate_element_json`] or call [`bump_version`].
///
/// Elbow arrows are not re-routed here (upstream routes them when the update
/// has `points` or `fixedSegments`, or is empty): use
/// [`scene_mutate_element`] (or [`mutate_element_json_with_map`]) for those
/// updates.
pub fn mutate_element(
    element: &mut Element,
    env: &mut dyn Env,
    f: impl FnOnce(&mut Element),
) -> bool {
    let before = element.clone();
    f(element);

    let points_changed = before.points() != element.points();
    if points_changed {
        if let Some(points) = element.points() {
            let (w, h) = size_from_points(points);
            // Upstream spreads the computed size *under* the caller's updates,
            // so an explicit width/height in the same edit wins.
            if element.width == before.width {
                element.width = w;
            }
            if element.height == before.height {
                element.height = h;
            }
        }
    }

    if *element == before {
        return false;
    }
    // Callers may set these explicitly (upstream: `updates.version ?? ...`).
    if element.version == before.version {
        element.version += 1;
    }
    if element.version_nonce == before.version_nonce {
        element.version_nonce = env.random_integer();
    }
    element.updated = env.now_ms();
    true
}

/// Exact port of `mutateElement(element, elementsMap, updates)` for a JS-style
/// partial update (`updates` uses the JSON property names). This is the
/// primitive to expose to callers that think in upstream terms (FFI, golden
/// tests).
///
/// Change detection follows upstream precisely:
/// - primitives (and `null`) are skipped when equal (numbers compared numerically);
/// - `scale` is compared component-wise;
/// - `points` of equal length are compared ignoring `points[0]`;
/// - any other object or array value (including `groupIds`) always counts as
///   a change, because upstream compares those by reference.
///
/// If `points` is given, `width`/`height` from `getSizeFromPoints` are applied
/// first, then the caller's keys (so an explicit `width` wins). `version` and
/// `versionNonce` in `updates` override the automatic bump.
///
/// On a decode error (an update with the wrong type for a known field) the
/// element is left unchanged.
///
/// Elbow arrows are routed as by `mutateElement` with an empty
/// `elementsMap` (their points are only normalized, bindings are not
/// followed); see [`mutate_element_json_with_map`] to route them in a scene.
pub fn mutate_element_json(
    element: &mut Element,
    env: &mut dyn Env,
    updates: &JsonMap,
) -> Result<bool, DecodeError> {
    mutate_element_json_with_map(element, ElementsMap::new(&[]), env, updates)
}

/// `mutateElement(element, elementsMap, updates)`: [`mutate_element_json`]
/// with the scene's elements, which routes elbow arrows
/// (`updateElbowArrowPoints`) when the update has `points` or
/// `fixedSegments`, or is empty (normalization). `elements_map` is
/// `scene.getNonDeletedElementsMap()`; `element` must not be borrowed from
/// it (pass a copy, see [`scene_mutate_element`]).
///
/// The routing sets `angle: 0`, `x`, `y`, `width`, `height`, `points`,
/// `fixedSegments` and `startIsSpecial`/`endIsSpecial` as upstream does.
/// [`mutate_element_json_with_map_options`] passes `mutateElement`'s
/// interactive options (an elbow arrow end being dragged) on to the routing.
pub fn mutate_element_json_with_map(
    element: &mut Element,
    elements_map: ElementsMap<'_>,
    env: &mut dyn Env,
    updates: &JsonMap,
) -> Result<bool, DecodeError> {
    mutate_element_json_with_map_options(
        element,
        elements_map,
        env,
        updates,
        &ElbowArrowOptions::default(),
    )
}

/// `mutateElement(element, elementsMap, updates, options)`:
/// [`mutate_element_json_with_map`] with the options the elbow arrow
/// routing reads while an end is dragged.
pub fn mutate_element_json_with_map_options(
    element: &mut Element,
    elements_map: ElementsMap<'_>,
    env: &mut dyn Env,
    updates: &JsonMap,
    options: &ElbowArrowOptions,
) -> Result<bool, DecodeError> {
    let Value::Object(mut current) = element.to_json() else {
        unreachable!("elements encode to objects")
    };

    let mut effective = JsonMap::new();
    let routes = element.is_elbow_arrow()
        && (updates.is_empty() // normalization case
            || updates.contains_key("points") // repositioning
            || updates.contains_key("fixedSegments")); // segment fixing
    if routes {
        let routed = update_elbow_arrow_points_with_options(
            &{
                let mut arrow = element.clone();
                // `x: updates.x ?? element.x`
                if let Some(x) = updates.get("x").and_then(Value::as_f64) {
                    arrow.x = x;
                }
                if let Some(y) = updates.get("y").and_then(Value::as_f64) {
                    arrow.y = y;
                }
                arrow
            },
            elements_map,
            &elbow_arrow_points_updates(updates),
            options,
        );
        effective = updates.clone();
        effective.insert("angle".into(), number(0.0));
        routed.write_json(&mut effective);
    } else {
        if let Some(points) = updates.get("points").and_then(Value::as_array) {
            let pts: Vec<Point> = points
                .iter()
                .filter_map(|p| Some([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?]))
                .collect();
            let (w, h) = size_from_points(&pts);
            effective.insert("width".into(), number(w));
            effective.insert("height".into(), number(h));
        }
        for (k, v) in updates {
            effective.insert(k.clone(), v.clone());
        }
    }

    let mut did_change = false;
    for (key, value) in &effective {
        let prev = current.get(key);
        let skip = match (key.as_str(), value) {
            ("scale", Value::Array(next)) => prev.and_then(Value::as_array).is_some_and(|p| {
                p.len() == 2 && next.len() == 2 && js_eq(&p[0], &next[0]) && js_eq(&p[1], &next[1])
            }),
            ("points", Value::Array(next)) => prev.and_then(Value::as_array).is_some_and(|p| {
                p.len() == next.len() && (1..p.len()).all(|i| point_eq(&p[i], &next[i]))
            }),
            (_, Value::Array(_) | Value::Object(_)) => false,
            (_, v) => prev.is_some_and(|p| js_eq(p, v)),
        };
        if skip {
            continue;
        }
        current.insert(key.clone(), value.clone());
        did_change = true;
    }

    if !did_change {
        return Ok(false);
    }

    let mut next = Element::from_json(Value::Object(current))?;
    next.version = match updates.get("version").and_then(Value::as_i64) {
        Some(v) => v,
        None => element.version + 1,
    };
    next.version_nonce = match updates.get("versionNonce").and_then(Value::as_i64) {
        Some(v) => v,
        None => env.random_integer(),
    };
    next.updated = env.now_ms();
    *element = next;
    Ok(true)
}

/// `scene.mutateElement(element, updates)` (`Scene.ts`): mutates
/// `elements[index]` with [`mutate_element_json_with_map`], the elements map
/// being the scene's non-deleted elements.
pub fn scene_mutate_element(
    elements: &mut [Element],
    index: usize,
    env: &mut dyn Env,
    updates: &JsonMap,
) -> Result<bool, DecodeError> {
    scene_mutate_element_with_options(elements, index, env, updates, &ElbowArrowOptions::default())
}

/// [`scene_mutate_element`] with `mutateElement`'s options (see
/// [`mutate_element_json_with_map_options`]).
pub fn scene_mutate_element_with_options(
    elements: &mut [Element],
    index: usize,
    env: &mut dyn Env,
    updates: &JsonMap,
    options: &ElbowArrowOptions,
) -> Result<bool, DecodeError> {
    let mut element = elements[index].clone();
    let changed = mutate_element_json_with_map_options(
        &mut element,
        ElementsMap::non_deleted(elements),
        env,
        updates,
        options,
    )?;
    elements[index] = element;
    Ok(changed)
}

/// The keys of a JSON update that `updateElbowArrowPoints` reads.
fn elbow_arrow_points_updates(updates: &JsonMap) -> ElbowArrowPointsUpdates {
    let binding = |key: &str| {
        updates
            .get(key)
            .map(|v| v.as_object().and_then(|m| parse_binding(m.clone())))
    };
    ElbowArrowPointsUpdates {
        points: updates.get("points").and_then(|v| {
            v.as_array()?
                .iter()
                .map(parse_point)
                .collect::<Option<Vec<_>>>()
        }),
        fixed_segments: updates
            .get("fixedSegments")
            .map(|v| parse_fixed_segments(v.clone())),
        start_binding: binding("startBinding"),
        end_binding: binding("endBinding"),
        // a JSON update's objects are never the element's own
        start_binding_is_arrows: false,
        end_binding_is_arrows: false,
        has_other_keys: updates.keys().any(|k| {
            !matches!(
                k.as_str(),
                "points" | "fixedSegments" | "startBinding" | "endBinding"
            )
        }),
    }
}

/// JS `===` on JSON primitives (numbers compared as f64).
fn js_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(_) | Value::Object(_), _) | (_, Value::Array(_) | Value::Object(_)) => false,
        _ => a == b,
    }
}

fn point_eq(a: &Value, b: &Value) -> bool {
    match (a.as_array(), b.as_array()) {
        (Some(a), Some(b)) => {
            a.len() >= 2 && b.len() >= 2 && js_eq(&a[0], &b[0]) && js_eq(&a[1], &b[1])
        }
        _ => false,
    }
}

/// `bumpVersion`: `version = (version ?? element.version) + 1`, new nonce,
/// new `updated`, without any other change.
pub fn bump_version(element: &mut Element, env: &mut dyn Env, version: Option<i64>) {
    element.version = version.unwrap_or(element.version) + 1;
    element.version_nonce = env.random_integer();
    element.updated = env.now_ms();
}

/// `getSizeFromPoints`: extent of the points.
pub fn size_from_points(points: &[Point]) -> (f64, f64) {
    if points.is_empty() {
        return (0.0, 0.0);
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for p in points {
        min_x = min_x.min(p[0]);
        min_y = min_y.min(p[1]);
        max_x = max_x.max(p[0]);
        max_y = max_y.max(p[1]);
    }
    (max_x - min_x, max_y - min_y)
}
