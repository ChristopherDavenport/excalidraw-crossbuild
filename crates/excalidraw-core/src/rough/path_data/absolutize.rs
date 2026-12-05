//! Port of `pathData/absolutize.ts`.
//!
//! Ported from path-data-parser@0.1.0 (src/absolutize.ts): https://github.com/pshihn/path-data-parser
//! MIT License, Copyright (c) 2020 Preet Shihn. See LICENSE.

use super::Segment;

fn seg(key: char, data: Vec<f64>) -> Segment {
    Segment { key, data }
}

/// `absolutize` in `absolutize.ts`: relative commands to absolute ones.
pub fn absolutize(segments: &[Segment]) -> Vec<Segment> {
    let mut cx = 0.0;
    let mut cy = 0.0;
    let mut subx = 0.0;
    let mut suby = 0.0;
    let mut out = Vec::with_capacity(segments.len());
    // `data.map((d, i) => (i % 2 ? d + cy : d + cx))`
    let shift = |data: &[f64], cx: f64, cy: f64| -> Vec<f64> {
        data.iter()
            .enumerate()
            .map(|(i, d)| if i % 2 == 1 { d + cy } else { d + cx })
            .collect()
    };
    for Segment { key, data } in segments {
        match key {
            'M' => {
                out.push(seg('M', data.clone()));
                cx = data[0];
                cy = data[1];
                subx = data[0];
                suby = data[1];
            }
            'm' => {
                cx += data[0];
                cy += data[1];
                out.push(seg('M', vec![cx, cy]));
                subx = cx;
                suby = cy;
            }
            'L' => {
                out.push(seg('L', data.clone()));
                cx = data[0];
                cy = data[1];
            }
            'l' => {
                cx += data[0];
                cy += data[1];
                out.push(seg('L', vec![cx, cy]));
            }
            'C' => {
                out.push(seg('C', data.clone()));
                cx = data[4];
                cy = data[5];
            }
            'c' => {
                let newdata = shift(data, cx, cy);
                cx = newdata[4];
                cy = newdata[5];
                out.push(seg('C', newdata));
            }
            'Q' => {
                out.push(seg('Q', data.clone()));
                cx = data[2];
                cy = data[3];
            }
            'q' => {
                let newdata = shift(data, cx, cy);
                cx = newdata[2];
                cy = newdata[3];
                out.push(seg('Q', newdata));
            }
            'A' => {
                out.push(seg('A', data.clone()));
                cx = data[5];
                cy = data[6];
            }
            'a' => {
                cx += data[5];
                cy += data[6];
                out.push(seg(
                    'A',
                    vec![data[0], data[1], data[2], data[3], data[4], cx, cy],
                ));
            }
            'H' => {
                out.push(seg('H', data.clone()));
                cx = data[0];
            }
            'h' => {
                cx += data[0];
                out.push(seg('H', vec![cx]));
            }
            'V' => {
                out.push(seg('V', data.clone()));
                cy = data[0];
            }
            'v' => {
                cy += data[0];
                out.push(seg('V', vec![cy]));
            }
            'S' => {
                out.push(seg('S', data.clone()));
                cx = data[2];
                cy = data[3];
            }
            's' => {
                let newdata = shift(data, cx, cy);
                cx = newdata[2];
                cy = newdata[3];
                out.push(seg('S', newdata));
            }
            'T' => {
                out.push(seg('T', data.clone()));
                cx = data[0];
                cy = data[1];
            }
            't' => {
                cx += data[0];
                cy += data[1];
                out.push(seg('T', vec![cx, cy]));
            }
            'Z' | 'z' => {
                out.push(seg('Z', Vec::new()));
                cx = subx;
                cy = suby;
            }
            _ => {}
        }
    }
    out
}
