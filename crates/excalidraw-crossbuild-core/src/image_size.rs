//! What inserting an image needs from the file itself, without decoding it:
//! its actual type (`getActualMimeTypeFromImage`, `normalizeFile`,
//! `packages/excalidraw/data/blob.ts`), the SVG markup fix-up
//! (`normalizeSVG`, `packages/element/src/image.ts`), and the natural size
//! a browser gives the decoded image (`HTMLImageElement.naturalWidth` /
//! `naturalHeight`), read from the file's header.
//!
//! The headers are parsed by hand: PNG (`IHDR`), JPEG (`SOFn`, with the
//! EXIF orientation), GIF (logical screen), WebP (`VP8 `, `VP8L`, `VP8X`),
//! BMP, and SVG (the root element's `width`/`height`, after
//! `normalizeSVG`).

/// `DEFAULT_IMAGE_OPTIONS.maxWidthOrHeight` (`packages/excalidraw/appState.ts`):
/// upstream scales inserted raster images down to fit it
/// (`resizeImageFile`, `data/blob.ts`).
pub const DEFAULT_MAX_WIDTH_OR_HEIGHT: f64 = 1440.0;

/// `DEFAULT_IMAGE_OPTIONS.maxFileSizeBytes` (`packages/excalidraw/appState.ts`):
/// inserting a larger file (after resizing) fails with `errors.fileTooBig`.
pub const DEFAULT_MAX_FILE_SIZE_BYTES: usize = 4 * 1024 * 1024;

/// `MIME_TYPES` entries for images (`packages/common/src/constants.ts`).
pub mod mime {
    pub const SVG: &str = "image/svg+xml";
    pub const PNG: &str = "image/png";
    pub const JPG: &str = "image/jpeg";
    pub const GIF: &str = "image/gif";
    pub const WEBP: &str = "image/webp";
    pub const BMP: &str = "image/bmp";
    pub const ICO: &str = "image/x-icon";
    pub const AVIF: &str = "image/avif";
    pub const JFIF: &str = "image/jfif";
}

/// `Object.values(IMAGE_MIME_TYPES)` (`packages/common/src/constants.ts`).
pub const IMAGE_MIME_TYPES: &[&str] = &[
    mime::SVG,
    mime::PNG,
    mime::JPG,
    mime::GIF,
    mime::WEBP,
    mime::BMP,
    mime::ICO,
    mime::AVIF,
    mime::JFIF,
];

/// Why an image file can't be inserted.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ImageError {
    /// Not one of [`IMAGE_MIME_TYPES`] (`errors.unsupportedFileType`), or
    /// one whose size we can't read (BMP and SVG aside, only the types
    /// browsers sniff: PNG, JPEG, GIF, WebP).
    #[error("unsupported image type: {mime_type}")]
    Unsupported { mime_type: String },
    /// The data isn't a valid image of its type
    /// (`errors.imageInsertError`, `errors.svgImageInsertError`).
    #[error("invalid {mime_type} image: {reason}")]
    Invalid { mime_type: String, reason: String },
    /// Larger than the limit (`errors.fileTooBig`).
    #[error("file too big: {size} bytes, the maximum is {max_size} bytes")]
    TooBig { size: usize, max_size: usize },
}

fn invalid(mime_type: &str, reason: impl Into<String>) -> ImageError {
    ImageError::Invalid {
        mime_type: mime_type.to_owned(),
        reason: reason.into(),
    }
}

/// `isSupportedImageFileType(type)` (`data/blob.ts`).
pub fn is_supported_image_file_type(mime_type: &str) -> bool {
    IMAGE_MIME_TYPES.contains(&mime_type)
}

/// The type `getActualMimeTypeFromImage` (`data/blob.ts`) reads from the
/// leading bytes: PNG, JPEG, GIF89a or lossy WebP (`VP8 `), else `None`
/// (upstream then keeps the file's own type).
pub fn get_actual_mime_type_from_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]) {
        Some(mime::PNG)
    } else if bytes.starts_with(&[255, 216, 255]) {
        Some(mime::JPG)
    } else if bytes.starts_with(b"GIF89a") {
        Some(mime::GIF)
    } else if bytes.len() >= 15 && bytes.starts_with(b"RIFF") && &bytes[8..15] == b"WEBPVP8" {
        // `/^82 73 70 70 \d+ \d+ \d+ \d+ 87 69 66 80 86 80 56\b/`
        Some(mime::WEBP)
    } else {
        None
    }
}

/// The type `normalizeFile` (`data/blob.ts`) gives an image file: the type
/// read from its bytes when it has one, else its own.
pub fn normalize_image_mime_type(mime_type: &str, bytes: &[u8]) -> String {
    if mime_type.is_empty() || mime_type.starts_with("image/") {
        if let Some(actual) = get_actual_mime_type_from_image(bytes) {
            return actual.to_owned();
        }
    }
    mime_type.to_owned()
}

/// An image's size in CSS pixels, as the browser reports it once decoded
/// (`naturalWidth`, `naturalHeight`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NaturalSize {
    pub width: f64,
    pub height: f64,
}

/// The natural size of an image of type `mime_type` (as
/// [`normalize_image_mime_type`] gives it). Raster images are recognized by
/// their bytes, as browsers decode them whatever their declared type; SVG
/// must be declared, and be normalized first ([`normalize_svg`]) for the
/// size to be the one upstream's browser sees.
///
/// DEVIATION: ICO and AVIF (which upstream accepts when the browser can
/// decode them) are not supported. A JPEG's EXIF orientation swaps the
/// sides as browsers do (`image-orientation: from-image`), but its EXIF
/// resolution (Chrome's density-corrected size) is ignored.
pub fn get_image_natural_size(mime_type: &str, bytes: &[u8]) -> Result<NaturalSize, ImageError> {
    if !is_supported_image_file_type(mime_type) {
        return Err(ImageError::Unsupported {
            mime_type: mime_type.to_owned(),
        });
    }
    let size = if bytes.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]) {
        png_size(bytes)
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        jpeg_size(bytes)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        gif_size(bytes)
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        webp_size(bytes)
    } else if bytes.starts_with(b"BM") {
        bmp_size(bytes)
    } else if mime_type == mime::SVG {
        let text = String::from_utf8_lossy(bytes);
        svg_size(&text)
    } else if matches!(mime_type, mime::ICO | mime::AVIF) {
        return Err(ImageError::Unsupported {
            mime_type: mime_type.to_owned(),
        });
    } else {
        Err("not a PNG, JPEG, GIF, WebP or BMP image".to_owned())
    };
    let (width, height) = size.map_err(|reason| invalid(mime_type, reason))?;
    if !(width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite()) {
        return Err(invalid(mime_type, "the image has no size"));
    }
    Ok(NaturalSize { width, height })
}

type SizeResult = Result<(f64, f64), String>;

fn truncated() -> String {
    "truncated header".to_owned()
}

fn u16_be(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes(
        b.get(at..at + 2)?.try_into().ok()?,
    )))
}

fn u16_le(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes(
        b.get(at..at + 2)?.try_into().ok()?,
    )))
}

fn u32_be(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u32_le(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u24_le(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 3)?;
    Some(u32::from(s[0]) | (u32::from(s[1]) << 8) | (u32::from(s[2]) << 16))
}

/// PNG: the `IHDR` chunk comes first.
fn png_size(b: &[u8]) -> SizeResult {
    if b.get(12..16) != Some(b"IHDR") {
        return Err("no IHDR chunk".into());
    }
    let w = u32_be(b, 16).ok_or_else(truncated)?;
    let h = u32_be(b, 20).ok_or_else(truncated)?;
    Ok((f64::from(w), f64::from(h)))
}

/// GIF: the logical screen size.
fn gif_size(b: &[u8]) -> SizeResult {
    let w = u16_le(b, 6).ok_or_else(truncated)?;
    let h = u16_le(b, 8).ok_or_else(truncated)?;
    Ok((f64::from(w), f64::from(h)))
}

/// WebP: the canvas of an extended file (`VP8X`), else the size in the
/// lossy (`VP8 `) or lossless (`VP8L`) bitstream header.
fn webp_size(b: &[u8]) -> SizeResult {
    match b.get(12..16) {
        Some(b"VP8 ") => {
            // frame tag (3 bytes), start code 9d 01 2a, then 14-bit sizes
            if b.get(23..26) != Some(&[0x9d, 0x01, 0x2a]) {
                return Err("bad VP8 start code".into());
            }
            let w = u16_le(b, 26).ok_or_else(truncated)? & 0x3fff;
            let h = u16_le(b, 28).ok_or_else(truncated)? & 0x3fff;
            Ok((f64::from(w), f64::from(h)))
        }
        Some(b"VP8L") => {
            if b.get(20) != Some(&0x2f) {
                return Err("bad VP8L signature".into());
            }
            let bits = u32_le(b, 21).ok_or_else(truncated)?;
            let w = (bits & 0x3fff) + 1;
            let h = ((bits >> 14) & 0x3fff) + 1;
            Ok((f64::from(w), f64::from(h)))
        }
        Some(b"VP8X") => {
            let w = u24_le(b, 24).ok_or_else(truncated)? + 1;
            let h = u24_le(b, 27).ok_or_else(truncated)? + 1;
            Ok((f64::from(w), f64::from(h)))
        }
        _ => Err("unknown WebP chunk".into()),
    }
}

/// BMP: the DIB header (a negative height is a top-down bitmap).
fn bmp_size(b: &[u8]) -> SizeResult {
    let header_size = u32_le(b, 14).ok_or_else(truncated)?;
    if header_size == 12 {
        // BITMAPCOREHEADER
        let w = u16_le(b, 18).ok_or_else(truncated)?;
        let h = u16_le(b, 20).ok_or_else(truncated)?;
        return Ok((f64::from(w), f64::from(h)));
    }
    let w = u32_le(b, 18).ok_or_else(truncated)? as i32;
    let h = u32_le(b, 22).ok_or_else(truncated)? as i32;
    Ok((f64::from(w).abs(), f64::from(h).abs()))
}

/// JPEG: the first start-of-frame marker's size, sides swapped when the
/// EXIF orientation (in `APP1`, before the frame) turns the image.
fn jpeg_size(b: &[u8]) -> SizeResult {
    let mut at = 2;
    let mut orientation = 1;
    loop {
        // markers start with 0xFF, possibly padded with more of them
        if b.get(at) != Some(&0xFF) {
            return Err("no frame header".into());
        }
        while b.get(at) == Some(&0xFF) {
            at += 1;
        }
        let marker = *b.get(at).ok_or_else(truncated)?;
        at += 1;
        // markers without a length: TEM, RSTn, SOI
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            // EOI, or the scan started without a frame header
            return Err("no frame header".into());
        }
        let len = u16_be(b, at).ok_or_else(truncated)? as usize;
        if len < 2 {
            return Err("bad segment length".into());
        }
        let segment = b.get(at + 2..at + len);
        match marker {
            0xE1 => {
                if let Some(o) = segment.and_then(exif_orientation) {
                    orientation = o;
                }
            }
            // SOF0..SOF15, except DHT (C4), JPG (C8) and DAC (CC)
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                let h = u16_be(b, at + 3).ok_or_else(truncated)?;
                let w = u16_be(b, at + 5).ok_or_else(truncated)?;
                let (w, h) = (f64::from(w), f64::from(h));
                // orientations 5 to 8 turn the image by 90°
                return Ok(if (5..=8).contains(&orientation) {
                    (h, w)
                } else {
                    (w, h)
                });
            }
            _ => {}
        }
        at += len;
    }
}

/// The `Orientation` tag (0x0112) of an `APP1` EXIF segment's first IFD.
fn exif_orientation(segment: &[u8]) -> Option<u32> {
    let tiff = segment.strip_prefix(b"Exif\0\0")?;
    let le = match tiff.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |at: usize| {
        if le {
            u16_le(tiff, at)
        } else {
            u16_be(tiff, at)
        }
    };
    let u32_at = |at: usize| {
        if le {
            u32_le(tiff, at)
        } else {
            u32_be(tiff, at)
        }
    };
    if u16_at(2)? != 42 {
        return None;
    }
    let ifd = u32_at(4)? as usize;
    let count = u16_at(ifd)? as usize;
    (0..count).find_map(|i| {
        let entry = ifd + 2 + i * 12;
        // tag 0x0112, type SHORT
        (u16_at(entry)? == 0x0112 && u16_at(entry + 2)? == 3).then(|| u16_at(entry + 8))?
    })
}

// ---------------------------------------------------------------------------
// SVG
// ---------------------------------------------------------------------------

/// `SVG_NS` (`packages/common/src/constants.ts`).
const SVG_NS: &str = "http://www.w3.org/2000/svg";

/// One attribute of a start tag: its name, value, and where the value is
/// (between the quotes) in the markup.
struct Attribute<'a> {
    name: &'a str,
    value: &'a str,
    value_span: (usize, usize),
}

/// The root `<svg>` element of `markup`: where it starts, where its
/// attributes end (before `>` or `/>`), its attributes, and where the
/// element ends.
struct SvgRoot<'a> {
    start: usize,
    attributes_end: usize,
    attributes: Vec<Attribute<'a>>,
    end: usize,
}

impl SvgRoot<'_> {
    fn get(&self, name: &str) -> Option<&Attribute<'_>> {
        self.attributes.iter().find(|a| a.name == name)
    }
}

/// Finds the root `<svg>` element, skipping the prolog, comments, doctype
/// and processing instructions before it.
fn find_svg_root(markup: &str) -> Result<SvgRoot<'_>, String> {
    let bytes = markup.as_bytes();
    let mut at = 0;
    let start = loop {
        let lt = markup[at..].find('<').ok_or("no <svg> element")? + at;
        let rest = &markup[lt..];
        if rest.starts_with("<!--") {
            at = lt + rest.find("-->").ok_or("unterminated comment")? + 3;
        } else if rest.starts_with("<?") {
            at = lt
                + rest
                    .find("?>")
                    .ok_or("unterminated processing instruction")?
                + 2;
        } else if rest.starts_with("<!") {
            at = skip_doctype(markup, lt)?;
        } else if rest.starts_with("<svg")
            && matches!(
                bytes.get(lt + 4),
                Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')
            )
        {
            break lt;
        } else {
            return Err("the root element is not <svg>".into());
        }
    };
    // the start tag's attributes
    let mut at = start + 4;
    let mut attributes = Vec::new();
    let is_space = |c: u8| matches!(c, b' ' | b'\t' | b'\r' | b'\n');
    let attributes_end;
    let self_closing;
    loop {
        while bytes.get(at).copied().is_some_and(is_space) {
            at += 1;
        }
        match bytes.get(at) {
            None => return Err("unterminated <svg> tag".into()),
            Some(b'>') => {
                attributes_end = at;
                self_closing = false;
                break;
            }
            Some(b'/') if bytes.get(at + 1) == Some(&b'>') => {
                attributes_end = at;
                self_closing = true;
                break;
            }
            _ => {}
        }
        let name_start = at;
        while bytes
            .get(at)
            .is_some_and(|&c| !is_space(c) && !matches!(c, b'=' | b'>' | b'/'))
        {
            at += 1;
        }
        if at == name_start {
            return Err("malformed <svg> tag".into());
        }
        let name = &markup[name_start..at];
        while bytes.get(at).copied().is_some_and(is_space) {
            at += 1;
        }
        if bytes.get(at) != Some(&b'=') {
            return Err(format!("attribute {name} has no value"));
        }
        at += 1;
        while bytes.get(at).copied().is_some_and(is_space) {
            at += 1;
        }
        let quote = match bytes.get(at) {
            Some(&q @ (b'"' | b'\'')) => q,
            _ => return Err(format!("attribute {name} is not quoted")),
        };
        let value_start = at + 1;
        let value_end = markup[value_start..]
            .find(quote as char)
            .ok_or("unterminated attribute value")?
            + value_start;
        attributes.push(Attribute {
            name,
            value: &markup[value_start..value_end],
            value_span: (value_start, value_end),
        });
        at = value_end + 1;
    }
    let end = if self_closing {
        attributes_end + 2
    } else {
        let close = markup.rfind("</svg").ok_or("no </svg> end tag")?;
        close + markup[close..].find('>').ok_or("unterminated </svg> tag")? + 1
    };
    if end <= attributes_end {
        return Err("no </svg> end tag".into());
    }
    Ok(SvgRoot {
        start,
        attributes_end,
        attributes,
        end,
    })
}

/// The end of a `<!DOCTYPE ...>` starting at `at`, with its internal
/// subset in brackets.
fn skip_doctype(markup: &str, at: usize) -> Result<usize, String> {
    let mut depth = 0;
    for (i, c) in markup[at..].char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            '>' if depth <= 0 => return Ok(at + i + 1),
            _ => {}
        }
    }
    Err("unterminated doctype".into())
}

/// The `width` and `height` of `/\d+ +\d+ +(\d+(?:\.\d+)?) +(\d+(?:\.\d+)?)/`
/// matched anywhere in `view_box`, as `normalizeSVG` reads them.
fn view_box_size(view_box: &str) -> Option<(&str, &str)> {
    let b = view_box.as_bytes();
    let digits = |mut at: usize| {
        let start = at;
        while b.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        (at > start).then_some(at)
    };
    let spaces = |mut at: usize| {
        let start = at;
        while b.get(at) == Some(&b' ') {
            at += 1;
        }
        (at > start).then_some(at)
    };
    // `\d+(?:\.\d+)?`, greedy
    let number = |at: usize| {
        let end = digits(at)?;
        Some(match b.get(end) {
            Some(b'.') => digits(end + 1).unwrap_or(end),
            _ => end,
        })
    };
    // a greedy digit run never leaves digits a shorter run could use
    // before ` +`, so no backtracking is needed
    (0..b.len()).find_map(|start| {
        let at = spaces(digits(start)?)?;
        let at = spaces(digits(at)?)?;
        let w_end = number(at)?;
        let h_start = spaces(w_end)?;
        let h_end = number(h_start)?;
        Some((&view_box[at..w_end], &view_box[h_start..h_end]))
    })
}

/// `normalizeSVG(SVGString)` (`packages/element/src/image.ts`): the root
/// `<svg>` gets an `xmlns`, a `width` and `height` (`%` and `auto` don't
/// count; missing ones come from the `viewBox`, else 50) and a `viewBox`,
/// so the image has a size wherever it's drawn. Returns the root element's
/// markup (`svg.outerHTML`).
///
/// DEVIATION: upstream parses the markup into a DOM and serializes the
/// root element again; we rewrite only its start tag and keep the rest of
/// the markup as it was, so the bytes (and the file id hashed from them)
/// can differ from upstream's wherever its serializer rewrites markup
/// (quotes, entities, namespaces, empty elements). Markup that a DOM parser
/// would reject is not always rejected here.
pub fn normalize_svg(svg_string: &str) -> Result<String, ImageError> {
    let root = find_svg_root(svg_string).map_err(|reason| invalid(mime::SVG, reason))?;
    let attr = |name: &str| root.get(name).map(|a| a.value);
    // `%` and `auto` don't count, nor does an empty value (falsy)
    fn usable(v: Option<&str>) -> Option<&str> {
        v.filter(|v| !(v.is_empty() || v.contains('%') || *v == "auto"))
    }

    let mut width = usable(attr("width"));
    let mut height = usable(attr("height"));
    let view_box = attr("viewBox").filter(|v| !v.is_empty());

    // `(name, value)` set with `setAttribute`, in its order
    let mut set: Vec<(&str, String)> = Vec::new();
    if attr("xmlns").is_none() {
        set.push(("xmlns", SVG_NS.to_owned()));
    }
    if width.is_none() || height.is_none() {
        let mut w = width.unwrap_or("50");
        let mut h = height.unwrap_or("50");
        if let Some((vw, vh)) = view_box.and_then(view_box_size) {
            (w, h) = (vw, vh);
        }
        (width, height) = (Some(w), Some(h));
        set.push(("width", w.to_owned()));
        set.push(("height", h.to_owned()));
    }
    if view_box.is_none() {
        let (w, h) = (width.unwrap_or("50"), height.unwrap_or("50"));
        set.push(("viewBox", format!("0 0 {w} {h}")));
    }

    // an existing attribute changes in place, a new one goes last
    let mut replaced: Vec<(usize, usize, String)> = Vec::new();
    let mut appended = String::new();
    for (name, value) in set {
        match root.get(name) {
            Some(a) => replaced.push((a.value_span.0, a.value_span.1, escape_attr(&value))),
            None => {
                appended.push_str(&format!(" {name}=\"{}\"", escape_attr(&value)));
            }
        }
    }
    replaced.sort_by_key(|r| r.0);
    let mut out = String::with_capacity(root.end - root.start + appended.len());
    let mut at = root.start;
    for (start, end, value) in replaced {
        out.push_str(&svg_string[at..start]);
        out.push_str(&value);
        at = end;
    }
    out.push_str(&svg_string[at..root.attributes_end]);
    out.push_str(&appended);
    out.push_str(&svg_string[root.attributes_end..root.end]);
    Ok(out)
}

fn escape_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

/// The natural size of a normalized SVG: its root's `width` and `height`.
fn svg_size(markup: &str) -> SizeResult {
    let root = find_svg_root(markup)?;
    let length = |name: &str| {
        let value = root
            .get(name)
            .map(|a| a.value)
            .ok_or_else(|| format!("no {name}"))?;
        css_length_px(value).ok_or_else(|| format!("{name} {value:?} is not a length"))
    };
    // DEVIATION: `naturalWidth`/`naturalHeight` are whole pixels; how a
    // browser rounds a fractional SVG size is not specified, we round
    let w = crate::rough::jsmath::round(length("width")?);
    let h = crate::rough::jsmath::round(length("height")?);
    Ok((w, h))
}

/// An absolute CSS length (`12`, `12px`, `1in`, `2.5cm`, ...) in pixels.
/// Font-relative units count with the 16px default font.
fn css_length_px(value: &str) -> Option<f64> {
    let value = value.trim();
    let split = value
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '+' | '-' | 'e' | 'E')))
        .unwrap_or(value.len());
    // an exponent's `e` may have been taken for the unit's (`em`, `ex`)
    let (mut number, mut unit) = value.split_at(split);
    if number.ends_with(['e', 'E']) && !unit.is_empty() {
        (number, unit) = value.split_at(split - 1);
    }
    let n: f64 = number.parse().ok()?;
    let scale = match unit.to_ascii_lowercase().as_str() {
        "" | "px" => 1.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "q" => 96.0 / 101.6,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "em" | "rem" => 16.0,
        "ex" => 8.0,
        _ => return None,
    };
    Some(n * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG's signature and `IHDR`.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut b = vec![137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13];
        b.extend_from_slice(b"IHDR");
        b.extend_from_slice(&width.to_be_bytes());
        b.extend_from_slice(&height.to_be_bytes());
        b.extend_from_slice(&[8, 6, 0, 0, 0]);
        b.extend_from_slice(&[0, 0, 0, 0]); // CRC, not checked
        b
    }

    /// A JPEG's SOI, an optional EXIF `APP1` with an orientation, a DQT
    /// segment, and `SOF0`.
    fn jpeg(width: u16, height: u16, orientation: Option<u16>, big_endian: bool) -> Vec<u8> {
        let mut b = vec![0xFF, 0xD8];
        if let Some(o) = orientation {
            let mut tiff: Vec<u8> = Vec::new();
            let u16b = |v: u16| {
                if big_endian {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                }
            };
            let u32b = |v: u32| {
                if big_endian {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                }
            };
            tiff.extend_from_slice(if big_endian { b"MM" } else { b"II" });
            tiff.extend_from_slice(&u16b(42));
            tiff.extend_from_slice(&u32b(8));
            tiff.extend_from_slice(&u16b(2)); // two entries
                                              // ImageDescription (ASCII), before the orientation
            tiff.extend_from_slice(&u16b(0x010E));
            tiff.extend_from_slice(&u16b(2));
            tiff.extend_from_slice(&u32b(4));
            tiff.extend_from_slice(b"abc\0");
            tiff.extend_from_slice(&u16b(0x0112));
            tiff.extend_from_slice(&u16b(3));
            tiff.extend_from_slice(&u32b(1));
            tiff.extend_from_slice(&u16b(o));
            tiff.extend_from_slice(&[0, 0]);
            tiff.extend_from_slice(&u32b(0)); // next IFD
            let mut app1 = b"Exif\0\0".to_vec();
            app1.extend_from_slice(&tiff);
            b.extend_from_slice(&[0xFF, 0xE1]);
            b.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
            b.extend_from_slice(&app1);
        }
        // DQT with a dummy table
        b.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x04, 0x00, 0x01]);
        // SOF0: length 11, precision 8, height, width, 1 component
        b.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 0x08]);
        b.extend_from_slice(&height.to_be_bytes());
        b.extend_from_slice(&width.to_be_bytes());
        b.extend_from_slice(&[0x01, 0x01, 0x11, 0x00]);
        b.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02]);
        b
    }

    fn size(mime_type: &str, bytes: &[u8]) -> (f64, f64) {
        let s = get_image_natural_size(mime_type, bytes).unwrap();
        (s.width, s.height)
    }

    #[test]
    fn png_size_from_ihdr() {
        assert_eq!(size(mime::PNG, &png(640, 480)), (640.0, 480.0));
        // decoded by content, whatever the declared type
        assert_eq!(size(mime::JPG, &png(3, 7)), (3.0, 7.0));
        let mut bad = png(1, 1);
        bad[12..16].copy_from_slice(b"IDAT");
        assert!(matches!(
            get_image_natural_size(mime::PNG, &bad),
            Err(ImageError::Invalid { .. })
        ));
        assert!(get_image_natural_size(mime::PNG, &png(1, 1)[..20]).is_err());
        assert!(get_image_natural_size(mime::PNG, &png(0, 10)).is_err());
    }

    #[test]
    fn jpeg_size_from_sof() {
        assert_eq!(
            size(mime::JPG, &jpeg(800, 600, None, false)),
            (800.0, 600.0)
        );
        assert_eq!(
            size(mime::JPG, &jpeg(800, 600, Some(1), false)),
            (800.0, 600.0)
        );
        assert_eq!(
            size(mime::JPG, &jpeg(800, 600, Some(3), true)),
            (800.0, 600.0)
        );
        // a portrait photo stored sideways (orientation 6, "rotate 90 CW")
        assert_eq!(
            size(mime::JPG, &jpeg(800, 600, Some(6), false)),
            (600.0, 800.0)
        );
        assert_eq!(
            size(mime::JPG, &jpeg(800, 600, Some(8), true)),
            (600.0, 800.0)
        );
        // padding 0xFF bytes before a marker
        let mut padded = jpeg(10, 20, None, false);
        padded.insert(2, 0xFF);
        assert_eq!(size(mime::JPG, &padded), (10.0, 20.0));
        // a scan without a frame
        let no_frame = [0xFF, 0xD8, 0xFF, 0xDA, 0x00, 0x02];
        assert!(get_image_natural_size(mime::JPG, &no_frame).is_err());
        assert!(get_image_natural_size(mime::JPG, &[0xFF, 0xD8, 0xFF]).is_err());
    }

    #[test]
    fn gif_webp_bmp_sizes() {
        let mut gif = b"GIF89a".to_vec();
        gif.extend_from_slice(&[0x2C, 0x01, 0x96, 0x00, 0xF7, 0, 0]);
        assert_eq!(size(mime::GIF, &gif), (300.0, 150.0));
        gif[4] = b'7';
        assert_eq!(size(mime::GIF, &gif), (300.0, 150.0));

        let riff = |chunk: &[u8], data: &[u8]| {
            let mut b = b"RIFF\0\0\0\0WEBP".to_vec();
            b.extend_from_slice(chunk);
            b.extend_from_slice(&(data.len() as u32).to_le_bytes());
            b.extend_from_slice(data);
            b
        };
        // lossy: frame tag, start code, 14-bit sizes (with scale bits set)
        let mut vp8 = vec![0x30, 0x01, 0x00, 0x9d, 0x01, 0x2a];
        vp8.extend_from_slice(&(400u16 | 0x4000).to_le_bytes());
        vp8.extend_from_slice(&(300u16 | 0x8000).to_le_bytes());
        assert_eq!(size(mime::WEBP, &riff(b"VP8 ", &vp8)), (400.0, 300.0));
        // lossless: 0x2f, then (w-1) | (h-1) << 14
        let bits: u32 = 99 | (49 << 14);
        let mut vp8l = vec![0x2f];
        vp8l.extend_from_slice(&bits.to_le_bytes());
        assert_eq!(size(mime::WEBP, &riff(b"VP8L", &vp8l)), (100.0, 50.0));
        // extended: flags, reserved, 24-bit (w-1), (h-1)
        let mut vp8x = vec![0x10, 0, 0, 0];
        vp8x.extend_from_slice(&[0xFF, 0x0F, 0x00]); // 4095 → 4096
        vp8x.extend_from_slice(&[0x01, 0x00, 0x00]); // 1 → 2
        assert_eq!(size(mime::WEBP, &riff(b"VP8X", &vp8x)), (4096.0, 2.0));
        assert!(get_image_natural_size(mime::WEBP, &riff(b"ALPH", &[0; 10])).is_err());

        let mut bmp = b"BM".to_vec();
        bmp.extend_from_slice(&[0; 12]);
        bmp.extend_from_slice(&40u32.to_le_bytes());
        bmp.extend_from_slice(&20i32.to_le_bytes());
        bmp.extend_from_slice(&(-10i32).to_le_bytes());
        assert_eq!(size(mime::BMP, &bmp), (20.0, 10.0));
    }

    #[test]
    fn unsupported_and_undecodable() {
        assert_eq!(
            get_image_natural_size("application/pdf", b"%PDF-1.7"),
            Err(ImageError::Unsupported {
                mime_type: "application/pdf".into()
            })
        );
        assert!(matches!(
            get_image_natural_size(mime::AVIF, b"\0\0\0\x20ftypavif"),
            Err(ImageError::Unsupported { .. })
        ));
        assert!(matches!(
            get_image_natural_size(mime::PNG, b"not an image"),
            Err(ImageError::Invalid { .. })
        ));
        assert!(get_image_natural_size(mime::PNG, b"").is_err());
    }

    #[test]
    fn mime_type_from_leading_bytes() {
        assert_eq!(normalize_image_mime_type(mime::JPG, &png(1, 1)), mime::PNG);
        assert_eq!(
            normalize_image_mime_type("", &jpeg(1, 1, None, false)),
            mime::JPG
        );
        // GIF87a isn't sniffed upstream
        assert_eq!(
            normalize_image_mime_type(mime::PNG, b"GIF87a...."),
            mime::PNG
        );
        assert_eq!(
            normalize_image_mime_type(mime::PNG, b"GIF89a...."),
            mime::GIF
        );
        assert_eq!(
            normalize_image_mime_type(mime::PNG, b"RIFF\x01\x02\x03\x04WEBPVP8 "),
            mime::WEBP
        );
        assert_eq!(normalize_image_mime_type(mime::SVG, b"<svg/>"), mime::SVG);
        // not an image type: kept
        assert_eq!(
            normalize_image_mime_type("text/plain", &png(1, 1)),
            "text/plain"
        );
    }

    fn svg_natural(markup: &str) -> (f64, f64) {
        let normalized = normalize_svg(markup).unwrap();
        size(mime::SVG, normalized.as_bytes())
    }

    #[test]
    fn normalize_svg_sets_missing_sizes() {
        // complete: unchanged, the prolog dropped (`outerHTML`)
        let full = r#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80" viewBox="0 0 12 8"><rect/></svg>"#;
        assert_eq!(
            normalize_svg(&format!("<?xml version=\"1.0\"?>\n<!-- c -->\n{full}\n")).unwrap(),
            full
        );
        assert_eq!(svg_natural(full), (120.0, 80.0));

        // from the viewBox, which also wins over a lone width
        assert_eq!(
            normalize_svg(r#"<svg viewBox="0 0 300 150.5"><g/></svg>"#).unwrap(),
            r#"<svg viewBox="0 0 300 150.5" xmlns="http://www.w3.org/2000/svg" width="300" height="150.5"><g/></svg>"#
        );
        assert_eq!(
            svg_natural(r#"<svg width="10" viewBox="0 0 30 20"/>"#),
            (30.0, 20.0)
        );
        // % and auto don't count, and change in place
        assert_eq!(
            normalize_svg(
                r#"<svg width="100%" height='auto' xmlns="http://www.w3.org/2000/svg"></svg>"#
            )
            .unwrap(),
            r#"<svg width="50" height='50' xmlns="http://www.w3.org/2000/svg" viewBox="0 0 50 50"></svg>"#
        );
        // nothing at all: 50 × 50
        assert_eq!(
            normalize_svg("<svg/>").unwrap(),
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="50" height="50" viewBox="0 0 50 50"/>"#
        );
        // a viewBox the pattern doesn't match (negative origin matches from
        // its digits; commas don't match)
        assert_eq!(svg_natural(r#"<svg viewBox="-10 0 40 20"/>"#), (40.0, 20.0));
        assert_eq!(svg_natural(r#"<svg viewBox="0,0,40,20"/>"#), (50.0, 50.0));
        // units
        assert_eq!(
            svg_natural(r#"<svg width="1in" height="2.54cm"/>"#),
            (96.0, 96.0)
        );
        assert_eq!(
            svg_natural(r#"<svg width="10px" height="1e1"/>"#),
            (10.0, 10.0)
        );
        assert_eq!(
            svg_natural(r#"<svg width="2em" height="3ex"/>"#),
            (32.0, 24.0)
        );
    }

    #[test]
    fn invalid_svg() {
        assert!(normalize_svg("<html><svg/></html>").is_err());
        assert!(normalize_svg("not markup").is_err());
        assert!(normalize_svg("<svg width=10>").is_err());
        assert!(normalize_svg("<svg>").is_err());
        let bad_unit = normalize_svg(r#"<svg width="10furlongs" height="1"/>"#).unwrap();
        assert!(get_image_natural_size(mime::SVG, bad_unit.as_bytes()).is_err());
        let zero = normalize_svg(r#"<svg width="0" height="1"/>"#).unwrap();
        assert!(get_image_natural_size(mime::SVG, zero.as_bytes()).is_err());
    }

    #[test]
    fn view_box_pattern() {
        assert_eq!(view_box_size("0 0 100 50"), Some(("100", "50")));
        assert_eq!(view_box_size("0   0  1.5 2.25"), Some(("1.5", "2.25")));
        assert_eq!(view_box_size("0.5 0 100 50"), Some(("100", "50")));
        assert_eq!(view_box_size("0 0 100. 50"), None);
        assert_eq!(view_box_size("0 0 100"), None);
    }
}
