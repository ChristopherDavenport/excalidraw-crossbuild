//! `compressToBase64` / `decompressFromBase64` of lz-string
//! (<https://github.com/pieroxy/lz-string>, MIT, `libs/lz-string.js`,
//! functions `_compress` and `_decompress`).
//!
//! The Obsidian Excalidraw plugin stores compressed drawings with
//! `LZString.compressToBase64`. lz-string works on JS strings, i.e. UTF-16
//! code units, so both directions convert through UTF-16 here.
//!
//! Upstream's dictionaries are keyed by strings. This port keeps the same
//! LZW variant but represents the compressor's dictionary as a trie keyed by
//! `(prefix code, code unit)` and the decompressor's entries as ranges of the
//! output buffer; both produce identical bit streams.

use std::collections::{HashMap, HashSet};

const KEY_STR_BASE64: &[u8; 65] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/=";

/// `LZString.compressToBase64(input)`.
pub fn compress_to_base64(input: &str) -> String {
    let units: Vec<u16> = input.encode_utf16().collect();
    let mut res = compress(&units, 6, |v| KEY_STR_BASE64[v as usize] as char);
    match res.len() % 4 {
        1 => res.push_str("==="),
        2 => res.push_str("=="),
        3 => res.push('='),
        _ => {}
    }
    res
}

/// `LZString.decompressFromBase64(input)`. `None` is upstream's `null`
/// (empty or malformed input); a truncated stream gives `Some("")`.
/// Characters outside the base64 alphabet read as 0, as upstream's lookup
/// of an unknown character yields `undefined`.
pub fn decompress_from_base64(input: &str) -> Option<String> {
    if input.is_empty() {
        return None;
    }
    let mut table = [0u32; 128];
    for (i, &c) in KEY_STR_BASE64.iter().enumerate() {
        table[c as usize] = i as u32;
    }
    let values: Vec<u32> = input
        .encode_utf16()
        .map(|u| table.get(u as usize).copied().unwrap_or(0))
        .collect();
    let units = decompress(values.len(), 32, |i| values.get(i).copied().unwrap_or(0))?;
    Some(String::from_utf16_lossy(&units))
}

struct BitWriter<F: Fn(u32) -> char> {
    bits_per_char: u32,
    to_char: F,
    val: u32,
    position: u32,
    out: String,
}

impl<F: Fn(u32) -> char> BitWriter<F> {
    /// Writes the low `n` bits of `value`, least significant first.
    fn write(&mut self, mut value: u32, n: u32) {
        for _ in 0..n {
            self.val = (self.val << 1) | (value & 1);
            if self.position == self.bits_per_char - 1 {
                self.position = 0;
                self.out.push((self.to_char)(self.val));
                self.val = 0;
            } else {
                self.position += 1;
            }
            value >>= 1;
        }
    }
}

/// `_compress(uncompressed, bitsPerChar, getCharFromInt)`.
fn compress(input: &[u16], bits_per_char: u32, to_char: impl Fn(u32) -> char) -> String {
    let mut w = BitWriter {
        bits_per_char,
        to_char,
        val: 0,
        position: 0,
        out: String::new(),
    };
    // Single code units and (prefix code, next unit) pairs share one
    // numbering, as upstream's string-keyed dictionary does.
    let mut single: HashMap<u16, u32> = HashMap::new();
    let mut pairs: HashMap<(u32, u16), u32> = HashMap::new();
    let mut to_create: HashSet<u16> = HashSet::new();
    let mut enlarge_in: u32 = 2;
    let mut dict_size: u32 = 3;
    let mut num_bits: u32 = 2;

    // The current phrase `w`: its code, and its unit when it is one unit long.
    let mut cur: Option<(u32, Option<u16>)> = None;

    // Emits `w` (upstream's block after `context_wc` misses the dictionary).
    let emit = |w: &mut BitWriter<_>,
                cur: (u32, Option<u16>),
                to_create: &mut HashSet<u16>,
                enlarge_in: &mut u32,
                num_bits: &mut u32| {
        match cur.1.filter(|u| to_create.contains(u)) {
            Some(unit) => {
                if unit < 256 {
                    w.write(0, *num_bits);
                    w.write(unit as u32, 8);
                } else {
                    w.write(1, *num_bits);
                    w.write(unit as u32, 16);
                }
                *enlarge_in -= 1;
                if *enlarge_in == 0 {
                    *enlarge_in = 1 << *num_bits;
                    *num_bits += 1;
                }
                to_create.remove(&unit);
            }
            None => w.write(cur.0, *num_bits),
        }
        *enlarge_in -= 1;
        if *enlarge_in == 0 {
            *enlarge_in = 1 << *num_bits;
            *num_bits += 1;
        }
    };

    for &c in input {
        let c_code = *single.entry(c).or_insert_with(|| {
            to_create.insert(c);
            let code = dict_size;
            dict_size += 1;
            code
        });
        match cur {
            None => cur = Some((c_code, Some(c))),
            Some(w_cur) => {
                if let Some(&wc) = pairs.get(&(w_cur.0, c)) {
                    cur = Some((wc, None));
                } else {
                    emit(
                        &mut w,
                        w_cur,
                        &mut to_create,
                        &mut enlarge_in,
                        &mut num_bits,
                    );
                    pairs.insert((w_cur.0, c), dict_size);
                    dict_size += 1;
                    cur = Some((c_code, Some(c)));
                }
            }
        }
    }
    if let Some(w_cur) = cur {
        emit(
            &mut w,
            w_cur,
            &mut to_create,
            &mut enlarge_in,
            &mut num_bits,
        );
    }
    // Mark the end of the stream.
    w.write(2, num_bits);
    // Flush the last char.
    loop {
        w.val <<= 1;
        if w.position == bits_per_char - 1 {
            w.out.push((w.to_char)(w.val));
            break;
        }
        w.position += 1;
    }
    w.out
}

struct BitReader<F: Fn(usize) -> u32> {
    next_value: F,
    reset_value: u32,
    val: u32,
    position: u32,
    index: usize,
}

impl<F: Fn(usize) -> u32> BitReader<F> {
    fn read(&mut self, n: u32) -> u32 {
        let mut bits = 0;
        for i in 0..n {
            let b = self.val & self.position;
            self.position >>= 1;
            if self.position == 0 {
                self.position = self.reset_value;
                self.val = (self.next_value)(self.index);
                self.index += 1;
            }
            if b > 0 {
                bits |= 1 << i;
            }
        }
        bits
    }
}

/// `_decompress(length, resetValue, getNextValue)`, returning UTF-16 code
/// units.
///
/// Dictionary entries from 3 on are ranges of `out`: each entry is a phrase
/// that was output, or an output phrase plus the unit that follows it
/// (`w + entry.charAt(0)`, where `entry` is output right after `w`).
fn decompress(
    length: usize,
    reset_value: u32,
    next_value: impl Fn(usize) -> u32,
) -> Option<Vec<u16>> {
    let mut r = BitReader {
        val: next_value(0),
        next_value,
        reset_value,
        position: reset_value,
        index: 1,
    };
    let mut out: Vec<u16> = Vec::new();
    let mut dict: Vec<(usize, usize)> = vec![(0, 0); 3];
    let mut enlarge_in: u32 = 4;
    let mut num_bits: u32 = 3;

    let first = match r.read(2) {
        0 => r.read(8) as u16,
        1 => r.read(16) as u16,
        2 => return Some(Vec::new()),
        // DEVIATION: upstream carries on with an `undefined` entry and
        // returns garbage or null; we treat the stream as malformed.
        _ => return None,
    };
    out.push(first);
    dict.push((0, 1));
    let mut w = (0usize, 1usize);

    loop {
        if r.index > length {
            return Some(Vec::new());
        }
        let start = out.len();
        let mut c = r.read(num_bits) as usize;
        let mut output = false;
        match c {
            0 | 1 => {
                let unit = r.read(if c == 0 { 8 } else { 16 }) as u16;
                // The new one-unit entry is output right away below, so it
                // can live at `start`.
                out.push(unit);
                dict.push((start, start + 1));
                c = dict.len() - 1;
                output = true;
                enlarge_in -= 1;
            }
            2 => return Some(out),
            _ => {}
        }
        if enlarge_in == 0 {
            enlarge_in = 1 << num_bits;
            num_bits += 1;
        }

        if !output {
            if c < dict.len() {
                let (s, e) = dict[c];
                out.extend_from_within(s..e);
            } else if c == dict.len() {
                let w0 = out[w.0];
                out.extend_from_within(w.0..w.1);
                out.push(w0);
            } else {
                return None;
            }
        }
        let entry = (start, out.len());
        dict.push((w.0, w.1 + 1));
        enlarge_in -= 1;
        w = entry;
        if enlarge_in == 0 {
            enlarge_in = 1 << num_bits;
            num_bits += 1;
        }
    }
}
