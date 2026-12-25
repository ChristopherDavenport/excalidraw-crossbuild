//! The scene's binary files (`BinaryFiles`, `fileId -> BinaryFileData`):
//! ids, data URLs and adding files, as `packages/excalidraw/data/blob.ts`
//! and `App.addMissingFiles` (`components/App.tsx`) do.
//!
//! Files stay JSON objects (`{mimeType, id, dataURL, created,
//! lastRetrieved?, version?}`) in [`crate::scene::Scene::files`], so unknown
//! keys survive a round trip. Files are not part of the undo history,
//! upstream or here.

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde_json::Value;

use crate::embed::base64_to_bytes;
use crate::model::JsonMap;

/// `MIME_TYPES.binary`, what `FileReader.readAsDataURL` writes for a blob
/// without a type.
pub const MIME_BINARY: &str = "application/octet-stream";

/// One `BinaryFileData` (`packages/excalidraw/types.ts`).
#[derive(Clone, Debug, PartialEq)]
pub struct BinaryFileData {
    pub id: String,
    pub mime_type: String,
    pub data_url: String,
    /// Epoch ms when the file was added.
    pub created: f64,
    /// Epoch ms when the file was last fetched from storage, if tracked.
    pub last_retrieved: Option<f64>,
    /// Bumped when `dataURL` changes for the same id.
    pub version: Option<f64>,
}

impl BinaryFileData {
    /// Read a `files` entry. Entries from the wild may lack fields: a
    /// missing `dataURL` makes it unusable (`None`); other missing fields
    /// get empty values (`id` falls back to the map key).
    pub fn from_json(key: &str, value: &Value) -> Option<BinaryFileData> {
        let o = value.as_object()?;
        let data_url = o.get("dataURL")?.as_str()?.to_owned();
        let str_field = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned);
        let num_field = |k: &str| o.get(k).and_then(Value::as_f64);
        Some(BinaryFileData {
            id: str_field("id").unwrap_or_else(|| key.to_owned()),
            mime_type: str_field("mimeType").unwrap_or_default(),
            data_url,
            created: num_field("created").unwrap_or(0.0),
            last_retrieved: num_field("lastRetrieved"),
            version: num_field("version"),
        })
    }

    /// The JSON object upstream stores, keys in its order.
    pub fn to_json(&self) -> Value {
        let mut m = JsonMap::new();
        m.insert("mimeType".into(), Value::String(self.mime_type.clone()));
        m.insert("id".into(), Value::String(self.id.clone()));
        m.insert("dataURL".into(), Value::String(self.data_url.clone()));
        m.insert("created".into(), crate::json::number(self.created));
        if let Some(t) = self.last_retrieved {
            m.insert("lastRetrieved".into(), crate::json::number(t));
        }
        if let Some(v) = self.version {
            m.insert("version".into(), crate::json::number(v));
        }
        Value::Object(m)
    }
}

/// `generateIdFromFile` (`data/blob.ts`): the SHA-1 digest of the file's
/// bytes, as 40 lowercase hex digits (`bytesToHexString`).
pub fn generate_id_from_file(bytes: &[u8]) -> String {
    sha1(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// `getDataURL` (`data/blob.ts`, `FileReader.readAsDataURL`): a base64
/// data URL. An empty `mime_type` becomes `application/octet-stream`, as
/// the browser does for a blob without a type.
pub fn get_data_url(bytes: &[u8], mime_type: &str) -> String {
    let mime_type = if mime_type.is_empty() {
        MIME_BINARY
    } else {
        mime_type
    };
    format!("data:{mime_type};base64,{}", STANDARD.encode(bytes))
}

/// The bytes of a data URL, as `dataURLToFile` (`data/blob.ts`) decodes
/// them: everything after the first `,` is base64 (`atob`). `None` when it
/// is not valid base64.
pub fn data_url_to_bytes(data_url: &str) -> Option<Vec<u8>> {
    let start = data_url.find(',').map_or(0, |i| i + 1);
    base64_to_bytes(&data_url[start..]).ok()
}

/// `App.addMissingFiles(files)` (`components/App.tsx`): adds the files
/// whose id isn't in `files` yet; an existing file is not replaced.
/// Returns the ids that were added.
///
/// DEVIATION: upstream rewrites an SVG file's data URL through
/// `normalizeSVG` (DOM parsing and re-serialization) and bumps its
/// `version`; SVG files are stored as given here.
pub fn add_missing_files(files: &mut JsonMap, new_files: &[BinaryFileData]) -> Vec<String> {
    let mut added = Vec::new();
    for file in new_files {
        if files.contains_key(&file.id) {
            continue;
        }
        files.insert(file.id.clone(), file.to_json());
        added.push(file.id.clone());
    }
    added
}

/// SHA-1 (FIPS 180-4), for [`generate_id_from_file`]: `crypto.subtle.digest`.
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, word) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sha1_test_vectors() {
        assert_eq!(
            generate_id_from_file(b""),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );
        assert_eq!(
            generate_id_from_file(b"abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            generate_id_from_file(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        let million_a = vec![b'a'; 1_000_000];
        assert_eq!(
            generate_id_from_file(&million_a),
            "34aa973cd4c4daa4f61eeb2bdbad27316534016f"
        );
    }

    #[test]
    fn data_url_round_trip() {
        let bytes = [0u8, 1, 2, 250, 255];
        let url = get_data_url(&bytes, "image/png");
        assert_eq!(url, "data:image/png;base64,AAEC+v8=");
        assert_eq!(data_url_to_bytes(&url).unwrap(), bytes);
        assert_eq!(
            get_data_url(b"x", ""),
            "data:application/octet-stream;base64,eA=="
        );
        assert_eq!(data_url_to_bytes("data:image/png;base64,%%%"), None);
    }

    #[test]
    fn add_missing_files_keeps_existing() {
        let mut files = JsonMap::new();
        files.insert(
            "a".into(),
            json!({"mimeType": "image/png", "id": "a", "dataURL": "data:image/png;base64,AA==", "created": 1, "custom": true}),
        );
        let new = |id: &str| BinaryFileData {
            id: id.into(),
            mime_type: "image/jpeg".into(),
            data_url: "data:image/jpeg;base64,AQ==".into(),
            created: 5.0,
            last_retrieved: Some(5.0),
            version: None,
        };
        let added = add_missing_files(&mut files, &[new("a"), new("b")]);
        assert_eq!(added, vec!["b".to_string()]);
        assert_eq!(files["a"]["mimeType"], "image/png");
        assert_eq!(files["a"]["custom"], true);
        assert_eq!(
            files["b"],
            json!({"mimeType": "image/jpeg", "id": "b", "dataURL": "data:image/jpeg;base64,AQ==", "created": 5, "lastRetrieved": 5})
        );
        let read = BinaryFileData::from_json("b", &files["b"]).unwrap();
        assert_eq!(read, new("b"));
        assert_eq!(BinaryFileData::from_json("x", &json!({"id": "x"})), None);
    }
}
