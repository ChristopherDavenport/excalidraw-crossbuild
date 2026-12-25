//! Scenes embedded in other files: `.excalidraw.png` and `.excalidraw.svg`.
//!
//! Ports:
//! - `packages/excalidraw/data/encode.ts`: byte strings, base64, the
//!   `{version, encoding, compressed, encoded}` payload wrapper and
//!   `decodeSvgBase64Payload`;
//! - `packages/excalidraw/data/image.ts`: the PNG `tEXt` chunk;
//! - `packages/excalidraw/scene/export.ts`: `encodeSvgBase64Payload`;
//! - the npm packages upstream uses for PNG chunks (`png-chunks-extract`,
//!   `png-chunks-encode`, `png-chunk-text`, all 1.0.0).
//!
//! # Byte strings
//!
//! Upstream carries binary data in JS strings whose UTF-16 code units are
//! 0..=255 ("byte strings"), because they travel inside JSON. Here a byte
//! string is a Rust `String` whose chars are U+0000..=U+00FF, i.e. the bytes
//! decoded as Latin-1.
//!
//! # Errors
//!
//! Upstream throws `"INVALID"` when a file holds no scene and `"FAILED"` when
//! the scene cannot be decoded. [`EmbedError::NoScene`] is `"INVALID"`; every
//! other variant is a failure to read a scene that is there (or a malformed
//! container).

use std::io::{Read, Write};

use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, STANDARD};
use base64::engine::DecodePaddingMode;
use base64::Engine;
use flate2::read::{GzDecoder, ZlibDecoder};
use flate2::write::ZlibEncoder;
use flate2::Compression;
use serde_json::{Map, Value};

use crate::json::stringify;
use crate::scene::{EXPORT_TYPE_EXCALIDRAW, MIME_EXCALIDRAW};

#[derive(Debug, thiserror::Error)]
pub enum EmbedError {
    /// Upstream `"INVALID"`: the image does not contain a scene.
    #[error("image doesn't contain scene")]
    NoScene,
    /// The PNG container is malformed (bad signature, CRC, missing IEND, …).
    #[error("invalid PNG: {0}")]
    InvalidPng(String),
    /// A `tEXt` chunk cannot be encoded or decoded (`png-chunk-text`).
    #[error("invalid PNG tEXt chunk: {0}")]
    InvalidTextChunk(String),
    /// The SVG has no `<svg>` root we can insert into.
    #[error("invalid SVG: {0}")]
    InvalidSvg(String),
    /// `atob` would throw `InvalidCharacterError`.
    #[error("invalid base64")]
    InvalidBase64,
    /// `btoa` on a string with code points above U+00FF.
    #[error("string contains characters outside Latin-1")]
    NotByteString,
    /// `decode: unknown encoding "…"`.
    #[error("unknown encoding {0:?}")]
    UnknownEncoding(String),
    /// The wrapper's `encoded` field is not a string.
    #[error("payload field `encoded` is not a string")]
    EncodedNotString,
    #[error("cannot inflate scene data: {0}")]
    Inflate(#[source] std::io::Error),
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// The payload is plain JSON but not of `type: "excalidraw"`.
    #[error("embedded data is not an Excalidraw scene")]
    NotExcalidraw,
    /// [`detect_and_extract`] does not recognize the bytes.
    #[error("unrecognized file format")]
    UnknownFormat,
    /// An `.excalidraw.md` drawing that cannot be read.
    #[error(transparent)]
    Obsidian(#[from] crate::obsidian::ObsidianError),
}

pub type Result<T, E = EmbedError> = std::result::Result<T, E>;

// -----------------------------------------------------------------------------
// byte (binary) strings
// -----------------------------------------------------------------------------

/// `toByteString(data: Uint8Array)` (`data/encode.ts`): each byte becomes
/// one char U+0000..=U+00FF.
pub fn to_byte_string(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

/// `toByteString(data: string)` (`data/encode.ts`): the UTF-8 bytes of
/// `text` as a byte string.
pub fn string_to_byte_string(text: &str) -> String {
    to_byte_string(text.as_bytes())
}

/// `byteStringToArrayBuffer` (`data/encode.ts`): one byte per UTF-16 code
/// unit. As with a JS `Uint8Array` store, a code unit above 0xFF keeps only
/// its low 8 bits.
pub fn byte_string_to_bytes(byte_string: &str) -> Vec<u8> {
    byte_string.encode_utf16().map(|u| u as u8).collect()
}

/// `byteStringToString` (`data/encode.ts`): decode a byte string as UTF-8.
pub fn byte_string_to_string(byte_string: &str) -> String {
    utf8_decode(&byte_string_to_bytes(byte_string))
}

/// `new TextDecoder("utf-8").decode(bytes)`: invalid sequences become
/// U+FFFD and a leading byte-order mark is dropped.
fn utf8_decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}

/// The bytes of a byte string, failing on chars above U+00FF (what `btoa`
/// and `png-chunk-text` reject).
fn latin1_bytes(byte_string: &str) -> Result<Vec<u8>> {
    byte_string
        .chars()
        .map(|c| u8::try_from(c).map_err(|_| EmbedError::NotByteString))
        .collect()
}

// -----------------------------------------------------------------------------
// base64
// -----------------------------------------------------------------------------

const FORGIVING_BASE64: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::RequireNone)
        .with_decode_allow_trailing_bits(true),
);

/// `window.atob`: the HTML "forgiving-base64 decode". ASCII whitespace is
/// ignored anywhere, padding is optional, leftover bits are dropped.
fn atob(input: &str) -> Result<Vec<u8>> {
    let mut s: Vec<u8> = input
        .bytes()
        .filter(|b| !matches!(b, b'\t' | b'\n' | 0x0C | b'\r' | b' '))
        .collect();
    if s.len() % 4 == 0 {
        if s.ends_with(b"==") {
            s.truncate(s.len() - 2);
        } else if s.ends_with(b"=") {
            s.truncate(s.len() - 1);
        }
    }
    if s.len() % 4 == 1 {
        return Err(EmbedError::InvalidBase64);
    }
    FORGIVING_BASE64
        .decode(&s)
        .map_err(|_| EmbedError::InvalidBase64)
}

/// `stringToBase64` (`data/encode.ts`). With `is_byte_string`, `s` is a byte
/// string and is encoded as is; otherwise its UTF-8 bytes are encoded.
pub fn string_to_base64(s: &str, is_byte_string: bool) -> Result<String> {
    if is_byte_string {
        Ok(STANDARD.encode(latin1_bytes(s)?))
    } else {
        Ok(STANDARD.encode(s.as_bytes()))
    }
}

/// `base64ToString` (`data/encode.ts`). With `is_byte_string` the decoded
/// bytes are returned as a byte string; otherwise they are decoded as UTF-8.
pub fn base64_to_string(base64: &str, is_byte_string: bool) -> Result<String> {
    let bytes = atob(base64)?;
    Ok(if is_byte_string {
        to_byte_string(&bytes)
    } else {
        utf8_decode(&bytes)
    })
}

/// `base64ToArrayBuffer` (`data/encode.ts`, browser branch).
// DEVIATION: upstream uses Node's lenient `Buffer.from` when available; we
// always use `atob` semantics.
pub fn base64_to_bytes(base64: &str) -> Result<Vec<u8>> {
    atob(base64)
}

/// `base64urlToString` (`data/encode.ts`): returns a byte string.
pub fn base64url_to_string(s: &str) -> Result<String> {
    let len = s.encode_utf16().count();
    let mut normalized: String = s
        .chars()
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            c => c,
        })
        .collect();
    for _ in 0..(4 - len % 4) % 4 {
        normalized.push('=');
    }
    Ok(to_byte_string(&atob(&normalized)?))
}

// -----------------------------------------------------------------------------
// text encoding
// -----------------------------------------------------------------------------

/// `EncodedData` (`data/encode.ts`): the wrapper stored in PNG `tEXt` chunks
/// and SVG payloads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedData {
    /// A byte string: zlib data if `compressed`, else UTF-8 text.
    pub encoded: String,
    /// Always `"bstring"`.
    pub encoding: String,
    /// Whether `encoded` is zlib-compressed.
    pub compressed: bool,
    /// `"1"`; absent in old files.
    pub version: Option<String>,
}

impl EncodedData {
    /// `JSON.stringify(encodedData)`, keys in the order `encode` creates them.
    pub fn to_json_string(&self) -> String {
        stringify(&Value::Object(self.to_json_map()), 0)
    }

    fn to_json_map(&self) -> Map<String, Value> {
        let mut m = Map::new();
        if let Some(v) = &self.version {
            m.insert("version".into(), Value::String(v.clone()));
        }
        m.insert("encoding".into(), Value::String(self.encoding.clone()));
        m.insert("compressed".into(), Value::Bool(self.compressed));
        m.insert("encoded".into(), Value::String(self.encoded.clone()));
        m
    }
}

/// `encode` (`data/encode.ts`): wrap `text`, zlib-compressed unless
/// `compress` is false. If compression fails, falls back to plain bytes.
// DEVIATION: upstream compresses with pako (a zlib port); flate2 uses
// miniz_oxide, so the compressed bytes can differ. Both are valid zlib
// streams at the same level (6) and decode to the same text.
pub fn encode(text: &str, compress: bool) -> EncodedData {
    let deflated = if compress {
        deflate(text.as_bytes()).ok().filter(|d| !d.is_empty())
    } else {
        None
    };
    EncodedData {
        version: Some("1".into()),
        encoding: "bstring".into(),
        compressed: deflated.is_some(),
        encoded: match deflated {
            Some(d) => to_byte_string(&d),
            None => string_to_byte_string(text),
        },
    }
}

/// `decode` (`data/encode.ts`).
pub fn decode(data: &EncodedData) -> Result<String> {
    if data.encoding != "bstring" {
        return Err(EmbedError::UnknownEncoding(data.encoding.clone()));
    }
    if data.compressed {
        inflate_to_string(&byte_string_to_bytes(&data.encoded))
    } else {
        Ok(byte_string_to_string(&data.encoded))
    }
}

/// `decode` applied to a parsed JSON object, with JS semantics for odd
/// field types (`compressed` is tested for truthiness).
fn decode_json_object(obj: &Map<String, Value>) -> Result<String> {
    let encoding = match obj.get("encoding") {
        Some(Value::String(s)) => s.clone(),
        None => "undefined".into(),
        Some(other) => stringify(other, 0),
    };
    if encoding != "bstring" {
        return Err(EmbedError::UnknownEncoding(encoding));
    }
    let compressed = obj.get("compressed").is_some_and(js_truthy);
    let Some(Value::String(encoded)) = obj.get("encoded") else {
        return Err(EmbedError::EncodedNotString);
    };
    decode(&EncodedData {
        encoded: encoded.clone(),
        encoding,
        compressed,
        version: None,
    })
}

fn js_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn deflate(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes)?;
    encoder.finish()
}

/// pako's `inflate(data, { to: "string" })`: zlib or gzip (pako detects the
/// header), output decoded as UTF-8 with `TextDecoder`.
fn inflate_to_string(bytes: &[u8]) -> Result<String> {
    let mut out = Vec::new();
    let res = if bytes.starts_with(&[0x1F, 0x8B]) {
        GzDecoder::new(bytes).read_to_end(&mut out)
    } else {
        ZlibDecoder::new(bytes).read_to_end(&mut out)
    };
    res.map_err(EmbedError::Inflate)?;
    Ok(utf8_decode(&out))
}

/// The `try` block shared by `decodePngMetadata` (`data/image.ts`) and
/// `decodeSvgBase64Payload` (`data/encode.ts`): `json` is either an
/// [`EncodedData`] wrapper or (legacy) the scene JSON itself.
fn decode_payload_json(json: String) -> Result<String> {
    let value: Value = serde_json::from_str(&json)?;
    // `"encoded" in x` throws on primitives and is false for arrays.
    let Value::Object(obj) = &value else {
        return Err(EmbedError::NotExcalidraw);
    };
    if !obj.contains_key("encoded") {
        // legacy, un-encoded scene JSON
        if obj.get("type").and_then(Value::as_str) == Some(EXPORT_TYPE_EXCALIDRAW) {
            return Ok(json);
        }
        return Err(EmbedError::NotExcalidraw);
    }
    decode_json_object(obj)
}

// -----------------------------------------------------------------------------
// PNG chunks
// -----------------------------------------------------------------------------

pub const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// One PNG chunk, without its length and CRC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PngChunk {
    pub name: [u8; 4],
    pub data: Vec<u8>,
}

impl PngChunk {
    pub fn name_str(&self) -> String {
        to_byte_string(&self.name)
    }
}

fn read_u32(data: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

fn chunk_crc(name: &[u8; 4], data: &[u8]) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(name);
    h.update(data);
    h.finalize()
}

/// `png-chunks-extract`: split a PNG into chunks, checking the signature,
/// that IHDR comes first, every CRC, and that IEND is present. Anything after
/// IEND is dropped, and IEND's own CRC is not checked.
pub fn extract_png_chunks(data: &[u8]) -> Result<Vec<PngChunk>> {
    if !data.starts_with(&PNG_SIGNATURE) {
        return Err(EmbedError::InvalidPng("Invalid .png file header".into()));
    }
    let truncated = || EmbedError::InvalidPng("truncated chunk".into());
    let mut chunks = Vec::new();
    let mut idx = PNG_SIGNATURE.len();
    let mut ended = false;
    while idx < data.len() {
        if data.len() - idx < 8 {
            return Err(truncated());
        }
        let length = read_u32(data, idx) as usize;
        let name: [u8; 4] = [data[idx + 4], data[idx + 5], data[idx + 6], data[idx + 7]];
        idx += 8;
        if chunks.is_empty() && &name != b"IHDR" {
            return Err(EmbedError::InvalidPng("IHDR header missing".into()));
        }
        if &name == b"IEND" {
            ended = true;
            chunks.push(PngChunk {
                name,
                data: Vec::new(),
            });
            break;
        }
        // DEVIATION: upstream slices past the end and then fails the CRC
        // check (or reads garbage); we report truncation directly.
        if data.len() - idx < length.saturating_add(4) {
            return Err(truncated());
        }
        let chunk_data = data[idx..idx + length].to_vec();
        idx += length;
        let crc_expect = read_u32(data, idx);
        idx += 4;
        if chunk_crc(&name, &chunk_data) != crc_expect {
            return Err(EmbedError::InvalidPng(format!(
                "CRC values for {} header do not match, PNG file is likely corrupted",
                to_byte_string(&name)
            )));
        }
        chunks.push(PngChunk {
            name,
            data: chunk_data,
        });
    }
    if !ended {
        return Err(EmbedError::InvalidPng(
            ".png file ended prematurely: no IEND header was found".into(),
        ));
    }
    Ok(chunks)
}

/// `png-chunks-encode`: signature followed by each chunk with its length and
/// a freshly computed CRC.
pub fn encode_png_chunks(chunks: &[PngChunk]) -> Vec<u8> {
    let size = PNG_SIGNATURE.len() + chunks.iter().map(|c| 12 + c.data.len()).sum::<usize>();
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&PNG_SIGNATURE);
    for c in chunks {
        let len = u32::try_from(c.data.len()).expect("PNG chunk larger than 4 GiB");
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&c.name);
        out.extend_from_slice(&c.data);
        out.extend_from_slice(&chunk_crc(&c.name, &c.data).to_be_bytes());
    }
    out
}

/// A decoded `tEXt` chunk. Both fields are Latin-1 (byte strings).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextChunk {
    pub keyword: String,
    pub text: String,
}

/// `png-chunk-text` `encode`: `keyword NUL text`, both Latin-1, non-empty
/// and NUL-free; keyword shorter than 80 chars.
pub fn encode_text_chunk(keyword: &str, text: &str) -> Result<PngChunk> {
    let latin1_err = || {
        EmbedError::InvalidTextChunk(
            "Only Latin-1 characters are permitted in PNG tEXt chunks".into(),
        )
    };
    let kw = latin1_bytes(keyword).map_err(|_| latin1_err())?;
    let tx = latin1_bytes(text).map_err(|_| latin1_err())?;
    if kw.is_empty() || tx.is_empty() {
        return Err(latin1_err());
    }
    if kw.len() >= 80 {
        return Err(EmbedError::InvalidTextChunk(format!(
            "Keyword \"{keyword}\" is longer than the 79-character limit imposed by the PNG specification"
        )));
    }
    if kw.contains(&0) {
        return Err(EmbedError::InvalidTextChunk(
            "0x00 character is not permitted in tEXt keywords".into(),
        ));
    }
    if tx.contains(&0) {
        return Err(EmbedError::InvalidTextChunk(
            "0x00 character is not permitted in tEXt content".into(),
        ));
    }
    let mut data = kw;
    data.push(0);
    data.extend_from_slice(&tx);
    Ok(PngChunk {
        name: *b"tEXt",
        data,
    })
}

/// `png-chunk-text` `decode`: keyword up to the first NUL, the rest is text
/// (a second NUL is an error).
pub fn decode_text_chunk(data: &[u8]) -> Result<TextChunk> {
    let (keyword, text) = match data.iter().position(|&b| b == 0) {
        Some(i) => (&data[..i], &data[i + 1..]),
        None => (data, &[][..]),
    };
    if text.contains(&0) {
        return Err(EmbedError::InvalidTextChunk(
            "Invalid NULL character found. 0x00 character is not permitted in tEXt content".into(),
        ));
    }
    Ok(TextChunk {
        keyword: to_byte_string(keyword),
        text: to_byte_string(text),
    })
}

fn is_scene_text_chunk(c: &PngChunk) -> bool {
    &c.name == b"tEXt"
        && c.data.len() > MIME_EXCALIDRAW.len()
        && c.data.starts_with(MIME_EXCALIDRAW.as_bytes())
        && c.data[MIME_EXCALIDRAW.len()] == 0
}

/// `getTEXtChunk` (`data/image.ts`): the first `tEXt` chunk, whatever its
/// keyword.
pub fn get_text_chunk(png: &[u8]) -> Result<Option<TextChunk>> {
    extract_png_chunks(png)?
        .iter()
        .find(|c| &c.name == b"tEXt")
        .map(|c| decode_text_chunk(&c.data))
        .transpose()
}

// -----------------------------------------------------------------------------
// PNG metadata
// -----------------------------------------------------------------------------

/// `encodePngMetadata` (`data/image.ts`): add `metadata` (scene JSON) to the
/// PNG as a compressed [`EncodedData`] in a `tEXt` chunk with keyword
/// `application/vnd.excalidraw+json`.
pub fn encode_png_metadata(png: &[u8], metadata: &str) -> Result<Vec<u8>> {
    let mut chunks = extract_png_chunks(png)?;
    // DEVIATION: upstream always starts from a fresh canvas export. We may be
    // given a PNG that already holds a scene, so drop it first; otherwise the
    // old scene would be the one read back.
    chunks.retain(|c| !is_scene_text_chunk(c));
    let chunk = encode_text_chunk(MIME_EXCALIDRAW, &encode(metadata, true).to_json_string())?;
    // DEVIATION: upstream inserts before IEND. `getTEXtChunk` only looks at
    // the first tEXt chunk, so we insert before any existing tEXt chunk to
    // keep files with other text metadata readable by upstream.
    let pos = chunks
        .iter()
        .position(|c| &c.name == b"tEXt")
        .unwrap_or(chunks.len() - 1);
    chunks.insert(pos, chunk);
    Ok(encode_png_chunks(&chunks))
}

/// `decodePngMetadata` (`data/image.ts`): the scene JSON embedded in a PNG.
///
/// A legacy chunk holding the scene JSON itself is returned verbatim
/// (decoded as Latin-1, as upstream does).
// DEVIATION: upstream reads only the first tEXt chunk and reports INVALID if
// its keyword is not ours; we use the first tEXt chunk with our keyword.
pub fn decode_png_metadata(png: &[u8]) -> Result<String> {
    let chunks = extract_png_chunks(png)?;
    let Some(chunk) = chunks.iter().find(|c| is_scene_text_chunk(c)) else {
        return Err(EmbedError::NoScene);
    };
    let metadata = decode_text_chunk(&chunk.data)?;
    decode_payload_json(metadata.text)
}

// -----------------------------------------------------------------------------
// SVG payload
// -----------------------------------------------------------------------------

const SVG_PAYLOAD_START: &str = "<!-- payload-start -->";
const SVG_PAYLOAD_END: &str = "<!-- payload-end -->";
const SVG_PAYLOAD_VERSION_PREFIX: &str = "<!-- payload-version:";

fn svg_payload_type_marker() -> String {
    format!("payload-type:{MIME_EXCALIDRAW}")
}

/// `String.prototype.trim`: JS WhiteSpace and LineTerminator chars.
fn js_trim(s: &str) -> &str {
    const SPACES: &str =
        "\t\n\u{B}\u{C}\r \u{A0}\u{1680}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}";
    s.trim_matches(|c: char| SPACES.contains(c) || ('\u{2000}'..='\u{200A}').contains(&c))
}

/// `getSvgBase64Payload` (`data/encode.ts`): the trimmed text between the
/// first start marker and the end marker after it.
fn get_svg_base64_payload(svg: &str) -> Option<&str> {
    let start = svg.find(SVG_PAYLOAD_START)? + SVG_PAYLOAD_START.len();
    let end = start + svg[start..].find(SVG_PAYLOAD_END)?;
    Some(js_trim(&svg[start..end])).filter(|p| !p.is_empty())
}

/// The first match of `/<!-- payload-version:(\d+) -->/`, as
/// `(match start, match end, digits)`.
fn find_payload_version(svg: &str) -> Option<(usize, usize, &str)> {
    for (at, _) in svg.match_indices(SVG_PAYLOAD_VERSION_PREFIX) {
        let digits_start = at + SVG_PAYLOAD_VERSION_PREFIX.len();
        let rest = &svg[digits_start..];
        let n = rest.bytes().take_while(u8::is_ascii_digit).count();
        if n > 0 && rest[n..].starts_with(" -->") {
            return Some((at, digits_start + n + 4, &rest[..n]));
        }
    }
    None
}

/// `encodeSvgBase64Payload` (`scene/export.ts`): the children upstream
/// appends to the SVG's `<metadata>` element, serialized.
pub fn encode_svg_base64_payload(payload: &str) -> String {
    let json = encode(payload, true).to_json_string();
    // The wrapper JSON is ASCII plus the byte string, so it is Latin-1.
    let base64 = string_to_base64(&json, true).expect("payload JSON is a byte string");
    format!(
        "<!-- {} --><!-- payload-version:2 -->{SVG_PAYLOAD_START}{base64}{SVG_PAYLOAD_END}",
        svg_payload_type_marker()
    )
}

/// `decodeSvgBase64Payload` (`data/encode.ts`): the scene JSON embedded in
/// an SVG. Payload version 1 (or none) is base64 of UTF-8; version 2 is
/// base64 of a byte string.
pub fn decode_svg_base64_payload(svg: &str) -> Result<String> {
    if !svg.contains(&svg_payload_type_marker()) {
        return Err(EmbedError::NoScene);
    }
    let payload = get_svg_base64_payload(svg).ok_or(EmbedError::NoScene)?;
    let version = find_payload_version(svg).map_or("1", |(_, _, v)| v);
    let is_byte_string = version != "1";
    let json = base64_to_string(payload, is_byte_string)?;
    decode_payload_json(json)
}

/// Remove an existing Excalidraw payload (type and version comments, and
/// start/end markers with the data between them).
fn strip_svg_payload(svg: &str) -> String {
    let type_comment = format!("<!-- {} -->", svg_payload_type_marker());
    let mut out = svg.replace(&type_comment, "");
    while let Some((start, end, _)) = find_payload_version(&out) {
        out.replace_range(start..end, "");
    }
    while let Some(start) = out.find(SVG_PAYLOAD_START) {
        let after = start + SVG_PAYLOAD_START.len();
        let end = out[after..]
            .find(SVG_PAYLOAD_END)
            .map_or(after, |e| after + e + SVG_PAYLOAD_END.len());
        out.replace_range(start..end, "");
    }
    out
}

enum TagKind<'a> {
    Open {
        name: &'a str,
        self_closing: bool,
    },
    Close,
    /// Comment, CDATA, processing instruction or declaration.
    Other,
}

struct Tag<'a> {
    kind: TagKind<'a>,
    start: usize,
    end: usize,
}

fn after(s: &str, from: usize, pat: &str) -> Result<usize> {
    s[from..]
        .find(pat)
        .map(|i| from + i + pat.len())
        .ok_or_else(|| EmbedError::InvalidSvg(format!("unterminated markup, expected {pat:?}")))
}

/// End (after `>`) of a tag or declaration starting at `from`, skipping
/// quoted strings and, with `brackets`, a DOCTYPE internal subset.
fn tag_end(s: &str, from: usize, brackets: bool) -> Result<usize> {
    let mut quote = None;
    let mut depth = 0usize;
    for (i, b) in s.as_bytes()[from..].iter().enumerate() {
        match (quote, b) {
            (Some(q), _) if q == *b => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(*b),
            (None, b'[') if brackets => depth += 1,
            (None, b']') if brackets => depth = depth.saturating_sub(1),
            (None, b'>') if depth == 0 => return Ok(from + i + 1),
            _ => {}
        }
    }
    Err(EmbedError::InvalidSvg("unterminated tag".into()))
}

/// The next markup construct at or after `from`, or `None` at end of input.
fn next_tag(s: &str, from: usize) -> Result<Option<Tag<'_>>> {
    let Some(rel) = s[from..].find('<') else {
        return Ok(None);
    };
    let start = from + rel;
    let rest = &s[start..];
    let (kind, end) = if rest.starts_with("<!--") {
        (TagKind::Other, after(s, start + 4, "-->")?)
    } else if rest.starts_with("<![CDATA[") {
        (TagKind::Other, after(s, start + 9, "]]>")?)
    } else if rest.starts_with("<?") {
        (TagKind::Other, after(s, start + 2, "?>")?)
    } else if rest.starts_with("<!") {
        (TagKind::Other, tag_end(s, start, true)?)
    } else if rest.starts_with("</") {
        (TagKind::Close, tag_end(s, start, false)?)
    } else {
        let name_len = rest[1..]
            .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
            .unwrap_or(rest.len() - 1);
        let end = tag_end(s, start, false)?;
        let name = &rest[1..1 + name_len];
        let self_closing = s[..end - 1].ends_with('/');
        (TagKind::Open { name, self_closing }, end)
    };
    Ok(Some(Tag { kind, start, end }))
}

/// Insert `block` as the last child of the root `<svg>`'s first
/// `<metadata>` child, creating that element (as the root's first child) if
/// there is none.
fn insert_into_svg_metadata(svg: &str, block: &str) -> Result<String> {
    // Root start tag.
    let mut i = 0;
    let (root, self_closing) = loop {
        let tag =
            next_tag(svg, i)?.ok_or_else(|| EmbedError::InvalidSvg("no root element".into()))?;
        match tag.kind {
            TagKind::Other => i = tag.end,
            TagKind::Open {
                name: "svg",
                self_closing,
            } => break (tag, self_closing),
            _ => return Err(EmbedError::InvalidSvg("root element is not <svg>".into())),
        }
    };
    let new_metadata = format!("<metadata>{block}</metadata>");
    if self_closing {
        let open = svg[root.start..root.end - 2].trim_end();
        return Ok(format!(
            "{}{open}>{new_metadata}</svg>{}",
            &svg[..root.start],
            &svg[root.end..]
        ));
    }

    // Children of the root, looking for <metadata>.
    let mut depth = 1usize;
    let mut i = root.end;
    loop {
        let tag =
            next_tag(svg, i)?.ok_or_else(|| EmbedError::InvalidSvg("unclosed <svg>".into()))?;
        i = tag.end;
        match tag.kind {
            TagKind::Other => {}
            TagKind::Close => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            TagKind::Open { name, self_closing } => {
                if depth == 1 && name == "metadata" {
                    if self_closing {
                        let open = svg[tag.start..tag.end - 2].trim_end();
                        return Ok(format!(
                            "{}{open}>{block}</metadata>{}",
                            &svg[..tag.start],
                            &svg[tag.end..]
                        ));
                    }
                    let close = find_close(svg, tag.end)?;
                    return Ok(format!("{}{block}{}", &svg[..close], &svg[close..]));
                }
                if !self_closing {
                    depth += 1;
                }
            }
        }
    }
    Ok(format!(
        "{}{new_metadata}{}",
        &svg[..root.end],
        &svg[root.end..]
    ))
}

/// Start of the close tag matching an element whose content starts at `from`.
fn find_close(svg: &str, from: usize) -> Result<usize> {
    let mut depth = 1usize;
    let mut i = from;
    loop {
        let tag =
            next_tag(svg, i)?.ok_or_else(|| EmbedError::InvalidSvg("unclosed element".into()))?;
        i = tag.end;
        match tag.kind {
            TagKind::Close => {
                depth -= 1;
                if depth == 0 {
                    return Ok(tag.start);
                }
            }
            TagKind::Open {
                self_closing: false,
                ..
            } => depth += 1,
            _ => {}
        }
    }
}

// -----------------------------------------------------------------------------
// high-level API
// -----------------------------------------------------------------------------

/// The scene JSON embedded in an `.excalidraw.png`. See [`decode_png_metadata`].
pub fn extract_scene_from_png(png: &[u8]) -> Result<String> {
    decode_png_metadata(png)
}

/// Embed scene JSON in a PNG. See [`encode_png_metadata`].
pub fn embed_scene_in_png(png: &[u8], scene_json: &str) -> Result<Vec<u8>> {
    encode_png_metadata(png, scene_json)
}

/// The scene JSON embedded in an `.excalidraw.svg`. See
/// [`decode_svg_base64_payload`].
pub fn extract_scene_from_svg(svg: &str) -> Result<String> {
    decode_svg_base64_payload(svg)
}

/// Embed scene JSON in an existing SVG document, as [`encode_svg_base64_payload`]
/// does in upstream's `exportToSvg`: the payload comments go at the end of the
/// root's `<metadata>` element, which is created if missing. An Excalidraw
/// payload already in the document is removed first.
pub fn embed_scene_in_svg(svg: &str, scene_json: &str) -> Result<String> {
    let block = encode_svg_base64_payload(scene_json);
    let svg = if svg.contains(&svg_payload_type_marker()) {
        strip_svg_payload(svg)
    } else {
        svg.to_owned()
    };
    insert_into_svg_metadata(&svg, &block)
}

/// What [`detect_format`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceFormat {
    /// `.excalidraw` / `.json` (or any other JSON object).
    Json,
    Png,
    Svg,
    /// `.excalidraw.md` of the Obsidian Excalidraw plugin.
    ObsidianMarkdown,
}

/// Sniff the file type from its contents. Upstream decides by MIME type or
/// file extension (`getMimeType`, `data/blob.ts`); we have only bytes.
pub fn detect_format(bytes: &[u8]) -> Option<SourceFormat> {
    if bytes.starts_with(&PNG_SIGNATURE) {
        return Some(SourceFormat::Png);
    }
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let text = text.trim_ascii_start();
    if text.starts_with(b"{") {
        Some(SourceFormat::Json)
    } else if text.starts_with(b"<") && text.windows(4).any(|w| w == b"<svg") {
        Some(SourceFormat::Svg)
    } else if crate::obsidian::is_excalidraw_markdown(&String::from_utf8_lossy(text)) {
        Some(SourceFormat::ObsidianMarkdown)
    } else {
        None
    }
}

/// `parseFileContents` (`data/blob.ts`) for bytes of unknown type: the scene
/// JSON from a PNG or SVG with an embedded scene or from an `.excalidraw.md`
/// drawing, or the text of a JSON file as is. Parse the result with [`crate::scene::RawScene::parse`].
pub fn detect_and_extract(bytes: &[u8]) -> Result<String> {
    match detect_format(bytes) {
        Some(SourceFormat::Png) => decode_png_metadata(bytes),
        Some(SourceFormat::Svg) => decode_svg_base64_payload(&utf8_decode(bytes)),
        Some(SourceFormat::Json) => Ok(utf8_decode(bytes)),
        Some(SourceFormat::ObsidianMarkdown) => {
            Ok(crate::obsidian::extract_scene_json(&utf8_decode(bytes))?)
        }
        None => Err(EmbedError::UnknownFormat),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atob_is_forgiving() {
        assert_eq!(atob("aGk=").unwrap(), b"hi");
        assert_eq!(atob("aGk").unwrap(), b"hi");
        assert_eq!(atob(" a G\nk = ").unwrap(), b"hi");
        assert_eq!(atob("aGl").unwrap(), b"hi"); // trailing bits dropped
        assert!(atob("a").is_err());
        assert!(atob("aGk==").is_err());
        assert!(atob("a=Gk").is_err());
        assert!(atob("aGk*").is_err());
        assert!(atob("aGké").is_err());
    }

    #[test]
    fn byte_strings() {
        let bs = string_to_byte_string("é😀");
        assert_eq!(bs.chars().count(), 6);
        assert!(bs.chars().all(|c| (c as u32) < 256));
        assert_eq!(byte_string_to_string(&bs), "é😀");
        // Code units above 0xFF are truncated like a Uint8Array store.
        assert_eq!(byte_string_to_bytes("\u{141}"), vec![0x41]);
        assert_eq!(utf8_decode(b"\xEF\xBB\xBFa\xFF"), "a\u{FFFD}");
    }

    #[test]
    fn base64_helpers() {
        assert_eq!(string_to_base64("é", false).unwrap(), "w6k=");
        assert_eq!(string_to_base64("é", true).unwrap(), "6Q==");
        assert!(matches!(
            string_to_base64("😀", true),
            Err(EmbedError::NotByteString)
        ));
        assert_eq!(base64_to_string("w6k=", false).unwrap(), "é");
        assert_eq!(base64_to_string("w6k=", true).unwrap(), "\u{C3}\u{A9}");
        assert_eq!(base64url_to_string("-_8").unwrap(), "\u{FB}\u{FF}");
        assert_eq!(base64_to_bytes("AAE=").unwrap(), vec![0, 1]);
    }

    #[test]
    fn js_trim_matches_js() {
        assert_eq!(js_trim("\u{FEFF}\u{A0} x \n"), "x");
        assert_eq!(js_trim("\u{85}x"), "\u{85}x");
    }

    #[test]
    fn payload_version_regex() {
        assert_eq!(
            find_payload_version("<!-- payload-version:x --><!-- payload-version:12 -->")
                .map(|v| v.2),
            Some("12")
        );
        assert_eq!(find_payload_version("<!-- payload-version: -->"), None);
    }

    #[test]
    fn tag_scanner_handles_quotes_and_comments() {
        let svg = r#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY a ">">]><!-- <svg> --><svg a="1>2"><g><metadata/></g><metadata>x</metadata></svg>"#;
        let out = insert_into_svg_metadata(svg, "Y").unwrap();
        assert!(out.ends_with("<g><metadata/></g><metadata>xY</metadata></svg>"));
    }
}
