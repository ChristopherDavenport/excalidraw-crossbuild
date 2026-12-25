//! Port of `packages/history/src/history.ts`: [`History`] and the
//! `HistoryDelta` behaviour of [`StoreDelta`].

use super::capture_update::CaptureUpdateAction;
use super::delta::ApplyToOptions;
use super::store::{Store, StoreChange, StoreDelta};
use super::store_snapshot::StoreSnapshot;
use super::SceneElementsMap;
use crate::env::Env;
use crate::model::JsonMap;
use crate::text::TextMeasurer;

/// `HistoryChangedEvent` (`history.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryChangedEvent {
    pub is_undo_stack_empty: bool,
    pub is_redo_stack_empty: bool,
}

/// `History` (`history.ts`): the undo and redo stacks of `HistoryDelta`s.
#[derive(Clone, Debug, Default)]
pub struct History {
    pub undo_stack: Vec<StoreDelta>,
    pub redo_stack: Vec<StoreDelta>,
    /// The events `onHistoryChangedEmitter` triggered, oldest first; hosts
    /// drain them with [`History::take_events`].
    events: Vec<HistoryChangedEvent>,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_undo_stack_empty(&self) -> bool {
        self.undo_stack.is_empty()
    }

    pub fn is_redo_stack_empty(&self) -> bool {
        self.redo_stack.is_empty()
    }

    /// The `onHistoryChangedEmitter` events since the last call.
    pub fn take_events(&mut self) -> Vec<HistoryChangedEvent> {
        std::mem::take(&mut self.events)
    }

    fn trigger(&mut self) {
        self.events.push(HistoryChangedEvent {
            is_undo_stack_empty: self.is_undo_stack_empty(),
            is_redo_stack_empty: self.is_redo_stack_empty(),
        });
    }

    /// `clear()`.
    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// `record(delta)`: a non-empty local durable increment goes to the undo
    /// stack (inverted). The redo stack is cleared only by element changes.
    pub fn record(&mut self, delta: &StoreDelta, env: &mut dyn Env) {
        if delta.is_empty() || delta.is_history_delta {
            return;
        }
        let mut history_delta = StoreDelta::inverse(delta, env);
        history_delta.is_history_delta = true;
        let clears_redo = !history_delta.elements.is_empty();
        self.undo_stack.push(history_delta);
        if clears_redo {
            self.redo_stack.clear();
        }
        self.trigger();
    }

    /// `undo(elements, appState)`: `None` when there is nothing to undo.
    pub fn undo(
        &mut self,
        store: &mut Store,
        elements: &SceneElementsMap,
        app_state: &JsonMap,
        m: &dyn TextMeasurer,
        env: &mut dyn Env,
    ) -> Option<(SceneElementsMap, JsonMap)> {
        self.perform(store, elements, app_state, true, m, env)
    }

    /// `redo(elements, appState)`: `None` when there is nothing to redo.
    pub fn redo(
        &mut self,
        store: &mut Store,
        elements: &SceneElementsMap,
        app_state: &JsonMap,
        m: &dyn TextMeasurer,
        env: &mut dyn Env,
    ) -> Option<(SceneElementsMap, JsonMap)> {
        self.perform(store, elements, app_state, false, m, env)
    }

    fn pop(&mut self, undo: bool) -> Option<StoreDelta> {
        if undo {
            self.undo_stack.pop()
        } else {
            self.redo_stack.pop()
        }
    }

    /// `History.push(stack, entry)`: the inverse goes to the other stack.
    fn push(&mut self, undo: bool, entry: &StoreDelta, env: &mut dyn Env) {
        let inversed = StoreDelta::inverse(entry, env);
        if undo {
            self.redo_stack.push(inversed);
        } else {
            self.undo_stack.push(inversed);
        }
    }

    /// `perform(elements, appState, pop, push)`: applies entries until one
    /// makes a visible change, scheduling each applied delta as an
    /// `IMMEDIATELY` micro action (so it is emitted for sync).
    fn perform(
        &mut self,
        store: &mut Store,
        elements: &SceneElementsMap,
        app_state: &JsonMap,
        undo: bool,
        m: &dyn TextMeasurer,
        env: &mut dyn Env,
    ) -> Option<(SceneElementsMap, JsonMap)> {
        let result = self.perform_inner(store, elements, app_state, undo, m, env);
        // triggered once, before returning
        self.trigger();
        result
    }

    fn perform_inner(
        &mut self,
        store: &mut Store,
        elements: &SceneElementsMap,
        app_state: &JsonMap,
        undo: bool,
        m: &dyn TextMeasurer,
        env: &mut dyn Env,
    ) -> Option<(SceneElementsMap, JsonMap)> {
        let mut history_delta = self.pop(undo)?;
        let action = CaptureUpdateAction::Immediately;
        let mut prev_snapshot = store.snapshot().clone();
        let mut next_elements = elements.clone();
        let mut next_app_state = app_state.clone();

        loop {
            let contains_visible_change;
            {
                let (elements, app_state, visible) = apply_history_delta(
                    &mut history_delta,
                    &next_elements,
                    &next_app_state,
                    &prev_snapshot,
                    m,
                    env,
                );
                next_elements = elements;
                next_app_state = app_state;
                contains_visible_change = visible;

                let next_snapshot = prev_snapshot
                    .maybe_clone(action, Some(&next_elements), Some(&next_app_state), env)
                    .map(std::sync::Arc::new)
                    .unwrap_or_else(|| prev_snapshot.clone());
                let change = StoreChange::create(&prev_snapshot, &next_snapshot, env);
                let delta = StoreDelta::apply_latest_changes(
                    &history_delta,
                    &prev_snapshot.elements,
                    &next_elements,
                    env,
                );
                if !delta.is_empty() {
                    store.schedule_micro_action_change(action, change, Some(delta.clone()));
                    history_delta = delta;
                }
                prev_snapshot = next_snapshot;
            }
            self.push(undo, &history_delta, env);

            if contains_visible_change {
                break;
            }
            match self.pop(undo) {
                Some(next) => history_delta = next,
                None => break,
            }
        }
        Some((next_elements, next_app_state))
    }
}

/// `HistoryDelta.applyTo(elements, appState, snapshot)`: applies the delta
/// without its `version` / `versionNonce` (an undo is a new change), falling
/// back to the snapshot's copy of elements missing from the scene.
pub fn apply_history_delta(
    delta: &mut StoreDelta,
    elements: &SceneElementsMap,
    app_state: &JsonMap,
    snapshot: &StoreSnapshot,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> (SceneElementsMap, JsonMap, bool) {
    let options = ApplyToOptions {
        excluded_properties: vec!["version", "versionNonce"],
    };
    let (next_elements, elements_visible) =
        delta
            .elements
            .apply_to(elements, &snapshot.elements, &options, m, env);
    let (next_app_state, app_state_visible) = delta.app_state.apply_to(app_state, &next_elements);
    (
        next_elements,
        next_app_state,
        elements_visible || app_state_visible,
    )
}
