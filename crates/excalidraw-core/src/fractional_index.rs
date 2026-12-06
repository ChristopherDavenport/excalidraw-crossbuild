//! Fractional indices: the z-order keys stored in `Element::index`.
//!
//! Two upstream sources are ported here:
//! - `packages/fractional-indexing/src/index.ts` (rocicorp's
//!   `fractional-indexing`, vendored by Excalidraw): key generation between
//!   two keys, base-62 digits `0-9A-Za-z`. Output strings and error messages
//!   match upstream exactly.
//! - `packages/element/src/fractionalIndex.ts`: validating, ordering and
//!   re-syncing the indices of an element array with its array order.
//!
//! Array order is the z-order; indices are kept in sync with it. Index
//! assignment goes through [`mutate_element`], so (as upstream) an element
//! whose index changes gets `version + 1`, a new `versionNonce` and `updated`.

use std::borrow::Borrow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use crate::env::Env;
use crate::model::{BoundElementType, Element, ElementData};
use crate::mutate::mutate_element;

// ---------------------------------------------------------------------------
// packages/fractional-indexing/src/index.ts
// ---------------------------------------------------------------------------

/// `BASE_62_DIGITS`.
pub const BASE_62_DIGITS: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// The errors `fractional-indexing` throws; `Display` gives upstream's
/// `Error.message` verbatim.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OrderKeyError {
    /// `${a} >= ${b}`
    #[error("{0} >= {1}")]
    NotAscending(String, String),
    #[error("trailing zero")]
    TrailingZero,
    #[error("invalid integer part of order key: {0}")]
    InvalidInteger(String),
    /// The head is printed as JS would: `undefined` for an empty key.
    #[error("invalid order key head: {0}")]
    InvalidHead(String),
    #[error("invalid order key: {0}")]
    InvalidKey(String),
    #[error("cannot decrement any more")]
    CannotDecrement,
    #[error("cannot increment any more")]
    CannotIncrement,
}

/// Keys handled past validation are ASCII, so bytes stand in for JS strings.
fn s(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `digits.indexOf(c)`, `-1` when absent (or `c` is `undefined`).
fn index_of(digits: &[u8], c: Option<u8>) -> i64 {
    c.and_then(|c| digits.iter().position(|&d| d == c))
        .map_or(-1, |p| p as i64)
}

/// `midpoint(a, b, digits)` from `fractional-indexing`.
///
/// `a` may be empty, `b` is `None` or non-empty, `a < b` if `b` is set, no
/// trailing zeros allowed.
fn midpoint(a: &[u8], b: Option<&[u8]>, digits: &[u8]) -> Result<Vec<u8>, OrderKeyError> {
    let zero = digits[0];
    if let Some(b) = b {
        if a >= b {
            return Err(OrderKeyError::NotAscending(s(a), s(b)));
        }
    }
    if a.last() == Some(&zero) || b.is_some_and(|b| b.last() == Some(&zero)) {
        return Err(OrderKeyError::TrailingZero);
    }
    if let Some(b) = b.filter(|b| !b.is_empty()) {
        // remove longest common prefix. pad `a` with 0s as we go. note that we
        // don't need to pad `b`, because it can't end before `a` while
        // traversing the common prefix.
        let mut n = 0;
        while Some(a.get(n).copied().unwrap_or(zero)) == b.get(n).copied() {
            n += 1;
        }
        if n > 0 {
            let mut out = b[..n].to_vec();
            out.extend(midpoint(a.get(n..).unwrap_or(&[]), Some(&b[n..]), digits)?);
            return Ok(out);
        }
    }
    // first digits (or lack of digit) are different
    let digit_a = if a.is_empty() {
        0
    } else {
        index_of(digits, a.first().copied())
    };
    let digit_b = match b {
        Some(b) => index_of(digits, b.first().copied()),
        None => digits.len() as i64,
    };
    if digit_b - digit_a > 1 {
        // Math.round(0.5 * (digitA + digitB))
        let mid_digit = (0.5 * (digit_a + digit_b) as f64 + 0.5).floor() as usize;
        return Ok(vec![digits[mid_digit]]);
    }
    // first digits are consecutive
    if let Some(b) = b.filter(|b| b.len() > 1) {
        return Ok(b[..1].to_vec());
    }
    // `b` is null or has length 1 (a single digit). the first digit of `a` is
    // the previous digit to `b`, or 9 if `b` is null. given, for example,
    // midpoint('49', '5'), return '4' + midpoint('9', null), which will become
    // '4' + '9' + midpoint('', null), which is '495'
    let mut out = vec![digits[digit_a as usize]];
    out.extend(midpoint(a.get(1..).unwrap_or(&[]), None, digits)?);
    Ok(out)
}

/// `validateInteger`.
fn validate_integer(int: &[u8]) -> Result<(), OrderKeyError> {
    if int.len() != get_integer_length(int.first().copied())? {
        return Err(OrderKeyError::InvalidInteger(s(int)));
    }
    Ok(())
}

/// `getIntegerLength`.
fn get_integer_length(head: Option<u8>) -> Result<usize, OrderKeyError> {
    match head {
        Some(h @ b'a'..=b'z') => Ok((h - b'a') as usize + 2),
        Some(h @ b'A'..=b'Z') => Ok((b'Z' - h) as usize + 2),
        Some(h) => Err(OrderKeyError::InvalidHead((h as char).to_string())),
        None => Err(OrderKeyError::InvalidHead("undefined".into())),
    }
}

/// `getIntegerPart`.
fn get_integer_part(key: &[u8]) -> Result<&[u8], OrderKeyError> {
    let integer_part_length = get_integer_length(key.first().copied())?;
    if integer_part_length > key.len() {
        return Err(OrderKeyError::InvalidKey(s(key)));
    }
    Ok(&key[..integer_part_length])
}

/// `"A" + digits[0].repeat(26)`: the smallest integer part, which upstream
/// does not accept as a key on its own.
fn smallest_integer(digits: &[u8]) -> Vec<u8> {
    let mut v = vec![b'A'];
    v.extend(std::iter::repeat(digits[0]).take(26));
    v
}

/// `validateOrderKey(key)` with the base-62 digits.
pub fn validate_order_key(key: &str) -> Result<(), OrderKeyError> {
    validate_order_key_with(key, BASE_62_DIGITS.as_bytes())
}

fn validate_order_key_with(key: &str, digits: &[u8]) -> Result<(), OrderKeyError> {
    // `key.split("")` splits into UTF-16 code units; none of a non-ASCII
    // character's units is a digit, so checking chars is equivalent.
    let valid_chars = key
        .chars()
        .all(|c| c.is_ascii() && digits.contains(&(c as u8)));
    if !valid_chars || key.as_bytes() == smallest_integer(digits).as_slice() {
        return Err(OrderKeyError::InvalidKey(key.to_owned()));
    }
    // getIntegerPart will throw if the first character is bad, or the key is
    // too short. we'd call it to check these things even if we didn't need
    // the result
    let key = key.as_bytes();
    let i = get_integer_part(key)?;
    let f = &key[i.len()..];
    if f.last() == Some(&digits[0]) {
        return Err(OrderKeyError::InvalidKey(s(key)));
    }
    Ok(())
}

/// `incrementInteger`; `None` past the largest integer.
fn increment_integer(x: &[u8], digits: &[u8]) -> Result<Option<Vec<u8>>, OrderKeyError> {
    validate_integer(x)?;
    let head = x[0];
    let mut digs = x[1..].to_vec();
    let mut carry = true;
    let mut i = digs.len();
    while carry && i > 0 {
        i -= 1;
        let d = (index_of(digits, Some(digs[i])) + 1) as usize;
        if d == digits.len() {
            digs[i] = digits[0];
        } else {
            digs[i] = digits[d];
            carry = false;
        }
    }
    if carry {
        if head == b'Z' {
            return Ok(Some(vec![b'a', digits[0]]));
        }
        if head == b'z' {
            return Ok(None);
        }
        let h = head + 1;
        if h > b'a' {
            digs.push(digits[0]);
        } else {
            digs.pop();
        }
        let mut out = vec![h];
        out.extend(digs);
        return Ok(Some(out));
    }
    let mut out = vec![head];
    out.extend(digs);
    Ok(Some(out))
}

/// `decrementInteger`; `None` below the smallest integer.
fn decrement_integer(x: &[u8], digits: &[u8]) -> Result<Option<Vec<u8>>, OrderKeyError> {
    validate_integer(x)?;
    let head = x[0];
    let last = *digits.last().expect("digits");
    let mut digs = x[1..].to_vec();
    let mut borrow = true;
    let mut i = digs.len();
    while borrow && i > 0 {
        i -= 1;
        let d = index_of(digits, Some(digs[i])) - 1;
        if d == -1 {
            digs[i] = last;
        } else {
            digs[i] = digits[d as usize];
            borrow = false;
        }
    }
    if borrow {
        if head == b'a' {
            return Ok(Some(vec![b'Z', last]));
        }
        if head == b'A' {
            return Ok(None);
        }
        let h = head - 1;
        if h < b'Z' {
            digs.push(last);
        } else {
            digs.pop();
        }
        let mut out = vec![h];
        out.extend(digs);
        return Ok(Some(out));
    }
    let mut out = vec![head];
    out.extend(digs);
    Ok(Some(out))
}

/// `generateKeyBetween(a, b)`: a key strictly between `a` (`None` = start)
/// and `b` (`None` = end). Both must be valid keys with `a < b`.
pub fn generate_key_between(a: Option<&str>, b: Option<&str>) -> Result<String, OrderKeyError> {
    let digits = BASE_62_DIGITS.as_bytes();
    if let Some(a) = a {
        validate_order_key_with(a, digits)?;
    }
    if let Some(b) = b {
        validate_order_key_with(b, digits)?;
    }
    // Both are ASCII from here on.
    let (a, b) = (a.map(str::as_bytes), b.map(str::as_bytes));
    if let (Some(a), Some(b)) = (a, b) {
        if a >= b {
            return Err(OrderKeyError::NotAscending(s(a), s(b)));
        }
    }
    let Some(a) = a else {
        let Some(b) = b else {
            return Ok(s(&[b'a', digits[0]]));
        };
        let ib = get_integer_part(b)?;
        let fb = &b[ib.len()..];
        if ib == smallest_integer(digits).as_slice() {
            let mut out = ib.to_vec();
            out.extend(midpoint(&[], Some(fb), digits)?);
            return Ok(s(&out));
        }
        if ib < b {
            return Ok(s(ib));
        }
        return match decrement_integer(ib, digits)? {
            Some(res) => Ok(s(&res)),
            None => Err(OrderKeyError::CannotDecrement),
        };
    };

    let Some(b) = b else {
        let ia = get_integer_part(a)?;
        let fa = &a[ia.len()..];
        return match increment_integer(ia, digits)? {
            Some(i) => Ok(s(&i)),
            None => {
                let mut out = ia.to_vec();
                out.extend(midpoint(fa, None, digits)?);
                Ok(s(&out))
            }
        };
    };

    let ia = get_integer_part(a)?;
    let fa = &a[ia.len()..];
    let ib = get_integer_part(b)?;
    let fb = &b[ib.len()..];
    if ia == ib {
        let mut out = ia.to_vec();
        out.extend(midpoint(fa, Some(fb), digits)?);
        return Ok(s(&out));
    }
    let Some(i) = increment_integer(ia, digits)? else {
        return Err(OrderKeyError::CannotIncrement);
    };
    if i.as_slice() < b {
        return Ok(s(&i));
    }
    let mut out = ia.to_vec();
    out.extend(midpoint(fa, None, digits)?);
    Ok(s(&out))
}

/// `generateNKeysBetween(a, b, n)`: `n` distinct sorted keys between `a`
/// and `b`. With both `None` returns `a0, a1, ...`; with one `None`,
/// consecutive "integer" keys; otherwise relatively short keys in between.
pub fn generate_n_keys_between(
    a: Option<&str>,
    b: Option<&str>,
    n: usize,
) -> Result<Vec<String>, OrderKeyError> {
    if n == 0 {
        return Ok(Vec::new());
    }
    if n == 1 {
        return Ok(vec![generate_key_between(a, b)?]);
    }
    if b.is_none() {
        let mut c = generate_key_between(a, b)?;
        let mut result = Vec::with_capacity(n);
        result.push(c.clone());
        for _ in 0..n - 1 {
            c = generate_key_between(Some(&c), b)?;
            result.push(c.clone());
        }
        return Ok(result);
    }
    if a.is_none() {
        let mut c = generate_key_between(a, b)?;
        let mut result = Vec::with_capacity(n);
        result.push(c.clone());
        for _ in 0..n - 1 {
            c = generate_key_between(a, Some(&c))?;
            result.push(c.clone());
        }
        result.reverse();
        return Ok(result);
    }
    let mid = n / 2;
    let c = generate_key_between(a, b)?;
    let mut result = generate_n_keys_between(a, Some(&c), mid)?;
    let rest = generate_n_keys_between(Some(&c), b, n - mid - 1)?;
    result.push(c);
    result.extend(rest);
    Ok(result)
}

// ---------------------------------------------------------------------------
// JS semantics helpers
// ---------------------------------------------------------------------------

/// JS `<`/`>` on strings: compares UTF-16 code units (which differs from
/// Rust's `str` order for characters outside the BMP).
pub(crate) fn js_str_cmp(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        return a.as_bytes().cmp(b.as_bytes());
    }
    a.encode_utf16().cmp(b.encode_utf16())
}

/// JS truthiness of an `index`: `null` and `""` are falsy.
fn truthy(index: Option<&str>) -> Option<&str> {
    index.filter(|s| !s.is_empty())
}

/// `ToNumber` on a string, enough for `null <= "..."` comparisons.
fn js_to_number(s: &str) -> f64 {
    let t = s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if t.is_empty() {
        return 0.0;
    }
    let radix = |p: &str, r: u32| {
        t.strip_prefix(p)
            .filter(|d| !d.is_empty())
            .and_then(|d| u128::from_str_radix(d, r).ok())
            .map(|v| v as f64)
    };
    for (p, r) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if t.starts_with(p) {
            return radix(p, r).unwrap_or(f64::NAN);
        }
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if t.chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
    {
        t.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}

/// JS `a <= b` where each side is a string or `null`.
fn js_le_opt(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => js_str_cmp(a, b) != Ordering::Greater,
        (None, None) => true,
        (None, Some(b)) => 0.0 <= js_to_number(b),
        (Some(a), None) => js_to_number(a) <= 0.0,
    }
}

/// `Array.prototype.sort` as V8 implements it (TimSort,
/// `third_party/v8/builtins/array-sort.tq`), returning the permutation:
/// `result[k]` is the original position of the element that ends up at `k`.
///
/// `less(a, b)` means `comparefn(a, b) < 0`, the only test V8 makes. Ported
/// so that comparators that are not a total order (upstream's
/// `orderByFractionalIndex` returns `1` both ways for unindexed elements)
/// give the same order as upstream running on V8.
pub(crate) fn js_sort_permutation(
    len: usize,
    mut less: impl FnMut(usize, usize) -> bool,
) -> Vec<usize> {
    let mut work: Vec<usize> = (0..len).collect();
    if len < 2 {
        return work;
    }
    let mut ts = TimSort {
        less: &mut less,
        min_gallop: MIN_GALLOP,
        runs: Vec::new(),
    };
    let mut remaining = len;
    let mut low = 0;
    let min_run_length = compute_min_run_length(remaining);
    while remaining != 0 {
        let mut current_run_length = ts.count_and_make_run(&mut work, low, low + remaining);
        if current_run_length < min_run_length {
            let forced_run_length = min_run_length.min(remaining);
            ts.binary_insertion_sort(
                &mut work,
                low,
                low + current_run_length,
                low + forced_run_length,
            );
            current_run_length = forced_run_length;
        }
        ts.runs.push((low, current_run_length));
        ts.merge_collapse(&mut work);
        low += current_run_length;
        remaining -= current_run_length;
    }
    ts.merge_force_collapse(&mut work);
    work
}

const MIN_GALLOP: usize = 7;

fn compute_min_run_length(n_arg: usize) -> usize {
    let mut n = n_arg;
    let mut r = 0;
    while n >= 64 {
        r |= n & 1;
        n >>= 1;
    }
    n + r
}

struct TimSort<'a, F: FnMut(usize, usize) -> bool> {
    less: &'a mut F,
    min_gallop: usize,
    /// Pending runs: `(base, length)`.
    runs: Vec<(usize, usize)>,
}

impl<F: FnMut(usize, usize) -> bool> TimSort<'_, F> {
    fn lt(&mut self, a: usize, b: usize) -> bool {
        (self.less)(a, b)
    }

    fn binary_insertion_sort(
        &mut self,
        w: &mut [usize],
        low: usize,
        start_arg: usize,
        high: usize,
    ) {
        let mut start = if low == start_arg {
            start_arg + 1
        } else {
            start_arg
        };
        while start < high {
            let mut left = low;
            let mut right = start;
            let pivot = w[start];
            while left < right {
                let mid = left + ((right - left) >> 1);
                if self.lt(pivot, w[mid]) {
                    right = mid;
                } else {
                    left = mid + 1;
                }
            }
            let mut p = start;
            while p > left {
                w[p] = w[p - 1];
                p -= 1;
            }
            w[left] = pivot;
            start += 1;
        }
    }

    fn count_and_make_run(&mut self, w: &mut [usize], low_arg: usize, high: usize) -> usize {
        let low = low_arg + 1;
        if low == high {
            return 1;
        }
        let mut run_length = 2;
        let element_low = w[low];
        let element_low_pre = w[low - 1];
        let is_descending = self.lt(element_low, element_low_pre);
        let mut previous = element_low;
        for &current in &w[low + 1..high] {
            let order_lt = self.lt(current, previous);
            if is_descending {
                if !order_lt {
                    break;
                }
            } else if order_lt {
                break;
            }
            previous = current;
            run_length += 1;
        }
        if is_descending {
            w[low_arg..low_arg + run_length].reverse();
        }
        run_length
    }

    fn run_invariant_established(&self, n: usize) -> bool {
        if n < 2 {
            return true;
        }
        let len_n = self.runs[n].1;
        let len_nm = self.runs[n - 1].1;
        let len_nmm = self.runs[n - 2].1;
        len_nmm > len_nm + len_n
    }

    fn merge_collapse(&mut self, w: &mut [usize]) {
        while self.runs.len() > 1 {
            let mut n = self.runs.len() - 2;
            if !self.run_invariant_established(n + 1) || !self.run_invariant_established(n) {
                if self.runs[n - 1].1 < self.runs[n + 1].1 {
                    n -= 1;
                }
                self.merge_at(w, n);
            } else if self.runs[n].1 <= self.runs[n + 1].1 {
                self.merge_at(w, n);
            } else {
                break;
            }
        }
    }

    fn merge_force_collapse(&mut self, w: &mut [usize]) {
        while self.runs.len() > 1 {
            let mut n = self.runs.len() - 2;
            if n > 0 && self.runs[n - 1].1 < self.runs[n + 1].1 {
                n -= 1;
            }
            self.merge_at(w, n);
        }
    }

    fn merge_at(&mut self, w: &mut [usize], i: usize) {
        let (mut base_a, mut length_a) = self.runs[i];
        let (base_b, mut length_b) = self.runs[i + 1];
        self.runs[i].1 = length_a + length_b;
        self.runs.remove(i + 1);

        // Where does b start in a? Elements in a before that can be ignored,
        // because they are already in place.
        let key_right = w[base_b];
        let k = self.gallop_right(w, key_right, base_a, length_a, 0);
        base_a += k;
        length_a -= k;
        if length_a == 0 {
            return;
        }

        // Where does a end in b? Elements in b after that can be ignored,
        // because they are already in place.
        let key_left = w[base_a + length_a - 1];
        length_b = self.gallop_left(w, key_left, base_b, length_b, length_b - 1);
        if length_b == 0 {
            return;
        }

        if length_a <= length_b {
            self.merge_low(w, base_a, length_a, base_b, length_b);
        } else {
            self.merge_high(w, base_a, length_a, base_b, length_b);
        }
    }

    /// Leftmost position in `array[base..base+length]` at which `key` belongs.
    fn gallop_left(
        &mut self,
        array: &[usize],
        key: usize,
        base: usize,
        length: usize,
        hint: usize,
    ) -> usize {
        let mut last_ofs: isize = 0;
        let mut offset: isize = 1;
        let hint_i = hint as isize;
        if self.lt(array[base + hint], key) {
            // a[hint] < key: gallop right
            let max_ofs = (length - hint) as isize;
            while offset < max_ofs {
                if !self.lt(array[base + hint + offset as usize], key) {
                    break;
                }
                last_ofs = offset;
                offset = (offset << 1) + 1;
            }
            if offset > max_ofs {
                offset = max_ofs;
            }
            last_ofs += hint_i;
            offset += hint_i;
        } else {
            // key <= a[hint]: gallop left
            let max_ofs = hint_i + 1;
            while offset < max_ofs {
                if self.lt(array[base + hint - offset as usize], key) {
                    break;
                }
                last_ofs = offset;
                offset = (offset << 1) + 1;
            }
            if offset > max_ofs {
                offset = max_ofs;
            }
            let tmp = last_ofs;
            last_ofs = hint_i - offset;
            offset = hint_i - tmp;
        }
        last_ofs += 1;
        while last_ofs < offset {
            let m = last_ofs + ((offset - last_ofs) >> 1);
            if self.lt(array[base + m as usize], key) {
                last_ofs = m + 1;
            } else {
                offset = m;
            }
        }
        offset as usize
    }

    /// Rightmost position in `array[base..base+length]` at which `key` belongs.
    fn gallop_right(
        &mut self,
        array: &[usize],
        key: usize,
        base: usize,
        length: usize,
        hint: usize,
    ) -> usize {
        let mut last_ofs: isize = 0;
        let mut offset: isize = 1;
        let hint_i = hint as isize;
        if self.lt(key, array[base + hint]) {
            // key < a[hint]: gallop left
            let max_ofs = hint_i + 1;
            while offset < max_ofs {
                if !self.lt(key, array[base + hint - offset as usize]) {
                    break;
                }
                last_ofs = offset;
                offset = (offset << 1) + 1;
            }
            if offset > max_ofs {
                offset = max_ofs;
            }
            let tmp = last_ofs;
            last_ofs = hint_i - offset;
            offset = hint_i - tmp;
        } else {
            // a[hint] <= key: gallop right
            let max_ofs = (length - hint) as isize;
            while offset < max_ofs {
                if self.lt(key, array[base + hint + offset as usize]) {
                    break;
                }
                last_ofs = offset;
                offset = (offset << 1) + 1;
            }
            if offset > max_ofs {
                offset = max_ofs;
            }
            last_ofs += hint_i;
            offset += hint_i;
        }
        last_ofs += 1;
        while last_ofs < offset {
            let m = last_ofs + ((offset - last_ofs) >> 1);
            if self.lt(key, array[base + m as usize]) {
                offset = m;
            } else {
                last_ofs = m + 1;
            }
        }
        offset as usize
    }

    fn merge_low(
        &mut self,
        w: &mut [usize],
        base_a: usize,
        length_a_arg: usize,
        base_b: usize,
        length_b_arg: usize,
    ) {
        let mut length_a = length_a_arg;
        let mut length_b = length_b_arg;
        let temp: Vec<usize> = w[base_a..base_a + length_a].to_vec();

        let mut dest = base_a;
        let mut cursor_temp = 0;
        let mut cursor_b = base_b;

        w[dest] = w[cursor_b];
        dest += 1;
        cursor_b += 1;

        enum Exit {
            Succeed,
            CopyB,
        }
        let exit = 'outer: {
            length_b -= 1;
            if length_b == 0 {
                break 'outer Exit::Succeed;
            }
            if length_a == 1 {
                break 'outer Exit::CopyB;
            }
            let mut min_gallop = self.min_gallop;
            loop {
                let mut nof_wins_a = 0;
                let mut nof_wins_b = 0;
                loop {
                    if self.lt(w[cursor_b], temp[cursor_temp]) {
                        w[dest] = w[cursor_b];
                        dest += 1;
                        cursor_b += 1;
                        nof_wins_b += 1;
                        length_b -= 1;
                        nof_wins_a = 0;
                        if length_b == 0 {
                            break 'outer Exit::Succeed;
                        }
                        if nof_wins_b >= min_gallop {
                            break;
                        }
                    } else {
                        w[dest] = temp[cursor_temp];
                        dest += 1;
                        cursor_temp += 1;
                        nof_wins_a += 1;
                        length_a -= 1;
                        nof_wins_b = 0;
                        if length_a == 1 {
                            break 'outer Exit::CopyB;
                        }
                        if nof_wins_a >= min_gallop {
                            break;
                        }
                    }
                }

                min_gallop += 1;
                let mut first_iteration = true;
                while nof_wins_a >= MIN_GALLOP || nof_wins_b >= MIN_GALLOP || first_iteration {
                    first_iteration = false;
                    min_gallop = 1.max(min_gallop - 1);
                    self.min_gallop = min_gallop;

                    nof_wins_a = self.gallop_right(&temp, w[cursor_b], cursor_temp, length_a, 0);
                    if nof_wins_a > 0 {
                        w[dest..dest + nof_wins_a]
                            .copy_from_slice(&temp[cursor_temp..cursor_temp + nof_wins_a]);
                        dest += nof_wins_a;
                        cursor_temp += nof_wins_a;
                        length_a -= nof_wins_a;
                        if length_a == 1 {
                            break 'outer Exit::CopyB;
                        }
                        // lengthA == 0 is impossible now if the comparison
                        // function is consistent, but we can't assume that it is.
                        if length_a == 0 {
                            break 'outer Exit::Succeed;
                        }
                    }
                    w[dest] = w[cursor_b];
                    dest += 1;
                    cursor_b += 1;
                    length_b -= 1;
                    if length_b == 0 {
                        break 'outer Exit::Succeed;
                    }

                    nof_wins_b = self.gallop_left(w, temp[cursor_temp], cursor_b, length_b, 0);
                    if nof_wins_b > 0 {
                        w.copy_within(cursor_b..cursor_b + nof_wins_b, dest);
                        dest += nof_wins_b;
                        cursor_b += nof_wins_b;
                        length_b -= nof_wins_b;
                        if length_b == 0 {
                            break 'outer Exit::Succeed;
                        }
                    }
                    w[dest] = temp[cursor_temp];
                    dest += 1;
                    cursor_temp += 1;
                    length_a -= 1;
                    if length_a == 1 {
                        break 'outer Exit::CopyB;
                    }
                }
                min_gallop += 1; // Penalize it for leaving galloping mode
                self.min_gallop = min_gallop;
            }
        };
        match exit {
            Exit::Succeed => {
                if length_a > 0 {
                    w[dest..dest + length_a]
                        .copy_from_slice(&temp[cursor_temp..cursor_temp + length_a]);
                }
            }
            Exit::CopyB => {
                // The last element of run A belongs at the end of the merge.
                w.copy_within(cursor_b..cursor_b + length_b, dest);
                w[dest + length_b] = temp[cursor_temp];
            }
        }
    }

    fn merge_high(
        &mut self,
        w: &mut [usize],
        base_a: usize,
        length_a_arg: usize,
        base_b: usize,
        length_b_arg: usize,
    ) {
        let mut length_a = length_a_arg;
        let mut length_b = length_b_arg;
        let temp: Vec<usize> = w[base_b..base_b + length_b].to_vec();

        // Cursors are signed: they may step to -1 just before finishing.
        let mut dest = (base_b + length_b - 1) as isize;
        let mut cursor_temp = length_b as isize - 1;
        let mut cursor_a = (base_a + length_a - 1) as isize;

        w[dest as usize] = w[cursor_a as usize];
        dest -= 1;
        cursor_a -= 1;

        enum Exit {
            Succeed,
            CopyA,
        }
        let exit = 'outer: {
            length_a -= 1;
            if length_a == 0 {
                break 'outer Exit::Succeed;
            }
            if length_b == 1 {
                break 'outer Exit::CopyA;
            }
            let mut min_gallop = self.min_gallop;
            loop {
                let mut nof_wins_a = 0;
                let mut nof_wins_b = 0;
                loop {
                    if self.lt(temp[cursor_temp as usize], w[cursor_a as usize]) {
                        w[dest as usize] = w[cursor_a as usize];
                        dest -= 1;
                        cursor_a -= 1;
                        nof_wins_a += 1;
                        length_a -= 1;
                        nof_wins_b = 0;
                        if length_a == 0 {
                            break 'outer Exit::Succeed;
                        }
                        if nof_wins_a >= min_gallop {
                            break;
                        }
                    } else {
                        w[dest as usize] = temp[cursor_temp as usize];
                        dest -= 1;
                        cursor_temp -= 1;
                        nof_wins_b += 1;
                        length_b -= 1;
                        nof_wins_a = 0;
                        if length_b == 1 {
                            break 'outer Exit::CopyA;
                        }
                        if nof_wins_b >= min_gallop {
                            break;
                        }
                    }
                }

                min_gallop += 1;
                let mut first_iteration = true;
                while nof_wins_a >= MIN_GALLOP || nof_wins_b >= MIN_GALLOP || first_iteration {
                    first_iteration = false;
                    min_gallop = 1.max(min_gallop - 1);
                    self.min_gallop = min_gallop;

                    let k = self.gallop_right(
                        w,
                        temp[cursor_temp as usize],
                        base_a,
                        length_a,
                        length_a - 1,
                    );
                    nof_wins_a = length_a - k;
                    if nof_wins_a > 0 {
                        dest -= nof_wins_a as isize;
                        cursor_a -= nof_wins_a as isize;
                        let from = (cursor_a + 1) as usize;
                        w.copy_within(from..from + nof_wins_a, (dest + 1) as usize);
                        length_a -= nof_wins_a;
                        if length_a == 0 {
                            break 'outer Exit::Succeed;
                        }
                    }
                    w[dest as usize] = temp[cursor_temp as usize];
                    dest -= 1;
                    cursor_temp -= 1;
                    length_b -= 1;
                    if length_b == 1 {
                        break 'outer Exit::CopyA;
                    }

                    let k =
                        self.gallop_left(&temp, w[cursor_a as usize], 0, length_b, length_b - 1);
                    nof_wins_b = length_b - k;
                    if nof_wins_b > 0 {
                        dest -= nof_wins_b as isize;
                        cursor_temp -= nof_wins_b as isize;
                        let from = (cursor_temp + 1) as usize;
                        let to = (dest + 1) as usize;
                        w[to..to + nof_wins_b].copy_from_slice(&temp[from..from + nof_wins_b]);
                        length_b -= nof_wins_b;
                        if length_b == 1 {
                            break 'outer Exit::CopyA;
                        }
                        // lengthB == 0 is impossible now if the comparison
                        // function is consistent, but we can't assume that it is.
                        if length_b == 0 {
                            break 'outer Exit::Succeed;
                        }
                    }
                    w[dest as usize] = w[cursor_a as usize];
                    dest -= 1;
                    cursor_a -= 1;
                    length_a -= 1;
                    if length_a == 0 {
                        break 'outer Exit::Succeed;
                    }
                }
                min_gallop += 1;
                self.min_gallop = min_gallop;
            }
        };
        match exit {
            Exit::Succeed => {
                if length_b > 0 {
                    let to = (dest - (length_b as isize - 1)) as usize;
                    w[to..to + length_b].copy_from_slice(&temp[..length_b]);
                }
            }
            Exit::CopyA => {
                // The first element of run B belongs at the front of the merge.
                dest -= length_a as isize;
                cursor_a -= length_a as isize;
                let from = (cursor_a + 1) as usize;
                w.copy_within(from..from + length_a, (dest + 1) as usize);
                w[dest as usize] = temp[cursor_temp as usize];
            }
        }
    }
}

// ---------------------------------------------------------------------------
// packages/element/src/fractionalIndex.ts
// ---------------------------------------------------------------------------

/// `InvalidFractionalIndexError` (`code: "ELEMENT_HAS_INVALID_INDEX"`), with
/// the messages upstream logs alongside it.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{}", messages.join("\n\n"))]
pub struct InvalidFractionalIndexError {
    pub messages: Vec<String>,
}

impl InvalidFractionalIndexError {
    pub const CODE: &'static str = "ELEMENT_HAS_INVALID_INDEX";
}

/// `stringifyElement` inside `validateFractionalIndices`.
fn stringify_element(element: Option<&Element>) -> String {
    match element {
        None => "undefined:undefined:undefined:undefined:undefined:undefined".into(),
        Some(e) => format!(
            "{}:{}:{}:{}:{}:{}",
            e.index.as_deref().unwrap_or("null"),
            e.id,
            e.type_name(),
            e.is_deleted,
            e.version,
            e.version_nonce
        ),
    }
}

/// `isTextBindableContainer(element)` (with `includeLocked = true`).
fn is_text_bindable_container(element: &Element) -> bool {
    matches!(
        element.data,
        ElementData::Rectangle
            | ElementData::StickyNote { .. }
            | ElementData::Diamond
            | ElementData::Ellipse
            | ElementData::Arrow(_)
    )
}

/// `hasBoundTextElement(element)`.
fn has_bound_text_element(element: &Element) -> bool {
    is_text_bindable_container(element)
        && element
            .bound_elements
            .as_ref()
            .is_some_and(|b| b.iter().any(|b| b.kind == BoundElementType::Text))
}

/// `getBoundTextElementId(container)`: `""` counts as no id (`|| null`).
fn get_bound_text_element_id(container: &Element) -> Option<&str> {
    container.bound_text_id().filter(|id| !id.is_empty())
}

/// `validateFractionalIndices(elements, { includeBoundTextValidation })`.
///
/// Checks that every index is a valid key and strictly increases along the
/// array; with `include_bound_text_validation`, also that a container's
/// bound text sits above it. Upstream logs and optionally throws; here the
/// error is returned and the caller decides (`shouldThrow`).
///
/// DEVIATION: `ignoreLogs` and `reconciliationContext` only affect upstream's
/// `console.error` output, which we don't produce.
pub fn validate_fractional_indices(
    elements: &[Element],
    include_bound_text_validation: bool,
) -> Result<(), InvalidFractionalIndexError> {
    let mut error_messages = Vec::new();
    let at =
        |i: isize| -> Option<&Element> { usize::try_from(i).ok().and_then(|i| elements.get(i)) };

    let elements_map: Option<HashMap<&str, &Element>> = include_bound_text_validation
        .then(|| elements.iter().map(|e| (e.id.as_str(), e)).collect());

    for i in 0..elements.len() as isize {
        let index = at(i).and_then(|e| e.index.as_deref());
        let predecessor_index = at(i - 1).and_then(|e| e.index.as_deref());
        let successor_index = at(i + 1).and_then(|e| e.index.as_deref());

        if !is_valid_fractional_index(index, predecessor_index, successor_index) {
            error_messages.push(format!(
                "Fractional indices invariant has been compromised: \"{}\", \"{}\", \"{}\"",
                stringify_element(at(i - 1)),
                stringify_element(at(i)),
                stringify_element(at(i + 1)),
            ));
        }

        // disabled by default, as we don't fix it
        if let Some(elements_map) = &elements_map {
            let container = &elements[i as usize];
            if has_bound_text_element(container) && !container.is_deleted {
                let text = get_bound_text_element_id(container).and_then(|id| elements_map.get(id));
                if let Some(text) = text {
                    if !text.is_deleted
                        && js_le_opt(text.index.as_deref(), container.index.as_deref())
                    {
                        error_messages.push(format!(
                            "Fractional indices invariant for bound elements has been compromised: \"{}\", \"{}\"",
                            stringify_element(Some(text)),
                            stringify_element(Some(container)),
                        ));
                    }
                }
            }
        }
    }

    if error_messages.is_empty() {
        Ok(())
    } else {
        Err(InvalidFractionalIndexError {
            messages: error_messages,
        })
    }
}

/// `isOrderedElement`: whether the element has a (truthy) index, i.e. was
/// ordered before. The index itself does not have to be valid.
fn is_ordered_element(element: &Element) -> bool {
    truthy(element.index.as_deref()).is_some()
}

/// `orderByFractionalIndex(elements)`: sort by index, breaking ties by id;
/// when either element has no index the comparator returns `1`
/// ("defensively keep the array order"). That comparator is not a total
/// order, so the result depends on the sort algorithm: we reproduce V8's
/// (see [`js_sort_permutation`]).
pub fn order_by_fractional_index(elements: &mut Vec<Element>) {
    let permutation = js_sort_permutation(elements.len(), |a, b| {
        let (a, b) = (&elements[a], &elements[b]);
        if is_ordered_element(a) && is_ordered_element(b) {
            let (ia, ib) = (
                a.index.as_deref().unwrap_or(""),
                b.index.as_deref().unwrap_or(""),
            );
            return match js_str_cmp(ia, ib) {
                Ordering::Less => true,
                Ordering::Greater => false,
                // break ties based on the element id
                Ordering::Equal => js_str_cmp(&a.id, &b.id) == Ordering::Less,
            };
        }
        // defensively keep the array order (comparator returns 1)
        false
    });
    let mut slots: Vec<Option<Element>> = std::mem::take(elements).into_iter().map(Some).collect();
    *elements = permutation
        .into_iter()
        .map(|i| {
            slots[i]
                .take()
                .expect("permutation visits each element once")
        })
        .collect();
}

/// `syncMovedIndices(elements, movedElements)`: give the moved elements
/// (by id) indices that fit their array position, touching nothing else. If
/// that fails or leaves the array invalid, falls back to
/// [`sync_invalid_indices`].
///
/// The only error is one from that fallback (upstream throws from it too).
pub fn sync_moved_indices<S>(
    elements: &mut [Element],
    moved_element_ids: &HashSet<S>,
    env: &mut dyn Env,
) -> Result<(), OrderKeyError>
where
    S: Borrow<str> + Hash + Eq,
{
    let attempt = || -> Option<Vec<(usize, String)>> {
        let indices_groups =
            get_moved_indices_groups(elements, |id| moved_element_ids.contains(id));

        // try generating indices, throws on invalid movedElements
        let elements_updates = generate_indices(elements, indices_groups).ok()?;
        let mut candidates: Vec<Option<&str>> =
            elements.iter().map(|e| e.index.as_deref()).collect();
        for (i, index) in &elements_updates {
            candidates[*i] = Some(index.as_str());
        }

        // ensure next indices are valid before mutation, throws on invalid ones
        // (we don't autofix invalid bound text indices, hence don't include it
        // in the validation)
        indices_are_valid(&candidates).then_some(elements_updates)
    };

    match attempt() {
        Some(elements_updates) => {
            // split mutation so we don't end up in an inconsistent state
            for (i, index) in elements_updates {
                mutate_element(&mut elements[i], env, |e| e.index = Some(index));
            }
            Ok(())
        }
        // fallback to default sync
        None => sync_invalid_indices(elements, env),
    }
}

/// `syncInvalidIndices(elements)`: re-index every element whose index is
/// missing, malformed or out of order with its neighbours, keeping valid
/// indices as they are.
///
/// WARN (upstream): in edge cases it could modify elements which were not
/// moved, as it's impossible to guess the actually moved elements from the
/// array itself.
///
/// Fails, without changing anything, only if a key cannot be generated
/// between the bounds it found (upstream throws in that case too).
pub fn sync_invalid_indices(
    elements: &mut [Element],
    env: &mut dyn Env,
) -> Result<(), OrderKeyError> {
    let indices_groups = get_invalid_indices_groups(elements);
    let elements_updates = generate_indices(elements, indices_groups)?;
    for (i, index) in elements_updates {
        mutate_element(&mut elements[i], env, |e| e.index = Some(index));
    }
    Ok(())
}

/// `syncInvalidIndicesImmutable(elements)`: like [`sync_invalid_indices`],
/// but on copies (`newElementWith(element, {index})`); returns the elements
/// in array order. If a key cannot be generated nothing is re-indexed
/// (upstream throws).
pub fn sync_invalid_indices_immutable(elements: &[Element], env: &mut dyn Env) -> Vec<Element> {
    let mut synced = elements.to_vec();
    let indices_groups = get_invalid_indices_groups(elements);
    if let Ok(elements_updates) = generate_indices(elements, indices_groups) {
        for (i, index) in elements_updates {
            crate::transform::update::new_element_with(
                &mut synced[i],
                env,
                &crate::transform::update::Updates::new().str("index", &index),
                false,
            );
        }
    }
    synced
}

/// `validateFractionalIndices` without bound text validation, reduced to
/// "would it throw", over candidate indices.
fn indices_are_valid(indices: &[Option<&str>]) -> bool {
    (0..indices.len()).all(|i| {
        let predecessor = if i == 0 { None } else { indices[i - 1] };
        let successor = indices.get(i + 1).copied().flatten();
        is_valid_fractional_index(indices[i], predecessor, successor)
    })
}

/// `getMovedIndicesGroups`: contiguous groups of positions of moved
/// elements. The first and last item of each group are the positions of the
/// lower and upper bound (`-1` / `len` past the ends).
fn get_moved_indices_groups(
    elements: &[Element],
    is_moved: impl Fn(&str) -> bool,
) -> Vec<Vec<isize>> {
    let mut indices_groups = Vec::new();
    let len = elements.len() as isize;
    let mut i: isize = 0;

    while i < len {
        if is_moved(&elements[i as usize].id) {
            let mut indices_group = vec![i - 1, i]; // push the lower bound index as the first item
            loop {
                i += 1;
                if i >= len || !is_moved(&elements[i as usize].id) {
                    break;
                }
                indices_group.push(i);
            }
            indices_group.push(i); // push the upper bound index as the last item
            indices_groups.push(indices_group);
        } else {
            i += 1;
        }
    }
    indices_groups
}

/// `getInvalidIndicesGroups`: contiguous groups of positions with invalid
/// indices. The first and last item of each group are the positions of the
/// found lower and upper bound, which do NOT have to be contiguous with it.
fn get_invalid_indices_groups(elements: &[Element]) -> Vec<Vec<isize>> {
    let len = elements.len() as isize;
    let index_at = |i: isize| -> Option<&str> {
        usize::try_from(i)
            .ok()
            .and_then(|i| elements.get(i))
            .and_then(|e| truthy(e.index.as_deref()))
    };
    let mut indices_groups = Vec::new();

    // once we find lowerBound / upperBound, it cannot be lower than that, so
    // we cache it for better perf.
    let mut lower_bound_index: isize = -1;
    let mut upper_bound_index: isize = 0;

    // @returns maybe valid lowerBound
    let get_lower_bound = |index: isize, lower_bound_index: isize| -> (Option<&str>, isize) {
        let lower_bound = index_at(lower_bound_index);
        // we are already iterating left to right, therefore there is no need
        // for additional looping
        let candidate = index_at(index - 1);
        match (lower_bound, candidate) {
            // first lowerBound / next lowerBound
            // WARN: candidate's index could be higher or same as the current element's index
            (None, Some(c)) => (Some(c), index - 1),
            (Some(l), Some(c)) if js_str_cmp(c, l) == Ordering::Greater => (Some(c), index - 1),
            // cache hit! take the last lower bound
            _ => (lower_bound, lower_bound_index),
        }
    };

    // @returns always valid upperBound
    let get_upper_bound = |index: isize, upper_bound_index: isize| -> (Option<&str>, isize) {
        let upper_bound = index_at(upper_bound_index);
        // cache hit! don't let it find the upper bound again
        if upper_bound.is_some() && index < upper_bound_index {
            return (upper_bound, upper_bound_index);
        }
        // set the current upperBoundIndex as the starting point
        let mut i = upper_bound_index;
        loop {
            i += 1;
            if i >= len {
                break;
            }
            let candidate = index_at(i);
            match (upper_bound, candidate) {
                // first upperBound / next upperBound
                (None, Some(c)) => return (Some(c), i),
                (Some(u), Some(c)) if js_str_cmp(c, u) == Ordering::Greater => return (Some(c), i),
                _ => {}
            }
        }
        // we reached the end, sky is the limit
        (None, i)
    };

    let mut i: isize = 0;
    while i < len {
        let current = elements[i as usize].index.as_deref();
        let (lower_bound, lbi) = get_lower_bound(i, lower_bound_index);
        let (upper_bound, ubi) = get_upper_bound(i, upper_bound_index);
        lower_bound_index = lbi;
        upper_bound_index = ubi;

        if !is_valid_fractional_index(current, lower_bound, upper_bound) {
            // push the lower bound index as the first item
            let mut indices_group = vec![lower_bound_index, i];
            loop {
                i += 1;
                if i >= len {
                    break;
                }
                let current = elements[i as usize].index.as_deref();
                let (next_lower_bound, next_lower_bound_index) =
                    get_lower_bound(i, lower_bound_index);
                let (next_upper_bound, next_upper_bound_index) =
                    get_upper_bound(i, upper_bound_index);

                if is_valid_fractional_index(current, next_lower_bound, next_upper_bound) {
                    break;
                }

                // assign bounds only for the moved elements
                lower_bound_index = next_lower_bound_index;
                upper_bound_index = next_upper_bound_index;

                indices_group.push(i);
            }
            // push the upper bound index as the last item
            indices_group.push(upper_bound_index);
            indices_groups.push(indices_group);
        } else {
            i += 1;
        }
    }
    indices_groups
}

/// `isValidFractionalIndex(index, predecessor, successor)`.
fn is_valid_fractional_index(
    index: Option<&str>,
    predecessor: Option<&str>,
    successor: Option<&str>,
) -> bool {
    let Some(index) = truthy(index) else {
        return false;
    };
    // Format validation
    if validate_order_key(index).is_err() {
        return false;
    }
    let lt = |a: &str, b: &str| js_str_cmp(a, b) == Ordering::Less;
    match (truthy(predecessor), truthy(successor)) {
        (Some(p), Some(s)) => lt(p, index) && lt(index, s),
        // first element
        (None, Some(s)) => lt(index, s),
        // last element
        (Some(p), None) => lt(p, index),
        // only element in the array
        (None, None) => true,
    }
}

/// `generateIndices(elements, indicesGroups)`: new indices keyed by array
/// position, in the order upstream's `Map` iterates them.
fn generate_indices(
    elements: &[Element],
    indices_groups: Vec<Vec<isize>>,
) -> Result<Vec<(usize, String)>, OrderKeyError> {
    // `elements[i]?.index`: untouched, so `""` reaches the generator (and fails).
    let index_at = |i: isize| -> Option<&str> {
        usize::try_from(i)
            .ok()
            .and_then(|i| elements.get(i))
            .and_then(|e| e.index.as_deref())
    };
    let mut updates: Vec<(usize, String)> = Vec::new();
    let mut position: HashMap<usize, usize> = HashMap::new();

    for mut indices in indices_groups {
        let lower_bound_index = indices.remove(0);
        let upper_bound_index = indices.pop().expect("group has bounds");

        let fractional_indices = generate_n_keys_between(
            index_at(lower_bound_index),
            index_at(upper_bound_index),
            indices.len(),
        )?;

        for (i, index) in indices.into_iter().zip(fractional_indices) {
            let element = i as usize;
            match position.get(&element) {
                Some(&p) => updates[p].1 = index,
                None => {
                    position.insert(element, updates.len());
                    updates.push((element, index));
                }
            }
        }
    }
    Ok(updates)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keys from rocicorp/fractional-indexing's own test suite (values
    /// confirmed against the vendored `index.ts` under Node).
    #[test]
    fn generate_key_between_cases() {
        let cases: &[(Option<&str>, Option<&str>, &str)] = &[
            (None, None, "a0"),
            (None, Some("a0"), "Zz"),
            (None, Some("Zz"), "Zy"),
            (Some("a0"), None, "a1"),
            (Some("a1"), None, "a2"),
            (Some("a0"), Some("a1"), "a0V"),
            (Some("a1"), Some("a2"), "a1V"),
            (Some("a0V"), Some("a1"), "a0l"),
            (Some("Zz"), Some("a0"), "ZzV"),
            (Some("Zz"), Some("a1"), "a0"),
            (None, Some("Y00"), "Xzzz"),
            (Some("bzz"), None, "c000"),
            (Some("a0"), Some("a0V"), "a0G"),
            (Some("a0"), Some("a0G"), "a08"),
            (Some("b125"), Some("b129"), "b127"),
            (Some("a0"), Some("a1V"), "a1"),
            (Some("Zz"), Some("a01"), "a0"),
            (None, Some("a0V"), "a0"),
            (None, Some("b999"), "b99"),
            (
                None,
                Some("A00000000000000000000000000"),
                "invalid order key: A00000000000000000000000000",
            ),
            (
                None,
                Some("A000000000000000000000000001"),
                "A000000000000000000000000000V",
            ),
            (
                Some("zzzzzzzzzzzzzzzzzzzzzzzzzzy"),
                None,
                "zzzzzzzzzzzzzzzzzzzzzzzzzzz",
            ),
            (
                Some("zzzzzzzzzzzzzzzzzzzzzzzzzzz"),
                None,
                "zzzzzzzzzzzzzzzzzzzzzzzzzzzV",
            ),
            (Some("a00"), None, "invalid order key: a00"),
            (Some("a00"), Some("a1"), "invalid order key: a00"),
            (Some("0"), Some("1"), "invalid order key head: 0"),
            (Some("a1"), Some("a0"), "a1 >= a0"),
            (Some(""), None, "invalid order key head: undefined"),
        ];
        for (a, b, expected) in cases {
            let actual = generate_key_between(*a, *b).unwrap_or_else(|e| e.to_string());
            assert_eq!(&actual, expected, "generateKeyBetween({a:?}, {b:?})");
        }
    }

    #[test]
    fn generate_n_keys_between_cases() {
        let cases: &[(Option<&str>, Option<&str>, usize, &str)] = &[
            (None, None, 5, "a0 a1 a2 a3 a4"),
            (Some("a4"), None, 10, "a5 a6 a7 a8 a9 aA aB aC aD aE"),
            (None, Some("a0"), 5, "Zv Zw Zx Zy Zz"),
            (
                Some("a0"),
                Some("a2"),
                20,
                "a04 a08 a0G a0K a0O a0V a0Z a0d a0l a0t a1 a14 a18 a1G a1O a1V a1Z a1d a1l a1t",
            ),
        ];
        for (a, b, n, expected) in cases {
            let actual = generate_n_keys_between(*a, *b, *n).unwrap().join(" ");
            assert_eq!(&actual, expected, "generateNKeysBetween({a:?}, {b:?}, {n})");
        }
    }

    #[test]
    fn js_sort_matches_stable_sort_for_total_orders() {
        // For a consistent comparator any correct sort gives the stable order.
        let mut seed: u64 = 12345;
        for len in [0usize, 1, 2, 5, 63, 64, 65, 200, 1000, 5000] {
            let keys: Vec<u32> = (0..len)
                .map(|_| {
                    seed = seed
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    ((seed >> 33) % 50) as u32
                })
                .collect();
            let perm = js_sort_permutation(len, |a, b| keys[a] < keys[b]);
            let mut expected: Vec<usize> = (0..len).collect();
            expected.sort_by_key(|&i| keys[i]);
            assert_eq!(perm, expected, "len {len}");
        }
    }

    #[test]
    fn js_to_number_basics() {
        assert_eq!(js_to_number(""), 0.0);
        assert_eq!(js_to_number(" 12 "), 12.0);
        assert_eq!(js_to_number("0x10"), 16.0);
        assert!(js_to_number("a1").is_nan());
        assert!(js_le_opt(None, None));
        assert!(!js_le_opt(None, Some("a1")));
    }
}
