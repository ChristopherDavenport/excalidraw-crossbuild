//! Port of `packages/history/src/deltaBase.ts`: [`Delta`], the difference
//! between two objects, and the comparisons the deltas are built on.
//!
//! Objects are JSON maps keyed by upstream's property names. JS compares
//! nested objects by reference; here two values are taken to be *distinct*
//! objects unless the caller says a property holds the same reference on
//! both sides (see [`SameRef`]). For distinct objects JS's
//! `isShallowEqual` reduces to [`is_shallow_equal`].

use serde_json::Value;

use super::js_key_order;
use super::types::truthy;
use crate::model::JsonMap;

/// The joins of `distinctKeysIterator`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Left,
    Right,
    Inner,
    Full,
}

/// Which side of a delta a modifier is applied to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartialType {
    Deleted,
    Inserted,
}

/// Whether a property holds the same JS object on both sides of a
/// comparison (properties not changed since the two objects were split).
/// `postProcess(deleted, inserted)` of `Delta.calculate`.
pub type PostProcess<'a> = &'a dyn Fn(&mut JsonMap, &mut JsonMap);

pub type SameRef<'a> = &'a dyn Fn(&str) -> bool;

/// Every nested object is distinct (deep copies).
pub fn distinct(_: &str) -> bool {
    false
}

/// `Delta<T>` (`deltaBase.ts`): `deleted` holds the previous values of the
/// changed properties, `inserted` the next ones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Delta {
    pub deleted: JsonMap,
    pub inserted: JsonMap,
}

impl Delta {
    /// `Delta.create(deleted, inserted)` without a modifier.
    pub fn new(deleted: JsonMap, inserted: JsonMap) -> Self {
        Self { deleted, inserted }
    }

    /// `Delta.create(deleted, inserted, modifier, modifierOptions)`: applies
    /// `modifier` to both partials, or only to the one `options` names.
    pub fn create(
        deleted: JsonMap,
        inserted: JsonMap,
        modifier: &mut dyn FnMut(JsonMap, PartialType) -> JsonMap,
        options: Option<PartialType>,
    ) -> Self {
        let deleted = if options != Some(PartialType::Inserted) {
            modifier(deleted, PartialType::Deleted)
        } else {
            deleted
        };
        let inserted = if options != Some(PartialType::Deleted) {
            modifier(inserted, PartialType::Inserted)
        } else {
            inserted
        };
        Self { deleted, inserted }
    }

    /// `Delta.calculate(prevObject, nextObject, modifier, postProcess)`.
    /// Upstream returns an empty delta when both are the same object; the
    /// callers check that.
    pub fn calculate(
        prev: &JsonMap,
        next: &JsonMap,
        same: SameRef<'_>,
        modifier: Option<&dyn Fn(JsonMap) -> JsonMap>,
        post_process: Option<PostProcess<'_>>,
    ) -> Self {
        let mut deleted = JsonMap::new();
        let mut inserted = JsonMap::new();
        for key in get_differences(prev, next, same) {
            insert_defined(&mut deleted, &key, prev.get(&key));
            insert_defined(&mut inserted, &key, next.get(&key));
        }
        if let Some(post_process) = post_process {
            post_process(&mut deleted, &mut inserted);
        }
        match modifier {
            Some(modifier) => Self::new(modifier(deleted), modifier(inserted)),
            None => Self::new(deleted, inserted),
        }
    }

    /// `Delta.empty()`.
    pub fn empty() -> Self {
        Self::default()
    }

    /// `Delta.isEmpty(delta)`.
    pub fn is_empty(&self) -> bool {
        self.deleted.is_empty() && self.inserted.is_empty()
    }

    /// `Delta.merge(delta1, delta2, delta3)`: spreads the partials in order.
    pub fn merge(d1: &Delta, d2: &Delta, d3: Option<&Delta>) -> Self {
        let mut deleted = d1.deleted.clone();
        let mut inserted = d1.inserted.clone();
        for d in std::iter::once(d2).chain(d3) {
            for (k, v) in &d.deleted {
                deleted.insert(k.clone(), v.clone());
            }
            for (k, v) in &d.inserted {
                inserted.insert(k.clone(), v.clone());
            }
        }
        Self::new(deleted, inserted)
    }
}

/// `partial[key] = value`, where an `undefined` value leaves the key out.
///
/// DEVIATION: upstream sets the key to `undefined` (it is then skipped by
/// `JSON.stringify` and by `Object.keys` checks only through its value);
/// a JSON map cannot hold `undefined`.
fn insert_defined(partial: &mut JsonMap, key: &str, value: Option<&Value>) {
    if let Some(value) = value {
        partial.insert(key.to_owned(), value.clone());
    }
}

/// `Delta.mergeObjects(prev, added, removed)`: `prev` without the keys of
/// `removed`, then `added` spread over it.
pub fn merge_objects(prev: &JsonMap, added: &JsonMap, removed: &JsonMap) -> JsonMap {
    let mut cloned = prev.clone();
    for key in removed.keys() {
        cloned.shift_remove(key);
    }
    for (k, v) in added {
        cloned.insert(k.clone(), v.clone());
    }
    cloned
}

/// `Delta.mergeArrays(prev, added, removed, predicate)`: the items keyed by
/// `group_by`, merged as objects, in JS key order.
pub fn merge_arrays(
    prev: &[Value],
    added: &[Value],
    removed: &[Value],
    group_by: fn(&Value) -> String,
) -> Vec<Value> {
    let merged = merge_objects(
        &array_to_object(prev, group_by),
        &array_to_object(added, group_by),
        &array_to_object(removed, group_by),
    );
    object_values(&merged)
}

/// `Object.values(object)`, in JS key order.
pub fn object_values(object: &JsonMap) -> Vec<Value> {
    js_key_order(object.keys())
        .into_iter()
        .map(|k| object[k.as_str()].clone())
        .collect()
}

/// `arrayToObject(array, groupBy)` (`common/src/utils.ts`).
pub fn array_to_object(array: &[Value], group_by: fn(&Value) -> String) -> JsonMap {
    let mut object = JsonMap::new();
    for value in array {
        object.insert(group_by(value), value.clone());
    }
    object
}

/// `(x) => x.id`.
pub fn by_id(value: &Value) -> String {
    match value.get("id") {
        Some(Value::String(s)) => s.clone(),
        Some(other) => js_to_string(other),
        None => "undefined".into(),
    }
}

/// `String(value)` for a JSON primitive.
fn js_to_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => crate::json::stringify(&Value::Number(n.clone()), 0),
        Value::Array(_) | Value::Object(_) => "[object Object]".into(),
    }
}

/// `Delta.diffObjects(deleted, inserted, property, setValue)`: reduces an
/// object-valued property of both partials to the keys that differ (with
/// `set_value` of their values), or removes it when nothing differs.
pub fn diff_objects(
    deleted: &mut JsonMap,
    inserted: &mut JsonMap,
    property: &str,
    set_value: fn(Option<&Value>) -> Value,
) {
    let d = deleted.get(property);
    let i = inserted.get(property);
    if !d.is_some_and(truthy) && !i.is_some_and(truthy) {
        return;
    }
    let is_object = |v: Option<&Value>| matches!(v, Some(Value::Object(_) | Value::Array(_)));
    if is_object(d) || is_object(i) {
        let as_object = |v: Option<&Value>| match v {
            Some(Value::Object(m)) => m.clone(),
            Some(Value::Array(a)) => a
                .iter()
                .enumerate()
                .map(|(i, v)| (i.to_string(), v.clone()))
                .collect(),
            _ => JsonMap::new(),
        };
        let deleted_object = as_object(d);
        let inserted_object = as_object(i);

        let deleted_differences: JsonMap =
            get_left_differences(&deleted_object, &inserted_object, &distinct)
                .into_iter()
                .map(|k| {
                    let v = set_value(deleted_object.get(&k));
                    (k, v)
                })
                .collect();
        let inserted_differences: JsonMap =
            get_right_differences(&deleted_object, &inserted_object, &distinct)
                .into_iter()
                .map(|k| {
                    let v = set_value(inserted_object.get(&k));
                    (k, v)
                })
                .collect();

        if !deleted_differences.is_empty() || !inserted_differences.is_empty() {
            deleted.insert(property.into(), Value::Object(deleted_differences));
            inserted.insert(property.into(), Value::Object(inserted_differences));
        } else {
            deleted.shift_remove(property);
            inserted.shift_remove(property);
        }
    } else if js_strict_eq(d, i) {
        deleted.shift_remove(property);
        inserted.shift_remove(property);
    }
}

/// `Delta.diffArrays(deleted, inserted, property, groupBy)`: reduces an
/// array-valued property of both partials to the items (keyed by
/// `group_by`) that differ, or removes it when nothing differs.
pub fn diff_arrays(
    deleted: &mut JsonMap,
    inserted: &mut JsonMap,
    property: &str,
    group_by: fn(&Value) -> String,
) {
    let d = deleted.get(property);
    let i = inserted.get(property);
    if !d.is_some_and(truthy) && !i.is_some_and(truthy) {
        return;
    }
    let as_array = |v: Option<&Value>| match v {
        Some(Value::Array(a)) => Some(a.clone()),
        _ => None,
    };
    let (da, ia) = (as_array(d), as_array(i));
    if da.is_none() && ia.is_none() {
        return;
    }
    let deleted_array = da.unwrap_or_default();
    let inserted_array = ia.unwrap_or_default();
    let deleted_object = array_to_object(&deleted_array, group_by);
    let inserted_object = array_to_object(&inserted_array, group_by);

    let deleted_differences = get_left_differences(&deleted_object, &inserted_object, &distinct);
    let inserted_differences = get_right_differences(&deleted_object, &inserted_object, &distinct);

    if !deleted_differences.is_empty() || !inserted_differences.is_empty() {
        let deleted_value: Vec<Value> = deleted_array
            .into_iter()
            .filter(|x| deleted_differences.contains(&group_by(x)))
            .collect();
        let inserted_value: Vec<Value> = inserted_array
            .into_iter()
            .filter(|x| inserted_differences.contains(&group_by(x)))
            .collect();
        deleted.insert(property.into(), Value::Array(deleted_value));
        inserted.insert(property.into(), Value::Array(inserted_value));
    } else {
        deleted.shift_remove(property);
        inserted.shift_remove(property);
    }
}

/// `Delta.isLeftDifferent(object1, object2)`.
pub fn is_left_different(o1: &JsonMap, o2: &JsonMap, same: SameRef<'_>) -> bool {
    !distinct_keys(Join::Left, o1, o2, false, same).is_empty()
}

/// `Delta.isRightDifferent(object1, object2)`.
pub fn is_right_different(o1: &JsonMap, o2: &JsonMap, same: SameRef<'_>) -> bool {
    !distinct_keys(Join::Right, o1, o2, false, same).is_empty()
}

/// `Delta.isInnerDifferent(object1, object2)`.
pub fn is_inner_different(o1: &JsonMap, o2: &JsonMap, same: SameRef<'_>) -> bool {
    !distinct_keys(Join::Inner, o1, o2, false, same).is_empty()
}

/// `Delta.isDifferent(object1, object2)`.
pub fn is_different(o1: &JsonMap, o2: &JsonMap, same: SameRef<'_>) -> bool {
    !distinct_keys(Join::Full, o1, o2, false, same).is_empty()
}

/// `Delta.getLeftDifferences(object1, object2)` (sorted).
pub fn get_left_differences(o1: &JsonMap, o2: &JsonMap, same: SameRef<'_>) -> Vec<String> {
    sorted(distinct_keys(Join::Left, o1, o2, false, same))
}

/// `Delta.getRightDifferences(object1, object2)` (sorted).
pub fn get_right_differences(o1: &JsonMap, o2: &JsonMap, same: SameRef<'_>) -> Vec<String> {
    sorted(distinct_keys(Join::Right, o1, o2, false, same))
}

/// `Delta.getInnerDifferences(object1, object2)` (sorted).
pub fn get_inner_differences(o1: &JsonMap, o2: &JsonMap, same: SameRef<'_>) -> Vec<String> {
    sorted(distinct_keys(Join::Inner, o1, o2, false, same))
}

/// `Delta.getDifferences(object1, object2)` (sorted).
pub fn get_differences(o1: &JsonMap, o2: &JsonMap, same: SameRef<'_>) -> Vec<String> {
    sorted(distinct_keys(Join::Full, o1, o2, false, same))
}

/// JS `Array.prototype.sort()` on strings: by UTF-16 code units.
fn sorted(mut keys: Vec<String>) -> Vec<String> {
    keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    keys
}

/// `Delta.distinctKeysIterator(join, object1, object2, skipShallowCompare)`:
/// the keys (of the join) whose values differ. Nested objects are compared
/// with [`is_shallow_equal`] unless `same` says the property holds one
/// object on both sides.
pub fn distinct_keys(
    join: Join,
    o1: &JsonMap,
    o2: &JsonMap,
    skip_shallow_compare: bool,
    same: SameRef<'_>,
) -> Vec<String> {
    let keys: Vec<&String> = match join {
        Join::Left => js_key_order(o1.keys()),
        Join::Right => js_key_order(o2.keys()),
        Join::Inner => js_key_order(o1.keys())
            .into_iter()
            .filter(|k| o2.contains_key(k.as_str()))
            .collect(),
        Join::Full => {
            let mut keys = js_key_order(o1.keys());
            keys.extend(
                js_key_order(o2.keys())
                    .into_iter()
                    .filter(|k| !o1.contains_key(k.as_str())),
            );
            keys
        }
    };

    let mut out = Vec::new();
    for key in keys {
        let v1 = o1.get(key.as_str());
        let v2 = o2.get(key.as_str());
        if values_identical(v1, v2, || same(key)) {
            continue;
        }
        if !skip_shallow_compare {
            if let (
                Some(a @ (Value::Object(_) | Value::Array(_))),
                Some(b @ (Value::Object(_) | Value::Array(_))),
            ) = (v1, v2)
            {
                if is_shallow_equal(a, b) {
                    continue;
                }
            }
        }
        out.push(key.clone());
    }
    out
}

/// `v1 === v2`, where containers are the same object only if `same()`.
fn values_identical(v1: Option<&Value>, v2: Option<&Value>, same: impl FnOnce() -> bool) -> bool {
    match (v1, v2) {
        (None, None) => true,
        (Some(a @ (Value::Object(_) | Value::Array(_))), Some(b)) if a == b => same(),
        _ => js_strict_eq(v1, v2),
    }
}

/// JS `===` between two (possibly `undefined`) values, containers being
/// distinct objects.
pub fn js_strict_eq(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => strict_eq(a, b),
        _ => false,
    }
}

fn strict_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(_) | Value::Object(_), _) | (_, Value::Array(_) | Value::Object(_)) => false,
        _ => a == b,
    }
}

/// `isShallowEqual(a, b)` (`common/src/utils.ts`) for two distinct objects:
/// same number of keys, and every value of `a` is `===` to `b`'s (nested
/// objects never are) or both are empty arrays.
pub fn is_shallow_equal(a: &Value, b: &Value) -> bool {
    let fallback = |x: &Value, y: &Value| match (x, y) {
        (Value::Array(x), Value::Array(y)) => x.is_empty() && y.is_empty(),
        _ => strict_eq(x, y),
    };
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| fallback(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| fallback(v, w)))
        }
        (Value::Array(x), Value::Object(y)) | (Value::Object(y), Value::Array(x)) => {
            x.is_empty() && y.is_empty()
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn map(v: Value) -> JsonMap {
        match v {
            Value::Object(m) => m,
            _ => panic!(),
        }
    }

    #[test]
    fn differences_follow_js_reference_semantics() {
        let a = map(
            json!({"x": 1, "g": ["a"], "p": [[0, 0]], "e": [], "b": {"id": "x", "fp": [0.5, 0.5]}}),
        );
        let b = map(
            json!({"x": 1, "g": ["a"], "p": [[0, 0]], "e": [], "b": {"id": "x", "fp": [0.5, 0.5]}}),
        );
        // nested non-empty containers of distinct objects always differ
        assert_eq!(get_differences(&a, &b, &distinct), ["b", "p"]);
        // unless they are the same object
        assert!(get_differences(&a, &b, &|_| true).is_empty());
    }

    #[test]
    fn merge_arrays_orders_like_object_values() {
        let prev = vec![json!({"id": "b"}), json!({"id": "2"})];
        let added = vec![json!({"id": "1"})];
        let merged = merge_arrays(&prev, &added, &[], by_id);
        let ids: Vec<String> = merged.iter().map(by_id).collect();
        assert_eq!(ids, ["1", "2", "b"]);
    }

    #[test]
    fn diff_objects_keeps_only_differences() {
        let mut deleted = map(json!({"selectedElementIds": {"A": true, "B": true}}));
        let mut inserted = map(json!({"selectedElementIds": {"B": true, "C": true}}));
        diff_objects(&mut deleted, &mut inserted, "selectedElementIds", |_| {
            json!(true)
        });
        assert_eq!(deleted, map(json!({"selectedElementIds": {"A": true}})));
        assert_eq!(inserted, map(json!({"selectedElementIds": {"C": true}})));
    }

    #[test]
    fn diff_arrays_keeps_only_differences() {
        let mut deleted = map(
            json!({"boundElements": [{"id": "a", "type": "arrow"}, {"id": "t", "type": "text"}]}),
        );
        let mut inserted = map(json!({"boundElements": [{"id": "t", "type": "text"}]}));
        diff_arrays(&mut deleted, &mut inserted, "boundElements", by_id);
        assert_eq!(
            deleted,
            map(json!({"boundElements": [{"id": "a", "type": "arrow"}]}))
        );
        assert_eq!(inserted, map(json!({"boundElements": []})));
    }
}
