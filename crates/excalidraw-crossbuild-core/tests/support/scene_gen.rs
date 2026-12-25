//! A deterministic generator of realistic `.excalidraw` scenes, for
//! benchmarks (`crates/excalidraw-crossbuild-ffi/benches/display_list.rs` includes this
//! file with `#[path]`). It depends on serde_json only.
//!
//! The same seed always gives the same scene. Randomness comes from a
//! seeded xorshift64*; nothing reads the clock.
//!
//! Layout: each group of elements takes one grid cell, so groups do not
//! overlap. Groups are picked per cell with these weights (percent):
//! shapes 35, containers with a bound label 15, standalone text 15, arrows
//! and lines 20, freedraw 10, frames with children 5. Containers, arrows
//! and frames produce more than one element, so the element mix is only
//! approximately these percentages. The scene is cut to exactly `n`
//! elements, and references to cut elements are removed.

use std::collections::HashSet;

use serde_json::{json, Value};

/// xorshift64* with a splitmix64 seed scramble.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        Rng(if z == 0 { 1 } else { z })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `0..n` (`n > 0`).
    fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }

    /// Uniform in `[lo, hi)`.
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        let unit = (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
        lo + (hi - lo) * unit
    }

    /// True with probability `percent / 100`.
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }
}

const STROKES: [&str; 5] = ["#1e1e1e", "#e03131", "#2f9e44", "#1971c2", "#f08c00"];
const BACKGROUNDS: [&str; 5] = ["transparent", "#a5d8ff", "#b2f2bb", "#ffec99", "#ffc9c9"];
const FILLS: [&str; 4] = ["hachure", "cross-hatch", "solid", "zigzag"];
const ROUGHNESS: [f64; 3] = [0.0, 1.0, 2.0];
const STROKE_STYLES: [&str; 3] = ["solid", "dashed", "dotted"];
const STROKE_WIDTHS: [f64; 3] = [1.0, 2.0, 4.0];
const SHAPE_TYPES: [&str; 4] = ["rectangle", "rectangle", "diamond", "ellipse"];
const WORDS: [&str; 12] = [
    "Start", "Review", "Deploy", "Ship it", "Idea", "Todo", "Check", "Notes", "Plan", "Build",
    "Test", "Done",
];
const CELL_W: f64 = 240.0;
const CELL_H: f64 = 180.0;
/// Rough text metrics, only used to give text elements plausible sizes.
const CHAR_W: f64 = 11.0;
const LINE_H: f64 = 25.0;

struct Gen {
    rng: Rng,
    elements: Vec<Value>,
    /// Indices of rectangles, diamonds, ellipses (containers included), the
    /// shapes arrows may bind to.
    bindable: Vec<usize>,
    next_id: u64,
    groups: usize,
}

/// A scene of (at least, then cut to) `n` elements, as a `.excalidraw` file
/// object: `type`, `version`, `source`, `elements`, `appState`, `files`.
pub fn generate_scene(n: usize, seed: u64) -> Value {
    let cols = ((n as f64).sqrt() * 1.5).ceil().max(1.0) as usize;
    let mut g = Gen {
        rng: Rng::new(seed),
        elements: Vec::with_capacity(n + 8),
        bindable: Vec::new(),
        next_id: 0,
        groups: 0,
    };
    while g.elements.len() < n {
        let slot = g.groups;
        g.groups += 1;
        let x = (slot % cols) as f64 * CELL_W;
        let y = (slot / cols) as f64 * CELL_H;
        match g.rng.below(100) {
            0..=34 => {
                g.shape(x, y, None);
            }
            35..=49 => g.container(x, y),
            50..=64 => g.standalone_text(x, y),
            65..=84 => g.linear(x, y),
            85..=94 => g.freedraw(x, y),
            _ => g.frame(x, y),
        }
    }
    g.elements.truncate(n);
    repair(&mut g.elements);
    json!({
        "type": "excalidraw",
        "version": 2,
        "source": "https://excalidraw.com",
        "elements": g.elements,
        "appState": { "gridSize": null, "viewBackgroundColor": "#ffffff" },
        "files": {}
    })
}

/// Drops references to elements that are no longer in the scene.
fn repair(elements: &mut [Value]) {
    let ids: HashSet<String> = elements
        .iter()
        .filter_map(|e| e["id"].as_str().map(str::to_owned))
        .collect();
    let live = |v: &Value| v.as_str().is_some_and(|id| ids.contains(id));
    for el in elements.iter_mut() {
        if let Some(list) = el["boundElements"].as_array_mut() {
            list.retain(|b| live(&b["id"]));
        }
        for key in ["startBinding", "endBinding"] {
            if !el[key].is_null() && !live(&el[key]["elementId"]) {
                el[key] = Value::Null;
            }
        }
        for key in ["containerId", "frameId"] {
            if !el[key].is_null() && !live(&el[key]) {
                el[key] = Value::Null;
            }
        }
    }
}

impl Gen {
    fn new_id(&mut self) -> String {
        self.next_id += 1;
        format!(
            "bench-{:06}-{:08x}",
            self.next_id,
            self.rng.next_u64() as u32
        )
    }

    /// The fields every element has, with random styling.
    fn base(&mut self, ty: &str, x: f64, y: f64, w: f64, h: f64, frame: Option<&str>) -> Value {
        let id = self.new_id();
        let updated = 1_796_536_483_000_u64 + self.elements.len() as u64;
        let rng = &mut self.rng;
        let background = *rng.pick(&BACKGROUNDS);
        json!({
            "id": id,
            "type": ty,
            "x": x,
            "y": y,
            "width": w,
            "height": h,
            "angle": 0,
            "strokeColor": *rng.pick(&STROKES),
            "backgroundColor": background,
            "fillStyle": *rng.pick(&FILLS),
            "strokeWidth": *rng.pick(&STROKE_WIDTHS),
            "strokeStyle": *rng.pick(&STROKE_STYLES),
            "roughness": *rng.pick(&ROUGHNESS),
            "opacity": 100,
            "groupIds": [],
            "frameId": frame,
            "index": null,
            "roundness": null,
            "seed": rng.next_u64() as u32,
            "version": 1 + rng.below(9),
            "versionNonce": rng.next_u64() as u32,
            "isDeleted": false,
            "boundElements": null,
            "updated": updated,
            "created": updated,
            "link": null,
            "locked": false
        })
    }

    /// Adds an element; rectangles, diamonds and ellipses become bindable.
    fn push(&mut self, el: Value) -> usize {
        let bindable = SHAPE_TYPES.contains(&el["type"].as_str().unwrap_or(""));
        self.elements.push(el);
        let idx = self.elements.len() - 1;
        if bindable {
            self.bindable.push(idx);
        }
        idx
    }

    fn id_of(&self, idx: usize) -> String {
        self.elements[idx]["id"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    /// Where an arrow leaves (`right`) or reaches a shape: the middle of
    /// its right or left edge. Arrows attach to edges, so a pointer at the
    /// center of a shape does not hit them.
    fn edge(&self, idx: usize, right: bool) -> (f64, f64) {
        let el = &self.elements[idx];
        let f = |k: &str| el[k].as_f64().unwrap_or(0.0);
        let x = if right { f("x") + f("width") } else { f("x") };
        (x, f("y") + f("height") / 2.0)
    }

    fn add_bound(&mut self, idx: usize, id: &str, ty: &str) {
        let el = &mut self.elements[idx];
        if !el["boundElements"].is_array() {
            el["boundElements"] = json!([]);
        }
        if let Some(list) = el["boundElements"].as_array_mut() {
            list.push(json!({ "id": id, "type": ty }));
        }
    }

    /// A rectangle, diamond or ellipse; returns its index.
    fn shape(&mut self, x: f64, y: f64, frame: Option<&str>) -> usize {
        let w = self.rng.range(80.0, 200.0).round();
        let h = self.rng.range(50.0, 120.0).round();
        let ty = *self.rng.pick(&SHAPE_TYPES);
        let mut el = self.base(ty, x, y, w, h, frame);
        el["roundness"] = if self.rng.chance(50) {
            json!({ "type": 3 })
        } else {
            Value::Null
        };
        self.push(el)
    }

    /// A shape with a bound text label.
    fn container(&mut self, x: f64, y: f64) {
        let idx = self.shape(x, y, None);
        let h = self.elements[idx]["height"].as_f64().unwrap_or(0.0);
        let container_id = self.id_of(idx);
        let label = *self.rng.pick(&WORDS);
        let text = self.text(
            label,
            x + 10.0,
            y + h / 2.0 - LINE_H / 2.0,
            Some(&container_id),
            true,
            None,
        );
        let text_id = text["id"].as_str().unwrap_or_default().to_owned();
        self.add_bound(idx, &text_id, "text");
        self.push(text);
    }

    /// A text element of one to three lines.
    fn standalone_text(&mut self, x: f64, y: f64) {
        let lines = 1 + self.rng.below(3) as usize;
        let parts: Vec<&str> = (0..lines).map(|_| *self.rng.pick(&WORDS)).collect();
        let text = self.text(&parts.join("\n"), x + 20.0, y + 20.0, None, false, None);
        self.push(text);
    }

    fn text(
        &mut self,
        content: &str,
        x: f64,
        y: f64,
        container: Option<&str>,
        centered: bool,
        frame: Option<&str>,
    ) -> Value {
        let lines: Vec<&str> = content.split('\n').collect();
        let max_chars = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
        let w = max_chars as f64 * CHAR_W;
        let h = lines.len() as f64 * LINE_H;
        let mut el = self.base("text", x, y, w, h, frame);
        el["fontSize"] = json!(20);
        el["fontFamily"] = json!(5);
        el["text"] = json!(content);
        el["originalText"] = json!(content);
        el["textAlign"] = json!(if centered { "center" } else { "left" });
        el["verticalAlign"] = json!(if centered { "middle" } else { "top" });
        el["containerId"] = json!(container);
        el["autoResize"] = json!(true);
        el["lineHeight"] = json!(1.25);
        el["labelPosition"] = Value::Null;
        el
    }

    /// An arrow (80%) or a line, 2 to 5 points; a sixth of arrows are
    /// elbows. Arrows bind to shapes, and a fifth of them carry a label.
    fn linear(&mut self, x: f64, y: f64) {
        let is_arrow = self.rng.chance(80);
        let elbow = is_arrow && self.rng.chance(17);
        let count = self.bindable.len() as u64;
        let start = if count > 0 && self.rng.chance(70) {
            let i = self.rng.below(count) as usize;
            Some(self.bindable[i])
        } else {
            None
        };
        let end = if count > 1 && self.rng.chance(60) {
            let i = self.rng.below(count) as usize;
            Some(self.bindable[i])
        } else {
            None
        };
        let (sx, sy) = match start {
            Some(i) => self.edge(i, true),
            None => (x + 40.0, y + 60.0),
        };
        let (ex, ey) = match end {
            Some(i) => self.edge(i, false),
            None => (
                sx + self.rng.range(60.0, 160.0),
                sy + self.rng.range(-40.0, 40.0),
            ),
        };
        let (dx, dy) = (ex - sx, ey - sy);
        let points: Vec<[f64; 2]> = if elbow {
            vec![[0.0, 0.0], [dx / 2.0, 0.0], [dx / 2.0, dy], [dx, dy]]
        } else {
            let n = 2 + self.rng.below(4) as usize;
            (0..n)
                .map(|k| {
                    if k == 0 {
                        [0.0, 0.0]
                    } else if k == n - 1 {
                        [dx, dy]
                    } else {
                        let t = k as f64 / (n - 1) as f64;
                        [
                            dx * t + self.rng.range(-15.0, 15.0),
                            dy * t + self.rng.range(-15.0, 15.0),
                        ]
                    }
                })
                .collect()
        };
        let min_x = points.iter().map(|p| p[0]).fold(0.0, f64::min);
        let max_x = points.iter().map(|p| p[0]).fold(0.0, f64::max);
        let min_y = points.iter().map(|p| p[1]).fold(0.0, f64::min);
        let max_y = points.iter().map(|p| p[1]).fold(0.0, f64::max);
        let ty = if is_arrow { "arrow" } else { "line" };
        let mut el = self.base(ty, sx, sy, max_x - min_x, max_y - min_y, None);
        el["roundness"] = json!({ "type": 2 });
        el["points"] = json!(points);
        el["lastCommittedPoint"] = Value::Null;
        el["startBinding"] = start.map_or(Value::Null, |i| binding(&self.id_of(i)));
        el["endBinding"] = end.map_or(Value::Null, |i| binding(&self.id_of(i)));
        if is_arrow {
            el["startArrowhead"] = Value::Null;
            el["endArrowhead"] = json!("arrow");
            el["elbowed"] = json!(elbow);
            if elbow {
                el["fixedSegments"] = Value::Null;
                el["startIsSpecial"] = Value::Null;
                el["endIsSpecial"] = Value::Null;
            }
        } else {
            el["startArrowhead"] = Value::Null;
            el["endArrowhead"] = Value::Null;
            el["polygon"] = json!(false);
        }
        let idx = self.push(el);
        let arrow_id = self.id_of(idx);
        if let Some(i) = start {
            self.add_bound(i, &arrow_id, "arrow");
        }
        if let Some(i) = end {
            self.add_bound(i, &arrow_id, "arrow");
        }
        if is_arrow && self.rng.chance(20) {
            let label = *self.rng.pick(&WORDS);
            let text = self.text(
                label,
                sx + dx / 2.0,
                sy + dy / 2.0,
                Some(&arrow_id),
                true,
                None,
            );
            let text_id = text["id"].as_str().unwrap_or_default().to_owned();
            self.add_bound(idx, &text_id, "text");
            self.push(text);
        }
    }

    /// A freedraw stroke of 50 to 300 points, a random walk.
    fn freedraw(&mut self, x: f64, y: f64) {
        let count = 50 + self.rng.below(251) as usize;
        let mut walk = Vec::with_capacity(count);
        let (mut px, mut py) = (0.0_f64, 0.0_f64);
        for _ in 0..count {
            px += self.rng.range(-3.0, 3.0);
            py += self.rng.range(-3.0, 3.0);
            walk.push((px, py));
        }
        let min_x = walk.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let min_y = walk.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
        let max_x = walk.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        let max_y = walk.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
        let points: Vec<[f64; 2]> = walk
            .iter()
            .map(|(px, py)| [px - min_x, py - min_y])
            .collect();
        let pressures: Vec<f64> = (0..count).map(|_| self.rng.range(0.2, 0.9)).collect();
        let mut el = self.base("freedraw", x, y, max_x - min_x, max_y - min_y, None);
        el["points"] = json!(points);
        el["pressures"] = json!(pressures);
        el["simulatePressure"] = json!(self.rng.chance(50));
        el["lastCommittedPoint"] = Value::Null;
        self.push(el);
    }

    /// A frame with two to four shapes inside it.
    fn frame(&mut self, x: f64, y: f64) {
        let mut el = self.base("frame", x, y, 320.0, 240.0, None);
        el["backgroundColor"] = json!("transparent");
        el["name"] = json!(format!("Frame {}", self.groups));
        let fidx = self.push(el);
        let fid = self.id_of(fidx);
        let children = 2 + self.rng.below(3) as usize;
        for k in 0..children {
            let cx = x + 16.0 + (k % 3) as f64 * 95.0;
            let cy = y + 60.0 + (k / 3) as f64 * 80.0;
            self.shape(cx, cy, Some(&fid));
        }
    }
}

fn binding(element_id: &str) -> Value {
    json!({ "elementId": element_id, "fixedPoint": [0.5, 0.5], "mode": "orbit" })
}
