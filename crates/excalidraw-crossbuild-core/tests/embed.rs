//! Scenes embedded in PNG and SVG, checked against upstream's fixtures
//! (`packages/excalidraw/tests/fixtures/`) and the expectations of
//! `packages/excalidraw/tests/export.test.tsx`.

use std::path::PathBuf;
use std::time::Instant;

use excalidraw_crossbuild_core::embed::*;
use excalidraw_crossbuild_core::scene::RawScene;
use serde_json::Value;

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/embed")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn fixture_str(name: &str) -> String {
    String::from_utf8(fixture(name)).unwrap()
}

/// The scene's elements as `(type, text)` pairs.
fn texts(json: &str) -> Vec<(String, String)> {
    let scene = RawScene::parse(json).expect("extracted JSON is a scene");
    scene
        .elements
        .iter()
        .map(|e| {
            (
                e["type"].as_str().unwrap().to_owned(),
                e["text"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

fn text_el(text: &str) -> Vec<(String, String)> {
    vec![("text".to_owned(), text.to_owned())]
}

/// A small scene with non-ASCII text, as `serializeAsJSON` would write it.
const SCENE: &str = r##"{
  "type": "excalidraw",
  "version": 2,
  "source": "https://excalidraw.com",
  "elements": [
    {
      "id": "A",
      "type": "text",
      "text": "😀 é ñ \u0000 \"quoted\"",
      "index": "a0"
    }
  ],
  "appState": {
    "viewBackgroundColor": "#ffffff"
  },
  "files": {}
}"##;

// --- upstream fixtures (export.test.tsx "import embedded …") ----------------

#[test]
fn png_v2_fixture() {
    let json = extract_scene_from_png(&fixture("smiley_embedded_v2.png")).unwrap();
    assert_eq!(texts(&json), text_el("😀"));
    let scene = RawScene::parse(&json).unwrap();
    assert_eq!(scene.kind.as_deref(), Some("excalidraw"));
    assert_eq!(scene.version, Some(2));
}

#[test]
fn png_v1_legacy_fixture() {
    // The tEXt chunk holds the scene JSON itself, returned verbatim.
    let png = fixture("test_embedded_v1.png");
    let json = extract_scene_from_png(&png).unwrap();
    assert_eq!(texts(&json), text_el("test"));
    let chunk = get_text_chunk(&png).unwrap().unwrap();
    assert_eq!(chunk.keyword, "application/vnd.excalidraw+json");
    assert_eq!(chunk.text, json);
}

#[test]
fn svg_v2_fixture() {
    let json = extract_scene_from_svg(&fixture_str("smiley_embedded_v2.svg")).unwrap();
    assert_eq!(texts(&json), text_el("😀"));
}

#[test]
fn svg_v1_legacy_fixture() {
    // No payload-version comment: base64 of UTF-8, holding the raw scene JSON.
    let json = extract_scene_from_svg(&fixture_str("test_embedded_v1.svg")).unwrap();
    assert_eq!(texts(&json), text_el("test"));
}

#[test]
fn svg_upstream_export_snapshot() {
    // `<metadata>` from the "export svg-embedded scene" snapshot: upstream's
    // own encoder output for its `testElements` (one text element "😀", id A).
    let json = extract_scene_from_svg(&fixture_str("export_snapshot_metadata.svg")).unwrap();
    let scene = RawScene::parse(&json).unwrap();
    assert_eq!(scene.elements.len(), 1);
    assert_eq!(scene.elements[0]["id"], "A");
    assert_eq!(scene.elements[0]["text"], "😀");
}

#[test]
fn png_and_svg_v2_fixtures_hold_the_same_scene() {
    let png = extract_scene_from_png(&fixture("smiley_embedded_v2.png")).unwrap();
    let svg = extract_scene_from_svg(&fixture_str("smiley_embedded_v2.svg")).unwrap();
    let png: Value = serde_json::from_str(&png).unwrap();
    let svg: Value = serde_json::from_str(&svg).unwrap();
    assert_eq!(png["elements"][0]["text"], svg["elements"][0]["text"]);
}

#[test]
fn plain_png_has_no_scene() {
    assert!(matches!(
        extract_scene_from_png(&fixture("smiley.png")),
        Err(EmbedError::NoScene)
    ));
}

// --- detect_and_extract -------------------------------------------------------

#[test]
fn detect_and_extract_all_formats() {
    for (name, format, text) in [
        ("smiley_embedded_v2.png", SourceFormat::Png, "😀"),
        ("test_embedded_v1.png", SourceFormat::Png, "test"),
        ("smiley_embedded_v2.svg", SourceFormat::Svg, "😀"),
        ("test_embedded_v1.svg", SourceFormat::Svg, "test"),
    ] {
        let bytes = fixture(name);
        assert_eq!(detect_format(&bytes), Some(format), "{name}");
        assert_eq!(
            texts(&detect_and_extract(&bytes).unwrap()),
            text_el(text),
            "{name}"
        );
    }

    let json = format!("\u{FEFF}\n{SCENE}");
    assert_eq!(detect_format(json.as_bytes()), Some(SourceFormat::Json));
    assert_eq!(
        detect_and_extract(json.as_bytes()).unwrap(),
        format!("\n{SCENE}")
    );

    assert_eq!(detect_format(b"GIF89a"), None);
    assert!(matches!(
        detect_and_extract(b"hello"),
        Err(EmbedError::UnknownFormat)
    ));
    assert!(matches!(
        detect_and_extract(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"),
        Err(EmbedError::NoScene)
    ));
}

// --- PNG round trips ----------------------------------------------------------

#[test]
fn png_round_trip() {
    let png = embed_scene_in_png(&fixture("smiley.png"), SCENE).unwrap();
    assert_eq!(extract_scene_from_png(&png).unwrap(), SCENE);
    // Chunk layout: inserted before IEND, image chunks untouched.
    let names: Vec<String> = extract_png_chunks(&png)
        .unwrap()
        .iter()
        .map(PngChunk::name_str)
        .collect();
    assert_eq!(names, ["IHDR", "PLTE", "IDAT", "tEXt", "IEND"]);
    let original = extract_png_chunks(&fixture("smiley.png")).unwrap();
    assert_eq!(extract_png_chunks(&png).unwrap()[..3], original[..3]);
    // The tEXt text is the compressed wrapper, as upstream writes it.
    let chunk = get_text_chunk(&png).unwrap().unwrap();
    assert!(chunk
        .text
        .starts_with(r#"{"version":"1","encoding":"bstring","compressed":true,"encoded":"x"#));
}

#[test]
fn png_reembed_replaces_scene() {
    let png = embed_scene_in_png(&fixture("smiley_embedded_v2.png"), SCENE).unwrap();
    assert_eq!(extract_scene_from_png(&png).unwrap(), SCENE);
    let chunks = extract_png_chunks(&png).unwrap();
    assert_eq!(chunks.iter().filter(|c| &c.name == b"tEXt").count(), 1);
}

#[test]
fn png_scene_chunk_goes_before_other_text_chunks() {
    let mut chunks = extract_png_chunks(&fixture("smiley.png")).unwrap();
    let iend = chunks.len() - 1;
    chunks.insert(iend, encode_text_chunk("Software", "something").unwrap());
    let png = embed_scene_in_png(&encode_png_chunks(&chunks), SCENE).unwrap();
    // Upstream's `getTEXtChunk` reads the first tEXt chunk only.
    let first = get_text_chunk(&png).unwrap().unwrap();
    assert_eq!(first.keyword, "application/vnd.excalidraw+json");
    assert_eq!(extract_scene_from_png(&png).unwrap(), SCENE);

    // Reading tolerates a foreign tEXt chunk in front of ours.
    let mut chunks = extract_png_chunks(&png).unwrap();
    let ours = chunks.iter().position(|c| &c.name == b"tEXt").unwrap();
    let theirs = chunks.remove(ours + 1);
    chunks.insert(ours, theirs);
    assert_eq!(
        extract_scene_from_png(&encode_png_chunks(&chunks)).unwrap(),
        SCENE
    );
}

#[test]
fn png_chunks_reencode_byte_identical() {
    for name in [
        "smiley.png",
        "smiley_embedded_v2.png",
        "test_embedded_v1.png",
    ] {
        let png = fixture(name);
        assert_eq!(
            encode_png_chunks(&extract_png_chunks(&png).unwrap()),
            png,
            "{name}"
        );
    }
}

#[test]
fn png_container_errors() {
    let png = fixture("smiley_embedded_v2.png");

    let mut bad_sig = png.clone();
    bad_sig[1] = b'X';
    assert!(matches!(
        extract_scene_from_png(&bad_sig),
        Err(EmbedError::InvalidPng(_))
    ));

    let mut bad_crc = png.clone();
    let n = bad_crc.len();
    bad_crc[n - 20] ^= 1; // inside the tEXt chunk
    let err = extract_scene_from_png(&bad_crc).unwrap_err();
    assert!(err.to_string().contains("CRC values for tEXt"), "{err}");

    let truncated = &png[..png.len() - 12]; // IEND removed
    let err = extract_scene_from_png(truncated).unwrap_err();
    assert!(err.to_string().contains("no IEND"), "{err}");

    assert!(matches!(
        extract_scene_from_png(&png[..png.len() - 40]),
        Err(EmbedError::InvalidPng(_))
    ));

    // IHDR must come first.
    let mut chunks = extract_png_chunks(&png).unwrap();
    chunks.swap(0, 1);
    assert!(matches!(
        extract_scene_from_png(&encode_png_chunks(&chunks)),
        Err(EmbedError::InvalidPng(_))
    ));
}

#[test]
fn png_payload_errors() {
    let with_text = |text: &str| {
        let mut chunks = extract_png_chunks(&fixture("smiley.png")).unwrap();
        let iend = chunks.len() - 1;
        chunks.insert(
            iend,
            encode_text_chunk("application/vnd.excalidraw+json", text).unwrap(),
        );
        encode_png_chunks(&chunks)
    };
    // Legacy JSON must be of type "excalidraw" (upstream "FAILED").
    assert!(matches!(
        extract_scene_from_png(&with_text(r#"{"type":"excalidrawlib"}"#)),
        Err(EmbedError::NotExcalidraw)
    ));
    assert!(matches!(
        extract_scene_from_png(&with_text("[]")),
        Err(EmbedError::NotExcalidraw)
    ));
    assert!(matches!(
        extract_scene_from_png(&with_text("not json")),
        Err(EmbedError::Json(_))
    ));
    assert!(matches!(
        extract_scene_from_png(&with_text(r#"{"encoding":"base64","encoded":""}"#)),
        Err(EmbedError::UnknownEncoding(e)) if e == "base64"
    ));
    assert!(matches!(
        extract_scene_from_png(&with_text(
            r#"{"encoding":"bstring","compressed":true,"encoded":"xyz"}"#
        )),
        Err(EmbedError::Inflate(_))
    ));
    // Uncompressed wrapper: `encoded` is the UTF-8 byte string.
    let wrapper = encode(SCENE, false);
    assert!(!wrapper.compressed);
    assert_eq!(
        extract_scene_from_png(&with_text(&wrapper.to_json_string())).unwrap(),
        SCENE
    );
}

#[test]
fn truncated_zlib_is_an_error() {
    let mut data = encode(SCENE, true);
    let n = data.encoded.chars().count();
    data.encoded = data.encoded.chars().take(n / 2).collect();
    assert!(decode(&data).is_err());
}

// --- text chunk ----------------------------------------------------------------

#[test]
fn text_chunk_codec() {
    let c = encode_text_chunk("k", "v\u{E9}").unwrap();
    assert_eq!(c.data, b"k\0v\xE9");
    assert_eq!(
        decode_text_chunk(&c.data).unwrap(),
        TextChunk {
            keyword: "k".into(),
            text: "v\u{E9}".into()
        }
    );
    assert!(encode_text_chunk("k", "😀").is_err());
    assert!(encode_text_chunk("k", "a\0b").is_err());
    assert!(encode_text_chunk("", "x").is_err());
    assert!(encode_text_chunk(&"k".repeat(80), "x").is_err());
    assert!(decode_text_chunk(b"k\0a\0b").is_err());
    assert_eq!(decode_text_chunk(b"k").unwrap().text, "");
}

// --- wrapper --------------------------------------------------------------------

#[test]
fn encode_decode_wrapper() {
    for compress in [true, false] {
        let data = encode(SCENE, compress);
        assert_eq!(data.compressed, compress);
        assert_eq!(data.version.as_deref(), Some("1"));
        assert_eq!(data.encoding, "bstring");
        assert!(data.encoded.chars().all(|c| (c as u32) < 256));
        assert_eq!(decode(&data).unwrap(), SCENE);
    }
    let unknown = EncodedData {
        encoding: "utf8".into(),
        ..encode("x", false)
    };
    assert!(matches!(
        decode(&unknown),
        Err(EmbedError::UnknownEncoding(_))
    ));
}

#[test]
fn encoded_wrapper_json_layout() {
    let data = encode("é\n", false);
    assert_eq!(
        data.to_json_string(),
        "{\"version\":\"1\",\"encoding\":\"bstring\",\"compressed\":false,\"encoded\":\"\u{C3}\u{A9}\\n\"}"
    );
}

#[test]
fn gzip_payload_is_accepted() {
    // pako's inflate auto-detects gzip as well as zlib.
    use flate2::write::GzEncoder;
    use std::io::Write;
    let mut gz = GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(SCENE.as_bytes()).unwrap();
    let data = EncodedData {
        encoded: to_byte_string(&gz.finish().unwrap()),
        encoding: "bstring".into(),
        compressed: true,
        version: Some("1".into()),
    };
    assert_eq!(decode(&data).unwrap(), SCENE);
}

// --- SVG ------------------------------------------------------------------------

/// export.test.tsx "test encoding/decoding scene for SVG export".
#[test]
fn svg_payload_round_trip() {
    let inner = encode_svg_base64_payload(SCENE);
    assert!(inner.starts_with(
        "<!-- payload-type:application/vnd.excalidraw+json --><!-- payload-version:2 --><!-- payload-start -->"
    ));
    assert!(inner.ends_with("<!-- payload-end -->"));
    assert_eq!(decode_svg_base64_payload(&inner).unwrap(), SCENE);
}

/// export.test.tsx "decodes an SVG payload padded with whitespace".
#[test]
fn svg_payload_padded_with_whitespace() {
    let svg = encode_svg_base64_payload(SCENE)
        .replace("<!-- payload-start -->", "<!-- payload-start -->\n  ")
        .replace("<!-- payload-end -->", " \n<!-- payload-end -->");
    assert_eq!(decode_svg_base64_payload(&svg).unwrap(), SCENE);
}

/// export.test.tsx "rejects malformed SVG payloads in linear time".
#[test]
fn svg_malformed_payloads_rejected_quickly() {
    let whitespace = " ".repeat(200_000);
    let prefix = "<!-- payload-type:application/vnd.excalidraw+json --><!-- payload-start -->";
    let start = Instant::now();
    for svg in [
        format!("{prefix}{whitespace}"),
        format!("{prefix}a{whitespace}"),
        format!("{prefix}{whitespace}<!-- payload-end -->"),
    ] {
        assert!(matches!(
            decode_svg_base64_payload(&svg),
            Err(EmbedError::NoScene)
        ));
    }
    assert!(start.elapsed().as_secs() < 1);
}

#[test]
fn svg_without_payload_type_is_no_scene() {
    let svg = encode_svg_base64_payload(SCENE).replace("payload-type:", "payload-kind:");
    assert!(matches!(
        decode_svg_base64_payload(&svg),
        Err(EmbedError::NoScene)
    ));
}

#[test]
fn svg_v1_with_encoded_wrapper() {
    // Payload version 1 holding a wrapper: base64 of the UTF-8 of the wrapper JSON.
    let json = encode(SCENE, true).to_json_string();
    let svg = format!(
        "<!-- payload-type:application/vnd.excalidraw+json --><!-- payload-start -->{}<!-- payload-end -->",
        string_to_base64(&json, false).unwrap()
    );
    assert_eq!(decode_svg_base64_payload(&svg).unwrap(), SCENE);
}

const NS: &str = "xmlns=\"http://www.w3.org/2000/svg\"";

#[test]
fn svg_embed_creates_metadata() {
    let svg = format!(
        "<?xml version=\"1.0\"?>\n<svg {NS} viewBox=\"0 0 10 10\"><rect width=\"1\"/></svg>"
    );
    let out = embed_scene_in_svg(&svg, SCENE).unwrap();
    let block = encode_svg_base64_payload(SCENE);
    // Compressed bytes are deterministic, so the block is reproducible.
    assert_eq!(
        out,
        format!("<?xml version=\"1.0\"?>\n<svg {NS} viewBox=\"0 0 10 10\"><metadata>{block}</metadata><rect width=\"1\"/></svg>")
    );
    assert_eq!(extract_scene_from_svg(&out).unwrap(), SCENE);
}

#[test]
fn svg_embed_into_self_closing_root() {
    let out = embed_scene_in_svg(&format!("<svg {NS} />"), SCENE).unwrap();
    assert!(out.starts_with(&format!("<svg {NS}><metadata><!-- payload-type:")));
    assert!(out.ends_with("</metadata></svg>"));
    assert_eq!(extract_scene_from_svg(&out).unwrap(), SCENE);
}

#[test]
fn svg_embed_into_existing_metadata() {
    let svg = format!(
        "<svg {NS}><g><metadata>nested</metadata></g><metadata><rdf:RDF/></metadata><circle r=\"1\"/></svg>"
    );
    let out = embed_scene_in_svg(&svg, SCENE).unwrap();
    let block = encode_svg_base64_payload(SCENE);
    assert_eq!(
        out,
        format!("<svg {NS}><g><metadata>nested</metadata></g><metadata><rdf:RDF/>{block}</metadata><circle r=\"1\"/></svg>")
    );
    assert_eq!(extract_scene_from_svg(&out).unwrap(), SCENE);

    let out = embed_scene_in_svg(&format!("<svg {NS}><metadata /></svg>"), SCENE).unwrap();
    assert_eq!(out, format!("<svg {NS}><metadata>{block}</metadata></svg>"));
}

#[test]
fn svg_reembed_replaces_existing_payload() {
    for name in ["smiley_embedded_v2.svg", "test_embedded_v1.svg"] {
        let out = embed_scene_in_svg(&fixture_str(name), SCENE).unwrap();
        assert_eq!(extract_scene_from_svg(&out).unwrap(), SCENE, "{name}");
        assert_eq!(out.matches("payload-start").count(), 1, "{name}");
        assert_eq!(out.matches("payload-type:").count(), 1, "{name}");
        assert_eq!(out.matches("payload-version:").count(), 1, "{name}");
        assert!(out.contains("<metadata><!-- payload-type:"), "{name}");
    }
}

#[test]
fn svg_embed_rejects_non_svg() {
    assert!(matches!(
        embed_scene_in_svg("<html></html>", SCENE),
        Err(EmbedError::InvalidSvg(_))
    ));
    assert!(matches!(
        embed_scene_in_svg(&format!("<svg {NS}><g>"), SCENE),
        Err(EmbedError::InvalidSvg(_))
    ));
}
