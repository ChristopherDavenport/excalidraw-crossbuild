//! JavaScript value semantics on raw JSON, as `restore.ts` applies them to
//! the loose objects it reads from files: `||`, `??`, truthiness,
//! `isFiniteNumber` and `ToNumber`.
//!
//! A missing key is JS `undefined` and is represented as `None`.

use serde_json::Value;

use crate::json::number;
use crate::model::JsonMap;
use crate::text::unicode::js_trim;

/// Property lookup: `None` is `undefined`.
pub(crate) fn get<'a>(m: &'a JsonMap, key: &str) -> Option<&'a Value> {
    m.get(key)
}

/// JS truthiness of a value (`undefined` is falsy).
pub(crate) fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

/// `v == null`: `undefined` or `null`.
pub(crate) fn nullish(v: Option<&Value>) -> bool {
    matches!(v, None | Some(Value::Null))
}

/// `v || fallback`.
pub(crate) fn or(v: Option<&Value>, fallback: Value) -> Value {
    if truthy(v) {
        v.cloned().unwrap_or(fallback)
    } else {
        fallback
    }
}

/// `v ?? fallback`.
pub(crate) fn coalesce(v: Option<&Value>, fallback: Value) -> Value {
    if nullish(v) {
        fallback
    } else {
        v.cloned().unwrap_or(fallback)
    }
}

/// `isFiniteNumber` (`@excalidraw/math`).
pub(crate) fn finite_number(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64).filter(|f| f.is_finite())
}

/// JS `ToNumber`, as arithmetic and relational operators apply it.
/// `undefined` (and objects, arrays with more than one item) give NaN.
pub(crate) fn to_number(v: Option<&Value>) -> f64 {
    match v {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => string_to_number(s),
        // `[x]` converts through its string form, `[]` is 0
        Some(Value::Array(a)) => match a.as_slice() {
            [] => 0.0,
            [x] if !matches!(x, Value::Array(_) | Value::Object(_)) => match x {
                Value::Null => 0.0,
                Value::String(s) => string_to_number(s),
                Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
                // String(true) is "true"
                _ => f64::NAN,
            },
            _ => f64::NAN,
        },
        Some(Value::Object(_)) => f64::NAN,
    }
}

/// `StringToNumber`: decimal literals (with sign, exponent, `Infinity`) and
/// `0x` / `0o` / `0b` integers, surrounded by optional whitespace.
pub(crate) fn string_to_number(s: &str) -> f64 {
    let t = js_trim(s);
    if t.is_empty() {
        return 0.0;
    }
    let radix = match t.get(..2) {
        Some("0x" | "0X") => Some(16),
        Some("0o" | "0O") => Some(8),
        Some("0b" | "0B") => Some(2),
        _ => None,
    };
    if let Some(radix) = radix {
        let digits = &t[2..];
        if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
            return f64::NAN;
        }
        return digits.chars().fold(0.0, |acc, c| {
            acc * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0))
        });
    }
    let (sign, body) = match t.as_bytes()[0] {
        b'-' => (-1.0, &t[1..]),
        b'+' => (1.0, &t[1..]),
        _ => (1.0, t),
    };
    if body == "Infinity" {
        return sign * f64::INFINITY;
    }
    // StrUnsignedDecimalLiteral
    let b = body.as_bytes();
    let mut i = 0;
    let mut mantissa = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        mantissa += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            mantissa += 1;
        }
    }
    if mantissa == 0 {
        return f64::NAN;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return f64::NAN;
        }
    }
    if i != b.len() {
        return f64::NAN;
    }
    body.parse::<f64>().map(|f| sign * f).unwrap_or(f64::NAN)
}

/// A number as JS would hold it, as JSON (`NaN`/`Infinity` become `null`,
/// as `JSON.stringify` writes them).
pub(crate) fn num(v: f64) -> Value {
    number(v)
}

/// `Math.abs(a - b)`-style reads of a JSON number pair: `point[i]`.
pub(crate) fn point_coord(p: &Value, i: usize) -> f64 {
    to_number(p.as_array().and_then(|a| a.get(i)))
}

/// `isValidPoint` (`@excalidraw/math`): a two-item array of finite numbers.
pub(crate) fn valid_point(p: &Value) -> Option<[f64; 2]> {
    let a = p.as_array()?;
    if a.len() != 2 {
        return None;
    }
    Some([finite_number(a.first())?, finite_number(a.get(1))?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn truthiness() {
        assert!(!truthy(None));
        assert!(!truthy(Some(&json!(0))));
        assert!(!truthy(Some(&json!(""))));
        assert!(truthy(Some(&json!([]))));
        assert!(truthy(Some(&json!({}))));
        assert!(truthy(Some(&json!("0"))));
    }

    #[test]
    fn to_number_matches_js() {
        assert_eq!(to_number(Some(&json!(" 12 "))), 12.0);
        assert_eq!(to_number(Some(&json!("0x10"))), 16.0);
        assert_eq!(to_number(Some(&json!("1e3"))), 1000.0);
        assert_eq!(to_number(Some(&json!(""))), 0.0);
        assert!(to_number(Some(&json!("1e"))).is_nan());
        assert!(to_number(Some(&json!("12px"))).is_nan());
        assert_eq!(to_number(Some(&json!(null))), 0.0);
        assert!(to_number(None).is_nan());
        assert_eq!(to_number(Some(&json!(["5"]))), 5.0);
    }
}
