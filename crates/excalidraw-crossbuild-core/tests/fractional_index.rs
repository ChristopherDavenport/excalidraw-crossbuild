//! Port of `packages/excalidraw/tests/element/fractionalIndex.test.ts`.

use std::collections::HashSet;

use excalidraw_crossbuild_core::fractional_index::{
    generate_key_between, sync_invalid_indices, sync_moved_indices, validate_fractional_indices,
    validate_order_key,
};
use excalidraw_crossbuild_core::{DeterministicEnv, Element};
use serde_json::json;

/// `API.createElement({ id, index })`: a rectangle at version 1.
fn create_element(id: &str, index: Option<&str>) -> Element {
    Element::from_json(json!({
        "id": id, "type": "rectangle", "x": 0, "y": 0, "width": 100, "height": 100,
        "angle": 0, "strokeColor": "#1e1e1e", "backgroundColor": "transparent",
        "fillStyle": "solid", "strokeWidth": 2, "strokeStyle": "solid", "roughness": 1,
        "opacity": 100, "groupIds": [], "frameId": null, "index": index,
        "roundness": null, "seed": 1, "version": 1, "versionNonce": 0,
        "isDeleted": false, "boundElements": null, "updated": 1, "link": null, "locked": false
    }))
    .unwrap()
}

type ElementLike<'a> = (&'a str, Option<&'a str>);

fn prepare_arguments(elements_like: &[ElementLike]) -> Vec<Element> {
    elements_like
        .iter()
        .map(|(id, index)| create_element(id, *index))
        .collect()
}

/// `test(...)` from the upstream file: sync (moved or all invalid), then check
/// the result is valid, the order unchanged, the expected elements untouched
/// and every other element re-indexed with exactly one version bump.
fn check(
    elements: &[Element],
    moved_elements: Option<&HashSet<String>>,
    unchanged: &[&str],
    valid_input: bool,
) {
    // ensure the input is invalid (unless the flag is on)
    if !valid_input {
        assert!(
            validate_fractional_indices(elements, true).is_err(),
            "expected invalid input"
        );
    }

    // clone due to mutation
    let mut synced = elements.to_vec();
    let mut env = DeterministicEnv::new(42);

    // act
    match moved_elements {
        Some(moved) => sync_moved_indices(&mut synced, moved, &mut env).unwrap(),
        None => sync_invalid_indices(&mut synced, &mut env).unwrap(),
    }

    assert_eq!(synced.len(), elements.len());
    if let Err(e) = validate_fractional_indices(&synced, true) {
        panic!("synced elements are invalid: {e}");
    }

    let unchanged: HashSet<&str> = unchanged.iter().copied().collect();
    for (synced, element) in synced.iter().zip(elements) {
        // ensure the order hasn't changed
        assert_eq!(synced.id, element.id);

        if unchanged.contains(synced.id.as_str()) {
            // ensure we didn't mutate where we didn't want to mutate
            assert_eq!(synced.index, element.index, "{} index", synced.id);
            assert_eq!(synced.version, element.version, "{} version", synced.id);
        } else {
            assert_ne!(synced.index, element.index, "{} index", synced.id);
            // ensure we mutated just once, even with fallback triggered
            assert_eq!(synced.version, element.version + 1, "{} version", synced.id);
        }
    }
}

/// `testMovedIndicesSync`.
fn test_moved_indices_sync(
    elements: &[ElementLike],
    moved: &[&str],
    unchanged: &[&str],
    valid_input: bool,
) {
    let elements = prepare_arguments(elements);
    let moved: HashSet<String> = moved.iter().map(|s| s.to_string()).collect();
    check(&elements, Some(&moved), unchanged, valid_input);
}

/// `testInvalidIndicesSync`.
fn test_invalid_indices_sync(elements: &[ElementLike], unchanged: &[&str], valid_input: bool) {
    let elements = prepare_arguments(elements);
    check(&elements, None, unchanged, valid_input);
}

// describe("fractional index format validation")

#[test]
fn should_reject_malformed_base62_order_keys() {
    for key in ["a!", "a_", "a1!", "a1_", "zd0032"] {
        assert!(validate_order_key(key).is_err(), "{key}");
    }
}

#[test]
fn should_accept_valid_base62_order_keys() {
    let long_z = "z".repeat(28);
    for key in ["Zz", "a0", "a1", "a1V", long_z.as_str()] {
        assert!(validate_order_key(key).is_ok(), "{key}");
    }
}

// describe("sync invalid indices with array order")

#[test]
fn should_not_sync_empty_array() {
    test_moved_indices_sync(&[], &[], &[], true);
    test_invalid_indices_sync(&[], &[], true);
}

#[test]
fn should_not_sync_when_index_is_well_defined() {
    test_moved_indices_sync(&[("A", Some("a1"))], &[], &["A"], true);
    test_invalid_indices_sync(&[("A", Some("a1"))], &["A"], true);
}

#[test]
fn should_not_sync_when_indices_are_well_defined() {
    let els = [("A", Some("a1")), ("B", Some("a2")), ("C", Some("a3"))];
    test_moved_indices_sync(&els, &[], &["A", "B", "C"], true);
    test_invalid_indices_sync(&els, &["A", "B", "C"], true);
}

#[test]
fn should_sync_when_fractional_index_is_not_defined() {
    test_moved_indices_sync(&[("A", None)], &["A"], &[], false);
    test_invalid_indices_sync(&[("A", None)], &[], false);
}

#[test]
fn should_sync_when_fractional_index_is_malformed() {
    // "zd0032" has head "z" which requires length 28 per getIntegerLength,
    // but the string is far too short, so validateOrderKey throws for it
    test_invalid_indices_sync(&[("A", Some("zd0032"))], &[], false);
    test_invalid_indices_sync(
        &[("A", Some("a1")), ("B", Some("zd0032")), ("C", Some("a3"))],
        &["A", "C"],
        false,
    );
    test_invalid_indices_sync(&[("A", Some("a!"))], &[], false);
    test_invalid_indices_sync(
        &[("A", Some("a1")), ("B", Some("a!")), ("C", Some("a2"))],
        &["A", "C"],
        false,
    );
}

#[test]
fn should_sync_when_fractional_indices_are_duplicated() {
    test_invalid_indices_sync(&[("A", Some("a1")), ("B", Some("a1"))], &["A"], false);
    test_invalid_indices_sync(&[("A", Some("a1")), ("B", Some("a1"))], &["A"], false);
}

#[test]
fn should_sync_when_a_fractional_index_is_out_of_order() {
    let els = [("A", Some("a2")), ("B", Some("a1"))];
    test_moved_indices_sync(&els, &["B"], &["A"], false);
    test_moved_indices_sync(&els, &["A"], &["B"], false);
    test_invalid_indices_sync(&els, &["A"], false);
}

#[test]
fn should_sync_when_fractional_indices_are_out_of_order() {
    let els = [("A", Some("a3")), ("B", Some("a2")), ("C", Some("a1"))];
    test_moved_indices_sync(&els, &["B", "C"], &["A"], false);
    test_invalid_indices_sync(&els, &["A"], false);
}

#[test]
fn should_sync_when_incorrect_fractional_index_is_in_between_correct_ones() {
    let els = [("A", Some("a1")), ("B", Some("a0")), ("C", Some("a2"))];
    test_moved_indices_sync(&els, &["B"], &["A", "C"], false);
    test_invalid_indices_sync(&els, &["A", "C"], false);
}

#[test]
fn should_sync_when_incorrect_fractional_index_is_on_top_and_duplicated_below() {
    let els = [("A", Some("a1")), ("B", Some("a2")), ("C", Some("a1"))];
    test_moved_indices_sync(&els, &["C"], &["A", "B"], false);
    test_invalid_indices_sync(&els, &["A", "B"], false);
}

#[test]
fn should_sync_when_given_a_mix_of_duplicate_invalid_indices() {
    let els = [
        ("A", Some("a0")),
        ("B", Some("a2")),
        ("C", Some("a1")),
        ("D", Some("a1")),
        ("E", Some("a2")),
    ];
    test_moved_indices_sync(&els, &["C", "D", "E"], &["A", "B"], false);
    test_invalid_indices_sync(&els, &["A", "B"], false);
}

const MIX_UNDEFINED_INVALID: [ElementLike; 10] = [
    ("A", None),
    ("B", None),
    ("C", Some("a0")),
    ("D", Some("a2")),
    ("E", None),
    ("F", Some("a3")),
    ("G", None),
    ("H", Some("a1")),
    ("I", Some("a2")),
    ("J", None),
];

#[test]
fn should_sync_when_given_a_mix_of_undefined_invalid_indices() {
    test_moved_indices_sync(
        &MIX_UNDEFINED_INVALID,
        &["A", "B", "E", "G", "H", "I", "J"],
        &["C", "D", "F"],
        false,
    );
    test_invalid_indices_sync(&MIX_UNDEFINED_INVALID, &["C", "D", "F"], false);
}

#[test]
fn should_sync_all_moved_elements_regardless_of_their_validity() {
    test_moved_indices_sync(
        &[("A", Some("a2")), ("B", Some("a4"))],
        &["A"],
        &["B"],
        true,
    );
    test_moved_indices_sync(
        &[("A", Some("a2")), ("B", Some("a4"))],
        &["B"],
        &["A"],
        true,
    );
    test_moved_indices_sync(
        &[
            ("C", Some("a2")),
            ("D", Some("a3")),
            ("A", Some("a0")),
            ("B", Some("a1")),
        ],
        &["C", "D"],
        &["A", "B"],
        false,
    );
    test_moved_indices_sync(
        &[
            ("A", Some("a1")),
            ("B", Some("a2")),
            ("D", Some("a4")),
            ("C", Some("a3")),
            ("F", Some("a6")),
            ("E", Some("a5")),
            ("H", Some("a8")),
            ("G", Some("a7")),
            ("I", Some("a9")),
        ],
        &["D", "F", "H"],
        &["A", "B", "C", "E", "G", "I"],
        false,
    );
    {
        let els = [("A", Some("a1")), ("B", Some("a0")), ("C", Some("a2"))];
        test_moved_indices_sync(&els, &["B", "C"], &["A"], false);
        test_moved_indices_sync(&els, &["A", "B"], &["C"], false);
    }
    test_moved_indices_sync(
        &[
            ("A", Some("a0")),
            ("B", Some("a2")),
            ("C", Some("a1")),
            ("D", Some("a1")),
            ("E", Some("a2")),
        ],
        &["B", "D", "E"],
        &["A", "C"],
        false,
    );
    test_moved_indices_sync(
        &MIX_UNDEFINED_INVALID,
        &["A", "B", "D", "E", "F", "G", "J"],
        &["C", "H", "I"],
        false,
    );
}

// describe("should generate fractions for explicitly moved elements")

#[test]
fn should_generate_a_fraction_between_a_and_c() {
    let els = [
        ("A", Some("a1")),
        // doing actual fractions, without jitter 'a1' becomes 'a1V'
        // as V is taken as the charset's middle-right value
        ("B", Some("a1")),
        ("C", Some("a2")),
    ];
    test_moved_indices_sync(&els, &["B"], &["A", "C"], false);
    // as above, B will become fractional
    test_invalid_indices_sync(&els, &["A", "C"], false);
}

#[test]
fn should_generate_fractions_given_duplicated_indices() {
    let els = [
        ("A", Some("a01")),
        ("B", Some("a01")),
        ("C", Some("a01")),
        ("D", Some("a01")),
        ("E", Some("a02")),
        ("F", Some("a02")),
        ("G", Some("a02")),
    ];
    test_moved_indices_sync(&els, &["B", "C", "D", "E", "F"], &["A", "G"], false);
    test_moved_indices_sync(&els, &["A", "C", "D", "E", "G"], &["B", "F"], false);
    test_moved_indices_sync(&els, &["B", "C", "D", "F", "G"], &["A", "E"], false);
    // notice fallback considers first item (E) as a valid one
    test_invalid_indices_sync(&els, &["A", "E"], false);
}

// describe("should be able to sync 20K invalid indices")

const LENGTH: usize = 20_000;

#[test]
fn should_sync_all_empty_indices() {
    let ids: Vec<String> = (0..LENGTH).map(|i| format!("A_{i}")).collect();
    let elements: Vec<Element> = ids.iter().map(|id| create_element(id, None)).collect();
    let moved: HashSet<String> = ids.iter().cloned().collect();
    check(&elements, Some(&moved), &[], false);
    check(&elements, None, &[], false);
}

#[test]
fn should_sync_all_but_last_index_given_a_growing_array_of_indices() {
    let mut last_index: Option<String> = None;
    let elements: Vec<Element> = (0..LENGTH)
        .map(|i| {
            // going up from 'a0'
            last_index = Some(generate_key_between(last_index.as_deref(), None).unwrap());
            // assigning the last generated index, so sync can go down from there
            // without jitter lastIndex is 'c4BZ' for 20000th element
            let index = if i == LENGTH - 1 {
                last_index.as_deref()
            } else {
                None
            };
            create_element(&format!("A_{i}"), index)
        })
        .collect();
    assert_eq!(last_index.as_deref(), Some("c4BZ"));
    let mut moved: Vec<String> = (0..LENGTH).map(|i| format!("A_{i}")).collect();
    // remove last element
    moved.pop();
    let moved: HashSet<String> = moved.into_iter().collect();
    let unchanged = format!("A_{}", LENGTH - 1);
    check(&elements, Some(&moved), &[&unchanged], false);
    check(&elements, None, &[&unchanged], false);
}

#[test]
fn should_sync_all_but_first_index_given_a_declining_array_of_indices() {
    let mut last_index: Option<String> = None;
    let elements: Vec<Element> = (0..LENGTH)
        .map(|i| {
            // going down from 'a0'
            last_index = Some(generate_key_between(None, last_index.as_deref()).unwrap());
            create_element(&format!("A_{i}"), last_index.as_deref())
        })
        .collect();
    // without jitter lastIndex is 'XvoR' for 20000th element
    assert_eq!(last_index.as_deref(), Some("XvoR"));
    let mut moved: Vec<String> = (0..LENGTH).map(|i| format!("A_{i}")).collect();
    // remove first element
    moved.remove(0);
    let moved: HashSet<String> = moved.into_iter().collect();
    check(&elements, Some(&moved), &["A_0"], false);
    check(&elements, None, &["A_0"], false);
}

// describe("should automatically fallback to fixing all invalid indices")

#[test]
fn should_fallback_to_syncing_duplicated_indices_when_moved_elements_are_empty() {
    // the validation will throw as nothing was synced
    // therefore it will lead to triggering the fallback and fixing all invalid indices
    test_moved_indices_sync(
        &[("A", Some("a1")), ("B", Some("a1")), ("C", Some("a1"))],
        &[],
        &["A"],
        false,
    );
}

#[test]
fn should_fallback_to_syncing_undefined_invalid_indices_when_moved_elements_are_empty() {
    // since elements are invalid, this will fail the validation
    // leading to fallback fixing "B" and "C"
    test_moved_indices_sync(
        &[("A", Some("a1")), ("B", None), ("C", Some("a0"))],
        &[],
        &["A"],
        false,
    );
}

#[test]
fn should_fallback_to_syncing_unordered_indices_when_moved_element_is_invalid() {
    test_moved_indices_sync(
        &[("A", Some("a1")), ("B", Some("a2")), ("C", Some("a1"))],
        &["A"],
        &["A", "B"],
        false,
    );
}

#[test]
fn should_fallback_when_trying_to_generate_an_index_in_between_unordered_elements() {
    // 'B' is invalid, but so is 'C', which was not marked as moved
    // therefore it will try to generate a key between 'a2' and 'a1'
    // which it cannot do, thus will throw during generation and automatically fallback
    test_moved_indices_sync(
        &[("A", Some("a2")), ("B", None), ("C", Some("a1"))],
        &["B"],
        &["A"],
        false,
    );
}

#[test]
fn should_fallback_when_trying_to_generate_an_index_in_between_duplicate_indices() {
    // missed "E" therefore upper bound for 'B' is a01, while lower bound is 'a02'
    // therefore, similarly to above, it will fail during key generation and lead to fallback
    test_moved_indices_sync(
        &[
            ("A", Some("a01")),
            ("B", None),
            ("C", None),
            ("D", Some("a01")),
            ("E", Some("a01")),
            ("F", Some("a01")),
            ("G", None),
            ("I", Some("a03")),
            ("H", None),
        ],
        &["B", "C", "D", "F", "G", "H"],
        &["A", "I"],
        false,
    );
}

// Not upstream tests: exact outputs, confirmed against upstream under Node.

#[test]
fn sync_invalid_indices_exact_output() {
    let mut elements = prepare_arguments(&[
        ("A", Some("a1")),
        ("B", Some("a!")),
        ("C", Some("a2")),
        ("D", None),
    ]);
    let mut env = DeterministicEnv::new(42);
    sync_invalid_indices(&mut elements, &mut env).unwrap();
    let indices: Vec<_> = elements
        .iter()
        .map(|e| e.index.as_deref().unwrap())
        .collect();
    assert_eq!(indices, ["a1", "a1V", "a2", "a3"]);
    let versions: Vec<_> = elements.iter().map(|e| e.version).collect();
    assert_eq!(versions, [1, 2, 1, 2]);
}

#[test]
fn validate_reports_bound_text_below_container() {
    let mut container = create_element("C", Some("a1"));
    container.bound_elements = Some(vec![excalidraw_crossbuild_core::model::BoundElement {
        id: "T".into(),
        kind: excalidraw_crossbuild_core::model::BoundElementType::Text,
    }]);
    let text = create_element("T", Some("a0"));
    let elements = vec![text, container];
    // the array order is valid, the bound text order is not
    assert!(validate_fractional_indices(&elements, false).is_ok());
    let err = validate_fractional_indices(&elements, true).unwrap_err();
    assert_eq!(err.messages.len(), 1);
    assert!(err.messages[0]
        .starts_with("Fractional indices invariant for bound elements has been compromised"));
}
