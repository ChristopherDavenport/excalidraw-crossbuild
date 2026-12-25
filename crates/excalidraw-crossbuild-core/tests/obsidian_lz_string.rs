//! The lz-string port against vectors from the lz-string npm package
//! (`tests/data/obsidian/lz_string_vectors.json`, see `SOURCES.md`).

use std::path::Path;

use excalidraw_crossbuild_core::obsidian::lz_string::{compress_to_base64, decompress_from_base64};
use serde_json::Value;

fn vectors() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/obsidian/lz_string_vectors.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn compress_to_base64_matches_js() {
    let v = vectors();
    let vectors = v["vectors"].as_array().unwrap();
    assert!(vectors.len() > 50);
    for (k, case) in vectors.iter().enumerate() {
        let input = case["input"].as_str().unwrap();
        let expected = case["base64"].as_str().unwrap();
        assert_eq!(compress_to_base64(input), expected, "vector {k}");
        assert_eq!(
            decompress_from_base64(expected).as_deref(),
            Some(input),
            "vector {k}"
        );
    }
}

#[test]
fn decompress_from_base64_edge_cases_match_js() {
    let v = vectors();
    for case in v["decompress"].as_array().unwrap() {
        let input = case["base64"].as_str().unwrap();
        let expected = case["output"].as_str();
        assert_eq!(
            decompress_from_base64(input).as_deref(),
            expected,
            "{input:?}"
        );
    }
}
