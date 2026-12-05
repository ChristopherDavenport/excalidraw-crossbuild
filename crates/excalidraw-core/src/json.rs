//! JSON output matching `JSON.stringify`.
//!
//! `serde_json` writes the float `100.0` as `100.0` and NaN as an error; the
//! browser writes `100` and `null`. Excalidraw files are produced by
//! `JSON.stringify(data, null, 2)`, so we write numbers with `ryu-js`
//! (ECMAScript `Number::toString`) to stay byte-compatible.

use serde_json::{Map, Number, Value};

/// `JSON.stringify(value, null, indent)`. `indent = 0` gives compact output.
pub fn stringify(value: &Value, indent: usize) -> String {
    let mut out = String::new();
    write_value(&mut out, value, indent, 0);
    out
}

/// Convert an `f64` to a JSON value the way `JSON.stringify` would:
/// non-finite numbers become `null`, integral values stay integral.
pub fn number(v: f64) -> Value {
    if !v.is_finite() {
        return Value::Null;
    }
    if v.fract() == 0.0 && v.abs() < 9_007_199_254_740_992.0 {
        // -0 is written as 0 by JSON.stringify.
        return Value::Number(Number::from(v as i64));
    }
    Number::from_f64(v)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

fn write_number(out: &mut String, n: &Number) {
    if let Some(i) = n.as_i64() {
        out.push_str(&i.to_string());
    } else if let Some(u) = n.as_u64() {
        out.push_str(&u.to_string());
    } else if let Some(f) = n.as_f64() {
        if f.is_finite() {
            let mut buf = ryu_js::Buffer::new();
            out.push_str(buf.format(f));
        } else {
            out.push_str("null");
        }
    } else {
        out.push_str("null");
    }
}

fn write_string(out: &mut String, s: &str) {
    // serde_json's escaping matches JSON.stringify for valid UTF-8 strings.
    out.push_str(&serde_json::to_string(s).expect("string serialization cannot fail"));
}

fn newline(out: &mut String, indent: usize, depth: usize) {
    if indent > 0 {
        out.push('\n');
        for _ in 0..indent * depth {
            out.push(' ');
        }
    }
}

fn write_value(out: &mut String, value: &Value, indent: usize, depth: usize) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => write_number(out, n),
        Value::String(s) => write_string(out, s),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, indent, depth + 1);
                write_value(out, item, indent, depth + 1);
            }
            newline(out, indent, depth);
            out.push(']');
        }
        Value::Object(map) => write_object(out, map, indent, depth),
    }
}

fn write_object(out: &mut String, map: &Map<String, Value>, indent: usize, depth: usize) {
    if map.is_empty() {
        out.push_str("{}");
        return;
    }
    out.push('{');
    for (i, (k, v)) in map.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        newline(out, indent, depth + 1);
        write_string(out, k);
        out.push(':');
        if indent > 0 {
            out.push(' ');
        }
        write_value(out, v, indent, depth + 1);
    }
    newline(out, indent, depth);
    out.push('}');
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numbers_match_js() {
        assert_eq!(stringify(&number(100.0), 0), "100");
        assert_eq!(stringify(&number(-0.0), 0), "0");
        assert_eq!(stringify(&number(0.1 + 0.2), 0), "0.30000000000000004");
        assert_eq!(stringify(&number(1e21), 0), "1e+21");
        assert_eq!(stringify(&number(f64::NAN), 0), "null");
        assert_eq!(stringify(&json!(1.5e-7), 0), "1.5e-7");
    }

    #[test]
    fn layout_matches_js() {
        let v = json!({"a": [1, {"b": []}], "c": {}});
        assert_eq!(
            stringify(&v, 2),
            "{\n  \"a\": [\n    1,\n    {\n      \"b\": []\n    }\n  ],\n  \"c\": {}\n}"
        );
        assert_eq!(stringify(&v, 0), "{\"a\":[1,{\"b\":[]}],\"c\":{}}");
    }
}
