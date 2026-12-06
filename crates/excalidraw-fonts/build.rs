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
