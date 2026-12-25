//! Port of `packages/excalidraw/tests/element/groups.test.ts`
//! (`selectGroupsFromGivenElements`).
//!
//! Not ported: "does not repeatedly scan already selected groups during frame
//! dragging" counts property reads (a JS `Proxy`) inside
//! `getElementsInResizingFrame`; there is nothing to count in Rust.

use std::collections::BTreeMap;

use excalidraw_crossbuild_core::actions::groups::select_groups_from_given_elements;
use excalidraw_crossbuild_core::actions::new_element::{
    new_element, ElementOpts, GenericElementType,
};
use excalidraw_crossbuild_core::actions::ElementsState;
use excalidraw_crossbuild_core::env::DeterministicEnv;
use excalidraw_crossbuild_core::model::Element;

fn rectangle(env: &mut DeterministicEnv, id: &str, group_ids: &[&str]) -> Element {
    let opts = ElementOpts {
        id: Some(id.to_owned()),
        group_ids: group_ids.iter().map(|g| (*g).to_owned()).collect(),
        ..ElementOpts::rect(10.0, 10.0, 10.0, 10.0)
    };
    new_element(GenericElementType::Rectangle, &opts, env)
}

fn groups(ids: &[&str]) -> BTreeMap<String, bool> {
    ids.iter().map(|g| ((*g).to_owned(), true)).collect()
}

/// it("preserves nested group selection while editing a group")
#[test]
fn preserves_nested_group_selection_while_editing_a_group() {
    let mut env = DeterministicEnv::new(1);
    let elements = vec![
        rectangle(&mut env, "a", &["inner", "outer"]),
        rectangle(&mut env, "b", &["inner", "outer"]),
        rectangle(&mut env, "c", &["other", "outer"]),
        rectangle(&mut env, "d", &["other", "outer"]),
    ];
    let state = ElementsState::default();

    assert_eq!(
        select_groups_from_given_elements(&elements, &state),
        groups(&["outer"])
    );
    assert_eq!(
        select_groups_from_given_elements(
            &elements,
            &ElementsState {
                editing_group_id: Some("outer".into()),
                ..state.clone()
            }
        ),
        groups(&["inner", "other"])
    );
    assert!(state.selected_element_ids.is_empty());
    assert!(state.selected_group_ids.is_empty());
}

/// it("does not select singleton or ungrouped candidates")
#[test]
fn does_not_select_singleton_or_ungrouped_candidates() {
    let mut env = DeterministicEnv::new(1);
    let elements = vec![
        rectangle(&mut env, "a", &["singleton"]),
        rectangle(&mut env, "b", &[]),
    ];
    assert_eq!(
        select_groups_from_given_elements(&elements, &ElementsState::default()),
        groups(&[])
    );
}
