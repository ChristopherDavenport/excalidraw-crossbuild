//! Port of `packages/excalidraw/tests/element/sortElements.test.ts`
//! (`normalizeElementOrder`). The two `it.skip` cases are not ported.

use serde_json::json;

use excalidraw_crossbuild_core::actions::new_element::new_element_from_json;
use excalidraw_crossbuild_core::actions::sort_elements::{apply_order, normalize_element_order};
use excalidraw_crossbuild_core::env::DeterministicEnv;
use excalidraw_crossbuild_core::model::{BoundElement, BoundElementType, Element};
use excalidraw_crossbuild_core::text::measurements::TestMeasurer;

struct Api {
    env: DeterministicEnv,
}

impl Api {
    fn new() -> Self {
        Self {
            env: DeterministicEnv::new(1),
        }
    }

    /// `API.createElement({id, type, ...})`.
    fn create(&mut self, id: &str, type_name: &str, extra: serde_json::Value) -> Element {
        let mut opts = json!({"id": id});
        if type_name == "text" {
            opts["text"] = json!("");
        }
        for (k, v) in extra.as_object().unwrap() {
            opts[k] = v.clone();
        }
        new_element_from_json(
            type_name,
            opts.as_object().unwrap(),
            &TestMeasurer::new(),
            &mut self.env,
        )
        .unwrap()
    }

    fn rect(&mut self, id: &str, groups: &[&str]) -> Element {
        self.create(id, "rectangle", json!({"groupIds": groups}))
    }
}

fn assert_order(elements: Vec<Element>, expected: &[&str]) {
    let order = normalize_element_order(&elements);
    let actual: Vec<String> = apply_order(elements, &order)
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(actual, expected);
}

/// it("sort bound-text elements")
#[test]
fn sort_bound_text_elements() {
    let mut api = Api::new();
    let mut container = api.create("container", "rectangle", json!({}));
    let bound_text = api.create("boundText", "text", json!({"containerId": "container"}));
    let other = api.create("otherElement", "rectangle", json!({"boundElements": []}));
    let other2 = api.create("otherElement2", "rectangle", json!({"boundElements": []}));
    container.bound_elements = Some(vec![BoundElement {
        id: bound_text.id.clone(),
        kind: BoundElementType::Text,
    }]);

    let (c, t, o, o2) = (container, bound_text, other, other2);
    assert_order(vec![c.clone(), t.clone()], &["container", "boundText"]);
    assert_order(vec![t.clone(), c.clone()], &["container", "boundText"]);
    assert_order(
        vec![t.clone(), c.clone(), o.clone(), o2.clone()],
        &["container", "boundText", "otherElement", "otherElement2"],
    );
    assert_order(
        vec![c.clone(), o.clone(), t.clone()],
        &["container", "boundText", "otherElement"],
    );
    assert_order(
        vec![c.clone(), o.clone(), o2.clone(), t.clone()],
        &["container", "boundText", "otherElement", "otherElement2"],
    );
    assert_order(
        vec![t.clone(), o.clone(), c.clone(), o2.clone()],
        &["otherElement", "container", "boundText", "otherElement2"],
    );
    // noop
    assert_order(
        vec![o.clone(), c.clone(), t.clone(), o2.clone()],
        &["otherElement", "container", "boundText", "otherElement2"],
    );

    // text has existing containerId, but container doesn't list is
    // as a boundElement
    assert_order(
        vec![
            api.create("boundText", "text", json!({"containerId": "container"})),
            api.create("container", "rectangle", json!({})),
        ],
        &["boundText", "container"],
    );
    assert_order(
        vec![api.create("boundText", "text", json!({"containerId": "container"}))],
        &["boundText"],
    );
    assert_order(
        vec![api.create("container", "rectangle", json!({"boundElements": []}))],
        &["container"],
    );
    assert_order(
        vec![api.create(
            "container",
            "rectangle",
            json!({"boundElements": [{"id": "x", "type": "text"}]}),
        )],
        &["container"],
    );
    assert_order(
        vec![
            api.create("arrow", "arrow", json!({})),
            api.create(
                "container",
                "rectangle",
                json!({"boundElements": [{"id": "arrow", "type": "arrow"}]}),
            ),
        ],
        &["arrow", "container"],
    );
}

/// it("normalize group order")
#[test]
fn normalize_group_order() {
    let mut api = Api::new();
    assert_order(
        vec![
            api.rect("A_rect1", &["A"]),
            api.rect("rect2", &[]),
            api.rect("rect3", &[]),
            api.rect("A_rect4", &["A"]),
            api.rect("A_rect5", &["A"]),
            api.rect("rect6", &[]),
            api.rect("A_rect7", &["A"]),
        ],
        &[
            "A_rect1", "A_rect4", "A_rect5", "A_rect7", "rect2", "rect3", "rect6",
        ],
    );
    assert_order(
        vec![
            api.rect("A_rect1", &["A"]),
            api.rect("rect2", &[]),
            api.rect("B_rect3", &["B"]),
            api.rect("A_rect4", &["A"]),
            api.rect("B_rect5", &["B"]),
            api.rect("rect6", &[]),
            api.rect("A_rect7", &["A"]),
        ],
        &[
            "A_rect1", "A_rect4", "A_rect7", "rect2", "B_rect3", "B_rect5", "rect6",
        ],
    );
    // nested groups
    assert_order(
        vec![
            api.rect("A_rect1", &["A"]),
            api.rect("BA_rect2", &["B", "A"]),
        ],
        &["A_rect1", "BA_rect2"],
    );
    assert_order(
        vec![
            api.rect("BA_rect1", &["B", "A"]),
            api.rect("A_rect2", &["A"]),
        ],
        &["BA_rect1", "A_rect2"],
    );
    assert_order(
        vec![
            api.rect("BA_rect1", &["B", "A"]),
            api.rect("A_rect2", &["A"]),
            api.rect("CBA_rect3", &["C", "B", "A"]),
            api.rect("rect4", &[]),
            api.rect("A_rect5", &["A"]),
            api.rect("BA_rect5", &["B", "A"]),
            api.rect("BA_rect6", &["B", "A"]),
            api.rect("CBA_rect7", &["C", "B", "A"]),
            api.rect("X_rect8", &["X"]),
            api.rect("rect9", &[]),
            api.rect("YX_rect10", &["Y", "X"]),
            api.rect("X_rect11", &["X"]),
        ],
        &[
            "BA_rect1",
            "CBA_rect3",
            "CBA_rect7",
            "BA_rect5",
            "BA_rect6",
            "A_rect2",
            "A_rect5",
            "rect4",
            "X_rect8",
            "YX_rect10",
            "X_rect11",
            "rect9",
        ],
    );
    assert_order(
        vec![
            api.rect("A_rect1", &["A"]),
            api.rect("CBA_rect2", &["C", "B", "A"]),
            api.rect("A_rect3", &["A"]),
        ],
        &["A_rect1", "CBA_rect2", "A_rect3"],
    );
    assert_order(
        vec![
            api.rect("abcT_rect1", &["ab", "c", "T"]),
            api.rect("abcT_rect2", &["a", "bc", "T"]),
            api.rect("abcT_rect3", &["ab", "c", "T"]),
        ],
        &["abcT_rect1", "abcT_rect3", "abcT_rect2"],
    );
}
