//! Port of `packages/history/src/store.ts`: [`Store`], [`StoreDelta`],
//! [`StoreChange`] and the increments.

use std::sync::Arc;

use indexmap::IndexMap;
use serde_json::{json, Value};

use super::capture_update::CaptureUpdateAction;
use super::delta::{AppStateDelta, ElementsDelta};
use super::history::History;
use super::store_snapshot::StoreSnapshot;
use super::types::get_observed_app_state;
use super::{elements_map, SceneElementsMap};
use crate::env::Env;
use crate::fractional_index::sync_invalid_indices_immutable;
use crate::model::{Element, JsonMap};

/// `StoreChange` (`store.ts`): the elements (whole) and observed app state
/// properties that changed between two snapshots.
#[derive(Clone, Debug, Default)]
pub struct StoreChange {
    pub elements: IndexMap<String, Arc<Element>>,
    pub app_state: JsonMap,
}

impl StoreChange {
    /// `StoreChange.create(prevSnapshot, nextSnapshot)`.
    pub fn create(prev: &StoreSnapshot, next: &StoreSnapshot, env: &mut dyn Env) -> Self {
        Self {
            elements: next.get_changed_elements(prev, env),
            app_state: next.get_changed_app_state(prev),
        }
    }

    pub fn to_json(&self) -> Value {
        let elements: JsonMap = self
            .elements
            .iter()
            .map(|(id, e)| (id.clone(), e.to_json()))
            .collect();
        json!({ "elements": elements, "appState": self.app_state })
    }
}

/// `StoreDelta` (`store.ts`), and `HistoryDelta` (`history.ts`) when
/// `is_history_delta` is set: history does not record its own deltas again.
#[derive(Clone, Debug, PartialEq)]
pub struct StoreDelta {
    pub id: String,
    pub elements: ElementsDelta,
    pub app_state: AppStateDelta,
    pub is_history_delta: bool,
}

impl StoreDelta {
    /// `StoreDelta.create(elements, appState, opts)`: draws an id
    /// (`randomId()`) unless one is given.
    pub fn create(
        elements: ElementsDelta,
        app_state: AppStateDelta,
        id: Option<String>,
        is_history_delta: bool,
        env: &mut dyn Env,
    ) -> Self {
        let id = id.unwrap_or_else(|| env.random_id());
        Self {
            id,
            elements,
            app_state,
            is_history_delta,
        }
    }

    /// `StoreDelta.calculate(prevSnapshot, nextSnapshot)`.
    pub fn calculate(prev: &StoreSnapshot, next: &StoreSnapshot, env: &mut dyn Env) -> Self {
        let elements = if next.metadata.did_elements_change {
            ElementsDelta::calculate(&prev.elements, &next.elements, env)
        } else {
            ElementsDelta::empty()
        };
        let app_state = if next.metadata.did_app_state_change {
            AppStateDelta::calculate(&prev.app_state, &next.app_state)
        } else {
            AppStateDelta::empty()
        };
        Self::create(elements, app_state, None, false, env)
    }

    /// `StoreDelta.load(dto)` / `restore(dto)` from the JSON of
    /// [`StoreDelta::to_json`].
    pub fn load(value: &Value) -> Option<Self> {
        let id = value.get("id")?.as_str()?.to_owned();
        let elements = ElementsDelta::from_json(value.get("elements")?)?;
        let app_state = AppStateDelta::from_json(value.get("appState")?)?;
        Some(Self {
            id,
            elements,
            app_state,
            is_history_delta: false,
        })
    }

    /// `StoreDelta.squash(...deltas)`.
    pub fn squash(deltas: &[StoreDelta], env: &mut dyn Env) -> Self {
        let mut aggregated = Self::empty(env);
        for delta in deltas {
            aggregated.elements.squash(&delta.elements);
            aggregated.app_state.squash(&delta.app_state);
        }
        aggregated
    }

    /// `StoreDelta.inverse(delta)` (draws a new id); a `HistoryDelta` stays
    /// one.
    pub fn inverse(delta: &StoreDelta, env: &mut dyn Env) -> Self {
        Self::create(
            delta.elements.inverse(),
            delta.app_state.inverse(),
            None,
            delta.is_history_delta,
            env,
        )
    }

    /// `StoreDelta.applyLatestChanges(delta, prevElements, nextElements,
    /// modifierOptions)`: keeps the id.
    pub fn apply_latest_changes(
        delta: &StoreDelta,
        prev_elements: &SceneElementsMap,
        next_elements: &SceneElementsMap,
        env: &mut dyn Env,
    ) -> Self {
        Self::create(
            delta
                .elements
                .apply_latest_changes(prev_elements, next_elements, None),
            delta.app_state.clone(),
            Some(delta.id.clone()),
            delta.is_history_delta,
            env,
        )
    }

    /// `StoreDelta.empty()` (draws an id).
    pub fn empty(env: &mut dyn Env) -> Self {
        Self::create(
            ElementsDelta::empty(),
            AppStateDelta::empty(),
            None,
            false,
            env,
        )
    }

    /// `delta.isEmpty()`.
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty() && self.app_state.is_empty()
    }

    /// `JSON.stringify(delta)`'s object.
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "elements": self.elements.to_json(),
            "appState": self.app_state.to_json(),
        })
    }
}

/// `DurableIncrement` / `EphemeralIncrement` (`store.ts`).
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)] // short-lived; mirrors upstream's classes
pub enum StoreIncrement {
    /// A captured change, with the delta that history records.
    Durable {
        change: StoreChange,
        delta: StoreDelta,
    },
    /// A change that is not recorded (remote updates, in-progress gestures).
    Ephemeral { change: StoreChange },
}

impl StoreIncrement {
    pub fn change(&self) -> &StoreChange {
        match self {
            Self::Durable { change, .. } | Self::Ephemeral { change } => change,
        }
    }

    pub fn is_durable(&self) -> bool {
        matches!(self, Self::Durable { .. })
    }

    /// `JSON.stringify(increment)`'s object.
    pub fn to_json(&self) -> Value {
        match self {
            Self::Durable { change, delta } => json!({
                "type": "durable",
                "change": change.to_json(),
                "delta": delta.to_json(),
            }),
            Self::Ephemeral { change } => json!({
                "type": "ephemeral",
                "change": change.to_json(),
            }),
        }
    }
}

/// A scheduled micro action: `processAction({action, change, delta})`.
#[derive(Clone, Debug)]
struct MicroAction {
    action: CaptureUpdateAction,
    change: StoreChange,
    delta: Option<StoreDelta>,
}

/// `Store` (`store.ts`): captures changes of the scene and app state as
/// snapshots and increments.
///
/// Its two emitters are replaced by arguments and a buffer:
/// - `onDurableIncrementEmitter`, which the editor wires to
///   `history.record`, is the `history` argument of [`Store::commit`];
/// - `onStoreIncrementEmitter` has a subscriber while
///   [`Store::increments`] is `Some`, and its increments are collected there
///   (take them with [`Store::take_increments`]). Whether there is a
///   subscriber matters: `EVENTUALLY` commits do nothing without one.
#[derive(Clone, Debug)]
pub struct Store {
    snapshot: Arc<StoreSnapshot>,
    scheduled_macro_actions: Vec<CaptureUpdateAction>,
    scheduled_micro_actions: Vec<MicroAction>,
    pub increments: Option<Vec<StoreIncrement>>,
}

impl Default for Store {
    fn default() -> Self {
        Self::new()
    }
}

impl Store {
    pub fn new() -> Self {
        Self {
            snapshot: Arc::new(StoreSnapshot::empty()),
            scheduled_macro_actions: Vec::new(),
            scheduled_micro_actions: Vec::new(),
            increments: None,
        }
    }

    /// `store.snapshot`.
    pub fn snapshot(&self) -> &Arc<StoreSnapshot> {
        &self.snapshot
    }

    /// Subscribes to (`true`) or unsubscribes from the store increments.
    pub fn set_increments_enabled(&mut self, enabled: bool) {
        match (enabled, self.increments.is_some()) {
            (true, false) => self.increments = Some(Vec::new()),
            (false, true) => self.increments = None,
            _ => {}
        }
    }

    /// The increments emitted since the last call.
    pub fn take_increments(&mut self) -> Vec<StoreIncrement> {
        self.increments
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// `scheduleAction(action)`.
    pub fn schedule_action(&mut self, action: CaptureUpdateAction) {
        if !self.scheduled_macro_actions.contains(&action) {
            self.scheduled_macro_actions.push(action);
        }
    }

    /// `scheduleCapture()`.
    pub fn schedule_capture(&mut self) {
        self.schedule_action(CaptureUpdateAction::Immediately);
    }

    /// `scheduleMicroAction({action, change, delta})`.
    pub fn schedule_micro_action_change(
        &mut self,
        action: CaptureUpdateAction,
        change: StoreChange,
        delta: Option<StoreDelta>,
    ) {
        self.scheduled_micro_actions.push(MicroAction {
            action,
            change,
            delta,
        });
    }

    /// `scheduleMicroAction({action, elements, appState})`, as
    /// `updateScene({elements, appState, captureUpdate})` calls it: the
    /// change between the host's current scene (`current_elements`,
    /// `current_app_state`) and the given elements (their invalid indices
    /// fixed on copies) and app state.
    pub fn schedule_micro_action(
        &mut self,
        action: CaptureUpdateAction,
        current_elements: &[Element],
        current_app_state: &JsonMap,
        elements: Option<&[Element]>,
        app_state: Option<&JsonMap>,
        env: &mut dyn Env,
    ) {
        let current = StoreSnapshot::create(
            elements_map(current_elements),
            current_app_state,
            false,
            false,
        );
        let synced = elements.map(|elements| sync_invalid_indices_immutable(elements, env));
        let scheduled = current.maybe_clone(
            action,
            synced
                .as_ref()
                .map(|e| elements_map_shared(e, &current.elements))
                .as_ref(),
            app_state,
            env,
        );
        let change = match &scheduled {
            Some(scheduled) => StoreChange::create(&current, scheduled, env),
            None => StoreChange::default(),
        };
        self.schedule_micro_action_change(action, change, None);
    }

    /// `commit(elements, appState)`: runs the scheduled micro actions, then
    /// the scheduled macro action (`IMMEDIATELY` over `NEVER` over the
    /// default `EVENTUALLY`). Durable increments are recorded in `history`.
    pub fn commit(
        &mut self,
        elements: Option<&[Element]>,
        app_state: Option<&JsonMap>,
        mut history: Option<&mut History>,
        env: &mut dyn Env,
    ) {
        self.flush_micro_actions(history.as_deref_mut(), env);
        let action = self.get_scheduled_macro_action();
        // `processAction` returns before reading the elements; skip the map
        if action == CaptureUpdateAction::Eventually && self.increments.is_none() {
            self.scheduled_macro_actions.clear();
            return;
        }
        let elements = elements.map(|e| elements_map_shared(e, &self.snapshot.elements));
        self.process_action(action, elements.as_ref(), app_state, history, env);
        self.scheduled_macro_actions.clear();
    }

    /// [`Store::commit`] with elements already in a map.
    pub fn commit_map(
        &mut self,
        elements: &SceneElementsMap,
        app_state: &JsonMap,
        mut history: Option<&mut History>,
        env: &mut dyn Env,
    ) {
        self.flush_micro_actions(history.as_deref_mut(), env);
        let action = self.get_scheduled_macro_action();
        self.process_action(action, Some(elements), Some(app_state), history, env);
        self.scheduled_macro_actions.clear();
    }

    /// `clear()`.
    pub fn clear(&mut self) {
        self.snapshot = Arc::new(StoreSnapshot::empty());
        self.scheduled_macro_actions.clear();
    }

    fn flush_micro_actions(&mut self, mut history: Option<&mut History>, env: &mut dyn Env) {
        for micro in std::mem::take(&mut self.scheduled_micro_actions) {
            self.process_change(micro, history.as_deref_mut(), env);
        }
    }

    fn get_scheduled_macro_action(&self) -> CaptureUpdateAction {
        if self
            .scheduled_macro_actions
            .contains(&CaptureUpdateAction::Immediately)
        {
            CaptureUpdateAction::Immediately
        } else if self
            .scheduled_macro_actions
            .contains(&CaptureUpdateAction::Never)
        {
            CaptureUpdateAction::Never
        } else {
            CaptureUpdateAction::Eventually
        }
    }

    /// `processAction({action, change, delta})`.
    fn process_change(
        &mut self,
        micro: MicroAction,
        history: Option<&mut History>,
        env: &mut dyn Env,
    ) {
        if micro.action == CaptureUpdateAction::Eventually && self.increments.is_none() {
            return;
        }
        let next = Arc::new(self.snapshot.apply_change(&micro.change));
        self.emit(
            micro.action,
            &next,
            Some(micro.change),
            micro.delta,
            history,
            env,
        );
    }

    /// `processAction({action, elements, appState})`.
    fn process_action(
        &mut self,
        action: CaptureUpdateAction,
        elements: Option<&SceneElementsMap>,
        app_state: Option<&JsonMap>,
        history: Option<&mut History>,
        env: &mut dyn Env,
    ) {
        if action == CaptureUpdateAction::Eventually && self.increments.is_none() {
            return;
        }
        if elements.is_none() && app_state.is_none() {
            return;
        }
        let Some(next) = self.snapshot.maybe_clone(action, elements, app_state, env) else {
            return;
        };
        self.emit(action, &Arc::new(next), None, None, history, env);
    }

    fn emit(
        &mut self,
        action: CaptureUpdateAction,
        next: &Arc<StoreSnapshot>,
        change: Option<StoreChange>,
        delta: Option<StoreDelta>,
        history: Option<&mut History>,
        env: &mut dyn Env,
    ) {
        match action {
            CaptureUpdateAction::Immediately => {
                // emitDurableIncrement
                let change =
                    change.unwrap_or_else(|| StoreChange::create(&self.snapshot, next, env));
                let delta =
                    delta.unwrap_or_else(|| StoreDelta::calculate(&self.snapshot, next, env));
                if !delta.is_empty() {
                    if let Some(history) = history {
                        history.record(&delta, env);
                    }
                    if let Some(increments) = &mut self.increments {
                        increments.push(StoreIncrement::Durable { change, delta });
                    }
                }
                self.snapshot = next.clone();
            }
            CaptureUpdateAction::Never | CaptureUpdateAction::Eventually => {
                // emitEphemeralIncrement
                if self.increments.is_some() || change.is_none() {
                    let change =
                        change.unwrap_or_else(|| StoreChange::create(&self.snapshot, next, env));
                    if let Some(increments) = &mut self.increments {
                        increments.push(StoreIncrement::Ephemeral { change });
                    }
                }
                if action == CaptureUpdateAction::Never {
                    self.snapshot = next.clone();
                }
            }
        }
    }

    /// Replaces the snapshot (`store.snapshot = ...`).
    pub fn set_snapshot(&mut self, snapshot: Arc<StoreSnapshot>) {
        self.snapshot = snapshot;
    }
}

/// `arrayToMap(elements)` for `snapshot.maybeClone`, sharing the elements
/// that `snapshot` already holds unchanged (same id, version and
/// versionNonce) instead of copying them, so a commit deep-copies only the
/// changed elements, as upstream's snapshot does. `detectChangedElements`
/// reads only the id and version of an element whose version isn't higher
/// than the snapshot's, so the result is the same as with copies.
fn elements_map_shared(elements: &[Element], snapshot: &SceneElementsMap) -> SceneElementsMap {
    elements
        .iter()
        .map(|e| {
            let element = match snapshot.get(&e.id) {
                Some(prev)
                    if prev.version == e.version && prev.version_nonce == e.version_nonce =>
                {
                    prev.clone()
                }
                _ => Arc::new(e.clone()),
            };
            (e.id.clone(), element)
        })
        .collect()
}

/// The observed app state of a `HistoryAppState`, for hosts.
pub fn observed(app_state: &JsonMap) -> JsonMap {
    get_observed_app_state(app_state)
}
