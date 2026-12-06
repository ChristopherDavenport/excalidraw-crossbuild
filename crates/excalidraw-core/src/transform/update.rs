//! Partial element updates with upstream's change detection.
//!
//! Upstream passes `updates` objects to `mutateElement` (in place) and
//! `newElementWith` (a copy). Both skip keys whose value is `undefined` and
//! primitives equal to the current value, and both count *any* object or
//! array value as a change (with exceptions in `mutateElement` for
//! `groupIds`, `scale` and `points`), which bumps the version even when the
//! value is structurally equal. [`Updates`] is such an object, keyed by the
//! JSON property names, so call sites read like upstream's.

use serde_json::{json, Value};

use crate::env::Env;
use crate::json::number;
use crate::model::{Binding, BoundElement, Element, JsonMap, Point};
use crate::mutate::{bump_version, mutate_element_json, scene_mutate_element};

/// An upstream `ElementUpdate`: JSON property name → value. Keys that
/// upstream would set to `undefined` are simply left out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Updates(pub JsonMap);

impl Updates {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(mut self, key: &str, value: Value) -> Self {
        self.0.insert(key.to_owned(), value);
        self
    }

    pub fn num(self, key: &str, value: f64) -> Self {
        self.set(key, number(value))
    }

    /// `key: value ?? undefined`.
    pub fn opt_num(self, key: &str, value: Option<f64>) -> Self {
        match value {
            Some(v) => self.num(key, v),
            None => self,
        }
    }

    pub fn str(self, key: &str, value: &str) -> Self {
        self.set(key, Value::String(value.to_owned()))
    }

    pub fn bool(self, key: &str, value: bool) -> Self {
        self.set(key, Value::Bool(value))
    }

    pub fn null(self, key: &str) -> Self {
        self.set(key, Value::Null)
    }

    /// A `[number, number]` value (`scale`, `fixedPoint`).
    pub fn pair(self, key: &str, value: [f64; 2]) -> Self {
        self.set(key, json!([number(value[0]), number(value[1])]))
    }

    pub fn points(self, key: &str, points: &[Point]) -> Self {
        self.set(key, points_json(points))
    }

    /// Merges `other` over `self` (`{...self, ...other}`).
    pub fn merge(mut self, other: Updates) -> Self {
        for (k, v) in other.0 {
            self.0.insert(k, v);
        }
        self
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

pub(crate) fn points_json(points: &[Point]) -> Value {
    Value::Array(
        points
            .iter()
            .map(|p| json!([number(p[0]), number(p[1])]))
            .collect(),
    )
}

pub(crate) fn binding_json(binding: &Binding) -> Value {
    let mut m = binding.extra.clone();
    m.insert(
        "elementId".into(),
        Value::String(binding.element_id.clone()),
    );
    m.insert(
        "fixedPoint".into(),
        points_json(&[binding.fixed_point])[0].clone(),
    );
    m.insert(
        "mode".into(),
        Value::String(binding.mode.as_str().to_owned()),
    );
    Value::Object(m)
}

pub(crate) fn bound_elements_json(list: &[BoundElement]) -> Value {
    Value::Array(
        list.iter()
            .map(|b| json!({ "id": b.id, "type": b.kind.as_str() }))
            .collect(),
    )
}

/// `scene.mutateElement(element, updates)` (`mutateElement.ts`) on
/// `elements[index]`: [`mutate`], routing elbow arrows (when the update has
/// `points` or `fixedSegments`, or is empty) among the scene's non-deleted
/// elements.
pub fn mutate_in_scene(
    elements: &mut [Element],
    index: usize,
    env: &mut dyn Env,
    updates: &Updates,
) -> bool {
    if updates.is_empty() && !elements[index].is_elbow_arrow() {
        return false;
    }
    scene_mutate_element(elements, index, env, &updates.0).unwrap_or(false)
}

/// `mutateElement(element, elementsMap, updates)` (`mutateElement.ts`):
/// applies `updates` in place with upstream's change detection, bumping the
/// version if anything changed.
///
/// Elbow arrows are only normalized here, as with an empty `elementsMap`;
/// use [`mutate_in_scene`] to route them.
pub fn mutate(element: &mut Element, env: &mut dyn Env, updates: &Updates) -> bool {
    if updates.is_empty() {
        return false;
    }
    // A decode error means a value of the wrong type for a known field
    // (e.g. a non-finite number written as `null`); upstream would store it,
    // we leave the element as it is.
    mutate_element_json(element, env, &updates.0).unwrap_or(false)
}

/// `newElementWith(element, updates, force)` (`mutateElement.ts`): upstream
/// returns a changed copy; we change the element in place. Any object or
/// array value counts as a change; `points` do not resize the element.
/// A `version` or `versionNonce` in `updates` replaces the automatic bump.
/// Returns whether the element changed.
pub fn new_element_with(
    element: &mut Element,
    env: &mut dyn Env,
    updates: &Updates,
    force: bool,
) -> bool {
    let Value::Object(mut current) = element.to_json() else {
        unreachable!("elements encode to objects")
    };
    let did_change = updates.0.iter().any(|(key, value)| match value {
        Value::Array(_) | Value::Object(_) => true,
        v => !current.get(key).is_some_and(|prev| js_strict_eq(prev, v)),
    });
    if !did_change && !force {
        return false;
    }
    for (key, value) in &updates.0 {
        current.insert(key.clone(), value.clone());
    }
    if let Ok(next) = Element::from_json(Value::Object(current)) {
        *element = next;
    }
    // `version: updates.version ?? element.version + 1`,
    // `versionNonce: updates.versionNonce ?? randomInteger()`
    match updates.0.get("version").and_then(Value::as_i64) {
        Some(version) => {
            element.version = version;
            element.version_nonce = match updates.0.get("versionNonce").and_then(Value::as_i64) {
                Some(nonce) => nonce,
                None => env.random_integer(),
            };
            element.updated = env.now_ms();
        }
        None => match updates.0.get("versionNonce").and_then(Value::as_i64) {
            Some(nonce) => {
                element.version += 1;
                element.version_nonce = nonce;
                element.updated = env.now_ms();
            }
            None => bump_version(element, env, None),
        },
    }
    true
}

/// [`new_element_with`] on a copy, as upstream returns one: `element`
/// itself (unchanged) when nothing changed and `force` is false.
pub fn new_element_with_copy(
    element: &Element,
    env: &mut dyn Env,
    updates: &Updates,
    force: bool,
) -> Element {
    let mut copy = element.clone();
    new_element_with(&mut copy, env, updates, force);
    copy
}

/// JS `===` on JSON primitives.
fn js_strict_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(_) | Value::Object(_), _) | (_, Value::Array(_) | Value::Object(_)) => false,
        _ => a == b,
    }
}

/// `scene.mutateElement(element, { boundElements })` with a new array: an
/// array value always counts as a change upstream.
pub(crate) fn set_bound_elements(
    element: &mut Element,
    env: &mut dyn Env,
    list: Option<Vec<BoundElement>>,
) {
    let value = match &list {
        Some(l) => bound_elements_json(l),
        // `boundElements?.filter(...)` on `null` is `undefined`: no update
        None => return,
    };
    mutate(element, env, &Updates::new().set("boundElements", value));
}
