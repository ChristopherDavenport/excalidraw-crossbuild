//! An incremental display list: [`DisplayListSession`] hands a consumer only
//! the items that changed since its last update, plus the keys of the whole
//! list in paint order, so the consumer keeps the rest. During a drag with
//! the whole scene in view, one element changes and the other items' copies
//! into Kotlin, Swift or JavaScript are skipped.
//!
//! Not an upstream port: upstream's renderer redraws from its own element
//! objects (`renderer/staticScene.ts`) and never copies a list across a
//! boundary. A session changes only what is sent, never what is drawn:
//! applying its deltas in order gives exactly
//! [`ExcalidrawDocument::display_list`] for the same state.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use excalidraw_crossbuild_core::render::display_list as core;

use crate::render::DisplayItem;
use crate::{Bounds, ExcalidrawDocument};

/// A display-list item with the key it is known by in a
/// [`DisplayListDelta`].
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct KeyedDisplayItem {
    /// The item's key: see [`DisplayListDelta::order`].
    pub key: String,
    pub item: DisplayItem,
}

/// What changed in a display list since a [`DisplayListSession`]'s previous
/// update.
///
/// To apply it, keep a map from key to item: if `reset`, clear the map; then
/// insert every item of `changed` by its key, drop the keys not in `order`,
/// and paint the items of `order`, in that order, over `background_color`.
/// The result is the [`DisplayList`](crate::DisplayList) that
/// `display_list(dark, viewport)` returns for the same state.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DisplayListDelta {
    /// As [`DisplayList::background_color`](crate::DisplayList).
    pub background_color: String,
    /// The key of every item of the list, in paint order. A key is the
    /// item's element id, except for an embeddable's or iframe's
    /// placeholder label, whose element id is new on every build: its key is
    /// `<embeddable id>#label`, and for a frame's name label (a
    /// [`DrawPrimitive::FrameName`](crate::render::DrawPrimitive) item, whose
    /// element id is the frame's): its key is `<frame id>#name`. (A key
    /// already taken earlier in the list,
    /// which only odd element ids can cause, gets `#` appended until it is
    /// unique.)
    pub order: Vec<String>,
    /// The items whose key is new to the consumer or whose item differs from
    /// the one last sent for that key.
    pub changed: Vec<KeyedDisplayItem>,
    /// Drop every item held before applying this delta: set on the first
    /// update and after [`DisplayListSession::reset`]. `changed` then holds
    /// the whole list.
    pub reset: bool,
}

/// What a session last sent.
#[derive(Default)]
struct Sent {
    /// The core items of the last update, by key. `None` before the first
    /// update and after a reset.
    items: Option<HashMap<String, core::DisplayItem>>,
}

/// One consumer's view of a document's display list, in one theme: each
/// [`DisplayListSession::update`] returns what changed since the previous
/// one (see [`DisplayListDelta`]).
///
/// Each consumer (an editor, a second view of the same document) needs its
/// own session, since a session remembers what it sent. The session keeps
/// the document alive and locks it only during `update`; it remembers the
/// core items it last sent, whose primitives are shared with the document's
/// display-list cache, so it holds little memory of its own.
#[derive(uniffi::Object)]
pub struct DisplayListSession {
    document: Arc<ExcalidrawDocument>,
    dark: bool,
    sent: Mutex<Sent>,
}

impl DisplayListSession {
    pub(crate) fn new(document: Arc<ExcalidrawDocument>, dark: bool) -> Self {
        Self {
            document,
            dark,
            sent: Mutex::new(Sent::default()),
        }
    }
}

#[uniffi::export]
impl DisplayListSession {
    /// The display list now, as a change to what this session returned last:
    /// see [`DisplayListDelta`]. `viewport` culls as in
    /// [`ExcalidrawDocument::display_list`], and may differ between updates:
    /// items entering the view are sent, items leaving it are left out of
    /// `order`.
    #[uniffi::method(default(viewport = None))]
    pub fn update(&self, viewport: Option<Bounds>) -> DisplayListDelta {
        // Held through the build, so concurrent updates are sequenced. The
        // document never locks a session, so this can't deadlock.
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        let (list, iframe_likes) = self
            .document
            .build_core_display_list(self.dark, viewport, true);
        let previous = sent.items.take();
        let reset = previous.is_none();
        let previous = previous.unwrap_or_default();
        let mut order = Vec::with_capacity(list.items.len());
        let mut changed = Vec::new();
        let mut now = HashMap::with_capacity(list.items.len());
        // the element id of the previous item, if it was an iframe-like
        // element: the builder adds its placeholder label right after it
        let mut label_of: Option<String> = None;
        for item in list.items {
            let mut key = match label_of.take() {
                Some(owner) => owner + "#label",
                None => {
                    if iframe_likes.contains(&item.element_id) {
                        label_of = Some(item.element_id.clone());
                    }
                    if is_frame_name(&item) {
                        item.element_id.clone() + "#name"
                    } else {
                        item.element_id.clone()
                    }
                }
            };
            while now.contains_key(&key) {
                key.push('#');
            }
            if !previous.get(&key).is_some_and(|old| same_item(old, &item)) {
                changed.push(KeyedDisplayItem {
                    key: key.clone(),
                    item: (&item).into(),
                });
            }
            order.push(key.clone());
            now.insert(key, item);
        }
        sent.items = Some(now);
        DisplayListDelta {
            background_color: list.background_color,
            order,
            changed,
            reset,
        }
    }

    /// Makes the next update a reset: it sends the whole list. For a
    /// consumer that lost the items it held.
    pub fn reset(&self) {
        self.sent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .items = None;
    }

    /// The theme this session draws in.
    pub fn dark(&self) -> bool {
        self.dark
    }
}

/// Whether `item` is a frame's name label, which shares the frame's element
/// id.
fn is_frame_name(item: &core::DisplayItem) -> bool {
    matches!(
        item.primitives.first(),
        Some(core::Primitive::FrameName { .. })
    )
}

/// Whether the consumer's copy of `old` is `new`. Unchanged elements from the
/// display-list cache share their primitives, so `Arc::ptr_eq` decides most
/// items without a deep comparison. A NaN anywhere (an elbow arrow without a
/// shape has NaN coords) makes an item differ from itself, so it is sent
/// again: wasteful, never wrong.
fn same_item(old: &core::DisplayItem, new: &core::DisplayItem) -> bool {
    old.element_id == new.element_id
        && old.opacity == new.opacity
        && old.transform == new.transform
        && old.frame_clip == new.frame_clip
        && old.clip_out == new.clip_out
        && old.link == new.link
        && (Arc::ptr_eq(&old.primitives, &new.primitives) || old.primitives == new.primitives)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DisplayList;
    use serde_json::json;
    use std::collections::HashSet;

    /// What a consumer holds: the items by key.
    #[derive(Default)]
    struct Client(HashMap<String, DisplayItem>);

    impl Client {
        /// Applies `delta` as [`DisplayListDelta`] says, returning the list.
        fn apply(&mut self, delta: &DisplayListDelta) -> DisplayList {
            if delta.reset {
                self.0.clear();
            }
            for c in &delta.changed {
                self.0.insert(c.key.clone(), c.item.clone());
            }
            let order: HashSet<&String> = delta.order.iter().collect();
            self.0.retain(|k, _| order.contains(k));
            DisplayList {
                background_color: delta.background_color.clone(),
                items: delta.order.iter().map(|k| self.0[k].clone()).collect(),
            }
        }
    }

    fn open(elements: serde_json::Value) -> Arc<ExcalidrawDocument> {
        let scene = json!({"type": "excalidraw", "version": 2, "elements": elements});
        Arc::new(ExcalidrawDocument::open(scene.to_string().into_bytes(), None).unwrap())
    }

    fn rect(id: &str, x: f64) -> serde_json::Value {
        json!({"id": id, "type": "rectangle", "x": x, "y": 0, "width": 50, "height": 40})
    }

    fn embeddable(id: &str, x: f64) -> serde_json::Value {
        json!({"id": id, "type": "embeddable", "x": x, "y": 100, "width": 200, "height": 100,
               "link": "https://example.com"})
    }

    fn keys(delta: &DisplayListDelta) -> Vec<&str> {
        delta.changed.iter().map(|c| c.key.as_str()).collect()
    }

    #[test]
    fn the_first_update_and_a_reset_send_everything_then_only_changes() {
        let doc = open(json!([rect("a", 0.0), rect("b", 100.0)]));
        let session = Arc::clone(&doc).display_list_session(false);
        let mut client = Client::default();

        let first = session.update(None);
        assert!(first.reset);
        assert_eq!(first.order, ["a", "b"]);
        assert_eq!(keys(&first), ["a", "b"]);
        assert_eq!(client.apply(&first), doc.display_list(false, None));

        let same = session.update(None);
        assert!(!same.reset);
        assert_eq!(same.order, ["a", "b"]);
        assert!(same.changed.is_empty());

        doc.update_element("b".into(), json!({"x": 150}).to_string(), None)
            .unwrap();
        let moved = session.update(None);
        assert!(!moved.reset);
        assert_eq!(keys(&moved), ["b"]);
        assert_eq!(client.apply(&moved), doc.display_list(false, None));

        // `b` leaves the viewport and comes back
        let left = session.update(Some(Bounds {
            x1: 0.0,
            y1: 0.0,
            x2: 60.0,
            y2: 60.0,
        }));
        assert_eq!(left.order, ["a"]);
        assert!(left.changed.is_empty());
        client.apply(&left);
        let back = session.update(None);
        assert_eq!(keys(&back), ["b"]);
        assert_eq!(client.apply(&back), doc.display_list(false, None));

        session.reset();
        let again = session.update(None);
        assert!(again.reset);
        assert_eq!(keys(&again), ["a", "b"]);
        assert_eq!(client.apply(&again), doc.display_list(false, None));
        assert!(!session.update(None).reset);

        // sessions are independent: a new one starts with a reset, and the
        // dark one draws in the dark theme
        let dark = Arc::clone(&doc).display_list_session(true);
        assert!(dark.dark());
        let mut dark_client = Client::default();
        let d = dark.update(None);
        assert!(d.reset);
        assert_eq!(dark_client.apply(&d), doc.display_list(true, None));
        assert!(session.update(None).changed.is_empty());
    }

    /// The list with each placeholder label's element id (drawn from `env`
    /// on every build) blanked.
    fn without_label_ids(mut list: DisplayList, labels: &[usize]) -> DisplayList {
        for &i in labels {
            list.items[i].element_id.clear();
        }
        list
    }

    #[test]
    fn a_placeholder_label_is_keyed_by_its_embeddable() {
        // an element whose id is the label's key, to check keys stay unique
        let doc = open(json!([
            rect("e#label", 0.0),
            embeddable("e", 0.0),
            embeddable("f", 300.0)
        ]));
        let session = Arc::clone(&doc).display_list_session(false);
        let mut client = Client::default();

        let first = session.update(None);
        assert_eq!(
            first.order,
            ["e#label", "e", "e#label#", "f", "f#label"],
            "a label follows its embeddable; a taken key gets `#`"
        );
        let mut unique = first.order.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), first.order.len());
        let labels = [2, 4];
        assert_eq!(
            without_label_ids(client.apply(&first), &labels),
            without_label_ids(doc.display_list(false, None), &labels)
        );

        // nothing changed: the keys are stable, and only the labels, whose
        // element ids are new, are sent again
        let second = session.update(None);
        assert_eq!(second.order, first.order);
        assert!(keys(&second)
            .iter()
            .all(|k| *k == "e#label#" || *k == "f#label"));
        let applied = client.apply(&second);
        let label = &applied.items[4];
        assert_eq!(
            label.element_id,
            second.changed.last().unwrap().item.element_id
        );
        assert!(!applied
            .items
            .iter()
            .take(4)
            .any(|i| i.element_id == label.element_id));

        // moving an embeddable moves its label
        doc.update_element("f".into(), json!({"x": 400}).to_string(), None)
            .unwrap();
        let moved = session.update(None);
        assert!(keys(&moved).contains(&"f"));
        assert!(keys(&moved).contains(&"f#label"));
        assert!(!keys(&moved).contains(&"e"));
        assert_eq!(
            without_label_ids(client.apply(&moved), &labels),
            without_label_ids(doc.display_list(false, None), &labels)
        );
    }

    fn frame_name_of(list: &DisplayList, key_index: usize) -> &str {
        match &list.items[key_index].primitives[..] {
            [crate::render::DrawPrimitive::FrameName { text, .. }] => text,
            other => panic!("not a frame name: {other:?}"),
        }
    }

    #[test]
    fn a_frame_name_is_keyed_apart_from_its_frame() {
        let doc = open(json!([
            {"id": "fr", "type": "frame", "x": 0, "y": 0, "width": 200, "height": 100,
             "name": "One"},
            rect("fr#name", 300.0)
        ]));
        let session = Arc::clone(&doc).display_list_session(false);
        let mut client = Client::default();

        let first = session.update(None);
        assert_eq!(
            first.order,
            ["fr", "fr#name", "fr#name#"],
            "names come after all elements; a taken key gets `#`"
        );
        let applied = client.apply(&first);
        assert_eq!(applied, doc.display_list(false, None));
        assert_eq!(frame_name_of(&applied, 2), "One");
        assert!(session.update(None).changed.is_empty());

        // renaming changes the label only
        doc.update_element("fr".into(), json!({"name": "Two"}).to_string(), None)
            .unwrap();
        let renamed = session.update(None);
        assert_eq!(renamed.order, first.order);
        assert!(keys(&renamed).contains(&"fr#name#"));
        let applied = client.apply(&renamed);
        assert_eq!(applied, doc.display_list(false, None));
        assert_eq!(frame_name_of(&applied, 2), "Two");

        // moving or resizing the frame moves or cuts its label
        doc.update_element("fr".into(), json!({"x": 10, "width": 50}).to_string(), None)
            .unwrap();
        let moved = session.update(None);
        assert!(keys(&moved).contains(&"fr"));
        assert!(keys(&moved).contains(&"fr#name#"));
        assert_eq!(client.apply(&moved), doc.display_list(false, None));
    }
}
