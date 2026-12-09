//! Decodes the bundled WOFF2 files (upstream ships only WOFF2) into
//! TrueType in `OUT_DIR` (`.ttf` files are copied as they are), and
//! generates the face table `src/faces.rs` includes, from `fonts/faces.tsv`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn parse_ranges(s: &str) -> Vec<(u32, u32)> {
    s.split(',')
        .filter(|r| !r.trim().is_empty())
        .map(|r| {
            let r = r.trim().trim_start_matches("U+").trim_start_matches("u+");
            let (a, b) = r.split_once('-').unwrap_or((r, r));
            let p = |x: &str| {
                u32::from_str_radix(x, 16).unwrap_or_else(|e| panic!("bad range {r:?}: {e}"))
            };
            (p(a), p(b))
        })
        .collect()
}

/// A bundled font shipped under another name. Upstream's files for these
/// are subsets (OFL "Modified Versions"), which may not keep their Reserved
/// Font Names (OFL-1.1 condition 3; OFL FAQ 2.6), so the built TrueType
/// carries a name of ours. `family` is the manifest's (CSS) family, which
/// stays: scenes and renderers refer to the font by it, as upstream does.
/// See README.md, "Reserved Font Names". TODO before release: replace with
/// the unmodified originals, or confirm these names.
struct Rename {
    family: &'static str,
    /// The new family name (name IDs 1, 4, 16).
    name: &'static str,
    /// The new PostScript name (name ID 6).
    postscript: &'static str,
}

const RENAMED: &[Rename] = &[
    // Reserved Font Name "Lilita One" ("Lilita" in Google Fonts' OFL.txt)
    Rename {
        family: "Lilita One",
        name: "Excalidraw Mobile Heading",
        postscript: "ExcalidrawMobileHeading-Regular",
    },
    // Reserved Font Name "Cascadia Code"
    Rename {
        family: "Cascadia",
        name: "Excalidraw Mobile Code",
        postscript: "ExcalidrawMobileCode-Regular",
    },
];

fn be16(b: &[u8], at: usize) -> Result<u16, String> {
    b.get(at..at + 2)
        .map(|x| u16::from_be_bytes([x[0], x[1]]))
        .ok_or_else(|| format!("truncated at {at}"))
}

fn be32(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4)
        .map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
        .ok_or_else(|| format!("truncated at {at}"))
}

/// The OpenType table checksum: the sum of big-endian u32s, zero-padded.
fn checksum(b: &[u8]) -> u32 {
    b.chunks(4).fold(0u32, |sum, c| {
        let mut w = [0u8; 4];
        w[..c.len()].copy_from_slice(c);
        sum.wrapping_add(u32::from_be_bytes(w))
    })
}

/// A new `name` table (format 0): the family, full and typographic family
/// names (IDs 1, 4, 16) become `r.name`, the PostScript name (6) and the
/// unique id (3) are derived from `r.postscript`; every other record, the
/// copyright and licence among them, is kept as it is.
fn renamed_name_table(t: &[u8], r: &Rename) -> Result<Vec<u8>, String> {
    if be16(t, 0)? != 0 {
        return Err("name table format 1 is not handled".into());
    }
    let count = be16(t, 2)? as usize;
    let storage = be16(t, 4)? as usize;
    let mut records = Vec::new();
    for i in 0..count {
        let at = 6 + 12 * i;
        let (platform, encoding, language, name_id) = (
            be16(t, at)?,
            be16(t, at + 2)?,
            be16(t, at + 4)?,
            be16(t, at + 6)?,
        );
        let (len, off) = (be16(t, at + 8)? as usize, be16(t, at + 10)? as usize);
        let text = match name_id {
            1 | 4 | 16 => Some(r.name.to_owned()),
            3 => Some(format!("{};excalidraw-mobile", r.postscript)),
            6 => Some(r.postscript.to_owned()),
            _ => None,
        };
        let bytes = match text {
            // Unicode and Windows platforms store UTF-16BE; Macintosh Roman
            // is ASCII for these names
            Some(s) if platform == 0 || platform == 3 => {
                s.encode_utf16().flat_map(u16::to_be_bytes).collect()
            }
            Some(s) => s.into_bytes(),
            None => t
                .get(storage + off..storage + off + len)
                .ok_or("name record out of bounds")?
                .to_vec(),
        };
        records.push((platform, encoding, language, name_id, bytes));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&(count as u16).to_be_bytes());
    out.extend_from_slice(&((6 + 12 * count) as u16).to_be_bytes());
    let mut strings = Vec::new();
    for (platform, encoding, language, name_id, bytes) in &records {
        for v in [*platform, *encoding, *language, *name_id] {
            out.extend_from_slice(&v.to_be_bytes());
        }
        out.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
        out.extend_from_slice(&(strings.len() as u16).to_be_bytes());
        strings.extend_from_slice(bytes);
    }
    out.extend_from_slice(&strings);
    Ok(out)
}

/// The TrueType font `font` with its `name` table renamed (see
/// [`renamed_name_table`]): the tables are written again in their order,
/// 4-byte aligned, with new checksums and `head.checkSumAdjustment`.
fn rename_font(font: &[u8], r: &Rename) -> Result<Vec<u8>, String> {
    let num_tables = be16(font, 4)? as usize;
    let mut tables = Vec::new();
    for i in 0..num_tables {
        let at = 12 + 16 * i;
        let tag: [u8; 4] = font[at..at + 4].try_into().unwrap();
        let (off, len) = (be32(font, at + 8)? as usize, be32(font, at + 12)? as usize);
        let data = font.get(off..off + len).ok_or("table out of bounds")?;
        let data = if &tag == b"name" {
            renamed_name_table(data, r)?
        } else {
            data.to_vec()
        };
        tables.push((tag, off, data));
    }
    // the data in its original order; the directory keeps its (tag) order
    let mut order: Vec<usize> = (0..tables.len()).collect();
    order.sort_by_key(|&i| tables[i].1);
    let mut out = font[..12 + 16 * num_tables].to_vec();
    let mut head_at = None;
    for i in order {
        let (tag, _, data) = &tables[i];
        let off = out.len();
        let mut data = data.clone();
        if tag == b"head" {
            // checkSumAdjustment is zero while checksums are computed
            data.get_mut(8..12).ok_or("short head")?.fill(0);
            head_at = Some(off);
        }
        let dir = 12 + 16 * i;
        out[dir + 4..dir + 8].copy_from_slice(&checksum(&data).to_be_bytes());
        out[dir + 8..dir + 12].copy_from_slice(&(off as u32).to_be_bytes());
        out[dir + 12..dir + 16].copy_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(&data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    let head_at = head_at.ok_or("no head table")?;
    let adjustment = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
    out[head_at + 8..head_at + 12].copy_from_slice(&adjustment.to_be_bytes());
    Ok(out)
}

fn main() {
    let crate_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let fonts = crate_dir.join("fonts");
    let cjk = env::var_os("CARGO_FEATURE_CJK").is_some();
    println!("cargo:rerun-if-changed=fonts");
    println!("cargo:rerun-if-changed=build.rs");

    let manifest = fs::read_to_string(fonts.join("faces.tsv")).expect("fonts/faces.tsv");
    let mut table = String::from("&[\n");
    for line in manifest.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let mut cols = line.split('\t');
        let (family, file, ranges) = (
            cols.next().unwrap(),
            cols.next().unwrap(),
            cols.next().unwrap_or(""),
        );
        let family = match family.split_once(':') {
            Some(("cjk", f)) if cjk => f,
            Some(_) => continue,
            None => family,
        };
        let src = fonts.join(file);
        let bytes = fs::read(&src).unwrap_or_else(|e| {
            panic!(
                "{}: {e}{}",
                src.display(),
                if family == "Xiaolai" {
                    "\nthe `cjk` feature needs the Xiaolai files: run crates/excalidraw-fonts/scripts/fetch-cjk.sh"
                } else {
                    ""
                }
            )
        });
        let ttf_rel = Path::new("fonts").join(file).with_extension("ttf");
        let ttf = out_dir.join(&ttf_rel);
        // a .ttf is copied every time; a decoded .woff2 is reused unless
        // the source is newer
        if !file.ends_with(".woff2")
            || RENAMED.iter().any(|r| r.family == family)
            || !ttf.exists()
            || fs::metadata(&ttf).and_then(|m| m.modified()).ok()
                < fs::metadata(&src).and_then(|m| m.modified()).ok()
        {
            let data = if file.ends_with(".woff2") {
                wuff::decompress_woff2(&bytes)
                    .unwrap_or_else(|e| panic!("{}: woff2: {e:?}", src.display()))
            } else {
                bytes
            };
            let data = match RENAMED.iter().find(|r| r.family == family) {
                Some(r) => rename_font(&data, r)
                    .unwrap_or_else(|e| panic!("{}: renaming: {e}", src.display())),
                None => data,
            };
            fs::create_dir_all(ttf.parent().unwrap()).unwrap();
            fs::write(&ttf, data).unwrap();
        }
        let file_name = Path::new(file).file_name().unwrap().to_str().unwrap();
        let _ = writeln!(
            table,
            "    FaceDef {{ family: {family:?}, file: {:?}, ranges: &{:?}, data: include_bytes!(concat!(env!(\"OUT_DIR\"), {:?})) }},",
            file_name
                .trim_end_matches(".woff2")
                .trim_end_matches(".ttf"),
            parse_ranges(ranges),
            format!("/{}", ttf_rel.to_str().unwrap().replace('\\', "/")),
        );
    }
    table.push(']');
    fs::write(out_dir.join("faces.rs"), table).unwrap();
}
