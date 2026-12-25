//! Acceptance corpus generator.
//!
//! Drives the public `ExcalidrawDocument` API the way a Kotlin/Swift app
//! would (create, label, bind, drag, drop, resize, rotate, restyle, edit
//! text, delete, duplicate, copy/paste, reorder, group, reconcile) and writes
//! each session's scene as:
//!
//! - `<name>.excalidraw`      `to_json(false)`
//! - `<name>.excalidraw.svg`  `export_svg({"embedScene":true,"skipInliningFonts":true})`
//! - `<name>.dark.svg`        `export_svg({"theme":"dark","padding":24,"skipInliningFonts":true})`
//! - `<name>.excalidraw.png`  a blank raster with the scene embedded (the FFI
//!                            has no PNG export, see acceptance/README.md)
//! - `<name>.excalidraw.md`   `to_obsidian_markdown(Some(true))`
//!
//! plus `manifest.json`, which records every API call that failed and every
//! field that changed when our own library re-opened the files.
//!
//! Usage:
//!   acceptance-corpus-gen corpus <out-dir>
//!   acceptance-corpus-gen app-edit <app-file> <out-dir> <name>
//!   acceptance-corpus-gen measure <css-font> <text>...
//!
//! `ACCEPTANCE_MEASURER=mono` measures text like upstream's test mode (10px
//! per UTF-16 unit) instead of with the bundled fonts.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use base64::Engine;
use excalidraw_crossbuild_ffi::MeasureError;
use excalidraw_crossbuild_ffi::{
    ArrowBindMode, ArrowEnd, ExcalidrawDocument, TextMeasurer, TransformModifiers, ZOrder,
};
use serde_json::{json, Map, Value};

// ---------------------------------------------------------------------------
// session helpers
// ---------------------------------------------------------------------------

struct Mono;
impl TextMeasurer for Mono {
    fn line_width(&self, text: String, _font: String) -> Result<f64, MeasureError> {
        Ok(text.encode_utf16().count() as f64 * 10.0)
    }
}

fn measurer() -> Option<Arc<dyn TextMeasurer>> {
    match std::env::var("ACCEPTANCE_MEASURER").as_deref() {
        Ok("mono") => Some(Arc::new(Mono)),
        _ => None,
    }
}

struct Session {
    name: String,
    description: String,
    doc: ExcalidrawDocument,
    /// API calls that failed or returned an unexpected result.
    log: Vec<String>,
}

const NONE: TransformModifiers = TransformModifiers {
    keep_aspect_ratio: false,
    from_center: false,
    snap_angle: false,
};

impl Session {
    fn new(name: &str, description: &str) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            doc: ExcalidrawDocument::new_empty(measurer()),
            log: Vec::new(),
        }
    }

    fn from_doc(name: &str, description: &str, doc: ExcalidrawDocument) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            doc,
            log: Vec::new(),
        }
    }

    fn ok<T, E: std::fmt::Debug>(&mut self, what: &str, r: Result<T, E>) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.log.push(format!("{what}: {e:?}"));
                None
            }
        }
    }

    fn expect(&mut self, what: &str, cond: bool) {
        if !cond {
            self.log.push(format!("unexpected result: {what}"));
        }
    }

    fn create(&mut self, ty: &str, opts: Value) -> String {
        let r = self.doc.create_element(ty.into(), opts.to_string(), None);
        self.ok(&format!("create_element({ty}, {opts})"), r)
            .unwrap_or_default()
    }

    fn el(&self, id: &str) -> Value {
        self.doc
            .element_json(id.into())
            .map(|s| serde_json::from_str(&s).unwrap())
            .unwrap_or(Value::Null)
    }

    fn num(&self, id: &str, key: &str) -> f64 {
        self.el(id)[key].as_f64().unwrap_or(f64::NAN)
    }

    /// A shape with a label, as the editor makes one: select the shape,
    /// press Enter, type.
    fn labelled(&mut self, ty: &str, opts: Value, label: &str) -> (String, String) {
        let shape = self.create(ty, opts);
        let text = self.create("text", json!({"x": 0, "y": 0, "text": ""}));
        let bound = self.doc.bind_text(shape.clone(), text.clone());
        self.expect(&format!("bind_text({ty})"), bound);
        self.set_text(&text, label);
        (shape, text)
    }

    fn set_text(&mut self, id: &str, text: &str) -> bool {
        let r = self.doc.set_text(id.into(), text.into());
        self.ok(&format!("set_text({text:?})"), r).unwrap_or(false)
    }

    fn prop(&mut self, ids: &[&str], action: &str, value: Value) -> Vec<String> {
        let r = self.doc.set_property(
            Some(ids.iter().map(|s| s.to_string()).collect()),
            action.into(),
            value.to_string(),
        );
        self.ok(&format!("set_property({action}, {value})"), r)
            .unwrap_or_default()
    }

    fn arrow(&mut self, opts: Value) -> String {
        self.create("arrow", opts)
    }

    fn bind(&mut self, arrow: &str, end: ArrowEnd, target: &str, mode: ArrowBindMode) {
        let e = self.el(target);
        let cx = e["x"].as_f64().unwrap() + e["width"].as_f64().unwrap() / 2.0;
        let cy = e["y"].as_f64().unwrap() + e["height"].as_f64().unwrap() / 2.0;
        let ok = self
            .doc
            .bind_arrow(arrow.into(), end, target.into(), mode, cx, cy);
        self.expect(&format!("bind_arrow({end:?} -> {target})"), ok);
    }

    fn drag(&mut self, ids: &[&str], dx: f64, dy: f64, drop_at: Option<[f64; 2]>) {
        let ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
        // a drag delivers several pointer moves, each relative to pointer down
        self.doc.move_elements(ids.clone(), dx / 2.0, dy / 2.0);
        self.doc.move_elements(ids.clone(), dx / 2.0, dy / 2.0);
        if let Some([x, y]) = drop_at {
            let r = self.doc.drop_elements(ids, x, y);
            self.ok("drop_elements", r);
        }
    }

    fn gesture(&mut self, ids: &[&str], handle: &str, pointers: &[[f64; 2]], m: TransformModifiers) {
        self.doc
            .begin_transform(Some(ids.iter().map(|s| s.to_string()).collect()));
        for [x, y] in pointers {
            let r = self.doc.update_transform(handle.into(), *x, *y, m);
            self.ok(&format!("update_transform({handle}, {x}, {y})"), r);
        }
        let r = self.doc.end_transform();
        self.ok("end_transform", r);
    }

    fn center(&self, id: &str) -> [f64; 2] {
        let e = self.el(id);
        [
            e["x"].as_f64().unwrap() + e["width"].as_f64().unwrap() / 2.0,
            e["y"].as_f64().unwrap() + e["height"].as_f64().unwrap() / 2.0,
        ]
    }

    /// Rotation handle drag to `deg` degrees (clockwise from 12 o'clock).
    fn rotate(&mut self, ids: &[&str], center: [f64; 2], deg: f64, snap: bool) {
        let r = 200.0;
        let pts: Vec<[f64; 2]> = [deg / 3.0, deg * 2.0 / 3.0, deg]
            .iter()
            .map(|d| {
                let a = d.to_radians();
                [center[0] + r * a.sin(), center[1] - r * a.cos()]
            })
            .collect();
        self.gesture(
            ids,
            "rotation",
            &pts,
            TransformModifiers {
                snap_angle: snap,
                ..NONE
            },
        );
    }

    fn paste_image(&mut self, x: f64, y: f64, w: f64, h: f64, rgb: [u8; 3]) -> Vec<String> {
        // insert an image as the editor does on paste: element + file
        let scratch = ExcalidrawDocument::new_empty(None);
        let file_id = format!("acceptance-{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
        let id = scratch
            .create_element(
                "image".into(),
                json!({"x": 0, "y": 0, "width": w, "height": h, "fileId": file_id, "status": "saved"})
                    .to_string(), None,
            )
            .unwrap();
        let el: Value = serde_json::from_str(&scratch.element_json(id).unwrap()).unwrap();
        let png = solid_png(8, 8, rgb);
        let data_url = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(png)
        );
        let clip = json!({
            "type": "excalidraw/clipboard",
            "elements": [el],
            "files": { file_id.clone(): {
                "mimeType": "image/png", "id": file_id, "dataURL": data_url,
                "created": 1700000000000i64, "lastRetrieved": 1700000000000i64
            }}
        });
        let r = self.doc.paste(clip.to_string(), x, y);
        self.ok("paste(image)", r).unwrap_or_default()
    }
}

fn ids(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

// ---------------------------------------------------------------------------
// PNG helpers (the FFI cannot rasterize or embed into PNG)
// ---------------------------------------------------------------------------

fn png_chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let mut c = crc32fast::Hasher::new();
    c.update(ty);
    c.update(data);
    out.extend_from_slice(ty);
    out.extend_from_slice(data);
    out.extend_from_slice(&c.finalize().to_be_bytes());
}

fn solid_png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    png_chunk(&mut out, b"IHDR", &ihdr);
    let mut raw = Vec::new();
    for _ in 0..h {
        raw.push(0);
        for _ in 0..w {
            raw.extend_from_slice(&rgb);
        }
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&raw).unwrap();
    png_chunk(&mut out, b"IDAT", &z.finish().unwrap());
    png_chunk(&mut out, b"IEND", &[]);
    out
}

// ---------------------------------------------------------------------------
// JSON diff (element arrays by id)
// ---------------------------------------------------------------------------

fn diff_values(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let mut keys: Vec<&String> = x.keys().chain(y.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                let p = format!("{path}.{k}");
                match (x.get(k), y.get(k)) {
                    (Some(u), Some(v)) => diff_values(&p, u, v, out),
                    (u, v) => out.push(format!("{p}: {} -> {}", show(u), show(v))),
                }
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (u, v)) in x.iter().zip(y).enumerate() {
                diff_values(&format!("{path}[{i}]"), u, v, out);
            }
        }
        (Value::Number(x), Value::Number(y)) if x.as_f64() == y.as_f64() => {}
        _ if a == b => {}
        _ => out.push(format!("{path}: {} -> {}", short(a), short(b))),
    }
}

fn show(v: Option<&Value>) -> String {
    v.map(short).unwrap_or_else(|| "(absent)".into())
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 120 {
        format!("{}…", &s[..120])
    } else {
        s
    }
}

fn diff_elements(before: &Value, after: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let index = |v: &Value| -> Vec<(String, Value)> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .map(|e| (e["id"].as_str().unwrap_or("?").to_owned(), e.clone()))
                    .collect()
            })
            .unwrap_or_default()
    };
    let a = index(before);
    let b = index(after);
    let a_ids: Vec<&String> = a.iter().map(|(k, _)| k).collect();
    let b_ids: Vec<&String> = b.iter().map(|(k, _)| k).collect();
    if a_ids != b_ids {
        out.push(format!("element order/ids: {a_ids:?} -> {b_ids:?}"));
    }
    for (id, e) in &a {
        if let Some((_, f)) = b.iter().find(|(k, _)| k == id) {
            let ty = e["type"].as_str().unwrap_or("?");
            diff_values(&format!("{ty} {id}"), e, f, &mut out);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// output
// ---------------------------------------------------------------------------

// compared with upstream's export, which the harness runs with `skipInliningFonts`
const EMBED: &str = r#"{"embedScene":true,"skipInliningFonts":true}"#;
const DARK: &str = r#"{"theme":"dark","padding":24,"skipInliningFonts":true}"#;

fn svg_size(svg: &str) -> (u32, u32) {
    let attr = |name: &str| -> u32 {
        let key = format!(" {name}=\"");
        svg.find(&key)
            .and_then(|i| {
                let rest = &svg[i + key.len()..];
                rest[..rest.find('"')?].parse::<f64>().ok()
            })
            .map(|v| v.ceil().clamp(1.0, 4000.0) as u32)
            .unwrap_or(64)
    };
    (attr("width"), attr("height"))
}

/// Re-open `bytes` with our own library and report every element field that
/// changed: the library must read its own output back unchanged.
fn self_check(label: &str, bytes: &[u8], expected: &Value, out: &mut Map<String, Value>) {
    let diffs = match ExcalidrawDocument::open(bytes.to_vec(), measurer()) {
        Ok(doc) => {
            let got: Value = serde_json::from_str(&doc.elements_json(false)).unwrap();
            diff_elements(expected, &got)
        }
        Err(e) => vec![format!("open failed: {e:?}")],
    };
    out.insert(label.into(), json!(diffs));
}

fn save(s: &Session, dir: &Path) -> Value {
    let name = &s.name;
    let mut log = s.log.clone();
    let json_text = s.doc.to_json(false);
    let elements: Value = serde_json::from_str(&s.doc.elements_json(false)).unwrap();
    fs::write(dir.join(format!("{name}.excalidraw")), &json_text).unwrap();

    let mut files = vec![format!("{name}.excalidraw")];
    let mut exports = Vec::new();
    let mut self_checks = Map::new();
    self_check(".excalidraw", json_text.as_bytes(), &elements, &mut self_checks);

    for (file, config) in [
        (format!("{name}.excalidraw.svg"), EMBED),
        (format!("{name}.dark.svg"), DARK),
    ] {
        match s.doc.export_svg(Some(config.into())) {
            Ok(svg) => {
                fs::write(dir.join(&file), &svg).unwrap();
                if config == EMBED {
                    files.push(file.clone());
                    self_check(".excalidraw.svg", svg.as_bytes(), &elements, &mut self_checks);
                    let (w, h) = svg_size(&svg);
                    match excalidraw_crossbuild_core::embed::embed_scene_in_png(
                        &solid_png(w, h, [255, 255, 255]),
                        &json_text,
                    ) {
                        Ok(png) => {
                            let f = format!("{name}.excalidraw.png");
                            fs::write(dir.join(&f), &png).unwrap();
                            self_check(".excalidraw.png", &png, &elements, &mut self_checks);
                            files.push(f);
                        }
                        Err(e) => log.push(format!("embed_scene_in_png: {e:?}")),
                    }
                }
                exports.push(json!({"file": file, "config": serde_json::from_str::<Value>(config).unwrap()}));
            }
            Err(e) => log.push(format!("export_svg({config}): {e:?}")),
        }
    }

    let md = s.doc.to_obsidian_markdown(Some(true));
    let md_file = format!("{name}.excalidraw.md");
    fs::write(dir.join(&md_file), &md).unwrap();
    self_check(".excalidraw.md", md.as_bytes(), &elements, &mut self_checks);
    files.push(md_file);

    json!({
        "name": name,
        "description": s.description,
        "elementCount": elements.as_array().map(Vec::len).unwrap_or(0),
        "files": files,
        "exports": exports,
        "apiErrors": log,
        "selfCheck": self_checks,
    })
}

// ---------------------------------------------------------------------------
// sessions
// ---------------------------------------------------------------------------

fn all_types() -> Session {
    let mut s = Session::new(
        "all-types",
        "one element of every type the editor creates, with the editor's default round corners",
    );
    s.create("rectangle", json!({"x": 0, "y": 0, "width": 160, "height": 100, "roundness": {"type": 3}, "backgroundColor": "#a5d8ff", "fillStyle": "hachure"}));
    s.create("diamond", json!({"x": 200, "y": 0, "width": 140, "height": 110, "roundness": {"type": 2}, "backgroundColor": "#b2f2bb", "fillStyle": "cross-hatch"}));
    s.create("ellipse", json!({"x": 380, "y": 0, "width": 150, "height": 100, "backgroundColor": "#ffec99", "fillStyle": "solid"}));
    s.create("text", json!({"x": 0, "y": 140, "text": "Hello, Excalidraw!"}));
    s.create("text", json!({"x": 0, "y": 190, "text": "two\nlines", "fontSize": 28, "fontFamily": 6}));
    s.create("line", json!({"x": 200, "y": 150, "width": 150, "height": 60, "points": [[0, 0], [80, 60], [150, 10]], "roundness": {"type": 2}}));
    s.create("line", json!({"x": 380, "y": 140, "width": 120, "height": 100, "polygon": true, "backgroundColor": "#ffc9c9", "fillStyle": "solid", "points": [[0, 0], [120, 30], [40, 100], [0, 0]]}));
    s.create("arrow", json!({"x": 0, "y": 280, "width": 200, "height": 40, "points": [[0, 0], [200, 40]], "roundness": {"type": 2}, "endArrowhead": "arrow"}));
    s.create("arrow", json!({"x": 240, "y": 280, "width": 160, "height": 0, "points": [[0, 0], [160, 0]], "startArrowhead": "dot", "endArrowhead": "triangle"}));
    let pts: Vec<[f64; 2]> = (0..40)
        .map(|i| {
            let t = i as f64 / 39.0;
            [t * 150.0, (t * 12.0).sin() * 20.0 + 20.0]
        })
        .collect();
    let pressures: Vec<f64> = (0..40).map(|i| 0.3 + (i as f64 / 80.0)).collect();
    let max_y = pts.iter().map(|p| p[1]).fold(f64::MIN, f64::max);
    let min_y = pts.iter().map(|p| p[1]).fold(f64::MAX, f64::min);
    let pts: Vec<[f64; 2]> = pts.iter().map(|p| [p[0], p[1] - min_y]).collect();
    s.create("freedraw", json!({"x": 430, "y": 280, "width": 150, "height": max_y - min_y, "points": pts, "pressures": pressures}));
    s.create("freedraw", json!({"x": 430, "y": 340, "width": 100, "height": 30, "points": [[0, 0], [30, 30], [60, 0], [100, 30]], "simulatePressure": true}));
    s.paste_image(80.0, 420.0, 120.0, 80.0, [230, 73, 128]);
    let f = s.create("frame", json!({"x": 650, "y": 0, "width": 300, "height": 220, "name": "Frame one"}));
    s.expect("frame created", !f.is_empty());
    s.create("magicframe", json!({"x": 650, "y": 260, "width": 240, "height": 160}));
    s.create("embeddable", json!({"x": 250, "y": 380, "width": 280, "height": 160, "link": "https://www.youtube.com/watch?v=dQw4w9WgXcQ"}));
    s.create("iframe", json!({"x": 650, "y": 460, "width": 200, "height": 120}));
    let note = s.create("stickynote", json!({"x": 960, "y": 0, "width": 200, "height": 200}));
    let t = s.create("text", json!({"x": 0, "y": 0, "text": ""}));
    let bound = s.doc.bind_text(note.clone(), t.clone());
    s.expect("bind_text(stickynote)", bound);
    s.set_text(&t, "Remember the milk and the bread");
    s.create("rectangle", json!({"x": 960, "y": 240, "width": 120, "height": 80, "link": "https://excalidraw.com", "strokeStyle": "dashed"}));
    s.create("ellipse", json!({"x": 960, "y": 360, "width": 80, "height": 80, "locked": true, "strokeStyle": "dotted", "opacity": 60}));
    s
}

fn labels() -> Session {
    let mut s = Session::new(
        "labels",
        "labels in every container type; typing wraps and grows the container; label styling",
    );
    let (r, rt) = s.labelled("rectangle", json!({"x": 0, "y": 0, "width": 160, "height": 70, "roundness": {"type": 3}}), "A label long enough to wrap onto several lines");
    s.expect("rectangle grew", s.num(&r, "height") > 70.0);
    let (e, _) = s.labelled("ellipse", json!({"x": 220, "y": 0, "width": 160, "height": 90}), "Ellipse label");
    let (d, dt) = s.labelled("diamond", json!({"x": 420, "y": 0, "width": 160, "height": 110, "roundness": {"type": 2}}), "Is it?");
    let a = s.arrow(json!({"x": 0, "y": 260, "width": 300, "height": 0, "points": [[0, 0], [300, 0]], "endArrowhead": "arrow"}));
    let at = s.create("text", json!({"x": 0, "y": 0, "text": ""}));
    let ok = s.doc.bind_text(a.clone(), at.clone());
    s.expect("bind_text(arrow)", ok);
    s.set_text(&at, "arrow label");
    // label styling through the container (upstream applies to bound text)
    s.prop(&[&r], "changeTextAlign", json!("left"));
    s.prop(&[&r], "changeVerticalAlign", json!("top"));
    s.prop(&[&e], "increaseFontSize", Value::Null);
    s.prop(&[&e], "increaseFontSize", Value::Null);
    s.prop(&[&d], "changeFontFamily", json!({"currentItemFontFamily": 8}));
    s.prop(&[&dt], "changeFontSize", json!(28));
    s.prop(&[&rt], "changeStrokeColor", json!({"color": "#1971c2"}));
    // fonts
    for (i, fam) in [1, 2, 3, 5, 6, 7, 8, 9].iter().enumerate() {
        s.create("text", json!({"x": 650, "y": i as f64 * 50.0, "text": format!("Font family {fam} – quick brown fox"), "fontFamily": fam}));
    }
    // free text edited after creation, then a multi-line edit
    let t = s.create("text", json!({"x": 0, "y": 340, "text": "draft"}));
    s.set_text(&t, "Edited free text\nsecond line\n  indented third");
    s.prop(&[&t], "changeTextAlign", json!("center"));
    // container label typed in several commits, as a user typing then fixing
    let (r2, r2t) = s.labelled("rectangle", json!({"x": 220, "y": 340, "width": 120, "height": 60}), "x");
    for txt in ["Short", "Now a much longer label that needs wrapping", "Now a much longer label that needs wrapping\nand a manual line break"] {
        s.set_text(&r2t, txt);
    }
    s.expect("container r2 grew", s.num(&r2, "height") > 60.0);
    s
}

fn arrows() -> Session {
    let mut s = Session::new(
        "arrows",
        "bound straight, curved and elbow arrows; moving targets; inside binding; unbinding; arrowheads",
    );
    let (a, _) = s.labelled("rectangle", json!({"x": 0, "y": 0, "width": 140, "height": 80, "roundness": {"type": 3}}), "Start");
    let (b, _) = s.labelled("ellipse", json!({"x": 360, "y": 20, "width": 140, "height": 90}), "Middle");
    let (c, _) = s.labelled("diamond", json!({"x": 180, "y": 260, "width": 160, "height": 120}), "End?");
    // straight arrow a -> b
    let ab = s.arrow(json!({"x": 150, "y": 40, "width": 200, "height": 20, "points": [[0, 0], [200, 20]], "endArrowhead": "arrow"}));
    s.bind(&ab, ArrowEnd::Start, &a, ArrowBindMode::Orbit);
    s.bind(&ab, ArrowEnd::End, &b, ArrowBindMode::Orbit);
    // curved arrow b -> c with a middle point
    let bc = s.arrow(json!({"x": 430, "y": 120, "width": 160, "height": 200, "points": [[0, 0], [20, 120], [-80, 200]], "roundness": {"type": 2}, "endArrowhead": "triangle"}));
    s.bind(&bc, ArrowEnd::Start, &b, ArrowBindMode::Orbit);
    s.bind(&bc, ArrowEnd::End, &c, ArrowBindMode::Orbit);
    // elbow arrow a -> c
    let ac = s.arrow(json!({"x": 70, "y": 90, "width": 100, "height": 230, "points": [[0, 0], [100, 230]], "elbowed": true, "roundness": null, "endArrowhead": "arrow"}));
    s.bind(&ac, ArrowEnd::Start, &a, ArrowBindMode::Orbit);
    s.bind(&ac, ArrowEnd::End, &c, ArrowBindMode::Orbit);
    // inside binding
    let (d, _) = s.labelled("rectangle", json!({"x": 600, "y": 260, "width": 160, "height": 100}), "Target");
    let ad = s.arrow(json!({"x": 340, "y": 330, "width": 300, "height": 0, "points": [[0, 0], [300, 0]], "endArrowhead": "bar"}));
    s.bind(&ad, ArrowEnd::Start, &c, ArrowBindMode::Orbit);
    s.bind(&ad, ArrowEnd::End, &d, ArrowBindMode::Inside);
    // move the targets: arrows follow, elbow re-routes
    s.drag(&[&b], 40.0, -20.0, None);
    s.drag(&[&c], -30.0, 60.0, None);
    s.drag(&[&d], 60.0, 40.0, None);
    // arrowheads and type
    s.prop(&[&ab], "changeArrowhead", json!({"position": "start", "type": "circle_outline"}));
    s.prop(&[&bc], "changeArrowhead", json!({"position": "end", "type": "diamond"}));
    // a free arrow, bound then unbound
    let free = s.arrow(json!({"x": 600, "y": 0, "width": 150, "height": 100, "points": [[0, 0], [150, 100]], "endArrowhead": "triangle_outline"}));
    s.bind(&free, ArrowEnd::End, &d, ArrowBindMode::Orbit);
    let un = s.doc.unbind_arrow(free.clone(), ArrowEnd::End);
    s.expect("unbind_arrow returned target", un.as_deref() == Some(d.as_str()));
    // an arrow dragged on its own unbinds from its targets
    s.drag(&[&ad], 0.0, 80.0, None);
    // elbow arrow made from a straight one via the arrow type action
    let el2 = s.arrow(json!({"x": 0, "y": 450, "width": 240, "height": 80, "points": [[0, 0], [240, 80]], "endArrowhead": "arrow"}));
    s.prop(&[&el2], "changeArrowType", json!("elbow"));
    s
}

fn frames() -> Session {
    let mut s = Session::new(
        "frames",
        "frames: drag shapes into and out of frames, drop, resize a frame over shapes, nested group in frame, delete a frame child",
    );
    let f1 = s.create("frame", json!({"x": 0, "y": 0, "width": 420, "height": 300, "name": "Sprint board"}));
    let f2 = s.create("frame", json!({"x": 500, "y": 0, "width": 300, "height": 300}));
    let (r, _) = s.labelled("rectangle", json!({"x": 0, "y": 380, "width": 120, "height": 70}), "Todo");
    let e = s.create("ellipse", json!({"x": 160, "y": 380, "width": 90, "height": 90, "backgroundColor": "#ffd8a8", "fillStyle": "solid"}));
    let t = s.create("text", json!({"x": 300, "y": 400, "text": "loose note"}));
    // drag into frame 1, dropping inside it
    s.drag(&[&r], 40.0, -330.0, Some([100.0, 85.0]));
    s.drag(&[&e], 60.0, -300.0, Some([265.0, 125.0]));
    s.expect("rect joined frame", s.el(&r)["frameId"] == json!(f1));
    // a group dragged into frame 2
    let g1 = s.create("rectangle", json!({"x": 520, "y": 380, "width": 80, "height": 50}));
    let g2 = s.create("diamond", json!({"x": 620, "y": 380, "width": 80, "height": 60}));
    s.ok("group", s.doc.group(Some(vec![g1.clone(), g2.clone()])));
    s.drag(&[&g1, &g2], 20.0, -300.0, Some([600.0, 110.0]));
    s.expect("group joined frame 2", s.el(&g2)["frameId"] == json!(f2));
    // drag from frame 1 to frame 2
    s.drag(&[&e], 300.0, 60.0, Some([625.0, 185.0]));
    s.expect("ellipse moved to frame 2", s.el(&e)["frameId"] == json!(f2));
    // drag the text partly over the frame edge without dropping in it
    s.drag(&[&t], 100.0, -120.0, Some([450.0, 290.0]));
    // move a frame: children follow
    s.drag(&[&f2], 40.0, 20.0, None);
    // resize frame 1 so that the loose text falls inside
    s.gesture(&[&f1], "se", &[[460.0, 320.0], [520.0, 360.0]], NONE);
    // a shape whose frame shrinks away from it leaves the frame
    let small = s.create("rectangle", json!({"x": 340, "y": 200, "width": 60, "height": 60}));
    s.drag(&[&small], 0.0, 1.0, Some([370.0, 231.0]));
    s.gesture(&[&f1], "e", &[[400.0, 180.0], [320.0, 180.0]], NONE);
    // delete a child, add a magic frame with a child
    s.ok("delete child", s.doc.delete_elements(Some(vec![t.clone()])));
    let mf = s.create("magicframe", json!({"x": 0, "y": 520, "width": 300, "height": 200}));
    let child = s.create("rectangle", json!({"x": 400, "y": 560, "width": 80, "height": 60}));
    s.drag(&[&child], -350.0, 20.0, Some([90.0, 610.0]));
    s.expect("child in magic frame", s.el(&child)["frameId"] == json!(mf));
    s
}

fn groups_zorder() -> Session {
    let mut s = Session::new(
        "groups-zorder",
        "groups, nested groups, ungroup, duplicate, every z-order action, moving groups",
    );
    let a = s.create("rectangle", json!({"x": 0, "y": 0, "width": 100, "height": 100, "backgroundColor": "#ffc9c9", "fillStyle": "solid"}));
    let b = s.create("rectangle", json!({"x": 50, "y": 50, "width": 100, "height": 100, "backgroundColor": "#b2f2bb", "fillStyle": "solid"}));
    let c = s.create("rectangle", json!({"x": 100, "y": 100, "width": 100, "height": 100, "backgroundColor": "#a5d8ff", "fillStyle": "solid"}));
    let (d, _) = s.labelled("ellipse", json!({"x": 250, "y": 0, "width": 120, "height": 80}), "grouped");
    let g = s.ok("group a b", s.doc.group(Some(vec![a.clone(), b.clone()]))).flatten();
    s.expect("group id", g.is_some());
    let outer = s.ok("group outer", s.doc.group(Some(vec![a.clone(), c.clone(), d.clone()]))).flatten();
    s.expect("outer group id", outer.is_some());
    s.ok("bringToFront a", s.doc.reorder(Some(vec![a.clone()]), ZOrder::BringToFront));
    s.ok("sendToBack c", s.doc.reorder(Some(vec![c.clone()]), ZOrder::SendToBack));
    s.ok("bringForward c", s.doc.reorder(Some(vec![c.clone()]), ZOrder::BringForward));
    s.ok("sendBackward d", s.doc.reorder(Some(vec![d.clone()]), ZOrder::SendBackward));
    s.drag(&[&a], 20.0, 200.0, None);
    let dups = s.ok("duplicate group", s.doc.duplicate_elements(Some(vec![b.clone()]))).unwrap_or_default();
    s.expect("duplicated 5", dups.len() == 5);
    if !dups.is_empty() {
        s.drag(&ids(&dups), 400.0, 0.0, None);
    }
    s.ok("ungroup", s.doc.ungroup(Some(vec![c.clone()])));
    // a second independent group, rotated as a whole
    let x = s.create("diamond", json!({"x": 0, "y": 500, "width": 120, "height": 120}));
    let y = s.create("ellipse", json!({"x": 160, "y": 500, "width": 120, "height": 120}));
    s.ok("group x y", s.doc.group(Some(vec![x.clone(), y.clone()])));
    s.rotate(&[&x, &y], [140.0, 560.0], 30.0, false);
    s
}

fn transforms() -> Session {
    let mut s = Session::new(
        "transforms",
        "resize every handle with and without modifiers, flips, rotation (free and snapped), text, lines, arrows, images, labelled containers, multi-selection",
    );
    let m = |k: bool, c: bool| TransformModifiers {
        keep_aspect_ratio: k,
        from_center: c,
        snap_angle: false,
    };
    let r1 = s.create("rectangle", json!({"x": 0, "y": 0, "width": 100, "height": 60}));
    s.gesture(&[&r1], "se", &[[130.0, 80.0], [180.0, 100.0]], NONE);
    let r2 = s.create("rectangle", json!({"x": 220, "y": 0, "width": 100, "height": 60, "roundness": {"type": 3}}));
    s.gesture(&[&r2], "nw", &[[200.0, -30.0]], m(true, false));
    let r3 = s.create("ellipse", json!({"x": 400, "y": 0, "width": 100, "height": 60}));
    s.gesture(&[&r3], "e", &[[540.0, 30.0]], m(false, true));
    let r4 = s.create("diamond", json!({"x": 0, "y": 160, "width": 100, "height": 80}));
    s.gesture(&[&r4], "w", &[[50.0, 200.0], [150.0, 200.0]], NONE); // flip
    let r5 = s.create("rectangle", json!({"x": 200, "y": 160, "width": 100, "height": 80}));
    s.gesture(&[&r5], "n", &[[250.0, 280.0]], NONE); // vertical flip
    let r6 = s.create("rectangle", json!({"x": 400, "y": 160, "width": 100, "height": 60}));
    let c6 = s.center(&r6);
    s.rotate(&[&r6], c6, 33.0, false);
    let r7 = s.create("rectangle", json!({"x": 600, "y": 160, "width": 100, "height": 60}));
    let c7 = s.center(&r7);
    s.rotate(&[&r7], c7, 50.0, true);
    // labelled container: resize narrower (label rewraps), then rotate
    let (lc, _) = s.labelled("rectangle", json!({"x": 0, "y": 320, "width": 220, "height": 70}), "This label rewraps when the box gets narrow");
    s.gesture(&[&lc], "e", &[[150.0, 350.0], [120.0, 350.0]], NONE);
    let clc = s.center(&lc);
    s.rotate(&[&lc], clc, -20.0, false);
    // text: corner resize scales the font, side resize wraps
    let t1 = s.create("text", json!({"x": 300, "y": 320, "text": "Scaled text"}));
    let w = s.num(&t1, "width");
    let h = s.num(&t1, "height");
    s.gesture(&[&t1], "se", &[[300.0 + w * 1.5, 320.0 + h * 1.5]], NONE);
    // an arbitrary corner scale: fractional font size, as users get it
    let t3 = s.create("text", json!({"x": 300, "y": 380, "text": "Odd scale 1.37"}));
    let w3 = s.num(&t3, "width");
    let h3 = s.num(&t3, "height");
    s.gesture(&[&t3], "se", &[[300.0 + w3 * 1.37, 380.0 + h3 * 1.37]], NONE);
    let (lc2, _) = s.labelled("ellipse", json!({"x": 800, "y": 320, "width": 160, "height": 90}), "Label scaled with its box");
    s.gesture(&[&lc2], "se", &[[800.0 + 160.0 * 1.29, 320.0 + 90.0 * 1.29]], m(true, false));
    let t2 = s.create("text", json!({"x": 300, "y": 470, "text": "Side resized text that wraps onto lines"}));
    s.gesture(&[&t2], "e", &[[420.0, 430.0]], NONE);
    // line and arrow
    let l = s.create("line", json!({"x": 600, "y": 320, "width": 120, "height": 60, "points": [[0, 0], [60, 60], [120, 0]]}));
    s.gesture(&[&l], "se", &[[780.0, 420.0]], NONE);
    let ar = s.arrow(json!({"x": 600, "y": 480, "width": 150, "height": 50, "points": [[0, 0], [150, 50]], "endArrowhead": "arrow"}));
    let car = s.center(&ar);
    s.rotate(&[&ar], car, 90.0, false);
    // image keeps aspect ratio by default (the app inverts Shift for images)
    let img = s.paste_image(100.0, 560.0, 120.0, 80.0, [40, 120, 200]);
    if let Some(img) = img.first() {
        s.gesture(&[img], "se", &[[220.0, 660.0]], m(true, false));
    }
    // multi-selection resize and rotate
    let m1 = s.create("rectangle", json!({"x": 400, "y": 560, "width": 80, "height": 50}));
    let m2 = s.create("ellipse", json!({"x": 500, "y": 600, "width": 60, "height": 60}));
    let m3 = s.create("text", json!({"x": 420, "y": 680, "text": "multi"}));
    s.gesture(&[&m1, &m2, &m3], "se", &[[620.0, 740.0]], m(true, false));
    s.rotate(&[&m1, &m2, &m3], [500.0, 650.0], 45.0, false);
    // freedraw resize
    let fd = s.create("freedraw", json!({"x": 800, "y": 560, "width": 100, "height": 40, "points": [[0, 0], [25, 40], [50, 0], [75, 40], [100, 0]], "simulatePressure": true}));
    s.gesture(&[&fd], "sw", &[[760.0, 650.0]], NONE);
    s
}

fn styles() -> Session {
    let mut s = Session::new(
        "styles",
        "every style property action on mixed selections",
    );
    let shapes: Vec<String> = (0..4)
        .map(|i| {
            let ty = ["rectangle", "ellipse", "diamond", "rectangle"][i];
            s.create(ty, json!({"x": i as f64 * 150.0, "y": 0, "width": 120, "height": 90}))
        })
        .collect();
    let (lab, _) = s.labelled("rectangle", json!({"x": 600, "y": 0, "width": 140, "height": 90}), "styled label");
    let line = s.create("line", json!({"x": 0, "y": 150, "width": 300, "height": 40, "points": [[0, 0], [150, 40], [300, 0]]}));
    let arrow = s.arrow(json!({"x": 350, "y": 150, "width": 300, "height": 40, "points": [[0, 0], [300, 40]], "endArrowhead": "arrow"}));
    let text = s.create("text", json!({"x": 0, "y": 230, "text": "Styled text"}));
    let all: Vec<&str> = shapes
        .iter()
        .map(String::as_str)
        .chain([lab.as_str(), line.as_str(), arrow.as_str(), text.as_str()])
        .collect();
    s.prop(&all, "changeStrokeColor", json!({"color": "#e03131"}));
    s.prop(&ids(&shapes), "changeBackgroundColor", json!({"color": "#ffec99"}));
    s.prop(&[&shapes[0]], "changeFillStyle", json!("solid"));
    s.prop(&[&shapes[1]], "changeFillStyle", json!("zigzag"));
    s.prop(&[&shapes[2]], "changeFillStyle", json!("cross-hatch"));
    s.prop(&[&shapes[0], &line], "changeStrokeWidth", json!("bold"));
    s.prop(&[&shapes[1]], "changeStrokeWidth", json!("medium"));
    s.prop(&[&shapes[2], &arrow], "changeSloppiness", json!(2));
    s.prop(&[&shapes[3]], "changeSloppiness", json!(0));
    s.prop(&[&shapes[1], &line], "changeStrokeStyle", json!("dashed"));
    s.prop(&[&shapes[2]], "changeStrokeStyle", json!("dotted"));
    s.prop(&[&shapes[3], &text], "changeOpacity", json!(40));
    s.prop(&[&shapes[0], &shapes[2]], "changeRoundness", json!("round"));
    s.prop(&[&line, &arrow], "changeRoundness", json!("round"));
    s.prop(&[&text, &lab], "changeFontSize", json!(36));
    s.prop(&[&text], "decreaseFontSize", Value::Null);
    s.prop(&[&text, &lab], "changeFontFamily", json!({"currentItemFontFamily": 3}));
    s.prop(&[&text], "changeTextAlign", json!("right"));
    s.prop(&[&lab], "changeVerticalAlign", json!("bottom"));
    s.prop(&[&arrow], "changeArrowhead", json!({"position": "start", "type": "cardinality_many"}));
    s.prop(&[&arrow], "changeArrowType", json!("sharp"));
    s
}

fn text_edits() -> Session {
    let mut s = Session::new(
        "text-edits",
        "text editing commits: growing and shrinking containers, clearing a label, deleting free text by emptying it",
    );
    let (r, rt) = s.labelled("rectangle", json!({"x": 0, "y": 0, "width": 200, "height": 60}), "one");
    let mut long = String::from("one");
    for w in ["two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"] {
        long.push(' ');
        long.push_str(w);
        s.set_text(&rt, &long);
    }
    let grown = s.num(&r, "height");
    s.expect("container grew while typing", grown > 60.0);
    s.set_text(&rt, "short again");
    let (e, et) = s.labelled("ellipse", json!({"x": 260, "y": 0, "width": 140, "height": 80}), "temporary");
    let deleted = s.set_text(&et, "   ");
    s.expect("emptied label deleted", deleted);
    s.expect("container kept", !s.el(&e).is_null());
    let t = s.create("text", json!({"x": 0, "y": 200, "text": "goes away"}));
    let deleted = s.set_text(&t, "");
    s.expect("emptied free text deleted", deleted);
    let t2 = s.create("text", json!({"x": 0, "y": 260, "text": "tabs\tand  spaces"}));
    s.set_text(&t2, "tabs\tand  spaces\n\nblank line above");
    let (_, dt) = s.labelled("diamond", json!({"x": 440, "y": 0, "width": 120, "height": 120}), "?");
    s.set_text(&dt, "A diamond label that is long");
    s
}

fn clipboard() -> Session {
    let mut s = Session::new(
        "clipboard",
        "copy/paste of labelled shapes with a bound arrow, duplicate of a frame with children, deletes that unbind arrows and take labels along",
    );
    let (a, at) = s.labelled("rectangle", json!({"x": 0, "y": 0, "width": 140, "height": 80}), "Copy me");
    let (b, bt) = s.labelled("ellipse", json!({"x": 300, "y": 0, "width": 140, "height": 80}), "and me");
    let ar = s.arrow(json!({"x": 150, "y": 40, "width": 140, "height": 0, "points": [[0, 0], [140, 0]], "endArrowhead": "arrow"}));
    s.bind(&ar, ArrowEnd::Start, &a, ArrowBindMode::Orbit);
    s.bind(&ar, ArrowEnd::End, &b, ArrowBindMode::Orbit);
    // what the web app copies for this selection: shapes, labels, arrow
    let clip = s.doc.copy(Some(vec![a.clone(), at.clone(), b.clone(), bt.clone(), ar.clone()]));
    let pasted = s.ok("paste", s.doc.paste(clip, 220.0, 260.0)).unwrap_or_default();
    s.expect("pasted 5", pasted.len() == 5);
    // copying a container without naming its label
    let clip2 = s.doc.copy(Some(vec![a.clone()]));
    let pasted2 = s.ok("paste container only", s.doc.paste(clip2, 600.0, 40.0)).unwrap_or_default();
    s.expect("container-only copy carries its label (web copies bound text)", pasted2.len() == 2);
    // duplicate a frame with children
    let f = s.create("frame", json!({"x": 0, "y": 420, "width": 260, "height": 180, "name": "dup me"}));
    let c = s.create("rectangle", json!({"x": 300, "y": 460, "width": 80, "height": 60}));
    s.drag(&[&c], -260.0, 0.0, Some([80.0, 490.0]));
    let dups = s.ok("duplicate frame", s.doc.duplicate_elements(Some(vec![f.clone()]))).unwrap_or_default();
    s.expect("frame duplicated with child", dups.len() == 2);
    // delete the arrow's start target: arrow stays, unbound; label goes with it
    let deleted = s.ok("delete target", s.doc.delete_elements(Some(vec![a.clone()]))).unwrap_or_default();
    s.expect("label deleted with container", deleted.contains(&at));
    // delete a pasted arrow's end target
    if let Some(first_ellipse) = pasted.iter().find(|id| s.el(id)["type"] == "ellipse").cloned() {
        s.ok("delete pasted ellipse", s.doc.delete_elements(Some(vec![first_ellipse])));
    }
    // copy from one document, paste in another (as between two apps)
    let other = ExcalidrawDocument::new_empty(measurer());
    let o1 = other
        .create_element("diamond".into(), json!({"x": 0, "y": 0, "width": 100, "height": 100, "backgroundColor": "#d0bfff", "fillStyle": "solid"}).to_string(), None)
        .unwrap();
    let clip3 = other.copy(Some(vec![o1]));
    s.ok("paste from other doc", s.doc.paste(clip3, 700.0, 500.0));
    s
}

fn reconcile_session() -> Session {
    let mut b = Session::new("reconcile-base", "");
    let (r, rt) = b.labelled("rectangle", json!({"x": 0, "y": 0, "width": 160, "height": 80}), "shared");
    let e = b.create("ellipse", json!({"x": 260, "y": 0, "width": 120, "height": 80}));
    let d = b.create("diamond", json!({"x": 0, "y": 160, "width": 120, "height": 100}));
    let bytes = b.doc.to_json(true).into_bytes();
    // two devices open the same file and edit it independently
    let a_doc = ExcalidrawDocument::open(bytes.clone(), measurer()).unwrap();
    let b_doc = ExcalidrawDocument::open(bytes, measurer()).unwrap();
    let mut sa = Session::from_doc("reconcile", "two diverged copies of one file, merged with reconcile", a_doc);
    let mut sb = Session::from_doc("reconcile-remote", "", b_doc);
    sa.log.extend(b.log.iter().map(|l| format!("base: {l}")));
    sa.drag(&[&r], 40.0, 30.0, None);
    sa.set_text(&rt, "shared, edited on A");
    sa.create("rectangle", json!({"x": 400, "y": 200, "width": 100, "height": 60}));
    sb.prop(&[&e], "changeBackgroundColor", json!({"color": "#ffc9c9"}));
    sb.prop(&[&e], "changeFillStyle", json!("solid"));
    sb.ok("delete d", sb.doc.delete_elements(Some(vec![d.clone()])));
    sb.create("ellipse", json!({"x": 400, "y": 0, "width": 80, "height": 80}));
    // both edit the same element: the higher version wins
    for _ in 0..3 {
        sb.drag(&[&r], -20.0, 0.0, None);
    }
    let remote = sb.doc.elements_json(true);
    let res = sa.doc.reconcile(remote);
    sa.ok("reconcile", res);
    sa.log.extend(sb.log.iter().map(|l| format!("remote: {l}")));
    sa
}

fn flowchart() -> Session {
    let mut s = Session::new(
        "flowchart",
        "a realistic diagram: labelled steps joined by bound arrows, a decision, an elbow arrow, a frame around part of it, a legend group",
    );
    let (start, _) = s.labelled("ellipse", json!({"x": 0, "y": 0, "width": 140, "height": 70, "backgroundColor": "#b2f2bb", "fillStyle": "solid"}), "Start");
    let (step1, _) = s.labelled("rectangle", json!({"x": -10, "y": 140, "width": 160, "height": 70, "roundness": {"type": 3}}), "Read the file");
    let (dec, _) = s.labelled("diamond", json!({"x": -20, "y": 290, "width": 180, "height": 120, "roundness": {"type": 2}}), "Valid?");
    let (ok, _) = s.labelled("rectangle", json!({"x": -10, "y": 490, "width": 160, "height": 70, "roundness": {"type": 3}}), "Render it");
    let (err, _) = s.labelled("rectangle", json!({"x": 280, "y": 315, "width": 180, "height": 70, "roundness": {"type": 3}, "backgroundColor": "#ffc9c9", "fillStyle": "solid"}), "Show an error and ask the user to pick another file");
    let join = |s: &mut Session, from: &str, to: &str, label: Option<&str>, elbow: bool| {
        let [fx, fy] = s.center(from);
        let [tx, ty] = s.center(to);
        let a = s.arrow(json!({"x": fx, "y": fy, "width": (tx - fx).abs(), "height": (ty - fy).abs(), "points": [[0, 0], [tx - fx, ty - fy]], "endArrowhead": "arrow", "elbowed": elbow, "roundness": if elbow { Value::Null } else { json!({"type": 2}) }}));
        s.bind(&a, ArrowEnd::Start, from, ArrowBindMode::Orbit);
        s.bind(&a, ArrowEnd::End, to, ArrowBindMode::Orbit);
        if let Some(l) = label {
            let t = s.create("text", json!({"x": 0, "y": 0, "text": ""}));
            let b = s.doc.bind_text(a.clone(), t.clone());
            s.expect("bind arrow label", b);
            s.set_text(&t, l);
        }
        a
    };
    join(&mut s, &start, &step1, None, false);
    join(&mut s, &step1, &dec, None, false);
    join(&mut s, &dec, &ok, Some("yes"), false);
    join(&mut s, &dec, &err, Some("no"), false);
    join(&mut s, &err, &step1, None, true);
    // frame around the error path, drawn afterwards and resized over it
    let f = s.create("frame", json!({"x": 260, "y": 280, "width": 100, "height": 100, "name": "Error handling"}));
    s.gesture(&[&f], "se", &[[400.0, 360.0], [490.0, 420.0]], NONE);
    // legend
    let l1 = s.create("rectangle", json!({"x": 560, "y": 0, "width": 30, "height": 20, "backgroundColor": "#b2f2bb", "fillStyle": "solid"}));
    let l2 = s.create("text", json!({"x": 600, "y": 0, "text": "start/end", "fontSize": 16}));
    let l3 = s.create("rectangle", json!({"x": 560, "y": 40, "width": 30, "height": 20, "backgroundColor": "#ffc9c9", "fillStyle": "solid"}));
    let l4 = s.create("text", json!({"x": 600, "y": 40, "text": "failure", "fontSize": 16}));
    s.ok("group legend", s.doc.group(Some(vec![l1, l2, l3, l4])));
    // tidy up: move the decision a bit, arrows follow
    s.drag(&[&dec], 0.0, 10.0, None);
    s.drag(&[&ok], 10.0, 20.0, None);
    s
}

fn unicode_text() -> Session {
    let mut s = Session::new(
        "unicode-text",
        "non-ASCII text: accents, symbols, RTL, emoji, CJK (fonts the bundled measurer only estimates)",
    );
    s.create("text", json!({"x": 0, "y": 0, "text": "Crème brûlée à la façon de Zoë – “quotes” … ±½"}));
    s.create("text", json!({"x": 0, "y": 60, "text": "Ελληνικά και Кириллица"}));
    s.create("text", json!({"x": 0, "y": 120, "text": "שלום עולם / مرحبا بالعالم"}));
    s.create("text", json!({"x": 0, "y": 180, "text": "Emoji: 🎉🚀👍🏽 done"}));
    s.create("text", json!({"x": 0, "y": 240, "text": "漢字かなカナ한글"}));
    s.labelled("rectangle", json!({"x": 500, "y": 0, "width": 180, "height": 80}), "Größenänderung für Übergrößen");
    s
}

fn obsidian_roundtrip(dir: &Path) -> Option<Session> {
    // open our own .excalidraw.md, edit it, write it back
    let md = fs::read(dir.join("flowchart.excalidraw.md")).ok()?;
    let doc = ExcalidrawDocument::open(md, measurer()).ok()?;
    let mut s = Session::from_doc(
        "obsidian-roundtrip",
        "flowchart.excalidraw.md re-opened, edited and saved again as Obsidian markdown",
        doc,
    );
    s.expect("is_obsidian", s.doc.is_obsidian());
    let first = s
        .doc
        .element_ids()
        .into_iter()
        .find(|id| s.el(id)["type"] == "rectangle")?;
    s.drag(&[&first], 30.0, 0.0, None);
    s.create("ellipse", json!({"x": 600, "y": 200, "width": 100, "height": 60}));
    Some(s)
}

// ---------------------------------------------------------------------------
// app-produced files: open, check, edit, save
// ---------------------------------------------------------------------------

fn app_edit(input: &Path, dir: &Path, name: &str) {
    let bytes = fs::read(input).expect("read input");
    let file: Value = serde_json::from_slice(&bytes).expect("input is JSON");
    let file_elements: Value = Value::Array(
        file["elements"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e["isDeleted"] != json!(true))
            .collect(),
    );
    let doc = match ExcalidrawDocument::open(bytes, measurer()) {
        Ok(d) => d,
        Err(e) => {
            let report = json!({"name": name, "openError": format!("{e:?}")});
            fs::write(dir.join(format!("{name}.report.json")), report.to_string()).unwrap();
            eprintln!("open failed: {e:?}");
            std::process::exit(1);
        }
    };
    let opened: Value = serde_json::from_str(&doc.elements_json(false)).unwrap();
    let open_diffs = diff_elements(&file_elements, &opened);
    let mut s = Session::from_doc(name, "app-made file opened, edited and saved by the library", doc);

    // edits a mobile user would make
    let all: Vec<Value> = serde_json::from_str::<Value>(&s.doc.elements_json(false))
        .unwrap()
        .as_array()
        .cloned()
        .unwrap();
    let of = |ty: &str| -> Vec<String> {
        all.iter()
            .filter(|e| e["type"] == ty)
            .map(|e| e["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let labels: Vec<String> = all
        .iter()
        .filter(|e| e["type"] == "text" && e["containerId"].is_string())
        .map(|e| e["id"].as_str().unwrap().to_owned())
        .collect();
    if let Some(t) = labels.first() {
        let old = s.el(t)["originalText"].as_str().unwrap_or("").to_owned();
        s.set_text(t, &format!("{old} (edited on mobile, long enough to wrap)"));
    }
    let shapes: Vec<String> = ["rectangle", "ellipse", "diamond"]
        .iter()
        .flat_map(|t| of(t))
        .collect();
    let arrows = of("arrow");
    let bound_shape = shapes
        .iter()
        .find(|id| {
            s.el(id)["boundElements"]
                .as_array()
                .is_some_and(|b| b.iter().any(|x| x["type"] == "arrow"))
        })
        .cloned();
    if let Some(sh) = &bound_shape {
        s.drag(&[sh], 30.0, 40.0, None);
    }
    if let Some(sh) = shapes.first() {
        s.prop(&[sh], "changeStrokeColor", json!({"color": "#2f9e44"}));
    }
    // new labelled shape connected to an existing one
    let (n, _) = s.labelled("ellipse", json!({"x": -250, "y": 0, "width": 160, "height": 80, "backgroundColor": "#d0bfff", "fillStyle": "solid"}), "Added on mobile");
    if let Some(target) = shapes.first() {
        let [fx, fy] = s.center(&n);
        let [tx, ty] = s.center(target);
        let a = s.arrow(json!({"x": fx, "y": fy, "width": (tx - fx).abs(), "height": (ty - fy).abs(), "points": [[0, 0], [tx - fx, ty - fy]], "endArrowhead": "arrow"}));
        s.bind(&a, ArrowEnd::Start, &n, ArrowBindMode::Orbit);
        let t = target.clone();
        s.bind(&a, ArrowEnd::End, &t, ArrowBindMode::Orbit);
    }
    // resize a frame, rotate a shape that is not bound
    if let Some(f) = of("frame").first() {
        let e = s.el(f);
        let (x2, y2) = (
            e["x"].as_f64().unwrap() + e["width"].as_f64().unwrap(),
            e["y"].as_f64().unwrap() + e["height"].as_f64().unwrap(),
        );
        s.gesture(&[f], "se", &[[x2 + 40.0, y2 + 30.0]], NONE);
    }
    if let Some(sh) = shapes.iter().rev().find(|id| Some(*id) != bound_shape.as_ref()) {
        let c = s.center(sh);
        s.rotate(&[sh], c, 15.0, false);
    }
    if let Some(a) = arrows.first() {
        s.prop(&[a], "changeStrokeStyle", json!("dashed"));
    }
    let mut entry = save(&s, dir);
    entry["openDiffs"] = json!(open_diffs);
    fs::write(
        dir.join(format!("{name}.report.json")),
        serde_json::to_string_pretty(&entry).unwrap(),
    )
    .unwrap();
    println!("{}", serde_json::to_string_pretty(&entry).unwrap());
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("corpus") => {
            let dir = Path::new(args.get(2).expect("out dir"));
            fs::create_dir_all(dir).unwrap();
            let sessions: Vec<fn() -> Session> = vec![
                all_types,
                labels,
                arrows,
                frames,
                groups_zorder,
                transforms,
                styles,
                text_edits,
                clipboard,
                reconcile_session,
                flowchart,
                unicode_text,
            ];
            let mut manifest = Vec::new();
            for make in sessions {
                let s = make();
                eprintln!("{}: {} API problems", s.name, s.log.len());
                manifest.push(save(&s, dir));
            }
            if let Some(s) = obsidian_roundtrip(dir) {
                let mut entry = save(&s, dir);
                // the edited file as to_obsidian_markdown(None) writes it
                let md = s.doc.to_obsidian_markdown(None);
                fs::write(dir.join("obsidian-roundtrip.excalidraw.md"), md).unwrap();
                entry["note"] = json!("the .excalidraw.md keeps the opened file's layout (to_obsidian_markdown(None))");
                manifest.push(entry);
            }
            fs::write(
                dir.join("manifest.json"),
                serde_json::to_string_pretty(&manifest).unwrap(),
            )
            .unwrap();
        }
        Some("app-edit") => {
            let input = Path::new(args.get(2).expect("input file"));
            let dir = Path::new(args.get(3).expect("out dir"));
            let name = args.get(4).expect("name");
            fs::create_dir_all(dir).unwrap();
            app_edit(input, dir, name);
        }
        Some("measure") => {
            // line widths with the bundled fonts, to compare with a browser's
            // canvas measureText: measure <css font> <text>...
            use excalidraw_crossbuild_core::text::measurements::TextMeasurer as _;
            let m = excalidraw_crossbuild_fonts::FontMeasurer::new();
            let font = args.get(2).expect("font");
            for text in &args[3..] {
                println!("{}", json!({"font": font, "text": text, "width": m.line_width(text, font)}));
            }
        }
        _ => {
            eprintln!("usage: acceptance-corpus-gen corpus <out-dir> | app-edit <file> <out-dir> <name>");
            std::process::exit(2);
        }
    }
}
