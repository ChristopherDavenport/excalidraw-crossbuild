//! The per-element display-list cache must never change what
//! `display_list` returns: after every kind of scene change, the cached
//! build equals the uncached one, in both themes. Neither may a
//! `DisplayListSession`: its deltas, applied in order, give `display_list`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Deref;
use std::sync::Arc;

use excalidraw_crossbuild_ffi::MeasureError;
use excalidraw_crossbuild_ffi::{
    ArrowBindMode, ArrowEnd, Bounds, DisplayItem, DisplayList, DisplayListSession,
    ExcalidrawDocument, PointerKind, PointerModifiers, TextMeasurer, Tool, TransformModifiers,
    ZOrder,
};
use serde_json::{json, Value};

struct Mono;
impl TextMeasurer for Mono {
    fn line_width(&self, text: String, _font: String) -> Result<f64, MeasureError> {
        Ok(text.encode_utf16().count() as f64 * 10.0)
    }
}

const NONE: PointerModifiers = PointerModifiers {
    shift: false,
    ctrl_or_cmd: false,
    alt: false,
};

/// A consumer of a [`DisplayListSession`]: the items it holds by key.
struct Consumer {
    session: Arc<DisplayListSession>,
    dark: bool,
    viewport: Option<Bounds>,
    held: RefCell<HashMap<String, DisplayItem>>,
}

/// What one consumer's update sent.
struct Sent {
    viewport: Option<Bounds>,
    changed: usize,
    order: usize,
}

/// A document with display-list sessions that live as long as it does:
/// light and dark over the whole scene, and one per theme culled to a
/// viewport.
struct Doc {
    doc: Arc<ExcalidrawDocument>,
    consumers: Vec<Consumer>,
}

impl Deref for Doc {
    type Target = ExcalidrawDocument;
    fn deref(&self) -> &ExcalidrawDocument {
        &self.doc
    }
}

impl Doc {
    /// Updates every session, applies the deltas as an app would, and
    /// checks each result equals `display_list` with the same arguments.
    fn sync(&self, what: &str) -> Vec<Sent> {
        self.consumers
            .iter()
            .map(|c| {
                let delta = c.session.update(c.viewport);
                let mut held = c.held.borrow_mut();
                if delta.reset {
                    held.clear();
                }
                for k in &delta.changed {
                    held.insert(k.key.clone(), k.item.clone());
                }
                let order: HashSet<&String> = delta.order.iter().collect();
                assert_eq!(order.len(), delta.order.len(), "keys are unique");
                held.retain(|k, _| order.contains(k));
                let applied = DisplayList {
                    background_color: delta.background_color.clone(),
                    items: delta.order.iter().map(|k| held[k].clone()).collect(),
                };
                assert_eq!(
                    applied,
                    self.display_list(c.dark, c.viewport),
                    "the session's deltas don't give the display list after {what} \
                     (dark = {}, {:?})",
                    c.dark,
                    c.viewport
                );
                Sent {
                    viewport: c.viewport,
                    changed: delta.changed.len(),
                    order: delta.order.len(),
                }
            })
            .collect()
    }
}

fn new_doc() -> Doc {
    let doc = Arc::new(ExcalidrawDocument::new_empty(Some(Arc::new(Mono))));
    let consumers = [
        (false, None),
        (true, None),
        (false, Some(VIEWPORTS[0])),
        (true, Some(VIEWPORTS[1])),
    ]
    .into_iter()
    .map(|(dark, viewport)| Consumer {
        session: Arc::clone(&doc).display_list_session(dark),
        dark,
        viewport,
        held: RefCell::default(),
    })
    .collect();
    Doc { doc, consumers }
}

/// Viewports that cut through the test scene.
const VIEWPORTS: [Bounds; 2] = [
    Bounds {
        x1: 0.0,
        y1: 0.0,
        x2: 150.0,
        y2: 150.0,
    },
    Bounds {
        x1: 120.0,
        y1: -50.0,
        x2: 400.0,
        y2: 90.0,
    },
];

/// How many checks culled part of the scene (neither nothing nor all).
static PARTIAL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Compare the cached and uncached display lists in both themes, whole and
/// culled to each of [`VIEWPORTS`]. A culled list is the whole list's items
/// for the elements in view, in the same order. Then the sessions' deltas
/// (see [`Doc::sync`]), whose sizes it returns.
fn check(doc: &Doc, what: &str) -> Vec<Sent> {
    for dark in [false, true] {
        let whole = doc.display_list(dark, None);
        assert_eq!(
            whole,
            doc.display_list_uncached(dark, None),
            "cached display list differs from uncached after {what} (dark = {dark})"
        );
        for viewport in VIEWPORTS {
            let culled = doc.display_list(dark, Some(viewport));
            assert_eq!(
                culled,
                doc.display_list_uncached(dark, Some(viewport)),
                "cached culled list differs from uncached after {what} (dark = {dark}, {viewport:?})"
            );
            if !culled.items.is_empty() && culled.items.len() < whole.items.len() {
                PARTIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            let mut rest = whole.items.iter();
            for item in &culled.items {
                assert!(
                    rest.any(|w| w == item),
                    "culled item {} is not in the whole list, in order, after {what}",
                    item.element_id
                );
            }
        }
    }
    doc.sync(what)
}

/// Warm the cache in both themes, so the next change is checked against
/// entries built before it.
fn warm(doc: &ExcalidrawDocument) {
    doc.display_list(false, None);
    doc.display_list(true, None);
}

fn el(doc: &ExcalidrawDocument, id: &str) -> Value {
    serde_json::from_str(&doc.element_json(id.into()).unwrap()).unwrap()
}

fn create(doc: &ExcalidrawDocument, kind: &str, opts: Value) -> String {
    doc.create_element(kind.into(), opts.to_string(), None)
        .unwrap()
}

fn shape(doc: &ExcalidrawDocument, kind: &str, x: f64, y: f64, fill: &str) -> String {
    create(
        doc,
        kind,
        json!({"x": x, "y": y, "width": 100, "height": 80,
               "backgroundColor": fill, "fillStyle": "solid"}),
    )
}

fn text(doc: &ExcalidrawDocument, x: f64, y: f64, body: &str) -> String {
    create(
        doc,
        "text",
        json!({"x": x, "y": y, "text": body, "fontSize": 20}),
    )
}

fn mods() -> TransformModifiers {
    TransformModifiers::default()
}

/// A drag with the mouse from `from` through `to`, checking nothing; the
/// caller checks after the whole gesture.
fn drag(doc: &ExcalidrawDocument, from: (f64, f64), to: &[(f64, f64)]) {
    doc.pointer_down(from.0, from.1, PointerKind::Mouse, NONE, 0.5);
    for &(x, y) in to {
        doc.pointer_move(x, y, NONE, 0.5).unwrap();
    }
    let &(x, y) = to.last().unwrap_or(&from);
    doc.pointer_up(x, y, NONE).unwrap();
}

/// A copy of element `id` as a peer would send it: `x` moved, version
/// bumped, so it wins the reconcile.
fn remote_copy(doc: &ExcalidrawDocument, id: &str, x: f64, version_bump: i64) -> Value {
    let mut v = el(doc, id);
    v["x"] = json!(x);
    v["version"] = json!(v["version"].as_i64().unwrap() + version_bump);
    v["versionNonce"] = json!(v["versionNonce"].as_i64().unwrap() + 1);
    v
}

#[test]
fn cached_display_list_matches_uncached_through_every_change() {
    let doc = new_doc();
    check(&doc, "a new document");

    // --- open a scene: every shape kind -------------------------------
    warm(&doc);
    let rect = shape(&doc, "rectangle", 0.0, 0.0, "#ffc9c9");
    check(&doc, "creating a rectangle");

    warm(&doc);
    let ellipse = shape(&doc, "ellipse", 200.0, 0.0, "#a5d8ff");
    check(&doc, "creating an ellipse");

    warm(&doc);
    let diamond = shape(&doc, "diamond", 400.0, 0.0, "#b2f2bb");
    check(&doc, "creating a diamond");

    // a container with bound text
    warm(&doc);
    let container = shape(&doc, "rectangle", 0.0, 200.0, "#fff3bf");
    check(&doc, "creating a container");
    warm(&doc);
    let bound = text(&doc, 10.0, 220.0, "inside");
    check(&doc, "creating bound text");
    warm(&doc);
    assert!(doc.bind_text(container.clone(), bound.clone()));
    check(&doc, "binding text to a container");

    // standalone text
    warm(&doc);
    let loose = text(&doc, 200.0, 200.0, "standalone");
    check(&doc, "creating standalone text");

    // arrows bound to shapes, one with a label
    warm(&doc);
    let a1 = create(
        &doc,
        "arrow",
        json!({"x": 100.0, "y": 40.0, "points": [[0.0, 0.0], [100.0, 0.0]]}),
    );
    check(&doc, "creating an arrow");
    warm(&doc);
    assert!(doc.bind_arrow(
        a1.clone(),
        ArrowEnd::Start,
        rect.clone(),
        ArrowBindMode::Orbit,
        0.0,
        0.0
    ));
    assert!(doc.bind_arrow(
        a1.clone(),
        ArrowEnd::End,
        ellipse.clone(),
        ArrowBindMode::Orbit,
        0.0,
        0.0
    ));
    check(&doc, "binding both ends of an arrow");

    warm(&doc);
    let a2 = create(
        &doc,
        "arrow",
        json!({"x": 450.0, "y": 100.0, "points": [[0.0, 0.0], [-100.0, 150.0]]}),
    );
    check(&doc, "creating a second arrow");
    warm(&doc);
    let label = text(&doc, 0.0, 0.0, "via");
    assert!(doc.bind_text(a2.clone(), label.clone()));
    check(&doc, "labelling an arrow");

    // a line
    warm(&doc);
    let line = create(
        &doc,
        "line",
        json!({"x": 0.0, "y": 400.0, "points": [[0.0, 0.0], [120.0, 40.0], [200.0, 0.0]]}),
    );
    check(&doc, "creating a line");

    // an image with a file
    let file = doc.add_file("image/png".into(), vec![1, 2, 3, 4], None);
    warm(&doc);
    let image = create(
        &doc,
        "image",
        json!({"x": 300.0, "y": 400.0, "width": 80, "height": 80, "fileId": file}),
    );
    check(&doc, "creating an image");

    // a frame with children
    warm(&doc);
    let frame = create(
        &doc,
        "frame",
        json!({"x": 600.0, "y": 0.0, "width": 300, "height": 300}),
    );
    check(&doc, "creating a frame");
    warm(&doc);
    let child = shape(&doc, "rectangle", 620.0, 20.0, "#d0bfff");
    doc.update_element(child.clone(), json!({"frameId": frame}).to_string(), None)
        .unwrap();
    check(&doc, "adding a child to a frame");

    // a freedraw stroke with the drawing tool
    doc.set_active_tool(Tool::Freedraw, false);
    warm(&doc);
    drag(
        &doc,
        (600.0, 500.0),
        &[
            (620.0, 510.0),
            (640.0, 530.0),
            (660.0, 520.0),
            (680.0, 540.0),
        ],
    );
    doc.set_active_tool(Tool::Selection, false);
    check(&doc, "drawing a freedraw stroke");

    // an arrow with the arrow tool
    doc.set_active_tool(Tool::Arrow, false);
    warm(&doc);
    drag(&doc, (50.0, 600.0), &[(120.0, 620.0), (200.0, 640.0)]);
    doc.set_active_tool(Tool::Selection, false);
    check(&doc, "drawing an arrow");

    // a rectangle with the rectangle tool
    doc.set_active_tool(Tool::Rectangle, false);
    warm(&doc);
    drag(&doc, (300.0, 600.0), &[(360.0, 640.0), (420.0, 660.0)]);
    check(&doc, "drawing a rectangle");

    // --- pointer drags: move the shapes ------------------------------
    doc.clear_history();
    warm(&doc);
    drag(&doc, (50.0, 40.0), &[(60.0, 45.0)]);
    check(&doc, "a first move");
    warm(&doc);
    drag(
        &doc,
        (60.0, 45.0),
        &[(90.0, 60.0), (120.0, 70.0), (150.0, 90.0)],
    );
    check(&doc, "a multi-step move");

    // a drag sends what moved: the rectangle and the arrow bound to it
    doc.pointer_down(150.0, 90.0, PointerKind::Mouse, NONE, 0.5);
    for step in 1..=4 {
        let (x, y) = (150.0 + 7.0 * f64::from(step), 90.0 + 3.0 * f64::from(step));
        doc.pointer_move(x, y, NONE, 0.5).unwrap();
        for sent in check(&doc, &format!("drag step {step}")) {
            if sent.viewport.is_none() {
                assert!(
                    (1..=2).contains(&sent.changed) && sent.order > 15,
                    "drag step {step} sent {} of {} items",
                    sent.changed,
                    sent.order
                );
            }
        }
    }
    doc.pointer_up(178.0, 102.0, NONE).unwrap();
    check(&doc, "the end of a drag");

    // --- resize and rotate ------------------------------------------
    warm(&doc);
    doc.begin_transform(Some(vec![ellipse.clone()]));
    doc.update_transform("se".into(), 360.0, 150.0, mods())
        .unwrap();
    doc.end_transform().unwrap();
    check(&doc, "resizing an ellipse");

    warm(&doc);
    doc.begin_transform(Some(vec![diamond.clone()]));
    doc.update_transform("rotation".into(), 500.0, 20.0, mods())
        .unwrap();
    doc.end_transform().unwrap();
    check(&doc, "rotating a diamond");

    // --- style properties ---------------------------------------------
    let styles: [(&str, &str, Value); 7] = [
        ("changeStrokeColor", "", json!({"color": "#e03131"})),
        ("changeBackgroundColor", "", json!({"color": "#2f9e44"})),
        ("changeFillStyle", "", json!("hachure")),
        ("changeStrokeWidth", "", json!("bold")),
        ("changeStrokeStyle", "", json!("dashed")),
        ("changeRoundness", "", json!("round")),
        ("changeOpacity", "", json!(50)),
    ];
    for (action, _, value) in styles {
        warm(&doc);
        doc.set_property(
            Some(vec![rect.clone(), ellipse.clone(), diamond.clone()]),
            action.into(),
            value.to_string(),
        )
        .unwrap();
        check(&doc, action);
    }
    warm(&doc);
    doc.set_property(
        Some(vec![a1.clone()]),
        "changeArrowhead".into(),
        json!({"position": "end", "type": "triangle"}).to_string(),
    )
    .unwrap();
    check(&doc, "changing an arrowhead");
    warm(&doc);
    doc.set_property(
        Some(vec![a2.clone()]),
        "changeArrowType".into(),
        json!("round").to_string(),
    )
    .unwrap();
    check(&doc, "changing an arrow type");
    warm(&doc);
    doc.set_property(
        Some(vec![bound.clone()]),
        "changeFontSize".into(),
        json!(28).to_string(),
    )
    .unwrap();
    check(&doc, "changing a font size");

    // --- edit text ----------------------------------------------------
    warm(&doc);
    doc.set_text(bound.clone(), "edited inside".into()).unwrap();
    check(&doc, "editing bound text");
    warm(&doc);
    doc.set_text(loose.clone(), "edited standalone".into())
        .unwrap();
    check(&doc, "editing standalone text");

    // --- background ---------------------------------------------------
    warm(&doc);
    doc.set_view_background_color("#1e1e1e".into());
    check(&doc, "changing the background colour");

    // --- group, reorder, duplicate, delete ----------------------------
    warm(&doc);
    doc.group(Some(vec![rect.clone(), ellipse.clone()]))
        .unwrap();
    check(&doc, "grouping");
    warm(&doc);
    doc.ungroup(Some(vec![rect.clone(), ellipse.clone()]))
        .unwrap();
    check(&doc, "ungrouping");

    for order in [
        ZOrder::SendToBack,
        ZOrder::BringToFront,
        ZOrder::SendBackward,
        ZOrder::BringForward,
    ] {
        warm(&doc);
        doc.reorder(Some(vec![diamond.clone()]), order).unwrap();
        check(&doc, &format!("reordering ({order:?})"));
    }

    warm(&doc);
    let copies = doc
        .duplicate_elements(Some(vec![container.clone()]))
        .unwrap();
    assert!(!copies.is_empty());
    check(&doc, "duplicating a container");

    warm(&doc);
    doc.delete_elements(Some(vec![line.clone(), image.clone()]))
        .unwrap();
    check(&doc, "deleting a line and an image");

    // --- undo and redo ------------------------------------------------
    let mut undone = 0;
    loop {
        warm(&doc);
        if !doc.undo() {
            break;
        }
        undone += 1;
        check(&doc, &format!("undo {undone}"));
    }
    assert!(undone > 0, "there was history to undo");
    let mut redone = 0;
    loop {
        warm(&doc);
        if !doc.redo() {
            break;
        }
        redone += 1;
        check(&doc, &format!("redo {redone}"));
    }
    assert_eq!(undone, redone, "redo walks back every undo");

    // --- theme flips --------------------------------------------------
    for i in 0..3 {
        doc.display_list(true, None);
        doc.display_list(false, None);
        let sent = check(&doc, &format!("theme flip {i}"));
        // a session is per theme: another theme's list changes nothing
        assert!(sent.iter().all(|s| s.changed == 0), "theme flip {i}");
    }

    // --- reconcile: a second document receives the first one's scene --
    let peer = new_doc();
    warm(&peer);
    let local = shape(&peer, "rectangle", 0.0, 0.0, "#ffffff");
    check(&peer, "the peer's own rectangle");

    warm(&peer);
    peer.reconcile(doc.elements_json(true)).unwrap();
    check(&peer, "reconciling a full remote scene");

    // the same id with different content and a newer version wins
    warm(&peer);
    let newer = remote_copy(&peer, &local, 777.0, 1);
    peer.reconcile(format!("[{newer}]")).unwrap();
    check(&peer, "reconciling a newer version of a local element");
    assert_eq!(el(&peer, &local)["x"].as_f64(), Some(777.0));

    // the same id with an older version is ignored
    warm(&peer);
    let older = remote_copy(&peer, &local, -5.0, -1);
    peer.reconcile(format!("[{older}]")).unwrap();
    check(&peer, "reconciling an older version of a local element");

    // a remote element with the same id and the same version but other
    // content, as a peer's concurrent edit would send
    warm(&peer);
    let mut tie = el(&peer, &local);
    tie["backgroundColor"] = json!("#000000");
    tie["versionNonce"] = json!(0);
    peer.reconcile(format!("[{tie}]")).unwrap();
    check(
        &peer,
        "reconciling a same-version element with other content",
    );

    // a remote deletion
    warm(&peer);
    let mut gone = el(&peer, &local);
    gone["isDeleted"] = json!(true);
    gone["version"] = json!(gone["version"].as_i64().unwrap() + 10);
    gone["versionNonce"] = json!(4242);
    peer.reconcile(format!("[{gone}]")).unwrap();
    check(&peer, "reconciling a remote deletion");

    // and the same element, restored by the first document's changes
    warm(&peer);
    peer.reconcile(doc.elements_json(true)).unwrap();
    check(&peer, "reconciling the scene again after a deletion");

    // --- the scene is still fine after all of it ----------------------
    check(&doc, "the final state of the first document");
    check(&peer, "the final state of the peer");
    // the viewports really cut through the scene, most of the time
    let partial = PARTIAL.load(std::sync::atomic::Ordering::Relaxed);
    assert!(partial > 50, "only {partial} culled lists were partial");
}
