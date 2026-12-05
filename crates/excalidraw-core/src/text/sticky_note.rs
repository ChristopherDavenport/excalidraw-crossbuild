//! Sticky note label layout: the parts of `packages/element/src/stickyNote.ts`
//! that fit the label's font and the note's height to its text
//! (`getStickyNoteLayout`, `updateStickyNoteLayout` and helpers). Rendering
//! (paths, footer, ink colours) is not ported here.

use std::collections::HashMap;

use super::element::{
    compute_bound_text_position, get_bound_text_element_id, get_position_after_height_change,
    js_round, VerticalResizeAnchor,
};
use super::font::{get_font_string, get_line_height};
use super::measurements::{js_max, js_min, measure_text, TextMeasurer};
use super::unicode::js_trim;
use super::wrapping::wrap_text;
use crate::env::Env;
use crate::model::{Element, ElementData, FontFamily};
use crate::mutate::mutate_element;

/// `MIN_FONT_SIZE` (`constants.ts`).
pub const MIN_FONT_SIZE: f64 = 1.0;
/// `STICKY_NOTE_MIN_FONT_SIZE` (`constants.ts`).
pub const STICKY_NOTE_MIN_FONT_SIZE: f64 = 16.0;
/// `STICKY_NOTE_MAX_FONT_SIZE` (`constants.ts`).
pub const STICKY_NOTE_MAX_FONT_SIZE: f64 = 512.0;
/// `STICKY_NOTE_FALLBACK_FONT_SIZE` (`constants.ts`).
pub const STICKY_NOTE_FALLBACK_FONT_SIZE: f64 = 28.0;
/// `STICKY_NOTE_FONT_STEP` (`constants.ts`).
pub const STICKY_NOTE_FONT_STEP: f64 = 2.0;
/// `STICKY_NOTE_PADDING` (`constants.ts`).
pub const STICKY_NOTE_PADDING: f64 = 16.0;
/// `STICKY_NOTE_FOOTER.height` (`constants.ts`): the creation-date footer.
pub const STICKY_NOTE_FOOTER_HEIGHT: f64 = 20.0;
/// `STICKY_NOTE_BODY_INSET_Y` (`constants.ts`): outer height minus label body height.
pub const STICKY_NOTE_BODY_INSET_Y: f64 = STICKY_NOTE_PADDING * 2.0 + STICKY_NOTE_FOOTER_HEIGHT;
/// `DEFAULT_STICKY_NOTE_SIZE` (`constants.ts`).
pub const DEFAULT_STICKY_NOTE_SIZE: f64 = 250.0;
/// `STICKY_NOTE_MIN_SIZE` (`constants.ts`).
pub const STICKY_NOTE_MIN_SIZE: f64 = 75.0;

fn base_height_of(container: &Element) -> f64 {
    match container.data {
        ElementData::StickyNote { base_height } => base_height,
        _ => container.height,
    }
}

/// `normalizeStickyNoteFontSize` (`stickyNote.ts`).
pub fn normalize_sticky_note_font_size(font_size: f64) -> f64 {
    if !font_size.is_finite() {
        return STICKY_NOTE_FALLBACK_FONT_SIZE;
    }
    STICKY_NOTE_MAX_FONT_SIZE.min(MIN_FONT_SIZE.max(font_size))
}

/// `isStickyNoteBoundText` (`stickyNote.ts`).
pub fn is_sticky_note_bound_text(text_element: &Element, elements: &[Element]) -> bool {
    super::element::get_container_element(text_element, elements)
        .is_some_and(|c| matches!(c.data, ElementData::StickyNote { .. }))
}

/// `getBaseFontSize` (`stickyNote.ts`): the font size the user picked (the
/// ceiling the fit shrinks from for a sticky label).
pub fn get_base_font_size(text_element: &Element, elements: &[Element]) -> Option<f64> {
    let t = text_element.text()?;
    Some(if is_sticky_note_bound_text(text_element, elements) {
        t.base_font_size.unwrap_or(t.font_size)
    } else {
        t.font_size
    })
}

/// `getStickyNoteMinSize` (`stickyNote.ts`): `(width, height)` of the
/// smallest note fitting one line at the label's font ceiling.
pub fn get_sticky_note_min_size(font_size: f64, font_family: &FontFamily) -> (f64, f64) {
    let line_height_px =
        (normalize_sticky_note_font_size(font_size) * get_line_height(font_family)).ceil();
    (
        js_max(
            STICKY_NOTE_MIN_SIZE,
            line_height_px + STICKY_NOTE_PADDING * 2.0,
        ),
        js_max(
            STICKY_NOTE_MIN_SIZE,
            line_height_px + STICKY_NOTE_BODY_INSET_Y,
        ),
    )
}

/// `StickyNoteLayoutOpts` (`stickyNote.ts`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StickyNoteLayoutOpts {
    /// Unwrapped text to lay out; defaults to the label's `originalText`.
    pub original_text: Option<String>,
    /// Absolute base-height intent; `None` keeps the note's `baseHeight`.
    pub base_height: Option<f64>,
    /// Absolute font-ceiling intent; `None` keeps the label's ceiling.
    pub base_font_size: Option<f64>,
    /// The edge that stays put when the height changes.
    pub anchor: VerticalResizeAnchor,
}

/// The `bindings` option of `updateStickyNoteLayout`.
#[derive(Clone, Copy, Debug)]
pub enum StickyBindings<'a> {
    /// `bindings: false`: the caller runs the bound-arrow pass itself.
    Skip,
    /// `bindings: { simultaneouslyUpdated }` (or omitted): arrows bound to
    /// the note follow it.
    Update(Option<&'a std::collections::HashSet<String>>),
}

/// `StickyNoteLayout["container"]`.
#[derive(Clone, Debug, PartialEq)]
pub struct StickyNoteContainerLayout {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub base_height: f64,
}

/// `StickyNoteLayout["text"]`.
#[derive(Clone, Debug, PartialEq)]
pub struct StickyNoteTextLayout {
    pub text: String,
    pub font_size: f64,
    pub base_font_size: f64,
    pub width: f64,
    pub height: f64,
    pub x: f64,
    pub y: f64,
    pub angle: f64,
}

/// `StickyNoteLayout` (`stickyNote.ts`).
#[derive(Clone, Debug, PartialEq)]
pub struct StickyNoteLayout {
    pub container: StickyNoteContainerLayout,
    pub text: Option<StickyNoteTextLayout>,
}

#[derive(Clone, Debug)]
struct FontFit {
    text: String,
    font_size: f64,
    width: f64,
    height: f64,
}

/// `fitStickyNoteFont` (`stickyNote.ts`): the largest font size on the grid
/// `{ceiling − k·STEP} ∪ {min}` whose wrapped text fits; `min` when nothing
/// fits. Binary search, warm-started from the previous size.
fn fit_sticky_note_font(
    fit: &dyn Fn(f64) -> FontFit,
    base_font_size: f64,
    font_size_min: f64,
    max_width: f64,
    max_height: f64,
    warm_start: f64,
) -> FontFit {
    // finite: `base_font_size` is normalized
    let steps = js_max(
        0.0,
        ((base_font_size - font_size_min) / STICKY_NOTE_FONT_STEP).ceil(),
    ) as i64;
    let size_at = |index: i64| {
        if index >= steps {
            font_size_min
        } else {
            base_font_size - index as f64 * STICKY_NOTE_FONT_STEP
        }
    };

    let mut fits: HashMap<i64, FontFit> = HashMap::new();
    let mut at = |index: i64| -> FontFit {
        fits.entry(index)
            .or_insert_with(|| fit(size_at(index)))
            .clone()
    };
    let does_fit = |index: i64, at: &mut dyn FnMut(i64) -> FontFit| {
        let r = at(index);
        r.width <= max_width && r.height <= max_height
    };

    if steps == 0 {
        return at(0);
    }

    // DEVIATION: a NaN warm start (NaN `fontSize`) snaps to index 0; upstream
    // would carry the NaN index into the search.
    let warm = js_round((base_font_size - warm_start) / STICKY_NOTE_FONT_STEP);
    let warm = if warm.is_nan() {
        0
    } else {
        js_min(js_max(warm, 0.0), steps as f64) as i64
    };

    let (mut lo, mut hi);
    if does_fit(warm, &mut at) {
        if warm == 0 || !does_fit(warm - 1, &mut at) {
            return at(warm);
        }
        lo = 0;
        hi = warm - 1;
    } else {
        if warm == steps {
            return at(steps);
        }
        lo = warm + 1;
        hi = steps;
    }
    while lo < hi {
        let mid = (lo + hi) >> 1;
        if does_fit(mid, &mut at) {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    at(lo)
}

/// `getStickyNoteLayout` (`stickyNote.ts`): the geometry of a note and its
/// label. Wraps the label at the note's width, fits the font under the
/// ceiling, grows the note past `baseHeight` only when the text overflows at
/// the minimum size, and positions the label. Pure.
pub fn get_sticky_note_layout(
    container: &Element,
    text_element: Option<&Element>,
    opts: &StickyNoteLayoutOpts,
    m: &dyn TextMeasurer,
) -> StickyNoteLayout {
    let base_width = js_max(container.width, STICKY_NOTE_MIN_SIZE);
    let stored_base_height = base_height_of(container);
    // `container.baseHeight || container.height`
    let stored_base_height = if stored_base_height == 0.0 || stored_base_height.is_nan() {
        container.height
    } else {
        stored_base_height
    };
    let base_height = js_max(
        opts.base_height.unwrap_or(stored_base_height),
        STICKY_NOTE_MIN_SIZE,
    );
    let anchor = opts.anchor;

    let Some((text_element, t)) = text_element.and_then(|e| Some((e, e.text()?))) else {
        // an empty note sits at its base height
        let (x, y) = get_position_after_height_change(container, base_height, anchor);
        return StickyNoteLayout {
            container: StickyNoteContainerLayout {
                x,
                y,
                width: base_width,
                height: base_height,
                base_height,
            },
            text: None,
        };
    };

    let original_text = opts.original_text.as_deref().unwrap_or(&t.original_text);
    let base_font_size = normalize_sticky_note_font_size(
        opts.base_font_size
            .or(t.base_font_size)
            .unwrap_or(t.font_size),
    );
    let font_size_min = STICKY_NOTE_MIN_FONT_SIZE.min(base_font_size);
    let max_width = js_max(base_width - STICKY_NOTE_PADDING * 2.0, 1.0);
    let max_height = js_max(base_height - STICKY_NOTE_BODY_INSET_Y, 0.0);
    let font_family = &t.font_family;
    let line_height = t.line_height;

    let fit = |font_size: f64| -> FontFit {
        let font = get_font_string(font_size, font_family);
        let text = wrap_text(original_text, &font, max_width, m);
        let metrics = measure_text(&text, &font, line_height, m);
        FontFit {
            text,
            font_size,
            width: metrics.width,
            height: metrics.height,
        }
    };

    let is_blank = js_trim(original_text).is_empty();
    let fitted = if is_blank {
        let metrics = measure_text(
            "",
            &get_font_string(base_font_size, font_family),
            line_height,
            m,
        );
        FontFit {
            text: String::new(),
            font_size: base_font_size,
            width: metrics.width,
            height: metrics.height,
        }
    } else {
        fit_sticky_note_font(
            &fit,
            base_font_size,
            font_size_min,
            max_width,
            max_height,
            t.font_size,
        )
    };

    let height = if is_blank {
        base_height
    } else {
        js_max(base_height, fitted.height + STICKY_NOTE_BODY_INSET_Y)
    };
    let (x, y) = get_position_after_height_change(container, height, anchor);
    let next_container = StickyNoteContainerLayout {
        x,
        y,
        width: base_width,
        height,
        base_height,
    };

    let mut laid_out_container = container.clone();
    laid_out_container.x = next_container.x;
    laid_out_container.y = next_container.y;
    laid_out_container.width = next_container.width;
    laid_out_container.height = next_container.height;
    if let ElementData::StickyNote { base_height: bh } = &mut laid_out_container.data {
        *bh = next_container.base_height;
    }
    let mut laid_out_text = text_element.clone();
    laid_out_text.width = fitted.width;
    laid_out_text.height = fitted.height;
    if let Some(lt) = laid_out_text.text_mut() {
        lt.text = fitted.text.clone();
        lt.font_size = fitted.font_size;
    }
    // `computeBoundTextPosition` only needs the elements for arrow containers
    let (text_x, text_y) = compute_bound_text_position(&laid_out_container, &laid_out_text, &[]);

    StickyNoteLayout {
        container: next_container,
        text: Some(StickyNoteTextLayout {
            text: fitted.text,
            font_size: fitted.font_size,
            base_font_size,
            width: fitted.width,
            height: fitted.height,
            x: text_x,
            y: text_y,
            angle: container.angle,
        }),
    }
}

/// `updateStickyNoteLayout` (`stickyNote.ts`): applies
/// [`get_sticky_note_layout`] to the note (and its label) in `elements`.
///
/// `text_id`: the label to lay out; `None` looks up the note's bound text
/// among the non-deleted elements.
///
/// Then runs `updateBoundElements(container)` so that arrows bound to the
/// note follow it.
///
/// DEVIATION: upstream skips that pass when the caller passes
/// `bindings: false` (`handleBindTextResize` does); there is no such option
/// here yet, so it always runs.
pub fn update_sticky_note_layout(
    elements: &mut [Element],
    container_id: &str,
    text_id: Option<&str>,
    opts: &StickyNoteLayoutOpts,
    bindings: StickyBindings<'_>,
    m: &dyn TextMeasurer,
    env: &mut dyn Env,
) -> Option<StickyNoteLayout> {
    let ci = elements.iter().position(|e| e.id == container_id)?;
    let ti = match text_id {
        Some(id) => elements.iter().position(|e| e.id == id),
        None => get_bound_text_element_id(&elements[ci])
            .map(str::to_owned)
            .and_then(|id| elements.iter().position(|e| e.id == id && !e.is_deleted)),
    };
    let layout = get_sticky_note_layout(&elements[ci], ti.map(|i| &elements[i]), opts, m);

    let c = &layout.container;
    mutate_element(&mut elements[ci], env, |e| {
        e.x = c.x;
        e.y = c.y;
        e.width = c.width;
        e.height = c.height;
        if let ElementData::StickyNote { base_height } = &mut e.data {
            *base_height = c.base_height;
        }
    });
    if let (Some(ti), Some(t)) = (ti, &layout.text) {
        mutate_element(&mut elements[ti], env, |e| {
            e.width = t.width;
            e.height = t.height;
            e.x = t.x;
            e.y = t.y;
            e.angle = t.angle;
            if let Some(td) = e.text_mut() {
                td.text = t.text.clone();
                td.font_size = t.font_size;
                td.base_font_size = Some(t.base_font_size);
            }
        });
    }
    if let StickyBindings::Update(simultaneously_updated) = bindings {
        if !elements[ci].is_deleted {
            crate::geometry::update_bound_elements(
                elements,
                container_id,
                simultaneously_updated,
                m,
                env,
            );
        }
    }
    Some(layout)
}
