//! The store, deltas and undo/redo. Port of `packages/history/src`.
//!
//! | module | upstream |
//! |---|---|
//! | [`capture_update`] | `captureUpdate.ts` |
//! | [`types`] | `types.ts` (`HistoryAppState`, `ObservedAppState`) |
//! | [`delta_base`] | `deltaBase.ts` (`Delta`) |
//! | [`delta`] | `delta.ts` (`ElementsDelta`, `AppStateDelta`) |
//! | [`store_snapshot`] | `storeSnapshot.ts` |
//! | [`store`] | `store.ts` (`Store`, `StoreDelta`, `StoreChange`, increments) |
//! | [`history`] | `history.ts` (`History`, `HistoryDelta`) |
//!
//! The editor drives these as follows, and so must a host:
//! 1. every edit schedules a capture mode ([`CaptureUpdateAction`]) with
//!    [`Store::schedule_action`], then calls [`Store::commit`] with the
//!    scene and the app state; an `IMMEDIATELY` commit whose delta is not
//!    empty is recorded by [`History::record`];
//! 2. undo and redo are [`crate::actions::history::action_undo`] /
//!    [`crate::actions::history::action_redo`], followed by a commit;
//! 3. remote changes go through [`Store::schedule_micro_action`] (`NEVER`),
//!    so they update the snapshot without being recorded.
//!
//! JS compares nested objects by reference, and the store keeps deep copies
//! of elements: two snapshots of a changed element share no nested object, so
//! for example an arrow's `startBinding` (which holds a `fixedPoint` array)
//! always shows up in its delta. The comparisons here reproduce that: see
//! [`delta_base::is_shallow_equal`].

pub mod capture_update;
pub mod delta;
pub mod delta_base;
// named after upstream's history.ts
#[allow(clippy::module_inception)]
pub mod history;
pub mod store;
pub mod store_snapshot;
pub mod types;

use std::sync::Arc;

use indexmap::IndexMap;

use crate::model::Element;

pub use capture_update::CaptureUpdateAction;
pub use delta::{AppStateDelta, ElementsDelta};
pub use delta_base::Delta;
pub use history::{History, HistoryChangedEvent};
pub use store::{Store, StoreChange, StoreDelta, StoreIncrement};
pub use store_snapshot::StoreSnapshot;

/// `SceneElementsMap` (`Map<id, element>`, insertion ordered). Elements are
/// shared: two maps holding the same `Arc` hold the same JS object.
pub type SceneElementsMap = IndexMap<String, Arc<Element>>;

/// `arrayToMap(elements)`.
pub fn elements_map(elements: &[Element]) -> SceneElementsMap {
    elements
        .iter()
        .map(|e| (e.id.clone(), Arc::new(e.clone())))
        .collect()
}

/// `Object.keys` order of a JS object whose keys were inserted in `keys`
/// order: integer-like keys (array indices) first, ascending, then the
/// others in insertion order.
pub(crate) fn js_key_order<'a, I>(keys: I) -> Vec<&'a String>
where
    I: IntoIterator<Item = &'a String>,
{
    let mut ints: Vec<(u32, &String)> = Vec::new();
    let mut others = Vec::new();
    for key in keys {
        match array_index(key) {
            Some(i) => ints.push((i, key)),
            None => others.push(key),
        }
    }
    ints.sort_by_key(|(i, _)| *i);
    ints.into_iter().map(|(_, k)| k).chain(others).collect()
}

/// A canonical array index (`"0"` .. `"4294967294"`).
fn array_index(key: &str) -> Option<u32> {
    if key.is_empty() || (key.len() > 1 && key.starts_with('0')) {
        return None;
    }
    if !key.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    key.parse::<u32>().ok().filter(|&i| i != u32::MAX)
}

/// `hashString(s)` (`element/src/sceneElements.ts`): djb2 over UTF-16 code
/// units, as an unsigned 32-bit integer.
pub(crate) fn hash_string(s: &str) -> u32 {
    let mut hash: f64 = 5381.0;
    for unit in s.encode_utf16() {
        hash = js_shl5(hash) + hash + unit as f64;
    }
    to_uint32(hash)
}

/// `hashElementsVersion(elements)` (`element/src/sceneElements.ts`).
pub(crate) fn hash_elements_version<'a>(elements: impl Iterator<Item = &'a Element>) -> u32 {
    let mut hash: f64 = 5381.0;
    for element in elements {
        hash = js_shl5(hash) + hash + element.version_nonce as f64;
    }
    to_uint32(hash)
}

/// `x << 5` in JS.
fn js_shl5(x: f64) -> f64 {
    (to_int32(x).wrapping_shl(5)) as f64
}

fn to_int32(x: f64) -> i32 {
    to_uint32(x) as i32
}

fn to_uint32(x: f64) -> u32 {
    if !x.is_finite() {
        return 0;
    }
    let m = x.trunc().rem_euclid(4294967296.0);
    m as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_key_order_puts_indices_first() {
        let keys: Vec<String> = ["b", "2", "a", "10", "01", "1"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let ordered: Vec<&str> = js_key_order(&keys)
            .into_iter()
            .map(|s| s.as_str())
            .collect();
        assert_eq!(ordered, ["1", "2", "10", "b", "a", "01"]);
    }

    #[test]
    fn hash_string_matches_js() {
        // hashString("") = 5381; hashString("a") = 5381*33 + 97
        assert_eq!(hash_string(""), 5381);
        assert_eq!(hash_string("a"), 177670);
        // long strings wrap like JS: computed in node
        // (s => { let h = 5381; for (let i = 0; i < s.length; i++) h = (h << 5) + h + s.charCodeAt(i); return h >>> 0 })("hello world, history")
        assert_eq!(
            hash_string("hello world, history"),
            js_reference("hello world, history")
        );
    }

    /// The JS algorithm step by step with explicit int32 wrapping.
    fn js_reference(s: &str) -> u32 {
        let mut h: f64 = 5381.0;
        for c in s.encode_utf16() {
            let shifted = ((h as i64 as u32 as i32).wrapping_shl(5)) as f64;
            h = shifted + h + c as f64;
        }
        (h as i64).rem_euclid(1 << 32) as u32
    }
}
