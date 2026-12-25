//! `.excalidraw.md` drawings of the Obsidian Excalidraw plugin.
//!
//! Samples live in `tests/data/obsidian/` (see `SOURCES.md` there). Set
//! `OBSIDIAN_SAMPLES_DIR` to also round-trip every `.md` file of a directory.

use std::path::{Path, PathBuf};

use excalidraw_crossbuild_core::embed::{
    detect_and_extract, detect_format, EmbedError, SourceFormat,
};
use excalidraw_crossbuild_core::model::ElementData;
use excalidraw_crossbuild_core::mutate::mutate_element;
use excalidraw_crossbuild_core::obsidian::{
    compress_drawing, parse_excalidraw_md, scene_to_json_string, DrawingEncoding,
    EmbeddedFileSource, ObsidianDocument, ObsidianError,
};
use excalidraw_crossbuild_core::restore::{load_scene, restore, LoadError, RestoreOptions};
use excalidraw_crossbuild_core::text::TestMeasurer;
use excalidraw_crossbuild_core::{DeterministicEnv, Element, RawScene, Scene};
use serde_json::Value;

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/obsidian")
}

fn read(name: &str) -> String {
    std::fs::read_to_string(data_dir().join(name)).unwrap()
}

/// Files that hold a readable drawing.
fn samples() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = std::fs::read_dir(data_dir())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".md") && n != "SOURCES.md")
        .filter(|n| !n.starts_with("Truncated") && !n.starts_with("Corrupt"))
        .map(|n| {
            let text = read(&n);
            (n, text)
        })
        .collect();
    out.sort();
    assert!(out.len() >= 10);
    out
}

/// Elements decoded without restoring them.
fn scene_of(doc: &ObsidianDocument) -> Scene {
    let raw = doc.raw_scene().unwrap();
    Scene {
        elements: raw
            .elements
            .into_iter()
            .map(|e| Element::from_json(e).unwrap())
            .collect(),
        app_state: raw.app_state,
        files: raw.files,
        source: raw.source,
    }
}

fn restored(doc: &ObsidianDocument, env: &mut DeterministicEnv) -> Scene {
    restore(
        doc.raw_scene().unwrap(),
        None,
        RestoreOptions::default(),
        &TestMeasurer::new(),
        env,
    )
}

fn round_trip(name: &str, text: &str) {
    let doc = parse_excalidraw_md(text).unwrap_or_else(|e| panic!("{name}: {e}"));
    let out = doc.to_markdown_json(doc.scene_value(), doc.is_compressed());
    assert!(out == text, "{name}: JSON round trip differs");
    let out = doc.to_markdown(&scene_of(&doc), doc.is_compressed());
    assert!(out == text, "{name}: scene round trip differs");
}

#[test]
fn every_sample_round_trips_byte_for_byte() {
    for (name, text) in samples() {
        round_trip(&name, &text);
    }
}

/// Edit the first text element of a restored scene: only its entry and its
/// drawing element change.
fn check_edit(name: &str, text: &str) {
    let doc = parse_excalidraw_md(text).unwrap();
    let mut env = DeterministicEnv::new(1);
    let mut scene = restored(&doc, &mut env);
    let Some(id) = scene
        .elements
        .iter()
        .find(|e| !e.is_deleted && matches!(e.data, ElementData::Text(_)))
        .map(|e| e.id.clone())
    else {
        return;
    };
    let unedited = parse_excalidraw_md(&doc.to_markdown(&scene, doc.is_compressed())).unwrap();
    let before: Vec<(String, String)> = unedited
        .text_elements()
        .iter()
        .map(|t| (t.id.clone(), t.raw.clone()))
        .collect();
    set_text(&mut scene, &id, "Edited [[Link]] text", &mut env);
    let out = doc.to_markdown(&scene, doc.is_compressed());
    assert!(out.starts_with(doc.header()), "{name}");
    let re = parse_excalidraw_md(&out).unwrap_or_else(|e| panic!("{name}: {e}"));
    let after: Vec<(String, String)> = re
        .text_elements()
        .iter()
        .map(|t| (t.id.clone(), t.raw.clone()))
        .collect();
    assert_eq!(after.len(), before.len(), "{name}");
    for ((aid, araw), (bid, braw)) in after.iter().zip(&before) {
        assert_eq!(aid, bid, "{name}");
        if *aid == id {
            assert_eq!(araw, "Edited [[Link]] text", "{name}");
        } else {
            assert_eq!(araw, braw, "{name}");
        }
    }
    assert_eq!(
        element(&re, &id)["rawText"],
        "Edited [[Link]] text",
        "{name}"
    );
    assert_eq!(
        element(&re, &id)["originalText"],
        "Edited [[Link]] text",
        "{name}"
    );
    assert_eq!(re.embedded_files(), doc.embedded_files(), "{name}");
}

#[test]
fn editing_text_in_every_sample() {
    for (name, text) in samples() {
        check_edit(&name, &text);
    }
}

/// Round-trips the `.md` files of `$OBSIDIAN_SAMPLES_DIR` (real vaults that
/// cannot be committed).
#[test]
fn external_samples_round_trip() {
    let Ok(dir) = std::env::var("OBSIDIAN_SAMPLES_DIR") else {
        return;
    };
    let mut n = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().map_or(true, |e| e != "md") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        if !excalidraw_crossbuild_core::obsidian::is_excalidraw_markdown(&text) {
            continue;
        }
        let name = path.display().to_string();
        let doc = match parse_excalidraw_md(&text) {
            Ok(doc) => doc,
            Err(e) => {
                eprintln!("skipping {name}: {e}");
                continue;
            }
        };
        round_trip(&name, &text);
        check_edit(&name, &text);
        // The plugin's compression and JSON layout are reproduced exactly.
        let content = block(&text);
        if doc.is_compressed() && content.lines().next().is_some_and(|l| l.len() == 256) {
            assert_eq!(compress_drawing(doc.scene_json()), content, "{name}");
        }
        n += 1;
    }
    eprintln!("round-tripped {n} external samples");
}

/// The content of the drawing's code block.
fn block(text: &str) -> &str {
    let start = text
        .find("```compressed-json\n")
        .map(|i| i + "```compressed-json\n".len())
        .or_else(|| text.find("```json\n").map(|i| i + "```json\n".len()))
        .unwrap();
    let end = start + text[start..].find("```").unwrap();
    text[start..end].trim_end()
}

#[test]
fn compression_and_json_layout_match_the_plugin() {
    // Drawings the plugin wrote: recompressing the decompressed JSON gives
    // the same block, and the JSON is `JSON.stringify(scene, null, "\t")`.
    for name in [
        "learningos-pipe-fds.md",
        "anasberka-mainmap.md",
        "saberzero1-drawing.excalidraw.md",
        "synthetic-commented-out.excalidraw.md",
    ] {
        let text = read(name);
        let doc = parse_excalidraw_md(&text).unwrap();
        assert_eq!(doc.encoding(), DrawingEncoding::CompressedJson);
        assert_eq!(compress_drawing(doc.scene_json()), block(&text), "{name}");
        assert_eq!(
            scene_to_json_string(doc.scene_value()),
            doc.scene_json(),
            "{name}"
        );
    }
    // Older files wrapped the base64 at 64 chars; the content is the same.
    let text = read("aircjm-drawing.md");
    let doc = parse_excalidraw_md(&text).unwrap();
    let joined: String = block(&text).split_whitespace().collect();
    let ours: String = compress_drawing(doc.scene_json())
        .split_whitespace()
        .collect();
    assert_eq!(ours, joined);
    // Uncompressed drawings.
    let text = read("learningos-troodon.md");
    let doc = parse_excalidraw_md(&text).unwrap();
    assert_eq!(doc.encoding(), DrawingEncoding::Json);
    assert_eq!(
        scene_to_json_string(doc.scene_value()),
        doc.scene_json().trim_end()
    );
}

#[test]
fn sections_are_parsed() {
    let doc = parse_excalidraw_md(&read("synthetic-commented-out.excalidraw.md")).unwrap();
    assert_eq!(doc.plugin_mode(), Some("parsed"));
    assert!(doc
        .frontmatter()
        .unwrap()
        .contains("custom-key: \"keep: me\"\n"));
    assert!(doc.header().ends_with("#\n"));
    let texts: Vec<(&str, &str)> = doc
        .text_elements()
        .iter()
        .map(|t| (t.id.as_str(), t.raw.as_str()))
        .collect();
    assert_eq!(
        texts,
        vec![
            ("txtAAAA1", "Hello [[World|Earth]]"),
            ("txtAAAA2", "Two\nlines")
        ]
    );
    let links: Vec<(&str, &str)> = doc
        .element_links()
        .iter()
        .map(|l| (l.id.as_str(), l.link.as_str()))
        .collect();
    assert_eq!(
        links,
        vec![
            ("rectBBB1", "https://example.com"),
            ("txtAAAA1", "[[World]]")
        ]
    );
    let files: Vec<&EmbeddedFileSource> = doc.embedded_files().iter().map(|f| &f.source).collect();
    assert_eq!(
        files,
        vec![
            &EmbeddedFileSource::Vault {
                link: "images/pic.png".into(),
                color_map: None
            },
            &EmbeddedFileSource::Vault {
                link: "docs/file.pdf#page=3".into(),
                color_map: Some("{\"#000000\":\"#ffffff\"}".into())
            },
            &EmbeddedFileSource::Url("https://example.com/logo.svg".into()),
            &EmbeddedFileSource::Latex("e^{i\\pi} + 1 = 0".into()),
        ]
    );
    assert_eq!(
        doc.raw_text("txtAAAA1").as_deref(),
        Some("Hello [[World|Earth]]")
    );

    // Legacy layout: a non-text element's link under Text Elements and the
    // old text element-link prefix.
    let doc = parse_excalidraw_md(&read("synthetic-legacy-links.excalidraw.md")).unwrap();
    assert_eq!(doc.plugin_mode(), Some("raw"));
    let texts: Vec<(&str, &str)> = doc
        .text_elements()
        .iter()
        .map(|t| (t.id.as_str(), t.raw.as_str()))
        .collect();
    assert_eq!(texts, vec![("legacy01", "Legacy text")]);
    let mut links: Vec<(&str, &str)> = doc
        .element_links()
        .iter()
        .map(|l| (l.id.as_str(), l.link.as_str()))
        .collect();
    links.sort();
    assert_eq!(
        links,
        vec![
            ("legacy01", "[[Old Note]]"),
            ("rect0001", "[[Linked Note]]")
        ]
    );

    // Old headings, 64-char lines, embedded markdown files.
    let doc = parse_excalidraw_md(&read("aircjm-drawing.md")).unwrap();
    assert_eq!(doc.embedded_files().len(), 2);
    assert!(matches!(
        &doc.embedded_files()[0].source,
        EmbeddedFileSource::Vault { link, .. } if link.ends_with(".md")
    ));

    // The single-line drawing of very old files.
    let doc = parse_excalidraw_md(&read("synthetic-single-line.excalidraw.md")).unwrap();
    assert_eq!(doc.scene_value()["elements"][0]["id"], "single01");
}

#[test]
fn load_scene_accepts_excalidraw_md() {
    for (name, text) in samples() {
        assert_eq!(
            detect_format(text.as_bytes()),
            Some(SourceFormat::ObsidianMarkdown),
            "{name}"
        );
        let doc = parse_excalidraw_md(&text).unwrap();
        assert_eq!(
            detect_and_extract(text.as_bytes()).unwrap(),
            doc.scene_json()
        );
        let mut env = DeterministicEnv::new(1);
        let scene = load_scene(
            text.as_bytes(),
            None,
            RestoreOptions::default(),
            &TestMeasurer::new(),
            &mut env,
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        let raw = doc.raw_scene().unwrap();
        assert!(scene.elements.len() <= raw.elements.len(), "{name}");
    }
    // The plugin's legacy `.excalidraw` files are scene JSON.
    let legacy = read("Legacy.excalidraw");
    let mut env = DeterministicEnv::new(1);
    let scene = load_scene(
        legacy.as_bytes(),
        None,
        RestoreOptions::default(),
        &TestMeasurer::new(),
        &mut env,
    )
    .unwrap();
    assert_eq!(scene.elements.len(), 2);
    assert_eq!(
        scene.elements[1].link.as_deref(),
        Some("[[Links/Árvíztűrő 测试|Alias]]")
    );
}

#[test]
fn broken_files_are_errors() {
    let truncated = read("Truncated.excalidraw.md");
    assert!(matches!(
        parse_excalidraw_md(&truncated),
        Err(ObsidianError::Json(_))
    ));
    let corrupt = read("Corrupt.excalidraw.md");
    assert!(matches!(
        parse_excalidraw_md(&corrupt),
        Err(ObsidianError::Decompress)
    ));
    let mut env = DeterministicEnv::new(1);
    assert!(matches!(
        load_scene(
            corrupt.as_bytes(),
            None,
            RestoreOptions::default(),
            &TestMeasurer::new(),
            &mut env
        ),
        Err(LoadError::Embed(EmbedError::Obsidian(
            ObsidianError::Decompress
        )))
    ));
    assert!(matches!(
        parse_excalidraw_md("# Just a note\n\n## Drawing\nnothing here\n"),
        Err(ObsidianError::NoDrawing)
    ));
    assert_eq!(detect_format(b"# Just a note\n"), None);
}

fn set_text(scene: &mut Scene, id: &str, text: &str, env: &mut DeterministicEnv) {
    let el = scene.get_mut(id).unwrap();
    mutate_element(el, env, |e| {
        if let ElementData::Text(t) = &mut e.data {
            t.text = text.to_owned();
            t.original_text = text.to_owned();
        }
    });
}

fn element<'a>(doc: &'a ObsidianDocument, id: &str) -> &'a Value {
    doc.scene_value()["elements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
        .unwrap()
}

#[test]
fn editing_text_updates_drawing_and_text_elements() {
    let text = read("learningos-pipe-fds.md");
    let doc = parse_excalidraw_md(&text).unwrap();
    let mut env = DeterministicEnv::new(1);
    let mut scene = restored(&doc, &mut env);
    set_text(&mut scene, "kFqNyeNG", "管道 Pipe!", &mut env);

    let out = doc.to_markdown(&scene, true);
    // Everything before the data section is unchanged.
    assert!(out.starts_with(doc.header()));
    let re = parse_excalidraw_md(&out).unwrap();
    assert!(re.is_compressed());
    let texts: Vec<(String, String)> = re
        .text_elements()
        .iter()
        .map(|t| (t.id.clone(), t.raw.clone()))
        .collect();
    let before: Vec<(String, String)> = doc
        .text_elements()
        .iter()
        .map(|t| (t.id.clone(), t.raw.clone()))
        .collect();
    assert_eq!(texts.len(), before.len());
    for ((id, raw), (bid, braw)) in texts.iter().zip(&before) {
        assert_eq!(id, bid);
        if id == "kFqNyeNG" {
            assert_eq!(raw, "管道 Pipe!");
        } else {
            assert_eq!(raw, braw);
        }
    }
    assert!(out.contains("\n管道 Pipe! ^kFqNyeNG\n\n"));
    let el = element(&re, "kFqNyeNG");
    assert_eq!(el["text"], "管道 Pipe!");
    assert_eq!(el["originalText"], "管道 Pipe!");
    assert_eq!(el["rawText"], "管道 Pipe!");
    // Written in the plugin's current layout.
    assert!(out.contains("# Excalidraw Data\n\n## Text Elements\n"));
    assert!(out.contains("%%\n## Drawing\n```compressed-json\n"));
    assert!(out.ends_with("```\n%%"));
    let block_text = block(&out);
    assert!(block_text
        .split("\n\n")
        .all(|l| l.len() <= 256 && !l.contains('\n')));

    // Saving again without changes reproduces the new file.
    assert_eq!(re.to_markdown(&scene_of(&re), true), out);
}

#[test]
fn editing_keeps_notes_links_and_embedded_files() {
    let text = read("synthetic-commented-out.excalidraw.md");
    let doc = parse_excalidraw_md(&text).unwrap();
    let mut env = DeterministicEnv::new(1);
    let mut scene = scene_of(&doc);
    set_text(&mut scene, "txtAAAA2", "Three\nlines\nnow", &mut env);
    let out = doc.to_markdown(&scene, false);

    let header_end = text.find("%%\n# Excalidraw Data").unwrap();
    assert_eq!(&out[..header_end], &text[..header_end]);
    let expected_data = "%%\n# Excalidraw Data\n\n## Text Elements\n\n^_dummy!_\n\n\
Hello [[World|Earth]] ^txtAAAA1\n\nThree\nlines\nnow ^txtAAAA2\n\n\
## Element Links\nrectBBB1: https://example.com\n\ntxtAAAA1: [[World]]\n\n\
## Embedded Files\n";
    assert!(
        out[header_end..].starts_with(expected_data),
        "{}",
        &out[header_end..]
    );
    let files_start = text.find("## Embedded Files\n").unwrap();
    let files_end = text.find("## Drawing").unwrap();
    assert!(out.contains(&text[files_start..files_end]));
    // The data section is a comment as a whole: no `%%` before the drawing.
    assert!(out.contains("$$\n\n## Drawing\n```json\n{\n\t\"type\": \"excalidraw\""));
    assert!(out.ends_with("}\n```\n%%"));

    let re = parse_excalidraw_md(&out).unwrap();
    assert_eq!(re.encoding(), DrawingEncoding::Json);
    // The parsed-mode text of the linked element was not edited, so it keeps
    // its raw text; the edited one gets its new text as raw text.
    assert_eq!(element(&re, "txtAAAA1")["rawText"], "Hello [[World|Earth]]");
    assert_eq!(element(&re, "txtAAAA2")["rawText"], "Three\nlines\nnow");
    // The deleted text element stays in the drawing but not in the markdown.
    assert_eq!(element(&re, "deleted1")["isDeleted"], true);
    assert!(re.text_elements().iter().all(|t| t.id != "deleted1"));
}

#[test]
fn new_elements_and_links_are_listed() {
    let text = read("Compressed.excalidraw.md");
    let doc = parse_excalidraw_md(&text).unwrap();
    let mut env = DeterministicEnv::new(1);
    let mut scene = scene_of(&doc);
    let mut t: Value = element(
        &parse_excalidraw_md(&read("synthetic-single-line.excalidraw.md")).unwrap(),
        "single01",
    )
    .clone();
    t["id"] = "newText1".into();
    t["text"] = "New [[Note]]".into();
    t["originalText"] = "New [[Note]]".into();
    t.as_object_mut().unwrap().remove("rawText");
    scene.elements.push(Element::from_json(t).unwrap());
    let rect = scene.get_mut("fixture-0").unwrap();
    mutate_element(rect, &mut env, |e| e.link = Some("[[Target]]".into()));

    let out = doc.to_markdown(&scene, true);
    assert!(out.starts_with("---\nexcalidraw-plugin: parsed\ntags: [automation-fixture]\n---\n\nUser Markdown retained.\n\n"));
    assert!(out.contains(
        "# Excalidraw Data\n\n## Text Elements\nNew [[Note]] ^newText1\n\n\
## Element Links\nfixture-0: [[Target]]\n\n%%\n## Drawing\n```compressed-json\n"
    ));
    let re = parse_excalidraw_md(&out).unwrap();
    assert_eq!(element(&re, "newText1")["rawText"], "New [[Note]]");
    assert_eq!(element(&re, "fixture-0")["link"], "[[Target]]");
    // appState and unknown properties survive.
    assert_eq!(re.scene_value()["appState"], doc.scene_value()["appState"]);
    assert_eq!(
        element(&re, "fixture-1")["customData"],
        element(&doc, "fixture-1")["customData"]
    );
}

#[test]
fn restored_scene_writes_back_plugin_properties() {
    // Restoring normalizes elements (and may bump versions); what restore did
    // not touch is written as the file had it.
    for (name, text) in samples() {
        let doc = parse_excalidraw_md(&text).unwrap();
        let mut env = DeterministicEnv::new(1);
        let scene = restored(&doc, &mut env);
        let out = doc.to_markdown(&scene, doc.is_compressed());
        let re = parse_excalidraw_md(&out).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(out.starts_with(doc.header()), "{name}");
        // The plugin's appState keys stay.
        let (a, b) = (
            &doc.scene_value()["appState"],
            &re.scene_value()["appState"],
        );
        for k in a
            .as_object()
            .map(|m| m.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default()
        {
            assert!(b.get(&k).is_some(), "{name}: appState.{k}");
        }
        // Text entries keep their raw text.
        let ids: Vec<(String, String)> = doc
            .text_elements()
            .iter()
            .filter(|t| scene.get(&t.id).is_some_and(|e| !e.is_deleted))
            .map(|t| (t.id.clone(), t.raw.clone()))
            .collect();
        let re_ids: Vec<(String, String)> = re
            .text_elements()
            .iter()
            .map(|t| (t.id.clone(), t.raw.clone()))
            .collect();
        assert_eq!(re_ids, ids, "{name}");
    }
}

#[test]
fn new_document_from_scene() {
    let src = parse_excalidraw_md(&read("synthetic-commented-out.excalidraw.md")).unwrap();
    let scene = scene_of(&src);
    let doc = ObsidianDocument::new();
    let out = doc.to_markdown(&scene, true);
    assert!(out.starts_with("---\n\nexcalidraw-plugin: parsed\ntags: [excalidraw]\n\n---\n\n# Excalidraw Data\n\n## Text Elements\nHello Earth ^txtAAAA1\n\nTwo\nlines ^txtAAAA2\n\n## Element Links\nrectBBB1: https://example.com\n\ntxtAAAA1: [[World]]\n\n%%\n## Drawing\n```compressed-json\n"), "{out}");
    let re = parse_excalidraw_md(&out).unwrap();
    let back = RawScene::from_value(re.scene_value().clone()).unwrap();
    assert_eq!(back.elements.len(), scene.elements.len());
    assert_eq!(re.to_markdown(&scene_of(&re), true), out);
}

// -----------------------------------------------------------------------------
// CRLF line endings. `crlf-*` are LF samples with each LF turned into CRLF
// (see SOURCES.md); they are also in `samples()`, so the round-trip and edit
// tests above run on them too.

const CRLF_PAIRS: [(&str, &str); 3] = [
    (
        "crlf-synthetic-commented-out.excalidraw.md",
        "synthetic-commented-out.excalidraw.md",
    ),
    (
        "crlf-Uncompressed.excalidraw.md",
        "Uncompressed.excalidraw.md",
    ),
    ("crlf-learningos-pipe-fds.md", "learningos-pipe-fds.md"),
];

fn to_crlf(s: &str) -> String {
    s.replace('\n', "\r\n")
}

/// Every LF of `s` is part of a CRLF.
fn all_crlf(s: &str) -> bool {
    s.match_indices('\n')
        .all(|(i, _)| i > 0 && s.as_bytes()[i - 1] == b'\r')
}

fn texts_of(doc: &ObsidianDocument) -> Vec<(String, String)> {
    doc.text_elements()
        .iter()
        .map(|t| (t.id.clone(), t.raw.clone()))
        .collect()
}

#[test]
fn crlf_files_read_like_lf_files() {
    for (crlf_name, lf_name) in CRLF_PAIRS {
        let crlf_text = read(crlf_name);
        let lf_text = read(lf_name);
        assert!(
            crlf_text.contains("\r\n") && all_crlf(&crlf_text),
            "{crlf_name}"
        );
        let crlf = parse_excalidraw_md(&crlf_text).unwrap_or_else(|e| panic!("{crlf_name}: {e}"));
        let lf = parse_excalidraw_md(&lf_text).unwrap();
        assert!(crlf.uses_crlf(), "{crlf_name}");
        assert!(!lf.uses_crlf(), "{lf_name}");
        assert_eq!(crlf.encoding(), lf.encoding(), "{crlf_name}");
        assert_eq!(crlf.scene_json(), lf.scene_json(), "{crlf_name}");
        assert_eq!(crlf.scene_value(), lf.scene_value(), "{crlf_name}");
        assert_eq!(texts_of(&crlf), texts_of(&lf), "{crlf_name}");
        assert_eq!(crlf.element_links(), lf.element_links(), "{crlf_name}");
        assert_eq!(crlf.embedded_files(), lf.embedded_files(), "{crlf_name}");
        assert_eq!(crlf.plugin_mode(), lf.plugin_mode(), "{crlf_name}");
        assert!(crlf.plugin_mode().is_some(), "{crlf_name}");
        // The header and frontmatter are the file's bytes.
        assert_eq!(crlf.header(), to_crlf(lf.header()), "{crlf_name}");
        assert_eq!(
            crlf.frontmatter().map(str::to_owned),
            lf.frontmatter().map(to_crlf),
            "{crlf_name}"
        );
        assert_eq!(crlf.source(), crlf_text);
        // Detection and loading.
        assert_eq!(
            detect_format(crlf_text.as_bytes()),
            Some(SourceFormat::ObsidianMarkdown)
        );
        assert_eq!(
            detect_and_extract(crlf_text.as_bytes()).unwrap(),
            lf.scene_json()
        );
        let mut env = DeterministicEnv::new(1);
        let a = restored(&crlf, &mut env);
        let mut env = DeterministicEnv::new(1);
        let b = restored(&lf, &mut env);
        assert_eq!(a.elements, b.elements, "{crlf_name}");
    }
}

#[test]
fn crlf_files_round_trip_byte_for_byte() {
    for (name, _) in CRLF_PAIRS {
        let text = read(name);
        round_trip(name, &text);
        let doc = parse_excalidraw_md(&text).unwrap();
        let mut env = DeterministicEnv::new(1);
        let out = doc.to_markdown(&restored(&doc, &mut env), doc.is_compressed());
        assert!(all_crlf(&out), "{name}");
    }
}

#[test]
fn editing_a_crlf_file_keeps_crlf() {
    for (crlf_name, lf_name) in CRLF_PAIRS {
        let crlf_text = read(crlf_name);
        let crlf = parse_excalidraw_md(&crlf_text).unwrap();
        let lf = parse_excalidraw_md(&read(lf_name)).unwrap();
        let edit = |doc: &ObsidianDocument, compress: bool| {
            let mut env = DeterministicEnv::new(1);
            let mut scene = scene_of(doc);
            let id = scene
                .elements
                .iter()
                .find(|e| !e.is_deleted && matches!(e.data, ElementData::Text(_)))
                .map(|e| e.id.clone());
            match id {
                Some(id) => set_text(&mut scene, &id, "Edited\n[[Link]]", &mut env),
                None => {
                    let id = scene.elements[0].id.clone();
                    let el = scene.get_mut(&id).unwrap();
                    mutate_element(el, &mut env, |e| e.link = Some("[[Target]]".into()));
                }
            }
            doc.to_markdown(&scene, compress)
        };
        for compress in [true, false] {
            let out = edit(&crlf, compress);
            let lf_out = edit(&lf, compress);
            assert_ne!(out, crlf_text, "{crlf_name}");
            assert!(all_crlf(&out), "{crlf_name}");
            // The same file as the LF one, with CRLF (and the lone CR that
            // ends `crlf-learningos-pipe-fds.md` kept).
            let mut expected = to_crlf(&lf_out);
            if crlf_text.ends_with('\r') {
                expected.push('\r');
            }
            assert!(out == expected, "{crlf_name} compress={compress}");
            let re = parse_excalidraw_md(&out).unwrap();
            assert!(re.uses_crlf());
            assert_eq!(re.is_compressed(), compress);
            let re_lf = parse_excalidraw_md(&lf_out).unwrap();
            assert_eq!(re.scene_value(), re_lf.scene_value(), "{crlf_name}");
            assert_eq!(texts_of(&re), texts_of(&re_lf), "{crlf_name}");
            // Saving again without changes reproduces it.
            assert!(
                re.to_markdown(&scene_of(&re), compress) == out,
                "{crlf_name}"
            );
        }
    }
}

#[test]
fn crlf_unchanged_sections_keep_their_bytes() {
    // Moving a shape changes only the drawing block.
    let text = read("crlf-synthetic-commented-out.excalidraw.md");
    let doc = parse_excalidraw_md(&text).unwrap();
    let mut env = DeterministicEnv::new(1);
    let mut scene = scene_of(&doc);
    let el = scene.get_mut("rectBBB1").unwrap();
    mutate_element(el, &mut env, |e| e.x += 10.0);
    let out = doc.to_markdown(&scene, true);
    let drawing = text.find("## Drawing\r\n").unwrap();
    assert_eq!(&out[..drawing], &text[..drawing]);
    assert!(out[drawing..].starts_with("## Drawing\r\n```compressed-json\r\n"));
    assert!(out.ends_with("\r\n```\r\n%%"));
    assert!(all_crlf(&out));
    // The compressed block is in lines separated by blank CRLF lines.
    let block_text = block_crlf(&out);
    assert!(block_text
        .split("\r\n\r\n")
        .all(|l| l.len() <= 256 && !l.contains(['\r', '\n'])));
    let re = parse_excalidraw_md(&out).unwrap();
    assert_eq!(
        element(&re, "rectBBB1")["x"],
        element(&doc, "rectBBB1")["x"].as_f64().unwrap() + 10.0
    );
}

/// The content of the compressed drawing block of a CRLF file.
fn block_crlf(text: &str) -> &str {
    let fence = "```compressed-json\r\n";
    let start = text.find(fence).unwrap() + fence.len();
    let end = start + text[start..].find("```").unwrap();
    text[start..end].trim_end()
}

#[test]
fn compressed_block_ignores_carriage_returns() {
    // CRs anywhere in the base64, as well as CRLF line ends.
    let lf = read("learningos-pipe-fds.md");
    let doc = parse_excalidraw_md(&lf).unwrap();
    let start = lf.find("```compressed-json\n").unwrap() + "```compressed-json\n".len();
    let mut text = lf.clone();
    text.insert(start + 10, '\r');
    text.insert(start + 3, '\r');
    let re = parse_excalidraw_md(&text).unwrap();
    assert_eq!(re.scene_json(), doc.scene_json());
    assert!(!re.uses_crlf());
    round_trip("stray CRs", &text);
}

#[test]
fn mixed_line_endings() {
    let lf = read("synthetic-commented-out.excalidraw.md");
    let frontmatter_end = lf.find("---\n#").unwrap() + 4;
    let edit = |doc: &ObsidianDocument| {
        let mut env = DeterministicEnv::new(1);
        let mut scene = scene_of(doc);
        set_text(&mut scene, "txtAAAA2", "Three\nlines", &mut env);
        doc.to_markdown(&scene, false)
    };

    // A few CRLF lines (the frontmatter) in an LF file: written with LF, the
    // frontmatter keeps its CRLFs.
    let mixed = format!(
        "{}{}",
        to_crlf(&lf[..frontmatter_end]),
        &lf[frontmatter_end..]
    );
    let doc = parse_excalidraw_md(&mixed).unwrap();
    assert!(!doc.uses_crlf());
    assert_eq!(doc.plugin_mode(), Some("parsed"));
    round_trip("mixed, mostly LF", &mixed);
    let out = edit(&doc);
    let head = to_crlf(&lf[..frontmatter_end]);
    assert!(out.starts_with(&head));
    assert!(!out[head.len()..].contains('\r'));
    assert!(out.contains("Three\nlines ^txtAAAA2\n\n"));

    // A few LF lines (the frontmatter) in a CRLF file: written with CRLF.
    let mixed = format!(
        "{}{}",
        &lf[..frontmatter_end],
        to_crlf(&lf[frontmatter_end..])
    );
    let doc = parse_excalidraw_md(&mixed).unwrap();
    assert!(doc.uses_crlf());
    round_trip("mixed, mostly CRLF", &mixed);
    let out = edit(&doc);
    assert!(out.starts_with(&lf[..frontmatter_end]));
    assert!(all_crlf(&out[frontmatter_end..]));
    assert!(out.contains("Three\r\nlines ^txtAAAA2\r\n\r\n"));

    // As many of each: the first line decides.
    let tie = "---\r\nexcalidraw-plugin: raw\n---\r\n\n## Drawing\r\n```json\n\
        {\"type\":\"excalidraw\",\"elements\":[],\"appState\":{},\"files\":{}}\r\n```\n";
    let doc = parse_excalidraw_md(tie).unwrap();
    assert!(doc.uses_crlf());
    assert_eq!(doc.plugin_mode(), Some("raw"));
    round_trip("tie", tie);
    let tie = tie
        .replacen("---\r\n", "---\n", 1)
        .replacen("raw\n", "raw\r\n", 1);
    let doc = parse_excalidraw_md(&tie).unwrap();
    assert!(!doc.uses_crlf());
    round_trip("tie, LF first", &tie);

    // A new document is LF.
    assert!(!ObsidianDocument::new().uses_crlf());
}

#[test]
fn lone_carriage_returns_are_content() {
    // A CR not followed by LF is kept in text entries; a CR ending the file
    // ends the last line.
    let lf = read("synthetic-commented-out.excalidraw.md");
    let text = lf.replacen("Hello [[World", "Hel\rlo [[World", 1) + "\r";
    let doc = parse_excalidraw_md(&text).unwrap();
    assert!(!doc.uses_crlf());
    assert_eq!(texts_of(&doc)[0].1, "Hel\rlo [[World|Earth]]");
    round_trip("lone CR", &text);

    // The closing fence may end the file with a CR.
    let crlf = read("crlf-Uncompressed.excalidraw.md");
    let text = crlf.strip_suffix("\n%%\r\n").unwrap();
    assert!(text.ends_with("```\r"));
    let doc = parse_excalidraw_md(text).unwrap();
    assert!(doc.uses_crlf());
    let lf = parse_excalidraw_md(&read("Uncompressed.excalidraw.md")).unwrap();
    assert_eq!(doc.scene_json(), lf.scene_json());
    round_trip("fence then CR", text);
}
