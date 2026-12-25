//! Drawings of the Obsidian Excalidraw plugin: `.excalidraw.md` files.
//!
//! The plugin (zsviczian/obsidian-excalidraw-plugin) is AGPL-3.0, so nothing
//! here is ported from it. This module implements the file format for
//! interoperability, from files the plugin wrote (its test vault and public
//! vaults) and its documentation. The plugin's older `.excalidraw` files are
//! plain scene JSON and load through [`crate::scene::RawScene`].
//!
//! # Layout
//!
//! ```text
//! ---                                   YAML frontmatter, e.g.
//! excalidraw-plugin: parsed             `parsed` or `raw` (how links show)
//! tags: [excalidraw]
//! ---
//! Any markdown ("back of the card" notes).
//!
//! %%                                    optional: the whole data section
//! # Excalidraw Data                     is an Obsidian comment
//!
//! ## Text Elements
//! Hello [[Some note]] ^Ab3dEf9h         raw text of each text element,
//!                                       then ` ^` and its 8-char id
//! ## Element Links
//! Xy12Ab34: [[Other note]]              `id: link`
//!
//! ## Embedded Files
//! 1f0c…: [[image.png]]                  `fileId: [[vault path]]`,
//! 2a7d…: https://example.com/a.svg      a URL,
//! 3b9e…: $$e^{i\pi}+1=0$$               or LaTeX
//!
//! %%                                    (when the section above is not
//! ## Drawing                             commented out as a whole)
//! ```compressed-json
//! N4KAkARALgngDgUwgLgAQQQDwMYEMA2AlgCYBOuA7h…   LZString.compressToBase64 of
//!                                              the scene JSON, in lines of
//! …                                            256 chars separated by blank
//! ```                                          lines (64 in older files)
//! %%
//! ```
//!
//! `## Drawing` may hold a `json` block instead. The scene JSON is what
//! `JSON.stringify(scene, null, "\t")` gives. Older plugin versions wrote
//! `# Text Elements`, `# Element Links`, `# Embedded files` and `# Drawing`
//! (no `# Excalidraw Data`), and before 2.0.26 element links of non-text
//! elements were listed under Text Elements.
//!
//! # Text elements
//!
//! The plugin keeps the raw text of a text element (with markdown links)
//! in the Text Elements section and in the element's `rawText` property; the
//! drawing's `text` / `originalText` hold either the raw text or, in parsed
//! mode, the text as displayed (links replaced by their aliases). When the
//! two disagree the plugin trusts the markdown (Obsidian rewrites links there
//! when a note is renamed).
//!
//! [`parse_excalidraw_md`] leaves the scene JSON exactly as stored.
//! [`ObsidianDocument::to_markdown`] regenerates the Text Elements section
//! from the scene's non-deleted text elements:
//! - an element whose `originalText` (or `text`) is what the file had keeps
//!   its raw text: the markdown entry, else `rawText`, else `text`;
//! - an element that is new or whose text changed gets `originalText` (or
//!   `text`) as raw text, and its `rawText` in the drawing is set to match.
//!
//! Entries keep the file's order; new text elements follow in z-order.
//! Element Links are regenerated the same way: an element's link is listed if
//! the file listed it, or if the link is new or changed; an unchanged link
//! keeps the markdown's spelling. Embedded Files are written back as they
//! were.
//!
//! # Writing back unchanged
//!
//! [`ObsidianDocument::to_markdown`] writes the frontmatter, the notes and
//! anything after the drawing byte for byte. The data section is copied as is
//! when the regenerated entries equal the parsed ones, and the drawing block
//! when the scene JSON equals the parsed one and `compress` matches; so a file
//! is reproduced byte for byte when nothing changed. Otherwise the changed
//! part is written in the plugin's current format.
//!
//! # Line endings
//!
//! Files with CRLF line endings (from Windows editors or Git's `autocrlf`)
//! are read like LF files: [`parse_excalidraw_md`] parses the text with each
//! CRLF, and a lone CR at the very end of the file, read as LF, and keeps the
//! original bytes for writing back. A CR not followed by LF elsewhere is
//! content and is kept. Parsed entries ([`ObsidianDocument::text_elements`],
//! links, embedded files) and [`ObsidianDocument::scene_json`] therefore use
//! LF; [`ObsidianDocument::source`], [`ObsidianDocument::header`] and
//! [`ObsidianDocument::frontmatter`] are the file's bytes.
//!
//! [`ObsidianDocument::to_markdown`] copies unchanged parts byte for byte,
//! whatever their line endings, and writes regenerated parts (the data
//! section, the drawing block) with the file's line ending: CRLF when more
//! lines of the file end in CRLF than in LF alone, LF when fewer, and on a
//! tie that of the first line. A new document ([`ObsidianDocument::new`])
//! uses LF. In a `compressed-json` block every whitespace character,
//! CR included, is ignored when decoding.

pub mod lz_string;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::json::stringify;
use crate::model::{Element, JsonMap};
use crate::restore::restore_app_state;
use crate::scene::{FileError, RawScene, Scene};

/// Why a file could not be read as an `.excalidraw.md` drawing.
#[derive(Debug, thiserror::Error)]
pub enum ObsidianError {
    /// No `## Drawing` section with a `json` or `compressed-json` block.
    #[error("no Excalidraw drawing section found")]
    NoDrawing,
    /// The `compressed-json` block does not decompress.
    #[error("cannot decompress the drawing")]
    Decompress,
    /// The drawing is not valid JSON.
    #[error("invalid drawing JSON: {0}")]
    Json(#[from] serde_json::Error),
}

/// How the drawing is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawingEncoding {
    /// A ```` ```json ```` block.
    Json,
    /// A ```` ```compressed-json ```` block (LZString base64).
    CompressedJson,
}

/// An entry of the Text Elements section: `raw ^id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextElementEntry {
    pub id: String,
    pub raw: String,
}

/// An entry of the Element Links section: `id: link`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElementLink {
    pub id: String,
    pub link: String,
}

/// What an Embedded Files entry points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmbeddedFileSource {
    /// `[[path]]` (or `![[path]]`), a vault link, possibly with `#page=…`
    /// or `|alias` parts; `color_map` is the JSON object that may follow.
    Vault {
        link: String,
        color_map: Option<String>,
    },
    /// `https://…`, `file://…`, `ftp://…`.
    Url(String),
    /// `$$latex$$`.
    Latex(String),
    /// Anything else, as written.
    Other(String),
}

/// An entry of the Embedded Files section: an image element's `fileId` and
/// where the plugin loads the image from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbeddedFile {
    pub file_id: String,
    pub source: EmbeddedFileSource,
}

/// A parsed `.excalidraw.md` file. Holds the original text, so that
/// [`to_markdown`](Self::to_markdown) can write everything but the changed
/// parts back unchanged.
#[derive(Clone, Debug)]
pub struct ObsidianDocument {
    /// The file as given (without a byte order mark). The offsets below are
    /// into this text.
    source: String,
    /// Regenerated parts are written with CRLF line endings.
    crlf: bool,
    /// Start of the data section (`# Excalidraw Data`, `## Text Elements`,
    /// or the `%%` before them); everything before it is kept verbatim.
    data_start: usize,
    /// Start of the `## Drawing` heading.
    drawing_start: usize,
    /// End of the drawing block, after the closing fence's newline and a
    /// directly following `%%`.
    drawing_end: usize,
    /// The drawing block ends with the `%%` that closes the comment.
    drawing_closes_comment: bool,
    encoding: DrawingEncoding,
    scene_json: String,
    scene: Value,
    data: DataSection,
}

#[derive(Clone, Debug, Default)]
struct DataSection {
    /// `%%` comes before `# Excalidraw Data` (no `%%` before `## Drawing`).
    commented_out: bool,
    /// A `%%` opens a comment somewhere before the drawing.
    has_open_fence: bool,
    /// The `^_dummy!_` placeholder entry the plugin can be set to write.
    dummy: bool,
    /// Text Elements entries in file order (including legacy link entries
    /// of non-text elements and entries for unknown ids).
    entries: Vec<TextElementEntry>,
    /// Element Links entries, plus legacy links (non-text entries under Text
    /// Elements, `%%***>>>text element-link:…<<<***%%` prefixes).
    links: Vec<ElementLink>,
    /// Text of the Embedded Files section after its heading, trimmed.
    embedded_files_text: Option<String>,
    embedded_files: Vec<EmbeddedFile>,
}

/// The plugin writes compressed drawings in lines of this many chars.
const COMPRESSED_LINE_LENGTH: usize = 256;
const DUMMY_ID: &str = "_dummy!_";

// -----------------------------------------------------------------------------
// Detection and parsing

/// Whether `text` looks like an `.excalidraw.md` drawing: it has a
/// `# Drawing` / `## Drawing` heading followed by a `json` or
/// `compressed-json` block.
pub fn is_excalidraw_markdown(text: &str) -> bool {
    find_drawing(&Normalized::new(text).text).is_some()
}

/// The scene JSON of an `.excalidraw.md` file (with LF line endings).
pub fn extract_scene_json(text: &str) -> Result<String, ObsidianError> {
    let normalized = Normalized::new(text);
    let found = find_drawing(&normalized.text).ok_or(ObsidianError::NoDrawing)?;
    decode_drawing(&found)
}

/// A file's text with LF line endings, and where CRs were removed.
struct Normalized<'a> {
    /// The text with each CRLF, and a CR ending the text, replaced by LF.
    text: Cow<'a, str>,
    /// Offsets in `text` of the LFs that were CRLF, ascending.
    crlf_at: Vec<usize>,
}

impl<'a> Normalized<'a> {
    fn new(source: &'a str) -> Self {
        if !source.contains('\r') {
            return Normalized {
                text: Cow::Borrowed(source),
                crlf_at: Vec::new(),
            };
        }
        let mut text = String::with_capacity(source.len());
        let mut crlf_at = Vec::new();
        let mut rest = source;
        while let Some(i) = rest.find("\r\n") {
            text.push_str(&rest[..i]);
            crlf_at.push(text.len());
            text.push('\n');
            rest = &rest[i + 2..];
        }
        text.push_str(rest);
        // A lone CR ending the file (same length, so offsets are unchanged).
        if text.ends_with('\r') {
            text.pop();
            text.push('\n');
        }
        Normalized {
            text: Cow::Owned(text),
            crlf_at,
        }
    }

    /// The offset in the source of offset `i` of the normalized text. An
    /// offset at an LF that was CRLF maps to the CR, so slices keep their
    /// line endings whole.
    fn source_offset(&self, i: usize) -> usize {
        i + self.crlf_at.partition_point(|&q| q < i)
    }

    /// Whether to write CRLF: more lines end in CRLF than in LF alone, or as
    /// many and the first line does.
    fn prefers_crlf(&self) -> bool {
        let crlf = self.crlf_at.len();
        if crlf == 0 {
            return false;
        }
        let lf = self.text.matches('\n').count() - crlf;
        crlf > lf || (crlf == lf && self.text.find('\n') == Some(self.crlf_at[0]))
    }
}

/// Append `s` to `out` with each LF not preceded by CR turned into CRLF.
fn push_crlf(out: &mut String, s: &str) {
    let mut prev = '\0';
    for c in s.chars() {
        if c == '\n' && prev != '\r' {
            out.push('\r');
        }
        out.push(c);
        prev = c;
    }
}

/// Parse an `.excalidraw.md` file. LF and CRLF line endings are accepted (see
/// the module docs, "Line endings").
pub fn parse_excalidraw_md(text: &str) -> Result<ObsidianDocument, ObsidianError> {
    let source = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let normalized = Normalized::new(source);
    let text: &str = &normalized.text;
    let found = find_drawing(text).ok_or(ObsidianError::NoDrawing)?;
    let scene_json = decode_drawing(&found)?;
    let scene: Value = serde_json::from_str(&scene_json)?;

    let head = &text[..found.start];
    let data_start = find_data_start(head);
    let data = parse_data_section(&head[data_start..], &scene);

    let mut drawing_end = found.end;
    let drawing_closes_comment = text[drawing_end..].starts_with("%%");
    if drawing_closes_comment {
        drawing_end += 2;
    }
    Ok(ObsidianDocument {
        source: source.to_owned(),
        crlf: normalized.prefers_crlf(),
        data_start: normalized.source_offset(data_start),
        drawing_start: normalized.source_offset(found.start),
        drawing_end: normalized.source_offset(drawing_end),
        drawing_closes_comment,
        encoding: found.encoding,
        scene_json,
        scene,
        data,
    })
}

struct FoundDrawing<'a> {
    /// Index of `#` of the heading.
    start: usize,
    /// End of the block (after the closing fence's newline).
    end: usize,
    encoding: DrawingEncoding,
    content: &'a str,
}

fn decode_drawing(found: &FoundDrawing) -> Result<String, ObsidianError> {
    match found.encoding {
        DrawingEncoding::Json => Ok(found.content.to_owned()),
        DrawingEncoding::CompressedJson => {
            let cleaned: String = found
                .content
                .chars()
                .filter(|c| !c.is_ascii_whitespace())
                .collect();
            match lz_string::decompress_from_base64(&cleaned) {
                Some(s) if !s.is_empty() => Ok(s),
                _ => Err(ObsidianError::Decompress),
            }
        }
    }
}

/// Positions of `\n# Drawing\n` / `\n## Drawing\n` headings (index of `#`).
fn drawing_headings(text: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    text.match_indices("\n#").filter_map(move |(i, _)| {
        let rest = &text[i + 1..];
        for h in ["# Drawing\n", "## Drawing\n"] {
            if rest.starts_with(h) {
                return Some((i + 1, i + 1 + h.len()));
            }
        }
        None
    })
}

/// Find the drawing block. The plugin prefers a `compressed-json` block when
/// the file contains one anywhere. The block must follow its heading with
/// nothing but non-backtick text in between and end with a ```` ``` ````
/// line. Very old files have the JSON on the line after the heading.
fn find_drawing(text: &str) -> Option<FoundDrawing<'_>> {
    let compressed = text.contains("```compressed-json\n");
    let (fence, encoding) = if compressed {
        ("```compressed-json\n", DrawingEncoding::CompressedJson)
    } else {
        ("```json\n", DrawingEncoding::Json)
    };
    for (start, after_heading) in drawing_headings(text) {
        let rest = &text[after_heading..];
        let Some(tick) = rest.find('`') else { break };
        if !rest[tick..].starts_with(fence) {
            continue;
        }
        let content_start = after_heading + tick + fence.len();
        // The block ends at the first "```" line end (JSON strings may hold
        // backticks, but not raw newlines).
        let (close, end) = match text[content_start..].find("```\n") {
            Some(i) => (content_start + i, content_start + i + 4),
            None if text.ends_with("```") && text.len() - 3 >= content_start => {
                (text.len() - 3, text.len())
            }
            None => continue,
        };
        return Some(FoundDrawing {
            start,
            end,
            encoding,
            content: &text[content_start..close],
        });
    }
    // Fallback: the drawing on the first line after the heading.
    let (start, after_heading) = drawing_headings(text).next()?;
    let mut line_start = after_heading;
    let mut encoding = DrawingEncoding::Json;
    for (f, enc) in [
        ("```json\n", DrawingEncoding::Json),
        ("```compressed-json\n", DrawingEncoding::CompressedJson),
    ] {
        if text[line_start..].starts_with(f) {
            line_start += f.len();
            encoding = enc;
        }
    }
    let line_end = text[line_start..]
        .find('\n')
        .map_or(text.len(), |i| line_start + i);
    let mut content = &text[line_start..line_end];
    content = content.strip_suffix("%%").unwrap_or(content);
    content = content.strip_suffix("```").unwrap_or(content);
    if content.trim().is_empty() {
        return None;
    }
    if encoding == DrawingEncoding::Json && !content.trim_start().starts_with('{') {
        return None;
    }
    Some(FoundDrawing {
        start,
        end: (line_end + 1).min(text.len()),
        encoding,
        content,
    })
}

/// Line starts of `s` with their lines (without the newline).
fn lines_with_starts(s: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut pos = 0;
    s.split_inclusive('\n').map(move |l| {
        let start = pos;
        pos += l.len();
        (start, l.strip_suffix('\n').unwrap_or(l))
    })
}

type HeadingTest<'a> = &'a dyn Fn(&str) -> bool;

/// Where the data section starts in `head` (the text before the drawing):
/// a `# Excalidraw Data` line, else a `# Text Elements` / `## Text Elements`
/// line, each with an optional `%%` line (and blank lines) before it; else
/// such a heading glued to the end of a line of notes; else the `%%` line
/// before the drawing; else the drawing itself.
fn find_data_start(head: &str) -> usize {
    let lines: Vec<(usize, &str)> = lines_with_starts(head).collect();
    let data_heading = |l: &str| l == "# Excalidraw Data";
    let text_heading = |l: &str| l == "# Text Elements" || l == "## Text Elements";
    let candidates: [(HeadingTest, &[&str]); 2] = [
        (&data_heading, &["# Excalidraw Data"]),
        (&text_heading, &["## Text Elements", "# Text Elements"]),
    ];
    for (is_heading, needles) in candidates {
        for (k, &(start, line)) in lines.iter().enumerate() {
            if line == "%%" {
                let next = lines[k + 1..].iter().find(|(_, l)| !l.is_empty());
                if next.is_some_and(|(_, l)| is_heading(l)) {
                    return start;
                }
            }
            if is_heading(line) {
                return start;
            }
        }
        // "…notes# Excalidraw Data" or "…notes%%\n# Excalidraw Data".
        for needle in needles {
            for (i, _) in head.match_indices(needle) {
                let after = &head[i + needle.len()..];
                if !(after.is_empty() || after.starts_with('\n')) {
                    continue;
                }
                let before = head[..i].trim_end_matches('\n');
                if let Some(p) = before.strip_suffix("%%") {
                    return p.len();
                }
                return i;
            }
        }
    }
    // `%%` (and blank lines) right before the drawing heading.
    let trimmed = head.trim_end_matches('\n');
    if let Some(p) = trimmed.strip_suffix("%%") {
        if p.is_empty() || p.ends_with('\n') {
            return p.len();
        }
    }
    head.len()
}

/// `\s` of JS regular expressions.
fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{B}' | '\u{C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// What `.` of JS regular expressions does not match.
fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// Byte length of the first `units` UTF-16 code units of `s` if they are
/// all non-line-terminators (JS `.{units}`).
fn utf16_prefix(s: &str, units: usize) -> Option<usize> {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n == units {
            return Some(i);
        }
        if is_line_terminator(c) {
            return None;
        }
        n += c.len_utf16();
        if n > units {
            return None;
        }
    }
    (n == units).then_some(s.len())
}

/// Text Elements entries: each entry's text runs up to whitespace, `^`, an
/// 8-unit id and one or more newlines.
fn parse_text_entries(region: &str) -> Vec<TextElementEntry> {
    let mut entries = Vec::new();
    let mut pos = 0;
    let mut iter = region.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if !is_js_space(c) || !region[i + c.len_utf8()..].starts_with('^') {
            continue;
        }
        let id_start = i + c.len_utf8() + 1;
        let Some(id_len) = utf16_prefix(&region[id_start..], 8) else {
            continue;
        };
        let id_end = id_start + id_len;
        if !region[id_end..].starts_with('\n') {
            continue;
        }
        let end = id_end + region[id_end..].len() - region[id_end..].trim_start_matches('\n').len();
        entries.push(TextElementEntry {
            id: region[id_start..id_end].to_owned(),
            raw: region[pos..i].to_owned(),
        });
        pos = end;
        while iter.peek().is_some_and(|&(j, _)| j < end) {
            iter.next();
        }
    }
    entries
}

/// `%%***>>>text element-link:[[…]]<<<***%%` at the start of a line: the
/// link of a text element in files from plugin versions before 1.4.
fn take_legacy_text_link(raw: &str) -> (String, Option<String>) {
    const OPEN: &str = "%%***>>>text element-link:";
    const CLOSE: &str = "<<<***%%";
    let mut link = None;
    let mut out = String::with_capacity(raw.len());
    for (k, line) in raw.split('\n').enumerate() {
        if k > 0 {
            out.push('\n');
        }
        let mut line = line;
        if let Some(rest) = line.strip_prefix(OPEN) {
            if let Some(end) = rest.find(CLOSE) {
                let l = &rest[..end];
                let valid = l.starts_with("[[")
                    && l.ends_with("]]")
                    && !l[2..l.len() - 2].contains(['<', '*', ']']);
                if valid {
                    link.get_or_insert_with(|| l.to_owned());
                    line = &rest[end + CLOSE.len()..];
                }
            }
        }
        out.push_str(line);
    }
    (out, link)
}

/// Element Links lines: `id: link` with an 8-unit id.
fn parse_element_links(region: &str) -> Vec<ElementLink> {
    let mut links = Vec::new();
    for line in region.split('\n') {
        let Some(n) = utf16_prefix(line, 8) else {
            continue;
        };
        let Some(rest) = line[n..].strip_prefix(':') else {
            continue;
        };
        links.push(ElementLink {
            id: line[..n].to_owned(),
            link: rest.trim_start_matches(is_js_space).to_owned(),
        });
    }
    links
}

fn is_url(s: &str) -> bool {
    ["http://", "https://", "file://", "ftp://", "ftps://"]
        .iter()
        .any(|p| s.starts_with(p))
}

/// Embedded Files entries: `fileId: [[path]] {colorMap}`, `fileId: URL`,
/// `fileId: $$latex$$` (LaTeX may span lines).
fn parse_embedded_files(region: &str) -> Vec<EmbeddedFile> {
    let mut files = Vec::new();
    let mut rest = region;
    while !rest.is_empty() {
        let line_end = rest.find('\n').unwrap_or(rest.len());
        let line = &rest[..line_end];
        let mut next = (line_end + 1).min(rest.len());
        let key_len = line
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(line.len());
        if let Some(value) = line[key_len..].strip_prefix(':') {
            let file_id = line[..key_len].to_owned();
            let value = value.trim_start_matches(is_js_space);
            let source = if value.starts_with("$$") {
                // The formula runs to the next `$$` (possibly on a later line).
                let from = value.as_ptr() as usize - rest.as_ptr() as usize + 2;
                match rest[from..].find("$$") {
                    Some(e) => {
                        let latex = &rest[from..from + e];
                        let after = from + e + 2;
                        next = rest[after..]
                            .find('\n')
                            .map_or(rest.len(), |i| after + i + 1);
                        EmbeddedFileSource::Latex(latex.to_owned())
                    }
                    None => EmbeddedFileSource::Other(value.to_owned()),
                }
            } else if let Some(link) = value
                .strip_prefix("![[")
                .or_else(|| value.strip_prefix("[["))
                .and_then(|v| v.find("]]").map(|e| (v, e)))
                .map(|(v, e)| (&v[..e], v[e + 2..].trim()))
            {
                let (link, tail) = link;
                EmbeddedFileSource::Vault {
                    link: link.to_owned(),
                    color_map: (tail.starts_with('{') && tail.ends_with('}'))
                        .then(|| tail.to_owned()),
                }
            } else if is_url(value) {
                let end = value.find(is_js_space).unwrap_or(value.len());
                EmbeddedFileSource::Url(value[..end].to_owned())
            } else {
                EmbeddedFileSource::Other(value.to_owned())
            };
            if !file_id.is_empty() {
                files.push(EmbeddedFile { file_id, source });
            }
        }
        rest = &rest[next..];
    }
    files
}

/// Find `needle` at the start of a line of `s`.
fn find_line(s: &str, needle: &str) -> Option<usize> {
    s.match_indices(needle)
        .map(|(i, _)| i)
        .find(|&i| i == 0 || s.as_bytes()[i - 1] == b'\n')
}

/// Ids of the scene's elements by type.
fn element_types(scene: &Value) -> HashMap<&str, &str> {
    scene_elements(scene)
        .iter()
        .filter_map(|e| Some((e.get("id")?.as_str()?, e.get("type")?.as_str()?)))
        .collect()
}

fn scene_elements(scene: &Value) -> &[Value] {
    scene
        .get("elements")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn parse_data_section(section: &str, scene: &Value) -> DataSection {
    let mut data = DataSection {
        has_open_fence: section.starts_with("%%") || section.trim_end_matches('\n').ends_with("%%"),
        ..DataSection::default()
    };
    // Section heading.
    let mut body = section;
    let mut prefix_len = 0;
    if let Some(rest) = body.strip_prefix("%%") {
        let r = rest.trim_start_matches('\n');
        if r.starts_with("# Excalidraw Data")
            || r.starts_with("# Text Elements")
            || r.starts_with("## Text Elements")
        {
            data.commented_out = true;
            prefix_len = section.len() - r.len();
        }
    }
    body = &body[prefix_len..];
    if let Some(r) = body.strip_prefix("# Excalidraw Data") {
        if r.is_empty() || r.starts_with('\n') {
            let r = r.strip_prefix('\n').unwrap_or(r);
            let r2 = r.strip_prefix('\n').unwrap_or(r);
            body = r;
            if let Some(t) = r2.strip_prefix("## Text Elements") {
                if t.is_empty() || t.starts_with('\n') {
                    body = t.strip_prefix('\n').unwrap_or(t);
                }
            }
        }
    } else {
        for h in ["## Text Elements", "# Text Elements"] {
            if let Some(t) = body.strip_prefix(h) {
                if t.is_empty() || t.starts_with('\n') {
                    body = t.strip_prefix('\n').unwrap_or(t);
                    break;
                }
            }
        }
    }
    // Without the commented-out heading, the `%%` before the drawing is not
    // part of any subsection.
    let mut content_end = body.len();
    if !data.commented_out {
        let t = body.trim_end_matches('\n');
        if let Some(p) = t.strip_suffix("%%") {
            if p.is_empty() || p.ends_with('\n') {
                content_end = p.len();
            }
        }
    }
    let body = &body[..content_end];

    let links_at = find_line(body, "## Element Links\n")
        .map(|i| (i, "## Element Links\n".len()))
        .or_else(|| find_line(body, "# Element Links\n").map(|i| (i, "# Element Links\n".len())));
    let files_at = find_line(body, "## Embedded Files\n")
        .map(|i| (i, "## Embedded Files\n".len()))
        .or_else(|| find_line(body, "# Embedded files\n").map(|i| (i, "# Embedded files\n".len())));
    let text_end = [links_at.map(|l| l.0), files_at.map(|f| f.0)]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(body.len());

    let types = element_types(scene);
    for mut entry in parse_text_entries(&body[..text_end]) {
        if entry.id == DUMMY_ID {
            data.dummy = true;
            continue;
        }
        match types.get(entry.id.as_str()) {
            Some(&t) if t != "text" => {
                // Before plugin 2.0.26, links of other elements were listed here.
                data.links.push(ElementLink {
                    id: entry.id.clone(),
                    link: entry.raw.clone(),
                });
            }
            _ => {
                let (raw, link) = take_legacy_text_link(&entry.raw);
                if let Some(link) = link {
                    entry.raw = raw;
                    data.links.push(ElementLink {
                        id: entry.id.clone(),
                        link,
                    });
                }
            }
        }
        data.entries.push(entry);
    }
    if let Some((at, len)) = links_at {
        let end = files_at.map_or(body.len(), |f| if f.0 > at { f.0 } else { body.len() });
        data.links.extend(parse_element_links(&body[at + len..end]));
    }
    if let Some((at, len)) = files_at {
        let end = links_at.map_or(body.len(), |l| if l.0 > at { l.0 } else { body.len() });
        let region = &body[at + len..end];
        data.embedded_files = parse_embedded_files(region);
        let trimmed = region.trim_end_matches(is_js_space);
        data.embedded_files_text = (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    data
}

// -----------------------------------------------------------------------------
// The document

impl ObsidianDocument {
    /// A new drawing in the plugin's default layout, for saving a scene as a
    /// `.excalidraw.md` file.
    pub fn new() -> ObsidianDocument {
        const BLANK: &str = "---\n\nexcalidraw-plugin: parsed\ntags: [excalidraw]\n\n---\n\n# Excalidraw Data\n\n## Text Elements\n%%\n## Drawing\n```json\n{\"type\":\"excalidraw\",\"version\":2,\"source\":\"https://excalidraw.com\",\"elements\":[],\"appState\":{},\"files\":{}}\n```\n%%";
        parse_excalidraw_md(BLANK).expect("the blank drawing parses")
    }

    /// The file as it was parsed.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Whether regenerated parts are written with CRLF line endings (see the
    /// module docs, "Line endings").
    pub fn uses_crlf(&self) -> bool {
        self.crlf
    }

    /// The scene JSON as stored (decompressed if it was compressed), with LF
    /// line endings.
    pub fn scene_json(&self) -> &str {
        &self.scene_json
    }

    pub fn scene_value(&self) -> &Value {
        &self.scene
    }

    /// The scene as a [`RawScene`], to restore with [`crate::restore::restore`].
    pub fn raw_scene(&self) -> Result<RawScene, FileError> {
        RawScene::from_value(self.scene.clone())
    }

    pub fn encoding(&self) -> DrawingEncoding {
        self.encoding
    }

    pub fn is_compressed(&self) -> bool {
        self.encoding == DrawingEncoding::CompressedJson
    }

    /// The YAML frontmatter between the `---` lines, if any, with the file's
    /// line endings.
    pub fn frontmatter(&self) -> Option<&str> {
        let header = self.header();
        let rest = header
            .strip_prefix("---\n")
            .or_else(|| header.strip_prefix("---\r\n"))?;
        let mut pos = 0;
        for line in rest.split_inclusive('\n') {
            if line.trim_end() == "---" {
                return Some(&rest[..pos]);
            }
            pos += line.len();
        }
        None
    }

    /// `excalidraw-plugin` in the frontmatter: `parsed` or `raw`.
    pub fn plugin_mode(&self) -> Option<&str> {
        self.frontmatter()?.lines().find_map(|l| {
            let v = l.strip_prefix("excalidraw-plugin:")?.trim();
            Some(v.trim_matches(|c| c == '"' || c == '\''))
        })
    }

    /// The markdown before the data section: frontmatter and notes, as in the
    /// file.
    pub fn header(&self) -> &str {
        &self.source[..self.data_start]
    }

    /// Text Elements entries in file order (raw text with links), excluding
    /// legacy link entries of non-text elements.
    pub fn text_elements(&self) -> Vec<&TextElementEntry> {
        let types = element_types(&self.scene);
        self.data
            .entries
            .iter()
            .filter(|e| types.get(e.id.as_str()).map_or(true, |&t| t == "text"))
            .collect()
    }

    /// The raw text the plugin keeps for a text element: its Text Elements
    /// entry, else its `rawText`, else its `text`.
    pub fn raw_text(&self, id: &str) -> Option<String> {
        if let Some(e) = self.text_elements().into_iter().rev().find(|e| e.id == id) {
            return Some(e.raw.clone());
        }
        let el = scene_elements(&self.scene)
            .iter()
            .find(|e| e.get("id").and_then(Value::as_str) == Some(id))?;
        str_prop(el, "rawText")
            .filter(|s| !s.is_empty())
            .or_else(|| str_prop(el, "text"))
            .map(str::to_owned)
    }

    /// Element links listed in the markdown (which take precedence over the
    /// drawing's `link` properties in the plugin).
    pub fn element_links(&self) -> &[ElementLink] {
        &self.data.links
    }

    /// Embedded Files entries.
    pub fn embedded_files(&self) -> &[EmbeddedFile] {
        &self.data.embedded_files
    }

    /// Write the file with `scene` as its drawing.
    ///
    /// Elements whose `version` and `versionNonce` are those of the file are
    /// written as the file had them; other elements as [`Element::to_json`].
    /// All elements are written, deleted ones included (as the plugin does
    /// for elements deleted while editing). appState keys keep the file's
    /// values unless the scene's differ from what restoring the file gives;
    /// `files` gains the scene's new or changed entries.
    pub fn to_markdown(&self, scene: &Scene, compress: bool) -> String {
        self.to_markdown_json(&self.scene_value_for(scene), compress)
    }

    /// Write the file with `scene_json` (a scene object) as its drawing.
    pub fn to_markdown_json(&self, scene_json: &Value, compress: bool) -> String {
        let mut scene = scene_json.clone();
        let (entries, links) = self.regenerate(&mut scene);

        let data_unchanged = self.data_unchanged(&entries, &links);
        let mut out = String::with_capacity(self.source.len());
        out.push_str(&self.source[..self.data_start]);
        if data_unchanged {
            out.push_str(&self.source[self.data_start..self.drawing_start]);
        } else {
            let mut section = String::new();
            self.write_data_section(&mut section, &entries, &links);
            self.push_generated(&mut out, &section);
        }

        let compress_unchanged = compress == self.is_compressed();
        if compress_unchanged && scene == self.scene {
            out.push_str(&self.source[self.drawing_start..self.drawing_end]);
        } else {
            let mut drawing = String::from("## Drawing\n");
            let json = scene_to_json_string(&scene);
            if compress {
                drawing.push_str("```compressed-json\n");
                drawing.push_str(&compress_drawing(&json));
                drawing.push('\n');
            } else {
                drawing.push_str("```json\n");
                drawing.push_str(&json);
                drawing.push('\n');
            }
            drawing.push_str("```\n");
            if self.drawing_closes_comment {
                drawing.push_str("%%");
            }
            self.push_generated(&mut out, &drawing);
        }
        if !data_unchanged && !self.data.has_open_fence && !self.drawing_closes_comment {
            // The regenerated data section opened a comment.
            out.push_str("%%");
        }
        out.push_str(&self.source[self.drawing_end..]);
        out
    }

    /// The scene JSON to store for `scene`, keeping what the file had where
    /// the scene did not change it.
    fn scene_value_for(&self, scene: &Scene) -> Value {
        let original: HashMap<&str, &Value> = scene_elements(&self.scene)
            .iter()
            .filter_map(|e| Some((e.get("id")?.as_str()?, e)))
            .collect();
        let unchanged = |el: &Element, orig: &Value| {
            orig.get("version").and_then(Value::as_i64) == Some(el.version)
                && orig.get("versionNonce").and_then(Value::as_i64) == Some(el.version_nonce)
                && orig
                    .get("isDeleted")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    == el.is_deleted
        };
        let elements: Vec<Value> = scene
            .elements
            .iter()
            .map(|el| match original.get(el.id.as_str()) {
                Some(orig) if unchanged(el, orig) => (*orig).clone(),
                _ => el.to_json(),
            })
            .collect();

        let mut top = match &self.scene {
            Value::Object(m) => m.clone(),
            _ => JsonMap::new(),
        };
        let orig_app_state = top
            .get("appState")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let restored = restore_app_state(&orig_app_state);
        let mut app_state = orig_app_state;
        for (k, v) in &scene.app_state {
            if restored.get(k) != Some(v) {
                app_state.insert(k.clone(), v.clone());
            }
        }
        let mut files = top
            .get("files")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let had_files = top.contains_key("files");
        for (k, v) in &scene.files {
            if files.get(k) != Some(v) {
                files.insert(k.clone(), v.clone());
            }
        }
        top.insert("elements".into(), Value::Array(elements));
        top.insert("appState".into(), Value::Object(app_state));
        if had_files || !files.is_empty() {
            top.insert("files".into(), Value::Object(files));
        }
        Value::Object(top)
    }

    /// Text Elements and Element Links entries for `scene`; syncs `rawText`
    /// of new and edited text elements in `scene`.
    fn regenerate(&self, scene: &mut Value) -> (Vec<TextElementEntry>, Vec<ElementLink>) {
        let orig_elements: HashMap<&str, &Value> = scene_elements(&self.scene)
            .iter()
            .filter_map(|e| Some((e.get("id")?.as_str()?, e)))
            .collect();
        let md_raw: HashMap<&str, &str> = self
            .data
            .entries
            .iter()
            .map(|e| (e.id.as_str(), e.raw.as_str()))
            .collect();
        let md_links: HashMap<&str, &str> = self
            .data
            .links
            .iter()
            .map(|l| (l.id.as_str(), l.link.as_str()))
            .collect();

        let mut texts: Vec<TextElementEntry> = Vec::new();
        let mut text_links: Vec<ElementLink> = Vec::new();
        let mut other_links: Vec<ElementLink> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut no_elements = Vec::new();
        let elements = scene
            .get_mut("elements")
            .and_then(Value::as_array_mut)
            .unwrap_or(&mut no_elements);
        for el in elements.iter_mut() {
            let Some(id) = str_prop(el, "id").map(str::to_owned) else {
                continue;
            };
            if el.get("isDeleted").and_then(Value::as_bool) == Some(true)
                || !seen.insert(id.clone())
            {
                continue;
            }
            let orig = orig_elements.get(id.as_str()).copied();
            let is_text = str_prop(el, "type") == Some("text");

            if is_text {
                let source_text = |e: &Value| {
                    str_prop(e, "originalText")
                        .or_else(|| str_prop(e, "text"))
                        .unwrap_or("")
                        .to_owned()
                };
                let current = source_text(el);
                let text_unchanged = orig.is_some_and(|o| {
                    str_prop(o, "type") == Some("text") && source_text(o) == current
                });
                let raw = if text_unchanged {
                    // Restoring drops `rawText` (upstream's cleanup of this
                    // plugin's property); put the file's back.
                    if let (Value::Object(m), Some(orig_raw)) =
                        (&mut *el, orig.and_then(|o| o.get("rawText")))
                    {
                        if !m.contains_key("rawText") {
                            m.insert("rawText".into(), orig_raw.clone());
                        }
                    }
                    md_raw
                        .get(id.as_str())
                        .map(|s| s.to_string())
                        .or_else(|| {
                            str_prop(el, "rawText")
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned)
                        })
                        .unwrap_or_else(|| str_prop(el, "text").unwrap_or("").to_owned())
                } else {
                    if let Value::Object(m) = el {
                        if m.get("rawText").and_then(Value::as_str) != Some(current.as_str()) {
                            m.insert("rawText".into(), Value::String(current.clone()));
                        }
                    }
                    current
                };
                texts.push(TextElementEntry {
                    id: id.clone(),
                    raw,
                });
            }

            let link = str_prop(el, "link").filter(|l| !l.is_empty());
            if let Some(link) = link {
                let link_unchanged = orig.is_some_and(|o| str_prop(o, "link") == Some(link));
                let md = md_links.get(id.as_str());
                if md.is_some() || !link_unchanged {
                    let link = match md {
                        Some(md) if link_unchanged => md.to_string(),
                        _ => link.to_owned(),
                    };
                    let entry = ElementLink { id, link };
                    if is_text {
                        text_links.push(entry);
                    } else {
                        other_links.push(entry);
                    }
                }
            }
        }

        // The file's order first, then new entries in z-order.
        let order: HashMap<&str, usize> = self
            .data
            .entries
            .iter()
            .enumerate()
            .rev()
            .map(|(k, e)| (e.id.as_str(), k))
            .collect();
        texts.sort_by_key(|t| order.get(t.id.as_str()).copied().unwrap_or(usize::MAX));
        let link_order: HashMap<&str, usize> = self
            .data
            .links
            .iter()
            .enumerate()
            .rev()
            .map(|(k, l)| (l.id.as_str(), k))
            .collect();
        other_links.sort_by_key(|l| link_order.get(l.id.as_str()).copied().unwrap_or(usize::MAX));
        let text_order: HashMap<&str, usize> = texts
            .iter()
            .enumerate()
            .map(|(k, t)| (t.id.as_str(), k))
            .collect();
        text_links.sort_by_key(|l| text_order.get(l.id.as_str()).copied().unwrap_or(usize::MAX));
        other_links.extend(text_links);
        (texts, other_links)
    }

    /// Append a regenerated part, written with LF, in the file's line ending.
    fn push_generated(&self, out: &mut String, s: &str) {
        if self.crlf {
            push_crlf(out, s);
        } else {
            out.push_str(s);
        }
    }

    fn data_unchanged(&self, texts: &[TextElementEntry], links: &[ElementLink]) -> bool {
        let types = element_types(&self.scene);
        let parsed_texts: Vec<&TextElementEntry> = self
            .data
            .entries
            .iter()
            .filter(|e| types.get(e.id.as_str()).map_or(true, |&t| t == "text"))
            .collect();
        if parsed_texts.len() != texts.len() || parsed_texts.iter().zip(texts).any(|(a, b)| *a != b)
        {
            return false;
        }
        let as_map = |ls: &[ElementLink]| -> HashMap<String, String> {
            ls.iter().map(|l| (l.id.clone(), l.link.clone())).collect()
        };
        as_map(&self.data.links) == as_map(links)
    }

    fn write_data_section(
        &self,
        out: &mut String,
        texts: &[TextElementEntry],
        links: &[ElementLink],
    ) {
        if self.data.commented_out {
            out.push_str("%%\n");
        }
        out.push_str("# Excalidraw Data\n\n## Text Elements\n");
        if self.data.dummy {
            out.push_str("\n^");
            out.push_str(DUMMY_ID);
            out.push_str("\n\n");
        }
        for t in texts {
            out.push_str(&t.raw);
            out.push_str(" ^");
            out.push_str(&t.id);
            out.push_str("\n\n");
        }
        if !links.is_empty() {
            out.push_str("## Element Links\n");
            for l in links {
                out.push_str(&l.id);
                out.push_str(": ");
                out.push_str(&l.link);
                out.push_str("\n\n");
            }
        }
        if let Some(files) = &self.data.embedded_files_text {
            out.push_str("## Embedded Files\n");
            out.push_str(files);
            out.push_str("\n\n");
        }
        if !self.data.commented_out {
            out.push_str("%%\n");
        }
    }
}

impl Default for ObsidianDocument {
    fn default() -> Self {
        Self::new()
    }
}

/// The content of a `compressed-json` block: `LZString.compressToBase64` in
/// lines of 256 chars separated by blank lines.
pub fn compress_drawing(json: &str) -> String {
    let compressed = lz_string::compress_to_base64(json);
    let lines: Vec<&str> = compressed
        .as_bytes()
        .chunks(COMPRESSED_LINE_LENGTH)
        .map(|c| std::str::from_utf8(c).expect("base64 is ASCII"))
        .collect();
    lines.join("\n\n")
}

fn str_prop<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// The drawing JSON as the plugin writes it: `JSON.stringify(scene, null,
/// "\t")`.
pub fn scene_to_json_string(value: &Value) -> String {
    // String values cannot contain raw newlines, so the leading spaces of
    // each line are exactly the indentation.
    let spaced = stringify(value, 1);
    let mut out = String::with_capacity(spaced.len());
    for (k, line) in spaced.split('\n').enumerate() {
        if k > 0 {
            out.push('\n');
        }
        let body = line.trim_start_matches(' ');
        for _ in 0..line.len() - body.len() {
            out.push('\t');
        }
        out.push_str(body);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_entries_match_plugin_rules() {
        let e = parse_text_entries("a ^12345678\n\nb\nc ^abcdefgh\nno ^short\nx ^ABCDEFGH\n");
        let got: Vec<(&str, &str)> = e.iter().map(|e| (e.id.as_str(), e.raw.as_str())).collect();
        assert_eq!(
            got,
            vec![
                ("12345678", "a"),
                ("abcdefgh", "b\nc"),
                ("ABCDEFGH", "no ^short\nx")
            ]
        );
        // The id is 8 UTF-16 units and must be followed by a newline.
        assert!(parse_text_entries("a ^1234567\n").is_empty());
        assert!(parse_text_entries("a ^123456789\n").is_empty());
        assert!(parse_text_entries("a ^12345678").is_empty());
    }

    #[test]
    fn legacy_text_link() {
        let (raw, link) = take_legacy_text_link("%%***>>>text element-link:[[Note]]<<<***%%Hello");
        assert_eq!(raw, "Hello");
        assert_eq!(link.as_deref(), Some("[[Note]]"));
    }

    #[test]
    fn embedded_files() {
        let f = parse_embedded_files(
            "abc: [[img.png]]\n\ndef: ![[doc.pdf#page=2]] {\"#000\":\"#fff\"}\n\nghi: https://x.y/z.svg\n\njkl: $$a\nb$$\n\nmno: something\n",
        );
        assert_eq!(f.len(), 5);
        assert_eq!(
            f[1].source,
            EmbeddedFileSource::Vault {
                link: "doc.pdf#page=2".into(),
                color_map: Some("{\"#000\":\"#fff\"}".into())
            }
        );
        assert_eq!(
            f[2].source,
            EmbeddedFileSource::Url("https://x.y/z.svg".into())
        );
        assert_eq!(f[3].source, EmbeddedFileSource::Latex("a\nb".into()));
        assert_eq!(f[4].source, EmbeddedFileSource::Other("something".into()));
    }

    #[test]
    fn line_endings_are_normalized() {
        let n = Normalized::new("a\r\nb\rc\nd\r\n\r");
        assert_eq!(n.text, "a\nb\rc\nd\n\n");
        assert_eq!(n.crlf_at, vec![1, 7]);
        // Offsets at a former CRLF map to its CR.
        let source = "a\r\nb\rc\nd\r\n\r";
        let pairs = [
            (0, 0),
            (1, 1),
            (2, 3),
            (3, 4),
            (5, 6),
            (6, 7),
            (7, 8),
            (8, 10),
            (9, 11),
        ];
        for (i, want) in pairs {
            assert_eq!(n.source_offset(i), want, "{i}");
            assert_eq!(Normalized::new(&source[want..]).text, &n.text[i..], "{i}");
        }
        assert!(n.prefers_crlf());
        assert!(!Normalized::new("a\nb\r\nc\n").prefers_crlf());
        assert!(Normalized::new("a\r\nb\nc").prefers_crlf());
        assert!(!Normalized::new("a\nb\r\nc").prefers_crlf());
        assert!(matches!(Normalized::new("a\nb").text, Cow::Borrowed(_)));

        let mut out = String::new();
        push_crlf(&mut out, "a\nb\r\nc\n");
        assert_eq!(out, "a\r\nb\r\nc\r\n");
    }

    #[test]
    fn tabs() {
        let v = serde_json::json!({"a": [1, {"b": "x  y"}]});
        assert_eq!(
            scene_to_json_string(&v),
            "{\n\t\"a\": [\n\t\t1,\n\t\t{\n\t\t\t\"b\": \"x  y\"\n\t\t}\n\t]\n}"
        );
    }
}
