//! Port of `packages/excalidraw/tests/data/reconcile.test.ts`, plus the
//! `bumpElementVersions` tests from `packages/excalidraw/tests/data/restore.test.ts`.

use std::collections::{HashMap, HashSet};

use excalidraw_crossbuild_core::fractional_index::sync_invalid_indices;
use excalidraw_crossbuild_core::mutate::mutate_element;
use excalidraw_crossbuild_core::reconcile::{
    bump_element_versions, reconcile_elements, LocalInProgress,
};
use excalidraw_crossbuild_core::{DeterministicEnv, Element, Env};
use serde_json::json;

fn element(id: &str, version: i64, version_nonce: i64, index: Option<&str>) -> Element {
    Element::from_json(json!({
        "id": id, "type": "rectangle", "x": 0, "y": 0, "width": 100, "height": 100,
        "angle": 0, "strokeColor": "#1e1e1e", "backgroundColor": "transparent",
        "fillStyle": "solid", "strokeWidth": 2, "strokeStyle": "solid", "roughness": 1,
        "opacity": 100, "groupIds": [], "frameId": null, "index": index,
        "roundness": null, "seed": 1, "version": version, "versionNonce": version_nonce,
        "isDeleted": false, "boundElements": null, "updated": 1, "link": null, "locked": false
    }))
    .unwrap()
}

type Cache = HashMap<String, Element>;

/// `createElement({ uid })`: parses `"A"` / `"A:2"` into `(uid, id, version)`.
fn parse_uid(uid: &str) -> (String, String, Option<i64>) {
    let (id, version) = match uid.split_once(':') {
        Some((id, v)) => (id, Some(v.parse::<i64>().unwrap())),
        None => (uid, None),
    };
    // `version ? `${id}:${version}` : id`
    let uid = match version {
        Some(v) if v != 0 => format!("{id}:{v}"),
        _ => id.to_owned(),
    };
    (uid, id.to_owned(), version)
}

/// `idsToElements`: elements sharing a uid between the local and remote
/// lists are copies of the same element (including the index and version it
/// got from syncing the first list).
fn ids_to_elements(ids: &[&str], cache: &mut Cache, env: &mut dyn Env) -> Vec<Element> {
    let mut acc = Vec::new();
    let mut uids = Vec::new();
    for raw in ids {
        let (uid, id, version) = parse_uid(raw);
        // createElement draws a nonce whether or not the element is cached
        let version_nonce = env.random_integer();
        let elem = match cache.get(&uid) {
            Some(cached) => cached.clone(),
            None => element(&id, version.unwrap_or(0), version_nonce, None),
        };
        acc.push(elem);
        uids.push(uid);
    }
    sync_invalid_indices(&mut acc, env).unwrap();
    // upstream caches the objects, which the sync then mutates
    for (uid, elem) in uids.into_iter().zip(&acc) {
        cache.insert(uid, elem.clone());
    }
    acc
}

fn ids(elements: &[Element]) -> Vec<String> {
    elements.iter().map(|e| e.id.clone()).collect()
}

/// `test(local, remote, target)`.
fn test(local: &[&str], remote: &[&str], target: &[&str]) {
    let mut env = DeterministicEnv::new(42);
    let no_app_state = LocalInProgress::default();
    let mut cache = Cache::new();
    let local_els = ids_to_elements(local, &mut cache, &mut env);
    let remote_els = ids_to_elements(remote, &mut cache, &mut env);

    let reconciled = reconcile_elements(
        local_els.clone(),
        remote_els.clone(),
        &no_app_state,
        &mut env,
    )
    .unwrap();

    let reconciled_ids = ids(&reconciled);
    let reconciled_indices: Vec<_> = reconciled.iter().map(|e| e.index.clone()).collect();
    let ctx = format!("local {local:?}, remote {remote:?}");

    assert_eq!(target.len(), reconciled.len(), "{ctx}");
    // expect no duplicated indices
    assert_eq!(
        reconciled_indices.len(),
        reconciled_indices.iter().collect::<HashSet<_>>().len(),
        "{ctx}"
    );
    let target_ids: Vec<String> = target
        .iter()
        .map(|uid| {
            let (id, source) = uid.split_once(':').unwrap();
            assert!(source == "L" || source == "R");
            id.to_owned()
        })
        .collect();
    assert_eq!(reconciled_ids, target_ids, "remote reconciliation: {ctx}");

    // convergent reconciliation on the remote client
    assert_eq!(
        ids(&reconcile_elements(
            remote_els.clone(),
            local_els.clone(),
            &no_app_state,
            &mut env
        )
        .unwrap()),
        reconciled_ids,
        "convergent reconciliation: {ctx}"
    );

    // bidirectional re-reconciliation on remote client
    assert_eq!(
        ids(&reconcile_elements(
            remote_els.clone(),
            reconciled.clone(),
            &no_app_state,
            &mut env
        )
        .unwrap()),
        reconciled_ids,
        "local re-reconciliation: {ctx}"
    );
}

#[test]
fn reconcile_elements_cases() {
    // -------------------------------------------------------------------------
    //
    // in following tests, we pass:
    //  (1) an array of local elements and their version (:1, :2...)
    //  (2) an array of remote elements and their version (:1, :2...)
    //  (3) expected reconciled elements
    //
    // in the reconciled array:
    //  :L means local element was resolved
    //  :R means remote element was resolved
    //
    // if versions are missing, it defaults to version 0
    // -------------------------------------------------------------------------

    test(&["A:1", "B:1", "C:1"], &["B:2"], &["A:L", "B:R", "C:L"]);
    test(
        &["A:1", "B:1", "C"],
        &["B:2", "A:2"],
        &["B:R", "A:R", "C:L"],
    );
    test(
        &["A:2", "B:1", "C"],
        &["B:2", "A:1"],
        &["A:L", "B:R", "C:L"],
    );
    test(&["A:1", "C:1"], &["B:1"], &["A:L", "B:R", "C:L"]);
    test(&["A", "B"], &["A:1"], &["A:R", "B:L"]);
    test(&["A"], &["A", "B"], &["A:L", "B:R"]);
    test(&["A"], &["A:1", "B"], &["A:R", "B:R"]);
    test(&["A:2"], &["A:1", "B"], &["A:L", "B:R"]);
    test(&["A:2"], &["B", "A:1"], &["A:L", "B:R"]);
    test(&["A:1"], &["B", "A:2"], &["B:R", "A:R"]);
    test(&["A"], &["A:1"], &["A:R"]);
    test(
        &["A", "B:1", "D"],
        &["B", "C:2", "A"],
        &["C:R", "A:R", "B:L", "D:L"],
    );

    // some of the following tests are kinda arbitrary and they're less
    // likely to happen in real-world cases
    test(&["A", "B"], &["B:1", "A:1"], &["B:R", "A:R"]);
    test(&["A:2", "B:2"], &["B:1", "A:1"], &["A:L", "B:L"]);
    test(
        &["A", "B", "C"],
        &["A", "B:2", "G", "C"],
        &["A:L", "B:R", "G:R", "C:L"],
    );
    test(
        &["A", "B", "C"],
        &["A", "B:2", "G"],
        &["A:R", "B:R", "C:L", "G:R"],
    );
    test(
        &["A:2", "B:2", "C"],
        &["D", "B:1", "A:3"],
        &["D:R", "B:L", "A:R", "C:L"],
    );
    test(
        &["A:2", "B:2", "C"],
        &["D", "B:2", "A:3", "C"],
        &["D:R", "B:L", "A:R", "C:L"],
    );
    test(
        &["A", "B", "C", "D", "E", "F"],
        &["A", "B:2", "X", "E:2", "F", "Y"],
        &["A:L", "B:R", "X:R", "C:L", "E:R", "D:L", "F:L", "Y:R"],
    );

    // fractional elements (previously annotated)
    test(
        &["A", "B", "C"],
        &["A", "B", "X", "Y", "Z"],
        &["A:R", "B:R", "C:L", "X:R", "Y:R", "Z:R"],
    );

    test(&["A"], &["X", "Y"], &["A:L", "X:R", "Y:R"]);
    test(&["A"], &["X", "Y", "Z"], &["A:L", "X:R", "Y:R", "Z:R"]);
    test(
        &["A", "B"],
        &["C", "D", "F"],
        &["A:L", "C:R", "B:L", "D:R", "F:R"],
    );

    test(
        &["A", "B", "C", "D"],
        &["C:1", "B", "D:1"],
        &["A:L", "C:R", "B:L", "D:R"],
    );
    test(
        &["A", "B", "C"],
        &["X", "A", "Y", "B", "Z"],
        &["X:R", "A:R", "Y:R", "B:L", "C:L", "Z:R"],
    );
    test(
        &["B", "A", "C"],
        &["X", "A", "Y", "B", "Z"],
        &["X:R", "A:R", "C:L", "Y:R", "B:R", "Z:R"],
    );
    test(&["A", "B"], &["A", "X", "Y"], &["A:R", "B:L", "X:R", "Y:R"]);
    test(
        &["A", "B", "C", "D", "E"],
        &["A", "X", "C", "Y", "D", "Z"],
        &["A:R", "B:L", "X:R", "C:R", "Y:R", "D:R", "E:L", "Z:R"],
    );
    test(
        &["X", "Y", "Z"],
        &["A", "B", "C"],
        &["A:R", "X:L", "B:R", "Y:L", "C:R", "Z:L"],
    );
    test(
        &["X", "Y", "Z"],
        &["A", "B", "C", "X", "D", "Y", "Z"],
        &["A:R", "B:R", "C:R", "X:L", "D:R", "Y:L", "Z:L"],
    );
    test(
        &["A", "B", "C", "D", "E"],
        &["C", "X", "A", "Y", "D", "E:1"],
        &["B:L", "C:L", "X:R", "A:R", "Y:R", "D:R", "E:R"],
    );
    test(
        &["C:1", "B", "D:1"],
        &["A", "B", "C:1", "D:1"],
        &["A:R", "B:R", "C:R", "D:R"],
    );

    test(
        &["C:1", "B", "D:1"],
        &["A", "B", "C:2", "D:1"],
        &["A:R", "B:L", "C:R", "D:L"],
    );

    test(
        &["A", "B", "C", "D"],
        &["A", "C:1", "B", "D:1"],
        &["A:L", "C:R", "B:L", "D:R"],
    );

    test(
        &["A", "B", "C", "D"],
        &["C", "X", "B", "Y", "A", "Z"],
        &["C:R", "D:L", "X:R", "B:R", "Y:R", "A:R", "Z:R"],
    );

    test(
        &["A", "B", "C", "D"],
        &["A", "B:1", "C:1"],
        &["A:R", "B:R", "C:R", "D:L"],
    );

    test(
        &["A", "B", "C", "D"],
        &["A", "C:1", "B:1"],
        &["A:R", "C:R", "B:R", "D:L"],
    );

    test(
        &["A", "B", "C", "D"],
        &["A", "C:1", "B", "D:1"],
        &["A:R", "C:R", "B:R", "D:R"],
    );

    test(&["A:1", "B:1", "C"], &["B:2"], &["A:L", "B:R", "C:L"]);
    test(
        &["A:1", "B:1", "C"],
        &["B:2", "C:2"],
        &["A:L", "B:R", "C:R"],
    );
    test(
        &["A", "B"],
        &["A", "C", "B", "D"],
        &["A:R", "C:R", "B:R", "D:R"],
    );
    test(&["A", "B"], &["B", "C", "D"], &["A:L", "B:R", "C:R", "D:R"]);
    test(&["A", "B"], &["C", "D"], &["A:L", "C:R", "B:L", "D:R"]);
    test(&["A", "B"], &["A", "B:1"], &["A:L", "B:R"]);
    test(&["A:2", "B"], &["A", "B:1"], &["A:L", "B:R"]);
    test(&["A:2", "B:2"], &["B:1"], &["A:L", "B:L"]);
    test(&["A:2", "B:2"], &["B:1", "C"], &["A:L", "B:L", "C:R"]);
    test(&["A:2", "B:2"], &["A", "C", "B:1"], &["A:L", "B:L", "C:R"]);

    // concurrent convergency
    test(
        &["A", "B", "C"],
        &["A", "B", "D"],
        &["A:R", "B:R", "C:L", "D:R"],
    );
    test(
        &["A", "B", "E"],
        &["A", "B", "D"],
        &["A:R", "B:R", "D:R", "E:L"],
    );
    test(
        &["A", "B", "C"],
        &["A", "B", "D", "E"],
        &["A:R", "B:R", "C:L", "D:R", "E:R"],
    );
    test(
        &["A", "B", "E"],
        &["A", "B", "D", "C"],
        &["A:R", "B:R", "D:R", "E:L", "C:R"],
    );
    test(&["A", "B"], &["B", "D"], &["A:L", "B:R", "D:R"]);
    test(
        &["C", "A", "B"],
        &["C", "B", "D"],
        &["C:R", "A:L", "B:R", "D:R"],
    );
}

#[test]
fn takes_a_newer_remote_copy_of_the_text_being_edited() {
    // the editor holds the draft and writes it on top (see textWysiwyg):
    // discarded here, the copy isn't sent again and the clients diverge.
    // Upstream passes `{ editingTextElement: local }`; that field is not
    // consulted, so `LocalInProgress` has no counterpart for it.
    let mut env = DeterministicEnv::new(42);
    let local = ids_to_elements(&["A:1"], &mut Cache::new(), &mut env).remove(0);
    let remote = ids_to_elements(&["A:2"], &mut Cache::new(), &mut env).remove(0);
    let reconciled = reconcile_elements(
        vec![local.clone()],
        vec![remote.clone()],
        &LocalInProgress::default(),
        &mut env,
    )
    .unwrap();
    assert_eq!(reconciled, vec![remote]);
    assert_ne!(reconciled[0], local);
}

#[test]
fn keeps_the_local_copy_being_resized_or_created() {
    // Not an upstream test: the `resizingElement` / `newElement` branch.
    let mut env = DeterministicEnv::new(42);
    let local = element("A", 1, 5, Some("a0"));
    let remote = element("A", 9, 1, Some("a0"));
    for state in [
        LocalInProgress {
            resizing_element_id: Some("A".into()),
            new_element_id: None,
        },
        LocalInProgress {
            resizing_element_id: None,
            new_element_id: Some("A".into()),
        },
    ] {
        let reconciled =
            reconcile_elements(vec![local.clone()], vec![remote.clone()], &state, &mut env)
                .unwrap();
        assert_eq!(reconciled, vec![local.clone()]);
    }
}

#[test]
fn test_identical_elements_reconciliation() {
    let test_identical = |local: &[(&str, i64, i64, &str)],
                          remote: &[(&str, i64, i64, &str)],
                          expected: &[&str]| {
        let mk = |els: &[(&str, i64, i64, &str)]| -> Vec<Element> {
            els.iter()
                .map(|(id, v, n, ix)| element(id, *v, *n, Some(ix)))
                .collect()
        };
        let mut env = DeterministicEnv::new(42);
        let ret = reconcile_elements(mk(local), mk(remote), &LocalInProgress::default(), &mut env)
            .unwrap();
        let ret_ids = ids(&ret);
        assert_eq!(
            ret_ids.iter().collect::<HashSet<_>>().len(),
            ret.len(),
            "reconcileElements: duplicate elements found"
        );
        assert_eq!(ret_ids, expected);
    };

    // identical id/version/versionNonce/index
    // -------------------------------------------------------------------------

    test_identical(&[("A", 1, 1, "a0")], &[("A", 1, 1, "a0")], &["A"]);
    test_identical(
        &[("A", 1, 1, "a0"), ("B", 1, 1, "a0")],
        &[("B", 1, 1, "a0"), ("A", 1, 1, "a0")],
        &["A", "B"],
    );

    // actually identical (arrays and element objects)
    // -------------------------------------------------------------------------
    // (Rust can't alias the two inputs; the upstream cases pass the same array
    // or the same objects as both sides, which here are equal copies.)

    let elements1 = [("A", 1, 1, "a0"), ("B", 1, 1, "a0")];
    test_identical(&elements1, &elements1, &["A", "B"]);

    let el1 = ("A", 1, 1, "a0");
    let el2 = ("B", 1, 1, "a0");
    test_identical(&[el1, el2], &[el2, el1], &["A", "B"]);
}

// bumpElementVersions (restore.test.ts). `restoreElements(elements, null)`
// is stood in for by what it does to these already-valid elements: assign
// missing indices via `syncInvalidIndices`.

fn restore_elements(elements: &[Element], env: &mut dyn Env) -> Vec<Element> {
    let mut restored = elements.to_vec();
    sync_invalid_indices(&mut restored, env).unwrap();
    restored
}

/// `newElementWith(element, updates)`.
fn new_element_with(element: &Element, env: &mut dyn Env, f: impl FnOnce(&mut Element)) -> Element {
    let mut copy = element.clone();
    mutate_element(&mut copy, env, f);
    copy
}

#[test]
fn bump_versions_of_local_duplicate_elements_when_supplied() {
    let mut env = DeterministicEnv::new(42);
    let rectangle = element("rect", 1, env.random_integer(), None); // version=1
    let ellipse = element("ell", 1, env.random_integer(), None);
    let rectangle_modified = new_element_with(&rectangle, &mut env, |e| e.is_deleted = true); // version=2

    let mut restored_elements = restore_elements(&[rectangle.clone(), ellipse.clone()], &mut env);
    bump_element_versions(
        &mut restored_elements,
        Some(std::slice::from_ref(&rectangle_modified)),
        &mut env,
    );

    assert_eq!(restored_elements[0].id, rectangle.id);
    assert_ne!(restored_elements[0].version_nonce, rectangle.version_nonce);
    assert_eq!(restored_elements[0].version, rectangle_modified.version + 1);
    assert_eq!(restored_elements[1].id, ellipse.id);
    assert_eq!(restored_elements[1].version, ellipse.version + 1);
}

#[test]
fn bump_versions_of_local_duplicate_elements_when_supplied_even_if_both_have_same_version() {
    let mut env = DeterministicEnv::new(42);
    let rectangle = element("rect", 1, env.random_integer(), None);

    let restored_rectangle_1 =
        restore_elements(std::slice::from_ref(&rectangle), &mut env).remove(0);
    let restored_rectangle_2 =
        restore_elements(std::slice::from_ref(&restored_rectangle_1), &mut env).remove(0);

    // restored rectangle version should be +1 because of re-index
    assert_ne!(rectangle.version, restored_rectangle_1.version);

    // restoring it again shouldn't re-index again
    assert_eq!(restored_rectangle_1.version, restored_rectangle_2.version);
    assert_eq!(
        restored_rectangle_1.version_nonce,
        restored_rectangle_2.version_nonce
    );

    let modified_rectangle_1 =
        new_element_with(&restored_rectangle_1, &mut env, |e| e.width = 500.0);
    let modified_rectangle_2 =
        new_element_with(&restored_rectangle_2, &mut env, |e| e.width = 600.0);

    let mut restored_elements =
        restore_elements(std::slice::from_ref(&modified_rectangle_1), &mut env);
    bump_element_versions(
        &mut restored_elements,
        Some(std::slice::from_ref(&modified_rectangle_2)),
        &mut env,
    );

    assert_eq!(restored_elements[0].id, rectangle.id);
    assert_eq!(restored_elements[0].id, modified_rectangle_1.id);
    assert_ne!(
        restored_elements[0].version_nonce,
        modified_rectangle_1.version_nonce
    );
    assert_eq!(
        restored_elements[0].version,
        modified_rectangle_2.version + 1
    );
}

#[test]
fn bump_element_versions_without_local_elements_is_a_no_op() {
    let mut env = DeterministicEnv::new(42);
    let original = vec![element("A", 3, 7, Some("a0"))];
    let mut elements = original.clone();
    bump_element_versions(&mut elements, None, &mut env);
    assert_eq!(elements, original);
}
