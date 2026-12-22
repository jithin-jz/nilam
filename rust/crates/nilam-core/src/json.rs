//! JSON as `JavaScriptSerializer` reads and writes it.
//!
//! The settings file is edited by people and shared with the C# version, so
//! what that reader accepts has to be accepted here: single quotes, names
//! without quotes, `.5`. Reading is forgiving about types as well. A value of
//! the wrong kind reads as absent, and the caller falls back to its default.

use std::fmt::Write as _;

use crate::text::{is_letter_or_digit, trim};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    /// In the order written. A repeated name keeps its first place and its last value.
    Object(Object),
    /// `"\/Date(0)\/"`, which the original turns into a date: not text, not a number.
    Date,
}

pub type Object = Vec<(String, Value)>;

/// The text is not JSON, even by this reader's standards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Malformed;

impl std::fmt::Display for Malformed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the text is not valid JSON")
    }
}

impl std::error::Error for Malformed {}

/// The original's limits, in UTF-16 units and levels.
const MAX_LENGTH: usize = 2_097_152;
const MAX_DEPTH: usize = 100;

/// `None` when the text is empty or its root is not an object.
///
/// # Errors
/// When the text is not JSON at all.
pub fn parse_object(text: &str) -> Result<Option<Object>, Malformed> {
    // Windows PowerShell writes a byte order mark.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if trim(text).is_empty() {
        return Ok(None);
    }
    if text.len() > MAX_LENGTH && text.encode_utf16().count() > MAX_LENGTH {
        return Err(Malformed);
    }
    let mut reader = Reader { rest: text };
    let value = reader.value(1)?;
    if reader.next_non_space().is_some() {
        return Err(Malformed);
    }
    Ok(match value {
        Value::Object(object) => Some(object),
        _ => None,
    })
}

/// Reading a value out of an object, or out of nothing.
pub trait Lookup {
    fn value(&self, key: &str) -> Option<&Value>;

    fn object(&self, key: &str) -> Option<&Object> {
        match self.value(key) {
            Some(Value::Object(o)) => Some(o),
            _ => None,
        }
    }

    fn array(&self, key: &str) -> Option<&[Value]> {
        match self.value(key) {
            Some(Value::Array(a)) => Some(a),
            _ => None,
        }
    }

    fn string(&self, key: &str) -> Option<&str> {
        match self.value(key) {
            Some(Value::String(s)) => Some(s),
            _ => None,
        }
    }

    fn number(&self, key: &str) -> Option<f64> {
        self.value(key).and_then(Value::as_number)
    }

    fn bool(&self, key: &str) -> Option<bool> {
        match self.value(key) {
            Some(Value::Bool(b)) => Some(*b),
            _ => None,
        }
    }
}

impl Lookup for Object {
    fn value(&self, key: &str) -> Option<&Value> {
        self.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

impl Lookup for Option<&Object> {
    fn value(&self, key: &str) -> Option<&Value> {
        self.and_then(|o| o.value(key))
    }
}

impl Value {
    /// A finite number; anything else is not one.
    #[must_use]
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(n) if n.is_finite() => Some(*n),
            _ => None,
        }
    }
}

/// Sets a value, keeping the place of one already there.
pub fn insert(object: &mut Object, key: String, value: Value) {
    match object.iter_mut().find(|(k, _)| *k == key) {
        Some((_, old)) => *old = value,
        None => object.push((key, value)),
    }
}

// ---- reading ----------------------------------------------------------------

struct Reader<'a> {
    rest: &'a str,
}

impl Reader<'_> {
    fn next(&mut self) -> Option<char> {
        let mut chars = self.rest.chars();
        let c = chars.next();
        self.rest = chars.as_str();
        c
    }

    fn peek_non_space(&mut self) -> Option<char> {
        self.rest = self.rest.trim_start();
        self.rest.chars().next()
    }

    fn next_non_space(&mut self) -> Option<char> {
        self.peek_non_space();
        self.next()
    }

    fn value(&mut self, depth: usize) -> Result<Value, Malformed> {
        if depth > MAX_DEPTH {
            return Err(Malformed);
        }
        match self.peek_non_space() {
            None => Ok(Value::Null),
            Some('{') => self.object(depth),
            Some('[') => self.array(depth),
            Some('"' | '\'') => {
                let start = self.rest;
                let text = self.string()?;
                let raw = &start[..start.len() - self.rest.len()];
                Ok(if is_date(raw) {
                    Value::Date
                } else {
                    Value::String(text)
                })
            }
            Some(_) => primitive(self.token()),
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, Malformed> {
        self.next();
        let mut object = Object::new();
        if self.peek_non_space() == Some('}') {
            self.next();
            return Ok(Value::Object(object));
        }
        loop {
            let key = match self.peek_non_space() {
                None | Some(':') => return Err(Malformed),
                Some('"' | '\'') => self.string()?,
                Some(_) => self.token().to_owned(),
            };
            if self.next_non_space() != Some(':') {
                return Err(Malformed);
            }
            let value = self.value(depth + 1)?;
            insert(&mut object, key, value);
            match self.next_non_space() {
                Some(',') => {}
                Some('}') => break,
                _ => return Err(Malformed),
            }
        }
        // The original takes this name to be a .NET type and refuses the file.
        if object.iter().any(|(k, _)| k == "__type") {
            return Err(Malformed);
        }
        Ok(Value::Object(object))
    }

    fn array(&mut self, depth: usize) -> Result<Value, Malformed> {
        self.next();
        let mut items = Vec::new();
        if self.peek_non_space() == Some(']') {
            self.next();
            return Ok(Value::Array(items));
        }
        loop {
            // Also refuses the extra comma in "[1,]": "]" is not a value.
            items.push(self.value(depth + 1)?);
            match self.next_non_space() {
                Some(',') => {}
                Some(']') => return Ok(Value::Array(items)),
                _ => return Err(Malformed),
            }
        }
    }

    /// A run of the characters numbers and words are made of; may be empty.
    fn token(&mut self) -> &str {
        let is_token = |c: char| {
            matches!(c, '.' | '-' | '_' | '+') || u16::try_from(u32::from(c)).is_ok_and(is_letter_or_digit)
        };
        let end = self.rest.find(|c| !is_token(c)).unwrap_or(self.rest.len());
        let (token, rest) = self.rest.split_at(end);
        self.rest = rest;
        token
    }

    fn string(&mut self) -> Result<String, Malformed> {
        let quote = self.next().ok_or(Malformed)?;
        // In UTF-16, as escapes are: half a surrogate pair becomes U+FFFD.
        let mut units = Vec::new();
        loop {
            let c = self.next().ok_or(Malformed)?;
            if c == quote {
                return Ok(String::from_utf16_lossy(&units));
            }
            if c != '\\' {
                units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
                continue;
            }
            units.push(match self.next().ok_or(Malformed)? {
                c @ ('"' | '\'' | '/' | '\\') => u16::try_from(u32::from(c)).map_err(|_| Malformed)?,
                'b' => 8,
                'f' => 12,
                'n' => 10,
                'r' => 13,
                't' => 9,
                'u' => {
                    let digits = self.rest.get(..4).ok_or(Malformed)?;
                    self.rest = &self.rest[4..];
                    let digits = digits.trim_matches([' ', '\t', '\n', '\u{b}', '\u{c}', '\r']);
                    if digits.starts_with('+') {
                        return Err(Malformed);
                    }
                    u16::from_str_radix(digits, 16).map_err(|_| Malformed)?
                }
                _ => return Err(Malformed),
            });
        }
    }
}

/// Matches `"\/Date(123+0530)\/"`, quotes included.
fn is_date(raw: &str) -> bool {
    let Some(inner) = raw
        .strip_prefix("\"\\/Date(")
        .and_then(|r| r.strip_suffix(")\\/\""))
    else {
        return false;
    };
    let digits = inner.strip_prefix('-').unwrap_or(inner);
    let zone = digits.trim_start_matches(|c: char| c.is_ascii_digit());
    let is_zone = |z: &str| {
        let mut bytes = z.bytes();
        match bytes.next() {
            None => true,
            Some(b'+' | b'-') => z.len() == 5 && bytes.all(|b| b.is_ascii_digit()),
            Some(b) => b.is_ascii_alphabetic() && z.len() == 1,
        }
    };
    zone.len() < digits.len() && is_zone(zone)
}

fn primitive(token: &str) -> Result<Value, Malformed> {
    match token {
        "null" => return Ok(Value::Null),
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        "NaN" => return Ok(Value::Number(f64::NAN)),
        "Infinity" => return Ok(Value::Number(f64::INFINITY)),
        "-Infinity" => return Ok(Value::Number(f64::NEG_INFINITY)),
        _ => {}
    }
    let has_exponent = token.contains(['e', 'E']);
    if !has_exponent {
        if let Ok(n) = token.parse::<i32>() {
            return Ok(Value::Number(f64::from(n)));
        }
        if let Ok(n) = token.parse::<i64>() {
            #[expect(
                clippy::cast_precision_loss,
                reason = "the original converts it to a double too"
            )]
            return Ok(Value::Number(n as f64));
        }
        if let Some(n) = decimal(token) {
            return Ok(Value::Number(n));
        }
    }
    // Rust also reads "inf" and "nan" in any case; .NET reads only the three above.
    let numeric = token
        .bytes()
        .all(|b| matches!(b, b'0'..=b'9' | b'.' | b'-' | b'+' | b'e' | b'E'));
    match token.parse::<f64>() {
        // Too large for a double is an error in .NET, not infinity.
        Ok(n) if numeric && n.is_finite() => Ok(Value::Number(n)),
        _ => Err(Malformed),
    }
}

/// A number without an exponent goes through .NET's 96-bit `decimal` on its way
/// to a double, which rounds twice: 11.244799999999999 comes out as 11.2448.
fn decimal(token: &str) -> Option<f64> {
    const MAX: u128 = (1 << 96) - 1;
    const MAX_SCALE: i32 = 28;

    let (negative, digits) = match token.strip_prefix(['-', '+']) {
        Some(rest) => (token.starts_with('-'), rest),
        // The sign may also trail: "5-".
        None => match token.strip_suffix(['-', '+']) {
            Some(rest) => (token.ends_with('-'), rest),
            None => (false, token),
        },
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.len() + fraction.len() == 0
        || !(whole.bytes().chain(fraction.bytes())).all(|b| b.is_ascii_digit())
    {
        return None;
    }

    let mut mantissa: u128 = 0;
    let mut scale: i32 = 0;
    let mut dropped = whole
        .bytes()
        .map(|b| (b, 0))
        .chain(fraction.bytes().map(|b| (b, 1)))
        .peekable();
    while let Some(&(digit, after_point)) = dropped.peek() {
        let next = mantissa * 10 + u128::from(digit - b'0');
        if next > MAX || scale + after_point > MAX_SCALE {
            break;
        }
        mantissa = next;
        scale += after_point;
        dropped.next();
    }
    if let Some(&(digit, after_point)) = dropped.peek() {
        if after_point == 0 {
            return None;
        }
        if digit >= b'5' {
            mantissa = (mantissa + 1).min(MAX);
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "split into its low 64 and high 32 bits"
    )]
    let (low, high) = (mantissa as u64, (mantissa >> 64) as u32);
    #[expect(clippy::cast_precision_loss, reason = "the rounding being reproduced")]
    let value = (low as f64 + f64::from(high) * 18_446_744_073_709_551_616.0)
        / format!("1e{scale}").parse::<f64>().ok()?;
    Some(if negative { -value } else { value })
}

// ---- writing ----------------------------------------------------------------

/// The text the original writes for the same value, byte for byte.
#[must_use]
pub fn to_string(value: &Value) -> String {
    let mut out = String::new();
    write(&mut out, value);
    out
}

fn write(out: &mut String, value: &Value) {
    match value {
        Value::Null | Value::Date => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&round_trip(*n)),
        Value::String(s) => write_string(out, s),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(out, item);
            }
            out.push(']');
        }
        Value::Object(object) => {
            out.push('{');
            for (i, (key, item)) in object.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(out, key);
                out.push(':');
                write(out, item);
            }
            out.push('}');
        }
    }
}

fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Also what would matter if the text ended up in a web page.
            '\0'..' ' | '\'' | '<' | '>' | '&' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                // INFALLIBLE: writing to a String cannot fail.
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `double.ToString("r")` on .NET Framework: 15 digits if they read back as the
/// same number, otherwise 17.
#[must_use]
pub fn round_trip(d: f64) -> String {
    let short = format!("{d:.14e}");
    if short.parse() == Ok(d) {
        general(&short, 15)
    } else {
        general(&format!("{d:.16e}"), 17)
    }
}

/// Lays `1.2300e4` out as .NET's general format does.
fn general(scientific: &str, precision: i32) -> String {
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let (sign, mantissa) = mantissa.strip_prefix('-').map_or(("", mantissa), |m| ("-", m));
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    if digits.is_empty() {
        return "0".to_owned();
    }
    let point = exponent + 1;
    if point > precision || point < -3 {
        let (first, rest) = digits.split_at(1);
        let dot = if rest.is_empty() { "" } else { "." };
        let e_sign = if exponent < 0 { '-' } else { '+' };
        return format!("{sign}{first}{dot}{rest}E{e_sign}{:02}", exponent.abs());
    }
    match usize::try_from(point) {
        Ok(point) if point >= digits.len() => format!("{sign}{digits:0<point$}"),
        Ok(point) if point > 0 => format!("{sign}{}.{}", &digits[..point], &digits[point..]),
        _ => format!(
            "{sign}0.{}{digits}",
            "0".repeat(usize::try_from(-point).unwrap_or(0))
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_people_write() {
        let o = parse_object("{'a': .5, b: [1, 2], \"c\": 'it\\'s'}")
            .unwrap()
            .unwrap();
        assert_eq!(o.number("a"), Some(0.5));
        assert_eq!(o.array("b").map(<[Value]>::len), Some(2));
        assert_eq!(o.string("c"), Some("it's"));
        assert_eq!(parse_object("{\"a\":1,}"), Err(Malformed));
        assert_eq!(parse_object(" "), Ok(None));
    }

    #[test]
    fn numbers_print_as_dotnet_prints_them() {
        for (n, text) in [
            (0.0, "0"),
            (1e14, "100000000000000"),
            (1e15, "1E+15"),
            (1e-5, "1E-05"),
            (0.0001, "0.0001"),
        ] {
            assert_eq!(round_trip(n), text);
        }
        assert_eq!(round_trip(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(round_trip(-11.2448), "-11.2448");
    }
}
