//! Sticky-note painting: the jittered paper outline, its shadow and the
//! creation-date footer (`packages/element/src/stickyNote.ts`).

use crate::geometry::utils::get_sticky_note_corner_radius;
use crate::model::{Element, Field};
use crate::rough::jsmath;
use crate::text::sticky_note::{STICKY_NOTE_MIN_SIZE, STICKY_NOTE_PADDING};

/// `STICKY_NOTE_SHADOW_OFFSET` (`constants.ts`).
pub const STICKY_NOTE_SHADOW_OFFSET: f64 = 3.0;
/// `STICKY_NOTE_SHADOW_OPACITY` (`constants.ts`).
pub const STICKY_NOTE_SHADOW_OPACITY: f64 = 0.16;
/// `STICKY_NOTE_EDGE_SHADOW_WIDTH` (`constants.ts`).
pub const STICKY_NOTE_EDGE_SHADOW_WIDTH: f64 = 0.5;
/// `STICKY_NOTE_EDGE_SHADOW_OPACITY` (`constants.ts`).
pub const STICKY_NOTE_EDGE_SHADOW_OPACITY: f64 = 0.08;

/// `STICKY_NOTE_FOOTER` (`constants.ts`).
pub mod footer {
    pub const FONT_SIZE: f64 = 12.0;
    pub const FONT_FAMILY: &str = "Helvetica, Arial, sans-serif";
    pub const BASELINE_FROM_BOTTOM: f64 = 14.0;
    pub const OPACITY: f64 = 1.0;
    pub const MIN_BODY_WIDTH_FOR_YEAR: f64 = 80.0;
}

const STICKY_NOTE_RENDER_ROUGHNESS: [f64; 3] = [0.0, 1.5, 8.0];

/// `StickyNoteRenderPoint`.
pub type RenderPoint = [f64; 2];

/// `StickyNotePathCommand`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StickyNotePathCommand {
    Move(RenderPoint),
    Line(RenderPoint),
    Quadratic {
        control: RenderPoint,
        point: RenderPoint,
    },
}

impl StickyNotePathCommand {
    fn point(&self) -> RenderPoint {
        match *self {
            Self::Move(p) | Self::Line(p) => p,
            Self::Quadratic { point, .. } => point,
        }
    }
}

/// `seededRandom(seed)` (`packages/common/src/random.ts`): mulberry32.
pub fn seeded_random(seed: f64) -> impl FnMut() -> f64 {
    let mut value = jsmath::to_int32(seed) as u32;
    move || {
        value = value.wrapping_add(0x6d2b_79f5);
        let mut next = value as i32;
        next = (next ^ ((next as u32) >> 15) as i32).wrapping_mul(next | 1);
        next ^= next.wrapping_add((next ^ ((next as u32) >> 7) as i32).wrapping_mul(next | 61));
        ((next ^ ((next as u32) >> 14) as i32) as u32) as f64 / 4294967296.0
    }
}

fn jitter(random: &mut impl FnMut() -> f64, amount: f64) -> f64 {
    (random() * 2.0 - 1.0) * amount
}

fn point_at_distance(from: RenderPoint, to: RenderPoint, distance: f64) -> RenderPoint {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let length = jsmath::hypot(dx, dy);
    if length == 0.0 || length.is_nan() {
        return from;
    }
    let ratio = jsmath::min(distance / length, 1.0);
    [from[0] + dx * ratio, from[1] + dy * ratio]
}

/// `getStickyNoteRenderPoints(element, { offsetX, offsetY, seedOffset })`.
pub fn get_sticky_note_render_points(
    element: &Element,
    offset_x: f64,
    offset_y: f64,
    seed_offset: f64,
) -> [RenderPoint; 4] {
    let roughness = jsmath::max(0.0, jsmath::min(2.0, jsmath::round(element.roughness)));
    let amount = if roughness.is_nan() {
        f64::NAN
    } else {
        jsmath::min(
            STICKY_NOTE_RENDER_ROUGHNESS[roughness as usize],
            jsmath::min(element.width, element.height) * 0.012,
        )
    };

    let (w, h) = (element.width, element.height);
    if amount == 0.0 || amount.is_nan() {
        return [
            [offset_x, offset_y],
            [offset_x + w, offset_y],
            [offset_x + w, offset_y + h],
            [offset_x, offset_y + h],
        ];
    }

    let mut random = seeded_random(element.seed as f64 + seed_offset);
    let mut j = || jitter(&mut random, amount);
    let p0 = [offset_x + j(), offset_y + j()];
    let p1 = [offset_x + w + j(), offset_y + j()];
    let p2 = [offset_x + w + j(), offset_y + h + j()];
    let p3 = [offset_x + j(), offset_y + h + j()];
    [p0, p1, p2, p3]
}

/// `getStickyNotePathCommands(element, { shadow })`.
pub fn get_sticky_note_path_commands(
    element: &Element,
    shadow: bool,
) -> Vec<StickyNotePathCommand> {
    use StickyNotePathCommand::*;

    let points = if shadow {
        get_sticky_note_render_points(
            element,
            STICKY_NOTE_SHADOW_OFFSET,
            STICKY_NOTE_SHADOW_OFFSET,
            1.0,
        )
    } else {
        get_sticky_note_render_points(element, 0.0, 0.0, 0.0)
    };
    let radius = get_sticky_note_corner_radius(element);
    let lifted_corner: Option<usize> = if element.roughness == 2.0 {
        Some((seeded_random(element.seed as f64)() * points.len() as f64).floor() as usize)
    } else {
        None
    };

    if radius == 0.0 && lifted_corner.is_none() {
        return vec![
            Move(points[0]),
            Line(points[1]),
            Line(points[2]),
            Line(points[3]),
        ];
    }

    let n = points.len();
    let corners: Vec<Vec<StickyNotePathCommand>> = (0..n)
        .map(|index| {
            let point = points[index];
            let prev = points[(index + n - 1) % n];
            let next = points[(index + 1) % n];
            let corner_radius = jsmath::min(
                jsmath::min(
                    radius,
                    jsmath::hypot(point[0] - prev[0], point[1] - prev[1]) / 2.0,
                ),
                jsmath::hypot(point[0] - next[0], point[1] - next[1]) / 2.0,
            );

            if Some(index) == lifted_corner {
                let size = jsmath::min(element.width, element.height);
                let reach = jsmath::min(size * 0.18, 40.0);
                let lift = jsmath::min(size * 0.02, 5.0) * if shadow { 0.5 } else { 1.0 };
                let tip = [
                    point[0]
                        + if index == 1 || index == 2 {
                            -lift
                        } else {
                            lift
                        },
                    point[1] + if index >= 2 { -lift } else { lift },
                ];
                let start = point_at_distance(point, prev, reach);
                let end = point_at_distance(point, next, reach);
                return vec![
                    Line(start),
                    Quadratic {
                        control: point_at_distance(point, prev, reach / 2.0),
                        point: point_at_distance(tip, start, corner_radius),
                    },
                    Quadratic {
                        control: tip,
                        point: point_at_distance(tip, end, corner_radius),
                    },
                    Quadratic {
                        control: point_at_distance(point, next, reach / 2.0),
                        point: end,
                    },
                ];
            }

            vec![
                Line(point_at_distance(point, prev, corner_radius)),
                Quadratic {
                    control: point,
                    point: point_at_distance(point, next, corner_radius),
                },
            ]
        })
        .collect();

    let mut commands = vec![Move(corners[0][corners[0].len() - 1].point())];
    for index in 1..=n {
        commands.extend(corners[index % n].iter().copied());
    }
    commands
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Calendar date `(year, month0, day)` of a time value in milliseconds,
/// shifted by `utc_offset_minutes` (JS `Date`'s local-time getters).
fn civil_date(ms: f64, utc_offset_minutes: f64) -> (i64, usize, i64) {
    let local = ms + utc_offset_minutes * 60_000.0;
    let days = (local / 86_400_000.0).floor() as i64;
    // Howard Hinnant's civil_from_days
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, (m - 1) as usize, d)
}

/// `getStickyNoteDateLabel(created, { short, now })`.
///
/// DEVIATION: upstream formats in the viewer's local time zone; we take a
/// fixed `utc_offset_minutes` (0 for UTC, as the golden harness runs).
pub fn get_sticky_note_date_label(
    created: &Field<i64>,
    short: bool,
    now_ms: f64,
    utc_offset_minutes: f64,
) -> Option<String> {
    let created = *created.as_option()? as f64;
    // `new Date(created)` is invalid beyond ±8.64e15 ms
    if !created.is_finite() || created.abs() > 8.64e15 {
        return None;
    }
    let (year, month, day) = civil_date(created, utc_offset_minutes);
    let label = format!("{day} {}", MONTHS[month]);
    let (now_year, _, _) = civil_date(now_ms, utc_offset_minutes);
    Some(if short || year == now_year {
        label
    } else {
        format!("{label} {year}")
    })
}

/// What `getStickyNoteFooter(element, now)` returns.
#[derive(Clone, Debug, PartialEq)]
pub struct StickyNoteFooter {
    pub text: String,
    /// Right end of the label's baseline, in note-local coordinates.
    pub x: f64,
    pub y: f64,
}

/// `getStickyNoteFooter(element, now)`.
pub fn get_sticky_note_footer(
    element: &Element,
    now_ms: f64,
    utc_offset_minutes: f64,
) -> Option<StickyNoteFooter> {
    if element.width < STICKY_NOTE_MIN_SIZE || element.height < STICKY_NOTE_MIN_SIZE {
        return None;
    }
    let text = get_sticky_note_date_label(
        &element.created,
        element.width - STICKY_NOTE_PADDING * 2.0 < footer::MIN_BODY_WIDTH_FOR_YEAR,
        now_ms,
        utc_offset_minutes,
    )?;
    Some(StickyNoteFooter {
        text,
        x: element.width - STICKY_NOTE_PADDING,
        y: element.height - footer::BASELINE_FROM_BOTTOM,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil_date(0.0, 0.0), (1970, 0, 1));
        // 2020-09-07T12:00:00Z
        assert_eq!(civil_date(1_599_480_000_000.0, 0.0), (2020, 8, 7));
        assert_eq!(civil_date(-1.0, 0.0), (1969, 11, 31));
    }
}
