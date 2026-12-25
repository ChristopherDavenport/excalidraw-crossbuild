//! Port of `packages/history/src/delta.ts`: [`ElementsDelta`] and
//! [`AppStateDelta`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};
use serde_json::{json, Value};

use super::delta_base::{
    by_id, diff_arrays, diff_objects, distinct, get_differences, get_right_differences,
    is_different, is_inner_different, is_right_different, is_shallow_equal, merge_arrays,
    merge_objects, Delta, PartialType,
};
use super::store_snapshot::StoreSnapshot;
use super::types::{get_observed_app_state, truthy, STANDALONE_KEYS};
use super::{js_key_order, SceneElementsMap};
use crate::env::Env;
use crate::fractional_index::{js_sort_permutation, js_str_cmp, sync_moved_indices};
use crate::geometry::binding::{
    bindable_element_rebind_affected, bindable_element_unbind_affected,
    bound_element_rebind_affected, bound_element_unbind_affected, update_bound_elements,
    BindingRepairScene, BINDING_PROPERTIES,
};
use crate::geometry::type_checks::{
    get_bound_text_element_id, has_bound_text_element, is_arrow_element, is_bindable_element,
};
use crate::model::{Element, JsonMap};
use crate::mutate::mutate_element_json;
use crate::text::{redraw_text_bounding_box, TextMeasurer};
use crate::transform::update::{new_element_with, Updates};

/// `Record<string, Delta>`: insertion ordered; iterate with
/// [`record_entries`] for JS key order.
pub type DeltaRecord = IndexMap<String, Delta>;

fn record_entries(record: &DeltaRecord) -> Vec<(&String, &Delta)> {
    js_key_order(record.keys())
        .into_iter()
        .map(|k| (k, &record[k.as_str()]))
        .collect()
}

fn object(value: Value) -> JsonMap {
    match value {
        Value::Object(map) => map,
        _ => JsonMap::new(),
    }
}

/// `{...element}` as a JSON object.
fn element_json(element: &Element) -> JsonMap {
    object(element.to_json())
}

// ---------------------------------------------------------------------------
// AppStateDelta
// ---------------------------------------------------------------------------

/// `AppStateDelta` (`delta.ts`): a [`Delta`] over observed app states.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppStateDelta {
    pub delta: Delta,
}

impl AppStateDelta {
    /// `AppStateDelta.create(delta)`.
    pub fn create(delta: Delta) -> Self {
        Self { delta }
    }

    /// `AppStateDelta.calculate(prevAppState, nextAppState)` over observed
    /// app states.
    pub fn calculate(prev: &JsonMap, next: &JsonMap) -> Self {
        let delta = Delta::calculate(
            prev,
            next,
            &distinct,
            Some(&Self::order_app_state_keys),
            Some(&Self::post_process),
        );
        Self { delta }
    }

    /// `AppStateDelta.empty()`.
    pub fn empty() -> Self {
        Self::default()
    }

    /// `inverse()`.
    pub fn inverse(&self) -> Self {
        Self {
            delta: Delta::new(self.delta.inserted.clone(), self.delta.deleted.clone()),
        }
    }

    /// `isEmpty()`.
    pub fn is_empty(&self) -> bool {
        self.delta.is_empty()
    }

    /// `squash(delta)`.
    pub fn squash(&mut self, delta: &AppStateDelta) {
        if delta.is_empty() {
            return;
        }
        let empty = JsonMap::new();
        let get = |partial: &JsonMap, key: &str| -> JsonMap {
            match partial.get(key) {
                Some(Value::Object(m)) => m.clone(),
                _ => JsonMap::new(),
            }
        };
        let mut merged_inserted = JsonMap::new();
        let mut merged_deleted = JsonMap::new();
        for key in [
            "selectedElementIds",
            "selectedGroupIds",
            "lockedMultiSelections",
        ] {
            let deleted = merge_objects(
                &get(&self.delta.deleted, key),
                &get(&delta.delta.deleted, key),
                &empty,
            );
            let inserted = merge_objects(
                &get(&self.delta.inserted, key),
                &get(&delta.delta.inserted, key),
                &empty,
            );
            if !deleted.is_empty() || !inserted.is_empty() {
                merged_deleted.insert(key.into(), Value::Object(deleted));
                merged_inserted.insert(key.into(), Value::Object(inserted));
            }
        }
        self.delta = Delta::merge(
            &self.delta,
            &delta.delta,
            Some(&Delta::new(merged_deleted, merged_inserted)),
        );
    }

    /// `applyTo(appState, nextElements)`: the next `HistoryAppState` and
    /// whether the change is visible.
    ///
    /// DEVIATION: upstream sets `selectedLinearElement` to a new
    /// `LinearElementEditor`; here it is `{elementId, isEditing}`.
    pub fn apply_to(
        &self,
        app_state: &JsonMap,
        next_elements: &SceneElementsMap,
    ) -> (JsonMap, bool) {
        let get = |partial: &JsonMap, key: &str| -> JsonMap {
            match partial.get(key) {
                Some(Value::Object(m)) => m.clone(),
                _ => JsonMap::new(),
            }
        };
        let deleted = &self.delta.deleted;
        let inserted = &self.delta.inserted;

        let mut next = app_state.clone();
        for (k, v) in inserted {
            if !matches!(
                k.as_str(),
                "selectedElementIds"
                    | "selectedGroupIds"
                    | "lockedMultiSelections"
                    | "selectedLinearElement"
            ) {
                next.insert(k.clone(), v.clone());
            }
        }
        for key in [
            "selectedElementIds",
            "selectedGroupIds",
            "lockedMultiSelections",
        ] {
            let merged = merge_objects(
                &get(app_state, key),
                &get(inserted, key),
                &get(deleted, key),
            );
            next.insert(key.into(), Value::Object(merged));
        }
        if let Some(linear) = inserted.get("selectedLinearElement") {
            let value = match linear {
                Value::Object(l)
                    if l.get("elementId")
                        .and_then(Value::as_str)
                        .is_some_and(|id| next_elements.contains_key(id)) =>
                {
                    json!({
                        "elementId": l["elementId"],
                        "isEditing": l.get("isEditing").is_some_and(truthy),
                    })
                }
                _ => Value::Null,
            };
            next.insert("selectedLinearElement".into(), value);
        }

        let visible = Self::filter_invisible_changes(app_state, &mut next, next_elements);
        (next, visible)
    }

    /// `filterInvisibleChanges(prevAppState, nextAppState, nextElements)`:
    /// drops selections of deleted elements from `next`; returns whether a
    /// visible change remains.
    fn filter_invisible_changes(
        prev: &JsonMap,
        next: &mut JsonMap,
        next_elements: &SceneElementsMap,
    ) -> bool {
        let prev_observed = get_observed_app_state(prev);
        let next_observed = get_observed_app_state(next);

        let standalone = |m: &JsonMap| -> JsonMap {
            m.iter()
                .filter(|(k, _)| STANDALONE_KEYS.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        let elements_props = |m: &JsonMap| -> JsonMap {
            m.iter()
                .filter(|(k, _)| !STANDALONE_KEYS.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };

        let contains_standalone_difference = is_right_different(
            &standalone(&prev_observed),
            &standalone(&next_observed),
            &distinct,
        );
        let prev_props = elements_props(&prev_observed);
        let next_props = elements_props(&next_observed);
        let contains_elements_difference = is_right_different(&prev_props, &next_props, &distinct);

        if !contains_standalone_difference && !contains_elements_difference {
            return false;
        }
        let mut visible = contains_standalone_difference;

        if contains_elements_difference {
            let changed = get_right_differences(&prev_props, &next_props, &distinct);
            let non_deleted_group_ids: HashSet<String> = if changed
                .iter()
                .any(|k| k == "editingGroupId" || k == "selectedGroupIds")
            {
                next_elements
                    .values()
                    .filter(|e| !e.is_deleted)
                    .flat_map(|e| e.group_ids.iter().cloned())
                    .collect()
            } else {
                HashSet::new()
            };
            let is_visible_element =
                |id: &str| next_elements.get(id).is_some_and(|e| !e.is_deleted);

            for key in changed {
                match key.as_str() {
                    "selectedElementIds" | "selectedGroupIds" => {
                        let ids = match next.get(&key) {
                            Some(Value::Object(m)) => m.clone(),
                            _ => JsonMap::new(),
                        };
                        if ids.is_empty() {
                            visible = true;
                            continue;
                        }
                        let mut filtered = ids.clone();
                        for id in js_key_order(ids.keys()) {
                            let keep = if key == "selectedElementIds" {
                                is_visible_element(id)
                            } else {
                                non_deleted_group_ids.contains(id.as_str())
                            };
                            if keep {
                                visible = true;
                            } else {
                                filtered.shift_remove(id.as_str());
                            }
                        }
                        next.insert(key.clone(), Value::Object(filtered));
                    }
                    "croppingElementId" => match next
                        .get(&key)
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        None => visible = true,
                        Some(id) if is_visible_element(id) => visible = true,
                        Some(_) => {
                            next.insert(key.clone(), Value::Null);
                        }
                    },
                    "editingGroupId" => match next
                        .get(&key)
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    {
                        None => visible = true,
                        Some(id) if non_deleted_group_ids.contains(id) => visible = true,
                        Some(_) => {
                            next.insert(key.clone(), Value::Null);
                        }
                    },
                    "selectedLinearElement" => {
                        let element_id = next.get(&key).filter(|v| truthy(v)).map(|v| {
                            v.get("elementId")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned()
                        });
                        match element_id {
                            None => visible = true,
                            Some(id) if is_visible_element(&id) => visible = true,
                            Some(_) => {
                                next.insert(key.clone(), Value::Null);
                            }
                        }
                    }
                    "lockedMultiSelections" => {
                        let units = |m: &JsonMap| match m.get(&key) {
                            Some(v) if truthy(v) => v.clone(),
                            _ => json!({}),
                        };
                        if !is_shallow_equal(&units(prev), &units(next)) {
                            visible = true;
                        }
                    }
                    "activeLockedId" => {
                        let id = |m: &JsonMap| match m.get(&key) {
                            Some(v) if truthy(v) => v.clone(),
                            _ => Value::Null,
                        };
                        if id(prev) != id(next) {
                            visible = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        visible
    }

    /// `postProcess(deleted, inserted)`.
    fn post_process(deleted: &mut JsonMap, inserted: &mut JsonMap) {
        diff_objects(deleted, inserted, "selectedElementIds", |_| {
            Value::Bool(true)
        });
        diff_objects(deleted, inserted, "selectedGroupIds", |prev| {
            prev.cloned().unwrap_or(Value::Bool(false))
        });
        diff_objects(deleted, inserted, "lockedMultiSelections", |prev| {
            prev.cloned().unwrap_or_else(|| json!({}))
        });
    }

    /// `orderAppStateKeys(partial)`: sorted keys.
    fn order_app_state_keys(partial: JsonMap) -> JsonMap {
        let mut keys: Vec<String> = partial.keys().cloned().collect();
        keys.sort();
        let mut partial = partial;
        keys.into_iter()
            .map(|k| {
                let v = partial.shift_remove(&k).unwrap_or(Value::Null);
                (k, v)
            })
            .collect()
    }

    pub fn to_json(&self) -> Value {
        json!({ "delta": { "deleted": self.delta.deleted, "inserted": self.delta.inserted } })
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        let delta = value.get("delta")?;
        Some(Self::create(Delta::new(
            object(delta.get("deleted")?.clone()),
            object(delta.get("inserted")?.clone()),
        )))
    }
}

// ---------------------------------------------------------------------------
// ElementsDelta
// ---------------------------------------------------------------------------

/// `ApplyToOptions` (`delta.ts`).
#[derive(Clone, Debug, Default)]
pub struct ApplyToOptions {
    /// Properties of the deltas not to apply (history excludes `version`
    /// and `versionNonce`: an undo is a new change).
    pub excluded_properties: Vec<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ApplyDirection {
    Forward,
    Backward,
}

/// `ApplyToFlags` (`delta.ts`).
#[derive(Clone, Copy, Debug, Default)]
struct ApplyToFlags {
    contains_visible_difference: bool,
    contains_zindex_difference: bool,
    apply_direction: Option<ApplyDirection>,
}

/// `ElementsDelta` (`delta.ts`): per element id, a [`Delta`] of its
/// properties (`id`, `updated` and, when applied by history, `version` and
/// `versionNonce` excluded). `added` turns `isDeleted` off, `removed` on,
/// `updated` leaves it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ElementsDelta {
    pub added: DeltaRecord,
    pub removed: DeltaRecord,
    pub updated: DeltaRecord,
}

fn is_deleted_of(partial: &JsonMap) -> Option<&Value> {
    partial.get("isDeleted")
}

/// `!!value`
fn bool_of(value: Option<&Value>) -> bool {
    value.is_some_and(truthy)
}

impl ElementsDelta {
    /// `ElementsDelta.create(added, removed, updated, {shouldRedistribute})`.
    pub fn create(
        added: DeltaRecord,
        removed: DeltaRecord,
        updated: DeltaRecord,
        should_redistribute: bool,
    ) -> Self {
        let delta = if should_redistribute {
            let mut next = Self::default();
            for record in [added, removed, updated] {
                let keys: Vec<String> = js_key_order(record.keys()).into_iter().cloned().collect();
                let mut record = record;
                for id in keys {
                    let delta = record.shift_remove(&id).expect("key exists");
                    if Self::satisfies_addition(&delta) {
                        next.added.insert(id, delta);
                    } else if Self::satisfies_removal(&delta) {
                        next.removed.insert(id, delta);
                    } else {
                        next.updated.insert(id, delta);
                    }
                }
            }
            next
        } else {
            Self {
                added,
                removed,
                updated,
            }
        };
        debug_assert!(
            delta.validate(),
            "ElementsDelta invariant broken: {delta:?}"
        );
        delta
    }

    fn satisfies_addition(delta: &Delta) -> bool {
        is_deleted_of(&delta.deleted) == Some(&Value::Bool(true))
            && !bool_of(is_deleted_of(&delta.inserted))
    }

    fn satisfies_removal(delta: &Delta) -> bool {
        !bool_of(is_deleted_of(&delta.deleted))
            && is_deleted_of(&delta.inserted) == Some(&Value::Bool(true))
    }

    fn satisfies_update(delta: &Delta) -> bool {
        bool_of(is_deleted_of(&delta.deleted)) == bool_of(is_deleted_of(&delta.inserted))
    }

    fn satisfies_common_invariants(delta: &Delta) -> bool {
        let version = |p: &JsonMap| p.get("version").and_then(Value::as_f64);
        match (version(&delta.deleted), version(&delta.inserted)) {
            (Some(d), Some(i)) => {
                d.fract() == 0.0 && i.fract() == 0.0 && d >= 0.0 && i >= 0.0 && d != i
            }
            _ => false,
        }
    }

    /// `ElementsDelta.validate` for the three records (upstream throws in
    /// dev and test builds).
    fn validate(&self) -> bool {
        let unique = |id: &str| {
            [&self.added, &self.removed, &self.updated]
                .iter()
                .filter(|r| r.contains_key(id))
                .count()
                == 1
        };
        let check = |record: &DeltaRecord, special: fn(&Delta) -> bool| {
            record
                .iter()
                .all(|(id, d)| Self::satisfies_common_invariants(d) && unique(id) && special(d))
        };
        check(&self.added, Self::satisfies_addition)
            && check(&self.removed, Self::satisfies_removal)
            && check(&self.updated, Self::satisfies_update)
    }

    /// `ElementsDelta.empty()`.
    pub fn empty() -> Self {
        Self::default()
    }

    /// `isEmpty()`.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.updated.is_empty()
    }

    /// `ElementsDelta.calculate(prevElements, nextElements)` between two
    /// snapshots (changed elements are distinct deep copies).
    pub fn calculate(prev: &SceneElementsMap, next: &SceneElementsMap, env: &mut dyn Env) -> Self {
        Self::calculate_with(prev, next, &|_, _| false, env)
    }

    /// `ElementsDelta.calculate`, where `same(id, key)` says whether property
    /// `key` of element `id` holds the same object in both maps.
    fn calculate_with(
        prev: &SceneElementsMap,
        next: &SceneElementsMap,
        same: &dyn Fn(&str, &str) -> bool,
        env: &mut dyn Env,
    ) -> Self {
        let mut added = DeltaRecord::new();
        let mut removed = DeltaRecord::new();
        let mut updated = DeltaRecord::new();

        for prev_element in prev.values() {
            if next.contains_key(&prev_element.id) {
                continue;
            }
            let deleted = element_json(prev_element);
            let mut inserted = JsonMap::new();
            inserted.insert("isDeleted".into(), Value::Bool(true));
            inserted.insert("version".into(), json!(prev_element.version + 1));
            inserted.insert("versionNonce".into(), json!(env.random_integer()));
            let delta = Delta::new(
                strip_irrelevant_props(deleted),
                strip_irrelevant_props(inserted),
            );
            if !prev_element.is_deleted {
                removed.insert(prev_element.id.clone(), delta);
            } else {
                updated.insert(prev_element.id.clone(), delta);
            }
        }

        for next_element in next.values() {
            let Some(prev_element) = prev.get(&next_element.id) else {
                let mut deleted = JsonMap::new();
                deleted.insert("isDeleted".into(), Value::Bool(true));
                deleted.insert("version".into(), json!(next_element.version - 1));
                deleted.insert("versionNonce".into(), json!(env.random_integer()));
                let inserted = element_json(next_element);
                let delta = Delta::new(
                    strip_irrelevant_props(deleted),
                    strip_irrelevant_props(inserted),
                );
                if !next_element.is_deleted {
                    added.insert(next_element.id.clone(), delta);
                } else {
                    updated.insert(next_element.id.clone(), delta);
                }
                continue;
            };

            if prev_element.version_nonce != next_element.version_nonce {
                let id = next_element.id.clone();
                let same_key = |key: &str| same(&id, key);
                let delta = Delta::calculate(
                    &element_json(prev_element),
                    &element_json(next_element),
                    &same_key,
                    Some(&strip_irrelevant_props),
                    Some(&Self::post_process),
                );
                if prev_element.is_deleted != next_element.is_deleted {
                    if prev_element.is_deleted && !next_element.is_deleted {
                        added.insert(id, delta);
                    } else {
                        removed.insert(id, delta);
                    }
                    continue;
                }
                updated.insert(id, delta);
            }
        }

        Self::create(added, removed, updated, false)
    }

    /// `inverse()`: `added` and `removed` swap.
    pub fn inverse(&self) -> Self {
        let inverse = |record: &DeltaRecord| -> DeltaRecord {
            record
                .iter()
                .map(|(id, d)| {
                    (
                        id.clone(),
                        Delta::new(d.inserted.clone(), d.deleted.clone()),
                    )
                })
                .collect()
        };
        Self::create(
            inverse(&self.removed),
            inverse(&self.added),
            inverse(&self.updated),
            false,
        )
    }

    /// `applyLatestChanges(prevElements, nextElements, modifierOptions)`:
    /// each partial re-read from the elements (`deleted` from `prev`,
    /// `inserted` from `next`), `boundElements` excepted; deltas left without
    /// a difference are dropped.
    pub fn apply_latest_changes(
        &self,
        prev: &SceneElementsMap,
        next: &SceneElementsMap,
        options: Option<PartialType>,
    ) -> Self {
        let apply = |record: &DeltaRecord| -> DeltaRecord {
            let mut modified = DeltaRecord::new();
            for (id, delta) in record_entries(record) {
                let prev_element = prev.get(id).map(|e| element_json(e));
                let next_element = next.get(id).map(|e| element_json(e));
                let latest = if prev_element.is_some() || next_element.is_some() {
                    let mut modifier = |partial: JsonMap, partial_type: PartialType| -> JsonMap {
                        let element = match partial_type {
                            PartialType::Deleted => prev_element.as_ref(),
                            PartialType::Inserted => next_element.as_ref(),
                        };
                        // the element wasn't found -> don't update the partial
                        let Some(element) = element else {
                            return partial;
                        };
                        let mut latest = JsonMap::new();
                        for (key, value) in &partial {
                            if key == "boundElements" {
                                latest.insert(key.clone(), value.clone());
                            } else if let Some(v) = element.get(key) {
                                latest.insert(key.clone(), v.clone());
                            }
                        }
                        latest
                    };
                    Delta::create(
                        delta.deleted.clone(),
                        delta.inserted.clone(),
                        &mut modifier,
                        options,
                    )
                } else {
                    delta.clone()
                };
                if is_inner_different(&latest.deleted, &latest.inserted, &distinct) {
                    modified.insert(id.clone(), latest);
                }
            }
            modified
        };
        Self::create(
            apply(&self.added),
            apply(&self.removed),
            apply(&self.updated),
            true,
        )
    }

    /// `squash(delta)`: merges `delta` into this one, per element.
    pub fn squash(&mut self, delta: &ElementsDelta) {
        if delta.is_empty() {
            return;
        }
        let bound_elements = |partial: &JsonMap| -> Vec<Value> {
            match partial.get("boundElements") {
                Some(Value::Array(a)) => a.clone(),
                _ => Vec::new(),
            }
        };
        let merge_bound_elements = |prev: &Delta, next: &Delta| -> Option<Delta> {
            let deleted = merge_arrays(
                &bound_elements(&prev.deleted),
                &bound_elements(&next.deleted),
                &[],
                by_id,
            );
            let inserted = merge_arrays(
                &bound_elements(&prev.inserted),
                &bound_elements(&next.inserted),
                &[],
                by_id,
            );
            if deleted.is_empty() && inserted.is_empty() {
                return None;
            }
            let mut d = JsonMap::new();
            d.insert("boundElements".into(), Value::Array(deleted));
            let mut i = JsonMap::new();
            i.insert("boundElements".into(), Value::Array(inserted));
            Some(Delta::new(d, i))
        };

        #[derive(Clone, Copy, PartialEq)]
        enum Kind {
            Added,
            Removed,
            Updated,
        }
        let find = |this: &Self, id: &str| -> Option<(Kind, Delta)> {
            if let Some(d) = this.added.get(id) {
                return Some((Kind::Added, d.clone()));
            }
            if let Some(d) = this.removed.get(id) {
                return Some((Kind::Removed, d.clone()));
            }
            this.updated.get(id).map(|d| (Kind::Updated, d.clone()))
        };

        for (kind, record) in [
            (Kind::Added, &delta.added),
            (Kind::Removed, &delta.removed),
            (Kind::Updated, &delta.updated),
        ] {
            for (id, next_delta) in record_entries(record) {
                match find(self, id) {
                    None => {
                        let target = match kind {
                            Kind::Added => &mut self.added,
                            Kind::Removed => &mut self.removed,
                            Kind::Updated => &mut self.updated,
                        };
                        target.insert(id.clone(), next_delta.clone());
                    }
                    Some((prev_kind, prev_delta)) => {
                        let merged = merge_bound_elements(&prev_delta, next_delta);
                        let merged = Delta::merge(&prev_delta, next_delta, merged.as_ref());
                        let target_kind = match kind {
                            Kind::Added => {
                                self.removed.shift_remove(id);
                                self.updated.shift_remove(id);
                                Kind::Added
                            }
                            Kind::Removed => {
                                self.added.shift_remove(id);
                                self.updated.shift_remove(id);
                                Kind::Removed
                            }
                            Kind::Updated => prev_kind,
                        };
                        let target = match target_kind {
                            Kind::Added => &mut self.added,
                            Kind::Removed => &mut self.removed,
                            Kind::Updated => &mut self.updated,
                        };
                        target.insert(id.clone(), merged);
                    }
                }
            }
        }
        debug_assert!(self.validate(), "ElementsDelta invariant broken: {self:?}");
    }

    /// `postProcess(deleted, inserted)`: `boundElements` reduced to the items
    /// that differ; `points` dropped when equal.
    fn post_process(deleted: &mut JsonMap, inserted: &mut JsonMap) {
        diff_arrays(deleted, inserted, "boundElements", by_id);
        let points = |p: &JsonMap| -> JsonMap {
            match p.get("points") {
                Some(Value::Array(a)) => a
                    .iter()
                    .enumerate()
                    .map(|(i, v)| (i.to_string(), v.clone()))
                    .collect(),
                Some(Value::Null) | None => JsonMap::new(),
                // not an array: compared as an object without keys
                Some(_) => JsonMap::new(),
            }
        };
        if !is_different(&points(deleted), &points(inserted), &distinct) {
            deleted.shift_remove("points");
            inserted.shift_remove("points");
        }
    }

    /// `applyTo(elements, snapshot, options)`: the elements with the deltas
    /// applied, bindings repaired and labels and bound arrows laid out, and
    /// whether that is a visible change. Binding repair adds the deltas of
    /// the elements it changed to this delta.
    pub fn apply_to(
        &mut self,
        elements: &SceneElementsMap,
        snapshot: &SceneElementsMap,
        options: &ApplyToOptions,
        m: &dyn TextMeasurer,
        env: &mut dyn Env,
    ) -> (SceneElementsMap, bool) {
        let mut ctx = ApplyCtx {
            prev: elements,
            next: elements.clone(),
            touched: HashMap::new(),
            flags: ApplyToFlags::default(),
            affected: IndexSet::new(),
            env,
        };

        let mut changed: IndexSet<String> = IndexSet::new();
        for record in [&self.added, &self.removed, &self.updated] {
            for (id, delta) in record_entries(record) {
                if ctx.apply_delta(id, delta, snapshot, options) {
                    changed.insert(id.clone());
                }
            }
        }

        self.resolve_conflicts(&mut ctx);
        for id in ctx.affected.clone() {
            changed.insert(id);
        }

        // what layout can move for the changed elements: a text's
        // container, and everything in `boundElements`
        let mut ids_to_check: IndexSet<String> = changed.clone();
        let mut i = 0;
        while i < ids_to_check.len() {
            let id = ids_to_check[i].clone();
            for element in [ctx.prev.get(&id), ctx.next.get(&id)].into_iter().flatten() {
                if let Some(container_id) = element.text().and_then(|t| t.container_id.clone()) {
                    ids_to_check.insert(container_id);
                }
                for binding in element.bound_elements.iter().flatten() {
                    ids_to_check.insert(binding.id.clone());
                }
            }
            i += 1;
        }
        // the "before" of each, with the properties layout changes since
        // marked as no longer shared
        let previous_elements: HashMap<String, Arc<Element>> = ids_to_check
            .iter()
            .filter_map(|id| Some((id.clone(), ctx.prev.get(id)?.clone())))
            .collect();

        ctx.reorder_elements(&changed);
        ctx.redraw_elements(&changed, m);

        let mut visible = ctx.flags.contains_visible_difference;
        if !visible {
            for id in &ids_to_check {
                if ctx.check_for_visible_difference(id, &previous_elements) {
                    visible = true;
                    break;
                }
            }
        }
        (ctx.next, visible)
    }

    /// `resolveConflicts(prevElements, nextElements, applyDirection)`.
    fn resolve_conflicts(&mut self, ctx: &mut ApplyCtx<'_>) {
        // the instances could have been updated: each call gets the latest
        let prev_of = |ctx: &ApplyCtx<'_>, id: &str| ctx.prev.get(id).map(|e| e.as_ref().clone());
        let next_of = |ctx: &ApplyCtx<'_>, id: &str| ctx.next.get(id).map(|e| e.as_ref().clone());
        for (id, _) in record_entries(&self.removed) {
            let prev = prev_of(ctx, id);
            bound_element_unbind_affected(ctx, prev.as_ref());
            let next = next_of(ctx, id);
            bound_element_unbind_affected(ctx, next.as_ref());
            let prev = prev_of(ctx, id);
            bindable_element_unbind_affected(ctx, prev.as_ref(), false);
            let next = next_of(ctx, id);
            bindable_element_unbind_affected(ctx, next.as_ref(), false);
        }
        for (id, _) in record_entries(&self.added) {
            Self::rebind_affected(ctx, id);
        }
        for (id, delta) in record_entries(&self.updated) {
            let touches_binding = delta
                .deleted
                .keys()
                .chain(delta.inserted.keys())
                .any(|k| BINDING_PROPERTIES.contains(&k.as_str()));
            if !touches_binding {
                continue;
            }
            if ctx.next.get(id).is_none_or_deleted() {
                continue;
            }
            Self::rebind_affected(ctx, id);
        }

        let prev_affected: SceneElementsMap = ctx
            .prev
            .iter()
            .filter(|(id, _)| ctx.affected.contains(*id))
            .map(|(id, e)| (id.clone(), e.clone()))
            .collect();
        let next_affected: SceneElementsMap = ctx
            .affected
            .iter()
            .filter_map(|id| Some((id.clone(), ctx.next.get(id)?.clone())))
            .collect();
        let touched = ctx.touched.clone();
        let same =
            move |id: &str, key: &str| !touched.get(id).is_some_and(|keys| keys.contains(key));
        let delta = Self::calculate_with(&prev_affected, &next_affected, &same, ctx.env);
        self.squash(&delta);
    }

    /// `ElementsDelta.rebindAffected(prevElements, nextElements, id, updater)`.
    fn rebind_affected(ctx: &mut ApplyCtx<'_>, id: &str) {
        let prev = ctx.prev.get(id).map(|e| e.as_ref().clone());
        bound_element_unbind_affected(ctx, prev.as_ref());
        let next = ctx.next.get(id).map(|e| e.as_ref().clone());
        bound_element_rebind_affected(ctx, next.as_ref());
        let prev = ctx.prev.get(id).map(|e| e.as_ref().clone());
        // arrows cannot be rebound, so only texts are unbound here
        bindable_element_unbind_affected(ctx, prev.as_ref(), true);
        let next = ctx.next.get(id).map(|e| e.as_ref().clone());
        bindable_element_rebind_affected(ctx, next.as_ref());
    }

    pub fn to_json(&self) -> Value {
        let record = |r: &DeltaRecord| -> JsonMap {
            record_entries(r)
                .into_iter()
                .map(|(id, d)| {
                    (
                        id.clone(),
                        json!({ "deleted": d.deleted, "inserted": d.inserted }),
                    )
                })
                .collect()
        };
        json!({
            "added": record(&self.added),
            "removed": record(&self.removed),
            "updated": record(&self.updated),
        })
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        let record = |key: &str| -> Option<DeltaRecord> {
            let map = value.get(key)?.as_object()?;
            Some(
                map.iter()
                    .map(|(id, d)| {
                        (
                            id.clone(),
                            Delta::new(
                                object(d.get("deleted").cloned().unwrap_or(Value::Null)),
                                object(d.get("inserted").cloned().unwrap_or(Value::Null)),
                            ),
                        )
                    })
                    .collect(),
            )
        };
        Some(Self {
            added: record("added")?,
            removed: record("removed")?,
            updated: record("updated")?,
        })
    }
}

/// `stripIrrelevantProps(partial)`: without `id` and `updated`.
fn strip_irrelevant_props(mut partial: JsonMap) -> JsonMap {
    partial.shift_remove("id");
    partial.shift_remove("updated");
    partial
}

trait OptionElementExt {
    fn is_none_or_deleted(&self) -> bool;
}

impl OptionElementExt for Option<&Arc<Element>> {
    fn is_none_or_deleted(&self) -> bool {
        self.is_none_or_else(|e| e.is_deleted)
    }
}

trait IsNoneOrElse<T> {
    fn is_none_or_else(&self, f: impl FnOnce(&T) -> bool) -> bool;
}

impl<T> IsNoneOrElse<T> for Option<T> {
    fn is_none_or_else(&self, f: impl FnOnce(&T) -> bool) -> bool {
        match self {
            None => true,
            Some(v) => f(v),
        }
    }
}

/// The state of one `applyTo`: `prev` is the caller's map, `next` the one
/// being built. JS shares element objects between them until an element is
/// replaced, and mutates replaced ones in place; `touched` records, per
/// element, the properties written since `prev`, which are the only ones
/// that can differ by reference from `prev`'s.
struct ApplyCtx<'a> {
    prev: &'a SceneElementsMap,
    next: SceneElementsMap,
    touched: HashMap<String, HashSet<String>>,
    flags: ApplyToFlags,
    /// `nextAffectedElements` of `resolveConflicts`, in order.
    affected: IndexSet<String>,
    env: &'a mut dyn Env,
}

impl ApplyCtx<'_> {
    fn touch<'k>(&mut self, id: &str, keys: impl IntoIterator<Item = &'k str>) {
        let set = self.touched.entry(id.to_owned()).or_default();
        for key in keys {
            set.insert(key.to_owned());
        }
    }

    /// Whether `next[id]` is still the object of `prev[id]`.
    fn is_shared(&self, id: &str) -> bool {
        match (self.prev.get(id), self.next.get(id)) {
            (Some(p), Some(n)) => Arc::ptr_eq(p, n),
            _ => false,
        }
    }

    /// `createGetter` + `applyDelta` + the applier's bookkeeping, for one
    /// delta. Returns whether an element was found (or created).
    fn apply_delta(
        &mut self,
        id: &str,
        delta: &Delta,
        snapshot: &SceneElementsMap,
        options: &ApplyToOptions,
    ) -> bool {
        // createGetter
        let element: Element = match self.next.get(id) {
            Some(e) => e.as_ref().clone(),
            None => match snapshot.get(id) {
                Some(e) => {
                    // brought from the snapshot: possibly a z-index difference
                    self.flags.contains_zindex_difference = true;
                    e.as_ref().clone()
                }
                None => {
                    // not in elements, not in snapshot? element might have
                    // been added remotely!
                    let mut base = JsonMap::new();
                    base.insert("id".into(), Value::String(id.to_owned()));
                    base.insert("version".into(), json!(1));
                    for (k, v) in &delta.inserted {
                        base.insert(k.clone(), v.clone());
                    }
                    let Ok(mut element) = Element::from_json(Value::Object(base)) else {
                        return false;
                    };
                    // `newElementWith({id, version: 1}, {...partial})`
                    element.version = 1;
                    new_element_with(
                        &mut element,
                        self.env,
                        &Updates(delta.inserted.clone()),
                        true,
                    );
                    element
                }
            },
        };

        // applyDelta
        let mut partial = JsonMap::new();
        for (key, value) in &delta.inserted {
            if key == "boundElements" || options.excluded_properties.contains(&key.as_str()) {
                continue;
            }
            partial.insert(key.clone(), value.clone());
        }
        let list = |p: &JsonMap| match p.get("boundElements") {
            Some(Value::Array(a)) => a.clone(),
            _ => Vec::new(),
        };
        let (deleted_bound, inserted_bound) = (list(&delta.deleted), list(&delta.inserted));
        if !deleted_bound.is_empty() || !inserted_bound.is_empty() {
            let current: Vec<Value> = match element.to_json().get("boundElements") {
                Some(Value::Array(a)) => a.clone(),
                _ => Vec::new(),
            };
            let merged = merge_arrays(&current, &inserted_bound, &deleted_bound, by_id);
            partial.insert("boundElements".into(), Value::Array(merged));
        }
        if !self.flags.contains_zindex_difference {
            self.flags.contains_zindex_difference =
                delta.deleted.get("index") != delta.inserted.get("index");
        }
        let mut next_element = element;
        new_element_with(&mut next_element, self.env, &Updates(partial.clone()), true);

        let keys: Vec<String> = partial.keys().cloned().collect();
        self.touch(id, keys.iter().map(String::as_str));
        self.touch(id, ["version", "versionNonce", "updated"]);

        if self.flags.apply_direction.is_none() {
            if let Some(prev) = self.prev.get(id) {
                self.flags.apply_direction = Some(if prev.version > next_element.version {
                    ApplyDirection::Backward
                } else {
                    ApplyDirection::Forward
                });
            }
        }
        self.next.insert(id.to_owned(), Arc::new(next_element));
        true
    }

    /// `reorderElements(elements, changed, flags)`.
    fn reorder_elements(&mut self, changed: &IndexSet<String>) {
        if !self.flags.contains_zindex_difference {
            return;
        }
        let unordered: Vec<Arc<Element>> = self.next.values().cloned().collect();
        let permutation = js_sort_permutation(unordered.len(), |a, b| {
            let (a, b) = (&unordered[a], &unordered[b]);
            let ordered = |e: &Element| e.index.as_deref().is_some_and(|i| !i.is_empty());
            if ordered(a) && ordered(b) {
                let (ia, ib) = (
                    a.index.as_deref().unwrap_or(""),
                    b.index.as_deref().unwrap_or(""),
                );
                return match js_str_cmp(ia, ib) {
                    std::cmp::Ordering::Less => true,
                    std::cmp::Ordering::Greater => false,
                    std::cmp::Ordering::Equal => {
                        js_str_cmp(&a.id, &b.id) == std::cmp::Ordering::Less
                    }
                };
            }
            false
        });
        let ordered: Vec<Arc<Element>> =
            permutation.iter().map(|&i| unordered[i].clone()).collect();

        let moved: Vec<String> = (0..unordered.len())
            .filter(|&i| unordered[i].id != ordered[i].id)
            .filter(|&i| changed.contains(&unordered[i].id))
            .map(|i| unordered[i].id.clone())
            .collect();
        if !self.flags.contains_visible_difference && !moved.is_empty() {
            self.flags.contains_visible_difference = true;
        }

        // The elements keep their indices; of those sharing one, a single
        // element keeps it (one that isn't changed, or else one that isn't
        // deleted). The rest get new ones.
        let rank = |e: &Element| {
            if e.is_deleted {
                0
            } else if changed.contains(&e.id) {
                1
            } else {
                2
            }
        };
        let mut conflicting: HashSet<String> = HashSet::new();
        let mut keeper = 0usize;
        for i in 0..ordered.len() {
            if ordered[i]
                .index
                .as_deref()
                .is_none_or_else(|s| s.is_empty())
            {
                // not all are ordered by their indices: all the moved get new ones
                conflicting = moved.iter().cloned().collect();
                break;
            }
            if i == keeper || ordered[i].index != ordered[keeper].index {
                keeper = i;
                continue;
            }
            let loser = if rank(&ordered[i]) > rank(&ordered[keeper]) {
                keeper
            } else {
                i
            };
            keeper = if loser == i { keeper } else { i };
            conflicting.insert(ordered[loser].id.clone());
        }

        let mut elements: Vec<Element> = ordered.iter().map(|e| e.as_ref().clone()).collect();
        // syncMovedIndices throws only from its own fallback
        let _ = sync_moved_indices(&mut elements, &conflicting, self.env);

        let mut next = SceneElementsMap::new();
        for (arc, element) in ordered.iter().zip(elements) {
            if **arc == element {
                next.insert(element.id.clone(), arc.clone());
            } else {
                let id = element.id.clone();
                self.touch(&id, ["index", "version", "versionNonce", "updated"]);
                next.insert(id, Arc::new(element));
            }
        }
        self.next = next;
    }

    /// `redrawElements(nextElements, changedElements)`: labels and bound
    /// arrows of the changed elements laid out again.
    ///
    /// DEVIATION: `updateBoundElements`' `changedElements` option is not
    /// passed: the arrows are laid out among the non-deleted elements only.
    fn redraw_elements(&mut self, changed: &IndexSet<String>, m: &dyn TextMeasurer) {
        let before: Vec<Arc<Element>> = self.next.values().cloned().collect();
        let mut elements: Vec<Element> = before.iter().map(|e| e.as_ref().clone()).collect();

        // `new Scene(nextElements)` runs syncInvalidIndices
        let _ = crate::fractional_index::sync_invalid_indices(&mut elements, self.env);

        // redrawTextBoundingBoxes
        let non_deleted = |elements: &[Element], id: &str| -> Option<usize> {
            elements.iter().rposition(|e| e.id == id && !e.is_deleted)
        };
        let mut boxes: IndexMap<String, (String, String)> = IndexMap::new();
        for id in changed {
            let Some(element) = elements.iter().rfind(|e| &e.id == id) else {
                continue;
            };
            if let Some(container_id) = element.text().and_then(|t| t.container_id.clone()) {
                if let Some(ci) = non_deleted(&elements, &container_id) {
                    boxes.insert(
                        elements[ci].id.clone(),
                        (elements[ci].id.clone(), element.id.clone()),
                    );
                }
            }
            if has_bound_text_element(element) {
                if let Some(text_id) = get_bound_text_element_id(element) {
                    if let Some(ti) = non_deleted(&elements, text_id) {
                        boxes.insert(
                            element.id.clone(),
                            (element.id.clone(), elements[ti].id.clone()),
                        );
                    }
                }
            }
        }
        for (container_id, text_id) in boxes.values() {
            let deleted = |id: &str| {
                elements
                    .iter()
                    .rfind(|e| e.id == id)
                    .is_none_or_else(|e| e.is_deleted)
            };
            if deleted(container_id) || deleted(text_id) {
                continue;
            }
            redraw_text_bounding_box(&mut elements, text_id, Some(container_id), m, self.env);
        }

        // redrawBoundArrows
        for id in changed {
            let Some(element) = elements.iter().rfind(|e| &e.id == id) else {
                continue;
            };
            if !element.is_deleted && is_bindable_element(element, true) {
                update_bound_elements(&mut elements, id, None, m, self.env);
            }
        }

        let mut next = SceneElementsMap::new();
        for (arc, element) in before.iter().zip(elements) {
            if **arc == element {
                next.insert(element.id.clone(), arc.clone());
            } else {
                let id = element.id.clone();
                let (a, b) = (element_json(arc), element_json(&element));
                let keys: Vec<String> = get_differences(&a, &b, &|_| true);
                self.touch(&id, keys.iter().map(String::as_str));
                next.insert(id, Arc::new(element));
            }
        }
        self.next = next;
    }

    /// `checkForVisibleDifference(previous, next, previousElements,
    /// nextElements)` for element `id`.
    fn check_for_visible_difference(
        &self,
        id: &str,
        previous_elements: &HashMap<String, Arc<Element>>,
    ) -> bool {
        let label_trimmed_empty =
            |e: &Element| e.text().is_some_and(|t| js_trim(&t.text).is_empty());
        let visible_element = |element: Option<&Arc<Element>>,
                               lookup: &dyn Fn(&str) -> Option<Arc<Element>>|
         -> Option<Arc<Element>> {
            let element = element?;
            if element.is_deleted {
                return None;
            }
            if label_trimmed_empty(element)
                && element
                    .bound_elements
                    .as_ref()
                    .is_none_or_else(|b| b.is_empty())
                && !lookup(
                    element
                        .text()
                        .and_then(|t| t.container_id.as_deref())
                        .unwrap_or(""),
                )
                .is_some_and(|c| is_arrow_element(&c))
            {
                return None;
            }
            Some(element.clone())
        };
        let lookup_prev = |id: &str| previous_elements.get(id).cloned();
        let lookup_next = |id: &str| self.next.get(id).cloned();

        let before = visible_element(previous_elements.get(id), &lookup_prev);
        let after = visible_element(self.next.get(id), &lookup_next);
        let (before, after) = match (before, after) {
            (Some(b), Some(a)) => (b, a),
            (None, None) => return false,
            _ => return true,
        };

        let visible_bindings =
            |element: &Element, lookup: &dyn Fn(&str) -> Option<Arc<Element>>| -> Value {
                Value::Array(
                    element
                        .bound_elements
                        .iter()
                        .flatten()
                        .filter(|binding| {
                            let label = lookup(&binding.id);
                            binding.kind != crate::model::BoundElementType::Text
                                || is_arrow_element(element)
                                || label.as_ref().is_none_or_else(|l| l.text().is_none())
                                || label.as_ref().is_some_and(|l| !label_trimmed_empty(l))
                        })
                        .map(|b| Value::String(format!("{}:{}", b.kind.as_str(), b.id)))
                        .collect(),
                )
            };

        let touched = self.touched.get(id);
        let same = |key: &str| !touched.is_some_and(|keys| keys.contains(key));
        get_differences(&element_json(&before), &element_json(&after), &same)
            .iter()
            .any(|key| match key.as_str() {
                "index" | "version" | "versionNonce" | "updated" | "created" => false,
                "boundElements" => !is_shallow_equal(
                    &visible_bindings(&before, &lookup_prev),
                    &visible_bindings(&after, &lookup_next),
                ),
                _ => true,
            })
    }
}

/// `String.prototype.trim()`.
fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

impl BindingRepairScene for ApplyCtx<'_> {
    fn get(&self, id: &str) -> Option<Element> {
        self.next.get(id).map(|e| e.as_ref().clone())
    }

    fn reread(&self, held: &Element) -> Element {
        // `held` is the caller's object: one shared with `prev` is replaced
        // on update (so `held` goes stale), any other is mutated in place
        match self.prev.get(&held.id) {
            Some(prev) if **prev == *held => held.clone(),
            _ => self
                .next
                .get(&held.id)
                .map(|e| e.as_ref().clone())
                .unwrap_or_else(|| held.clone()),
        }
    }

    /// The `updater` of `resolveConflicts`: only ever modifies the next
    /// element.
    fn update(&mut self, affected: &Element, updates: Updates) {
        let id = affected.id.clone();
        let Some(next_element) = self.next.get(&id).cloned() else {
            return;
        };
        let direction = self
            .flags
            .apply_direction
            .unwrap_or(ApplyDirection::Forward);
        let next_version = match direction {
            ApplyDirection::Forward => next_element.version + 1,
            ApplyDirection::Backward => next_element.version - 1,
        };
        let keys: Vec<String> = updates.0.keys().cloned().collect();

        let element = if self.is_shared(&id) {
            // a new instance, in case we didn't modify the element yet
            let mut element = next_element.as_ref().clone();
            let updates = updates.set("version", json!(next_version));
            new_element_with(&mut element, self.env, &updates, true);
            element
        } else {
            let prev_version = self.prev.get(&id).map(|e| e.version);
            let version = if prev_version != Some(next_element.version) {
                next_element.version
            } else {
                next_version
            };
            let mut element = next_element.as_ref().clone();
            let updates = updates.set("version", json!(version));
            let _ = mutate_element_json(&mut element, self.env, &updates.0);
            element
        };
        self.touch(&id, keys.iter().map(String::as_str));
        self.touch(&id, ["version", "versionNonce", "updated"]);
        self.affected.insert(id.clone());
        self.next.insert(id, Arc::new(element));
    }
}

/// `StoreSnapshot.empty().elements`.
pub fn empty_snapshot_elements() -> SceneElementsMap {
    StoreSnapshot::empty().elements
}
