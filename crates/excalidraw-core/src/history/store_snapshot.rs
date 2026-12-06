//! Port of `packages/history/src/storeSnapshot.ts`.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use indexmap::IndexMap;
use serde_json::Value;

use super::capture_update::CaptureUpdateAction;
use super::delta_base::{distinct, get_right_differences, is_right_different};
use super::store::StoreChange;
use super::types::{get_default_observed_app_state, get_observed_app_state};
use super::{hash_elements_version, hash_string, js_key_order, SceneElementsMap};
use crate::env::Env;
use crate::model::{Element, ElementData, JsonMap};
use crate::transform::update::{new_element_with_copy, Updates};

/// `StoreSnapshot.metadata`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapshotMetadata {
    pub did_elements_change: bool,
    pub did_app_state_change: bool,
    pub is_empty: bool,
}

/// `StoreSnapshot` (`storeSnapshot.ts`): the elements and observed app state
/// the store last captured. Elements that changed are deep copies; the
/// others are shared with the previous snapshot.
#[derive(Debug)]
pub struct StoreSnapshot {
    pub elements: SceneElementsMap,
    /// An `ObservedAppState`.
    pub app_state: JsonMap,
    pub metadata: SnapshotMetadata,
    last_changed_elements_hash: AtomicU32,
    last_changed_app_state_hash: AtomicU32,
}

impl StoreSnapshot {
    fn new(elements: SceneElementsMap, app_state: JsonMap, metadata: SnapshotMetadata) -> Self {
        Self {
            elements,
            app_state,
            metadata,
            last_changed_elements_hash: AtomicU32::new(0),
            last_changed_app_state_hash: AtomicU32::new(0),
        }
    }

    /// `StoreSnapshot.create(elements, appState, metadata)`. `app_state` is
    /// a `HistoryAppState` or an `ObservedAppState`.
    pub fn create(
        elements: SceneElementsMap,
        app_state: &JsonMap,
        did_elements_change: bool,
        did_app_state_change: bool,
    ) -> Self {
        Self::new(
            elements,
            get_observed_app_state(app_state),
            SnapshotMetadata {
                did_elements_change,
                did_app_state_change,
                is_empty: false,
            },
        )
    }

    /// `StoreSnapshot.empty()`.
    pub fn empty() -> Self {
        Self::new(
            SceneElementsMap::new(),
            get_default_observed_app_state(),
            SnapshotMetadata {
                is_empty: true,
                ..Default::default()
            },
        )
    }

    /// `snapshot.isEmpty()`.
    pub fn is_empty(&self) -> bool {
        self.metadata.is_empty
    }

    /// `getChangedElements(prevSnapshot)`: the elements that are not the
    /// same objects as in `prev`, plus deleted copies of the ones missing
    /// here (`newElementWith(prev, {isDeleted: true})`, which draws a nonce).
    pub fn get_changed_elements(
        &self,
        prev: &StoreSnapshot,
        env: &mut dyn Env,
    ) -> IndexMap<String, Arc<Element>> {
        let mut changed = IndexMap::new();
        for prev_element in prev.elements.values() {
            if !self.elements.contains_key(&prev_element.id) {
                changed.insert(
                    prev_element.id.clone(),
                    Arc::new(deleted_copy(prev_element, env)),
                );
            }
        }
        for next_element in self.elements.values() {
            let same = prev
                .elements
                .get(&next_element.id)
                .is_some_and(|p| Arc::ptr_eq(p, next_element));
            if !same {
                changed.insert(next_element.id.clone(), next_element.clone());
            }
        }
        changed
    }

    /// `getChangedAppState(prevSnapshot)`.
    pub fn get_changed_app_state(&self, prev: &StoreSnapshot) -> JsonMap {
        get_right_differences(&prev.app_state, &self.app_state, &distinct)
            .into_iter()
            .filter_map(|key| {
                let value = self.app_state.get(&key)?.clone();
                Some((key, value))
            })
            .collect()
    }

    /// `applyChange(change)`.
    pub fn apply_change(&self, change: &StoreChange) -> StoreSnapshot {
        let mut next_elements = self.elements.clone();
        for id in js_key_order(change.elements.keys()) {
            next_elements.insert(id.clone(), change.elements[id.as_str()].clone());
        }
        let mut app_state = self.app_state.clone();
        for (k, v) in &change.app_state {
            app_state.insert(k.clone(), v.clone());
        }
        StoreSnapshot::create(
            next_elements,
            &app_state,
            !change.elements.is_empty(),
            !change.app_state.is_empty(),
        )
    }

    /// `maybeClone(action, elements, appState)`: `None` when nothing changed
    /// (upstream returns `this`). `app_state` is a `HistoryAppState` or an
    /// `ObservedAppState`. Hashes of the last change are compared only for
    /// `EVENTUALLY`.
    pub fn maybe_clone(
        &self,
        action: CaptureUpdateAction,
        elements: Option<&SceneElementsMap>,
        app_state: Option<&JsonMap>,
        env: &mut dyn Env,
    ) -> Option<StoreSnapshot> {
        let should_compare_hashes = action == CaptureUpdateAction::Eventually;

        let next_elements = elements
            .and_then(|elements| self.detect_changed_elements(elements, should_compare_hashes, env))
            .map(|changed| self.create_elements_snapshot(&changed));
        let next_app_state = app_state.and_then(|app_state| {
            let observed = get_observed_app_state(app_state);
            self.detect_changed_app_state(&observed, should_compare_hashes)
                .then_some(observed)
        });

        let did_elements_change = next_elements.is_some();
        let did_app_state_change = next_app_state.is_some();
        if !did_elements_change && !did_app_state_change {
            return None;
        }
        Some(StoreSnapshot::new(
            next_elements.unwrap_or_else(|| self.elements.clone()),
            next_app_state.unwrap_or_else(|| self.app_state.clone()),
            SnapshotMetadata {
                did_elements_change,
                did_app_state_change,
                is_empty: false,
            },
        ))
    }

    /// `detectChangedAppState(nextObservedAppState, options)`.
    fn detect_changed_app_state(&self, next: &JsonMap, should_compare_hashes: bool) -> bool {
        if !is_right_different(&self.app_state, next, &distinct) {
            return false;
        }
        let hash = hash_string(&crate::json::stringify(&Value::Object(next.clone()), 0));
        if should_compare_hashes && self.last_changed_app_state_hash.load(Ordering::Relaxed) == hash
        {
            return false;
        }
        self.last_changed_app_state_hash
            .store(hash, Ordering::Relaxed);
        true
    }

    /// `detectChangedElements(nextElements, options)`: elements added, with
    /// a higher version, or missing (as deleted copies).
    fn detect_changed_elements(
        &self,
        next_elements: &SceneElementsMap,
        should_compare_hashes: bool,
        env: &mut dyn Env,
    ) -> Option<SceneElementsMap> {
        let mut changed = SceneElementsMap::new();
        for prev_element in self.elements.values() {
            if !next_elements.contains_key(&prev_element.id) {
                changed.insert(
                    prev_element.id.clone(),
                    Arc::new(deleted_copy(prev_element, env)),
                );
            }
        }
        for next_element in next_elements.values() {
            let is_change = match self.elements.get(&next_element.id) {
                None => true,
                Some(prev) => prev.version < next_element.version,
            };
            if is_change {
                if is_uninitialized_image(next_element) {
                    continue;
                }
                changed.insert(next_element.id.clone(), next_element.clone());
            }
        }
        if changed.is_empty() {
            return None;
        }
        let hash = hash_elements_version(changed.values().map(|e| e.as_ref()));
        if should_compare_hashes && self.last_changed_elements_hash.load(Ordering::Relaxed) == hash
        {
            return None;
        }
        self.last_changed_elements_hash
            .store(hash, Ordering::Relaxed);
        Some(changed)
    }

    /// `createElementsSnapshot(changedElements)`: shares the unchanged
    /// elements, deep-copies the changed ones.
    fn create_elements_snapshot(&self, changed: &SceneElementsMap) -> SceneElementsMap {
        let mut cloned = self.elements.clone();
        for element in changed.values() {
            cloned.insert(element.id.clone(), Arc::new(element.as_ref().clone()));
        }
        cloned
    }
}

/// `newElementWith(element, {isDeleted: true})`.
fn deleted_copy(element: &Element, env: &mut dyn Env) -> Element {
    new_element_with_copy(element, env, &Updates::new().bool("isDeleted", true), false)
}

/// `isImageElement(element) && !isInitializedImageElement(element)`.
fn is_uninitialized_image(element: &Element) -> bool {
    matches!(&element.data, ElementData::Image(image) if !image.file_id.as_deref().is_some_and(|id| !id.is_empty()))
}
