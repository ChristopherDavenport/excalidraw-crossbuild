//! The subsets of fonts with Reserved Font Names are shipped renamed (see
//! README.md, "Reserved Font Names", and `RENAMED` in build.rs).

use excalidraw_fonts::all_faces;
use rustybuzz::ttf_parser::{name_id, Face};

/// The names a font presents: family, full, PostScript and typographic
/// family names, in every record.
fn presented_names(face: &Face) -> Vec<String> {
    face.names()
        .into_iter()
        .filter(|n| {
            [
                name_id::FAMILY,
                name_id::FULL_NAME,
                name_id::POST_SCRIPT_NAME,
                name_id::TYPOGRAPHIC_FAMILY,
                name_id::UNIQUE_ID,
            ]
            .contains(&n.name_id)
        })
        .filter_map(|n| n.to_string())
        .collect()
}

#[test]
fn subsets_with_reserved_names_are_renamed() {
    let cases = [
        ("Lilita One", "Excalidraw Mobile Heading", "Lilita"),
        ("Cascadia", "Excalidraw Mobile Code", "Cascadia"),
    ];
    for (css_family, new_name, reserved) in cases {
        let faces: Vec<_> = all_faces()
            .iter()
            .filter(|f| f.family_name() == css_family)
            .collect();
        assert!(!faces.is_empty(), "no {css_family} faces");
        for f in faces {
            let face = Face::parse(f.data(), 0).expect("the renamed font parses");
            let names = presented_names(&face);
            assert!(
                names.iter().any(|n| n == new_name),
                "{css_family}: {names:?}"
            );
            assert!(
                names.iter().all(|n| !n.contains(reserved)),
                "{css_family} still presents {reserved:?}: {names:?}"
            );
            // the copyright notice, which the OFL requires, is kept
            let copyright = face
                .names()
                .into_iter()
                .find(|n| n.name_id == name_id::COPYRIGHT_NOTICE)
                .and_then(|n| n.to_string());
            assert!(
                copyright.is_some_and(|c| !c.is_empty()),
                "{css_family}: no copyright"
            );
            // and the glyphs are still there: some character of the face's
            // range maps to one
            let maps = |c: u32| {
                char::from_u32(c)
                    .and_then(|c| face.glyph_index(c))
                    .is_some()
            };
            let ranges = f.unicode_ranges();
            assert!(
                ranges.is_empty() && maps('a' as u32)
                    || ranges.iter().any(|&(a, b)| (a..=b).any(maps)),
                "{css_family}: no glyphs"
            );
        }
    }
}
