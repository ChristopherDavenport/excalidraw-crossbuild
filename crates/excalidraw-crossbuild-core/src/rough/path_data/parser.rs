//! Port of `pathData/parser.ts`.
//!
//! Ported from path-data-parser@0.1.0 (src/parser.ts): https://github.com/pshihn/path-data-parser
//! MIT License, Copyright (c) 2020 Preet Shihn. See LICENSE.

/// `Segment` in `parser.ts`: a command letter and its numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub key: char,
    pub data: Vec<f64>,
}

/// Errors upstream throws (or, for unparseable input, runs into).
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum PathError {
    /// Upstream: `TypeError` reading `tokens[0].type` after the tokenizer
    /// gave up on an unknown character.
    #[error("path data could not be tokenized")]
    Tokenize,
    #[error("Param not a number: {0},{1}")]
    ParamNotANumber(char, String),
    #[error("Path data ended short")]
    EndedShort,
    /// DEVIATION: upstream loops forever on numbers after a `Z`/`z`.
    #[error("numbers after a close-path command")]
    NumbersAfterClose,
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Command(char),
    Number(f64),
    Eod,
}

/// `PARAMS` in `parser.ts`.
fn params(key: char) -> Option<usize> {
    Some(match key {
        'A' | 'a' => 7,
        'C' | 'c' => 6,
        'H' | 'h' | 'V' | 'v' => 1,
        'L' | 'l' | 'M' | 'm' | 'T' | 't' => 2,
        'Q' | 'q' | 'S' | 's' => 4,
        'Z' | 'z' => 0,
        _ => return None,
    })
}

/// Length of the number at the start of `s`, matching
/// `/^(([-+]?[0-9]+(\.[0-9]*)?|[-+]?\.[0-9]+)([eE][-+]?[0-9]+)?)/`.
fn number_len(s: &[u8]) -> Option<usize> {
    let digits = |from: usize| s[from..].iter().take_while(|b| b.is_ascii_digit()).count();
    let mut i = 0;
    if i < s.len() && (s[i] == b'-' || s[i] == b'+') {
        i += 1;
    }
    let int = digits(i);
    if int > 0 {
        i += int;
        if i < s.len() && s[i] == b'.' {
            i += 1;
            i += digits(i);
        }
    } else {
        if i >= s.len() || s[i] != b'.' {
            return None;
        }
        let frac = digits(i + 1);
        if frac == 0 {
            return None;
        }
        i += 1 + frac;
    }
    if i < s.len() && (s[i] == b'e' || s[i] == b'E') {
        let mut j = i + 1;
        if j < s.len() && (s[j] == b'-' || s[j] == b'+') {
            j += 1;
        }
        let exp = digits(j);
        if exp > 0 {
            i = j + exp;
        }
    }
    Some(i)
}

/// `tokenize` in `parser.ts`. `None` where upstream returns `[]`.
fn tokenize(d: &str) -> Option<Vec<Token>> {
    let s = d.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if matches!(c, b' ' | b'\t' | b'\r' | b'\n' | b',') {
            i += 1;
        } else if params(c as char).is_some() {
            tokens.push(Token::Command(c as char));
            i += 1;
        } else if let Some(len) = number_len(&s[i..]) {
            let text = std::str::from_utf8(&s[i..i + len]).ok()?;
            // `${parseFloat(text)}` then `+text`: the round trip through a
            // string is exact except that it turns -0 into 0
            let v: f64 = text.trim_start_matches('+').parse().ok()?;
            tokens.push(Token::Number(if v == 0.0 { 0.0 } else { v }));
            i += len;
        } else {
            return None;
        }
    }
    tokens.push(Token::Eod);
    Some(tokens)
}

/// `parsePath` in `parser.ts`.
pub fn parse_path(d: &str) -> Result<Vec<Segment>, PathError> {
    let tokens = tokenize(d).ok_or(PathError::Tokenize)?;
    // a path not starting with M/m is parsed as `M0,0${d}`
    if !matches!(
        tokens[0],
        Token::Command('M') | Token::Command('m') | Token::Eod
    ) {
        return parse_path(&format!("M0,0{d}"));
    }
    let mut segments = Vec::new();
    let mut mode: Option<char> = None; // None is "BOD"
    let mut index = 0;
    let mut token = tokens[index].clone();
    while token != Token::Eod {
        let params_count: usize;
        let mut params_out = Vec::new();
        match (&token, mode) {
            (Token::Command(c), None) => {
                index += 1;
                params_count = params(*c).unwrap_or(0);
                mode = Some(*c);
            }
            (Token::Number(_), Some(m)) => {
                params_count = params(m).unwrap_or(0);
                if params_count == 0 {
                    return Err(PathError::NumbersAfterClose);
                }
            }
            (Token::Command(c), Some(_)) => {
                index += 1;
                params_count = params(*c).unwrap_or(0);
                mode = Some(*c);
            }
            _ => unreachable!("BOD with a non-M token is re-parsed above"),
        }
        let m = mode.expect("mode set");
        if index + params_count < tokens.len() {
            for t in &tokens[index..index + params_count] {
                match t {
                    Token::Number(v) => params_out.push(*v),
                    Token::Command(c) => return Err(PathError::ParamNotANumber(m, c.to_string())),
                    Token::Eod => return Err(PathError::ParamNotANumber(m, String::new())),
                }
            }
            segments.push(Segment {
                key: m,
                data: params_out,
            });
            index += params_count;
            token = tokens[index].clone();
            if m == 'M' {
                mode = Some('L');
            }
            if m == 'm' {
                mode = Some('l');
            }
        } else {
            return Err(PathError::EndedShort);
        }
    }
    Ok(segments)
}

/// `serialize` in `parser.ts`, with JS number formatting.
pub fn serialize(segments: &[Segment]) -> String {
    let mut tokens: Vec<String> = Vec::new();
    let n = |v: f64| crate::rough::jsmath::number_to_string(v);
    for seg in segments {
        tokens.push(seg.key.to_string());
        let d = &seg.data;
        match seg.key {
            'C' | 'c' => {
                tokens.push(n(d[0]));
                tokens.push(format!("{},", n(d[1])));
                tokens.push(n(d[2]));
                tokens.push(format!("{},", n(d[3])));
                tokens.push(n(d[4]));
                tokens.push(n(d[5]));
            }
            'S' | 's' | 'Q' | 'q' => {
                tokens.push(n(d[0]));
                tokens.push(format!("{},", n(d[1])));
                tokens.push(n(d[2]));
                tokens.push(n(d[3]));
            }
            _ => tokens.extend(d.iter().map(|v| n(*v))),
        }
    }
    tokens.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_numbers() {
        let segs = parse_path("M0,0L-.5.5,10e1,20H150V-20Z").unwrap();
        assert_eq!(segs[1].data, vec![-0.5, 0.5]);
        assert_eq!(segs[2].data, vec![100.0, 20.0]);
        assert_eq!(segs[5].key, 'Z');
    }

    #[test]
    fn implicit_move() {
        let segs = parse_path("L10 10").unwrap();
        assert_eq!(
            segs[0],
            Segment {
                key: 'M',
                data: vec![0.0, 0.0]
            }
        );
    }

    #[test]
    fn errors() {
        assert_eq!(parse_path("M0 0 X"), Err(PathError::Tokenize));
        assert_eq!(parse_path("M0 0 L1"), Err(PathError::EndedShort));
        assert_eq!(
            parse_path("M0 0 L1 C"),
            Err(PathError::ParamNotANumber('L', "C".into()))
        );
    }
}
