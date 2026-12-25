//! Structural editing: creating, inserting, deleting, duplicating, grouping
//! and re-ordering elements, as the editor's actions do.
//!
//! | module | upstream |
//! |---|---|
//! | [`new_element`] | `packages/element/src/newElement.ts` (element constructors) |
//! | [`insert`] | `Scene.insertElementsAtIndex` (`element/src/Scene.ts`), `App.insertNewElements`, paste (`App.addElementsFromPasteOrLibrary`, `AppDuplicate.duplicateAtSceneCoords`) |
//! | [`insert_images`] | inserting image files: `App.insertImages`, `initializeImage`, `newImagePlaceholder`, `getImageNaturalDimensions` (`excalidraw/components/App.tsx`) |
//! | [`selection`] | `packages/element/src/selection.ts` (`getSelectedElements`, `getElementsWithinSelection`, ...), `selectGroupsForSelectedElements` (`excalidraw/components/App.selection.ts`) |
//! | [`app_text`] | what a text edit is about: the queries of `AppText` and the target resolution of `startTextEditing` (`excalidraw/components/App.text.ts`) |
//! | [`arrow_text`] | dragging an arrow's label along it: `AppArrowText` (`excalidraw/components/App.arrowText.ts`), `LinearElementEditor.handleBoundTextDragging` |
//! | [`app_selection`] | the rest of `excalidraw/components/App.selection.ts` (`getSelectionStateForElements` and friends, `AppSelection`) |
//! | [`lasso`] | `packages/excalidraw/lasso/` (`getLassoSelectedElementIds`, `LassoTrail` without the drawing) |
//! | [`selection_tool`] | the selection tool's selection: `AppSelectionTool` (`excalidraw/components/App.selectionTool.ts`) and the parts of `App.tsx` it relies on, `actionSelectAll` |
//! | [`drawing_tool`] | drawing with the editor's tools: `handleCanvasPointerDown` and the pointer move and up handlers of `App.tsx` for the shape, frame, sticky-note, freedraw, line and arrow tools, `dragNewElement` (`element/src/dragElements.ts`), the drawing parts of `LinearElementEditor`, `actionFinalize` |
//! | [`groups`] | `packages/element/src/groups.ts` |
//! | [`frame`] | membership helpers of `packages/element/src/frame.ts`, `frameChildren.ts` |
//! | [`sort_elements`] | `packages/element/src/sortElements.ts` |
//! | [`duplicate`] | `packages/element/src/duplicate.ts`, `actionDuplicateSelection` |
//! | [`delete`] | `actionDeleteSelected` (`excalidraw/actions/actionDeleteSelected.tsx`), `fixBindingsAfterDeletion` (`element/src/binding.ts`) |
//! | [`zindex`] | `packages/element/src/zindex.ts` and the four actions of `actionZindex.tsx` |
//! | [`group`] | `actionGroup` / `actionUngroup` (`excalidraw/actions/actionGroup.tsx`) |
//! | [`history`] | `actionUndo` / `actionRedo` (`excalidraw/actions/actionHistory.tsx`) |
//!
//! Functions work on the scene's element array (`&mut Vec<Element>`, array
//! order is z-order, deleted elements included) and an [`ElementsState`],
//! the part of upstream's `AppState` they read (`selectedElementIds`,
//! `selectedGroupIds`, `editingGroupId`). Randomness (ids, seeds,
//! `versionNonce`) comes from [`Env`] in upstream's draw order, so in test
//! mode results match the web app exactly, versions included.
//!
//! The action-level functions ([`delete::action_delete_selected`],
//! [`duplicate::action_duplicate_selection`], [`zindex::action_send_backward`]
//! and friends, [`group::action_group`], [`group::action_ungroup`]) end the way
//! the app commits an action result: `scene.replaceAllElements(elements)`,
//! which runs `syncInvalidIndices`.
//!
//! UI state is mostly left out: callers get the ids that changed and, where
//! the action computes one cheaply, the next selection.

pub mod app_selection;
pub mod app_text;
pub mod arrow_text;
pub mod delete;
pub mod drawing_tool;
pub mod duplicate;
pub mod frame;
pub mod group;
pub mod groups;
pub mod history;
pub mod insert;
pub mod insert_images;
pub mod lasso;
pub mod line_editor;
pub mod new_element;
pub mod selection;
pub mod selection_tool;
pub mod sort_elements;
pub mod zindex;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::env::Env;
use crate::geometry::linear_element_editor::LinearElementEditor;
use crate::model::Element;
use crate::mutate::{bump_version, mutate_element};

pub use delete::{action_delete_selected, fix_bindings_after_deletion, DeleteResult};
pub use duplicate::{
    action_duplicate_selection, duplicate_element, duplicate_elements, DuplicateOptions,
    Duplication,
};
pub use group::{action_group, action_ungroup, GroupResult};
pub use insert::{
    insert_element, insert_elements_at_index, insert_new_element, insert_new_elements,
    paste_elements,
};
pub use new_element::*;
pub use selection::{get_selected_elements, select_groups_for_selected_elements};
pub use zindex::{
    action_bring_forward, action_bring_to_front, action_send_backward, action_send_to_back,
    move_all_left, move_all_right, move_one_left, move_one_right,
};

/// The selection part of upstream's `ElementsState` / `AppState`
/// (`selectedElementIds`, `selectedGroupIds`, `editingGroupId`), with the
/// line editor of a lone selected line or arrow (`selectedLinearElement`).
///
/// Use [`select_groups_for_selected_elements`] to derive a consistent state
/// from the elements a user tapped, as the editor does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ElementsState {
    pub selected_element_ids: BTreeSet<String>,
    /// `groupId -> selected`; `false` entries are kept as upstream keeps them.
    pub selected_group_ids: BTreeMap<String, bool>,
    pub editing_group_id: Option<String>,
    /// `selectedLinearElement`: the line editor (see `actions::line_editor`).
    /// The selection functions set it as upstream's
    /// `withLinearElementEditor` does.
    pub selected_linear_element: Option<LinearElementEditor>,
}

impl ElementsState {
    /// A state selecting `ids`, with no group selected or edited.
    pub fn with_selected<I, S>(ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            selected_element_ids: ids.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    /// `appState.selectedElementIds[id]`.
    pub fn is_selected(&self, id: &str) -> bool {
        self.selected_element_ids.contains(id)
    }

    /// `appState.selectedGroupIds[groupId]` (truthy).
    pub fn is_group_selected(&self, group_id: &str) -> bool {
        self.selected_group_ids
            .get(group_id)
            .copied()
            .unwrap_or(false)
    }

    /// `appState.editingGroupId`, `""` counting as none (JS truthiness).
    pub fn editing_group_id(&self) -> Option<&str> {
        self.editing_group_id.as_deref().filter(|g| !g.is_empty())
    }
}

/// `mutateElement` / `newElementWith` with an update that contains an object
/// or array value (`boundElements`, `groupIds`, bindings...): upstream counts
/// such a value as a change even when equal, so the element is always bumped.
pub(crate) fn mutate_with_object(
    element: &mut Element,
    env: &mut dyn Env,
    f: impl FnOnce(&mut Element),
) {
    if !mutate_element(element, env, f) {
        bump_version(element, env, None);
    }
}

/// `arrayToMap(elements)` over positions: id -> index of the last element
/// with that id (a JS `Map` built in order keeps the last value).
pub(crate) fn index_map(elements: &[Element]) -> HashMap<&str, usize> {
    elements
        .iter()
        .enumerate()
        .map(|(i, e)| (e.id.as_str(), i))
        .collect()
}

/// Ids of the elements that are new or whose `version`/`versionNonce`
/// differ from `before`, in `after`'s order.
pub fn changed_element_ids(before: &[Element], after: &[Element]) -> Vec<String> {
    let prev: HashMap<&str, (i64, i64)> = before
        .iter()
        .map(|e| (e.id.as_str(), (e.version, e.version_nonce)))
        .collect();
    after
        .iter()
        .filter(|e| prev.get(e.id.as_str()) != Some(&(e.version, e.version_nonce)))
        .map(|e| e.id.clone())
        .collect()
}
