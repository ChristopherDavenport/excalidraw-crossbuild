//! Port of `packages/excalidraw/tests/element/newElement.test.ts` (element
//! creation time), plus checks of the constructors' defaults.

use serde_json::json;

use excalidraw_crossbuild_core::actions::new_element::new_element_from_json;
use excalidraw_crossbuild_core::env::{DeterministicEnv, Env};
use excalidraw_crossbuild_core::model::{Element, Field};
use excalidraw_crossbuild_core::mutate::mutate_element;
use excalidraw_crossbuild_core::text::measurements::TestMeasurer;

/// `DeterministicEnv` with `getUpdatedTimestamp()` mocked.
struct ClockEnv {
    inner: DeterministicEnv,
    now: i64,
}

impl Env for ClockEnv {
    fn random_integer(&mut self) -> i64 {
        self.inner.random_integer()
    }
    fn random_id(&mut self) -> String {
        self.inner.random_id()
    }
    fn now_ms(&mut self) -> i64 {
        self.now
    }
}

fn create(type_name: &str, extra: serde_json::Value, env: &mut dyn Env) -> Element {
    let mut opts = json!({"x": 0, "y": 0});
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
        env,
    )
    .unwrap()
}

/// it.each([...])("initializes a new %s before any capture")
#[test]
fn initializes_created_before_any_capture() {
    for type_name in [
        "rectangle",
        "diamond",
        "ellipse",
        "text",
        "line",
        "arrow",
        "freedraw",
        "image",
        "frame",
        "magicframe",
        "embeddable",
        "iframe",
    ] {
        let mut env = ClockEnv {
            inner: DeterministicEnv::new(1),
            now: 123,
        };
        let element = create(type_name, json!({}), &mut env);
        assert_eq!(element.created, Field::Set(123), "{type_name}");

        env.now = 456;
        // newElementWith(element, {x: 50}) then mutateElement(edited, {y: 50})
        let mut edited = element.clone();
        mutate_element(&mut edited, &mut env, |e| e.x = 50.0);
        mutate_element(&mut edited, &mut env, |e| e.y = 50.0);
        assert_eq!(edited.created, Field::Set(123), "{type_name}");
        assert_eq!(edited.updated, 456, "{type_name}");
    }
}

/// it.each([123, 0, null])("preserves explicit created=%s when reconstructing
/// the same element")
#[test]
fn preserves_explicit_created_when_reconstructing_the_same_element() {
    for created in [json!(123), json!(0), json!(null)] {
        let mut env = DeterministicEnv::new(1);
        let original = create("rectangle", json!({"created": created}), &mut env);
        // newLinearElement({...original, type: "line"})
        let mut spread = original.to_json();
        spread["type"] = json!("line");
        let converted = new_element_from_json(
            "line",
            spread.as_object().unwrap(),
            &TestMeasurer::new(),
            &mut env,
        )
        .unwrap();
        assert_eq!(converted.id, original.id);
        assert_eq!(converted.to_json()["created"], created);
    }
}

/// `newElement` defaults (`DEFAULT_ELEMENT_PROPS`) and draw order: the id
/// comes from the id counter, the seed is the first PRNG draw, version 1 and
/// versionNonce 0.
#[test]
fn new_element_defaults() {
    let mut env = DeterministicEnv::new(1);
    let el = create("rectangle", json!({"width": 10, "height": 20}), &mut env);
    let v = el.to_json();
    assert_eq!(v["id"], "id0");
    assert_eq!(v["seed"], 48271);
    assert_eq!(v["version"], 1);
    assert_eq!(v["versionNonce"], 0);
    assert_eq!(v["strokeColor"], "#1e1e1e");
    assert_eq!(v["backgroundColor"], "transparent");
    assert_eq!(v["fillStyle"], "solid");
    assert_eq!(v["strokeWidth"], 2);
    assert_eq!(v["strokeStyle"], "solid");
    assert_eq!(v["roughness"], 1);
    assert_eq!(v["opacity"], 100);
    assert_eq!(v["locked"], false);
    assert_eq!(v["isDeleted"], false);
    assert_eq!(v["index"], serde_json::Value::Null);
    assert_eq!(v["groupIds"], json!([]));
    assert_eq!(v["frameId"], serde_json::Value::Null);
    assert_eq!(v["boundElements"], serde_json::Value::Null);
}
