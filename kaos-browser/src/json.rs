//! JSON, in `std`.
//!
//! The Chrome DevTools Protocol speaks JSON, and this crate has no
//! dependencies, so it is written here. Deliberately small: enough to build a
//! CDP command and read a CDP reply, and nothing beyond that. It is not a
//! general-purpose library and does not try to be one — no streaming, no
//! borrowed parsing, no arbitrary-precision numbers.
//!
//! Numbers are `f64`, which is what JSON actually specifies and what CDP
//! sends. Integer accessors round-trip through it, which is exact for every
//! value CDP uses (node ids, coordinates, indices) and would only lose
//! precision past 2^53.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// One JSON value.
///
/// Objects are a `BTreeMap` rather than a hash map so serialisation is stable:
/// two identical values produce identical text, which makes a protocol trace
/// diffable and a test assertable.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    /// An empty object, to be filled.
    #[must_use]
    pub fn object() -> Self {
        Self::Object(BTreeMap::new())
    }

    /// Insert into an object, ignoring the call on any other kind.
    pub fn set(&mut self, key: &str, value: impl Into<Self>) {
        if let Self::Object(map) = self {
            map.insert(key.to_string(), value.into());
        }
    }

    /// An object built from pairs.
    #[must_use]
    pub fn from_pairs(pairs: Vec<(&str, Self)>) -> Self {
        let mut object = Self::object();
        for (key, value) in pairs {
            object.set(key, value);
        }
        object
    }

    /// One member of an object.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(map) => map.get(key),
            _ => None,
        }
    }

    /// Walk a path of object keys.
    ///
    /// CDP replies nest — `result.result.value` — and reading them one `get`
    /// at a time is the kind of code that hides a typo in the middle.
    #[must_use]
    pub fn path(&self, keys: &[&str]) -> Option<&Self> {
        let mut here = self;
        for key in keys {
            here = here.get(key)?;
        }
        Some(here)
    }

    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(number) => Some(*number),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        self.as_f64().map(|number| number as i64)
    }

    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// The value as text, whatever kind it is.
    ///
    /// A string gives its contents; everything else gives its JSON form. CDP
    /// returns page values as whatever type the page produced, and a caller
    /// that wanted text should not have to care which.
    #[must_use]
    pub fn to_text(&self) -> String {
        match self {
            Self::String(text) => text.clone(),
            Self::Null => String::new(),
            other => other.encode(),
        }
    }

    /// Serialise.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(true) => out.push_str("true"),
            Self::Bool(false) => out.push_str("false"),
            Self::Number(number) => {
                // JSON has no infinity or NaN; null is the conventional stand-in
                // and is what a receiver can actually parse.
                if number.is_finite() {
                    let _ = write!(out, "{number}");
                } else {
                    out.push_str("null");
                }
            }
            Self::String(text) => write_string(text, out),
            Self::Array(items) => {
                out.push('[');
                for (at, item) in items.iter().enumerate() {
                    if at > 0 {
                        out.push(',');
                    }
                    item.write(out);
                }
                out.push(']');
            }
            Self::Object(map) => {
                out.push('{');
                for (at, (key, value)) in map.iter().enumerate() {
                    if at > 0 {
                        out.push(',');
                    }
                    write_string(key, out);
                    out.push(':');
                    value.write(out);
                }
                out.push('}');
            }
        }
    }

    /// Parse, or say where it went wrong.
    ///
    /// # Errors
    ///
    /// When the text is not one complete JSON value.
    pub fn parse(text: &str) -> Result<Self, String> {
        let bytes: Vec<char> = text.chars().collect();
        let mut at = 0usize;
        let value = parse_value(&bytes, &mut at)?;
        skip_space(&bytes, &mut at);
        if at != bytes.len() {
            return Err(format!("trailing text after the value at {at}"));
        }
        Ok(value)
    }
}

impl From<&str> for Json {
    fn from(value: &str) -> Self {
        Self::String(value.to_string())
    }
}
impl From<String> for Json {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}
impl From<f64> for Json {
    fn from(value: f64) -> Self {
        Self::Number(value)
    }
}
impl From<i64> for Json {
    fn from(value: i64) -> Self {
        Self::Number(value as f64)
    }
}
impl From<u64> for Json {
    fn from(value: u64) -> Self {
        Self::Number(value as f64)
    }
}
impl From<usize> for Json {
    fn from(value: usize) -> Self {
        Self::Number(value as f64)
    }
}
impl From<bool> for Json {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}
impl From<Vec<Self>> for Json {
    fn from(value: Vec<Self>) -> Self {
        Self::Array(value)
    }
}

/// Write a JSON string literal, escaping what must be escaped.
fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // Every other control character must be escaped or the result is
            // not valid JSON. A page's text reaches here, and pages contain
            // stranger bytes than anyone expects.
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn skip_space(bytes: &[char], at: &mut usize) {
    while *at < bytes.len() && bytes[*at].is_whitespace() {
        *at += 1;
    }
}

fn parse_value(bytes: &[char], at: &mut usize) -> Result<Json, String> {
    skip_space(bytes, at);
    let Some(&first) = bytes.get(*at) else {
        return Err("unexpected end of input".to_string());
    };
    match first {
        'n' => literal(bytes, at, "null", Json::Null),
        't' => literal(bytes, at, "true", Json::Bool(true)),
        'f' => literal(bytes, at, "false", Json::Bool(false)),
        '"' => parse_string(bytes, at).map(Json::String),
        '[' => parse_array(bytes, at),
        '{' => parse_object(bytes, at),
        _ => parse_number(bytes, at),
    }
}

fn literal(bytes: &[char], at: &mut usize, word: &str, value: Json) -> Result<Json, String> {
    for expected in word.chars() {
        if bytes.get(*at) != Some(&expected) {
            return Err(format!("expected `{word}` at {at}"));
        }
        *at += 1;
    }
    Ok(value)
}

fn parse_string(bytes: &[char], at: &mut usize) -> Result<String, String> {
    if bytes.get(*at) != Some(&'"') {
        return Err(format!("expected a string at {at}"));
    }
    *at += 1;
    let mut out = String::new();
    loop {
        let Some(&character) = bytes.get(*at) else {
            return Err("unterminated string".to_string());
        };
        *at += 1;
        match character {
            '"' => return Ok(out),
            '\\' => {
                let Some(&escape) = bytes.get(*at) else {
                    return Err("unterminated escape".to_string());
                };
                *at += 1;
                match escape {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'b' => out.push('\u{8}'),
                    'f' => out.push('\u{c}'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'u' => {
                        let code = hex4(bytes, at)?;
                        // A surrogate pair is two escapes describing one
                        // character. Joining them is not optional: a page title
                        // with an emoji arrives this way, and keeping the
                        // halves separate produces text that is not valid UTF-8
                        // in meaning even where it is in bytes.
                        if (0xd800..0xdc00).contains(&code)
                            && bytes.get(*at) == Some(&'\\')
                            && bytes.get(*at + 1) == Some(&'u')
                        {
                            *at += 2;
                            let low = hex4(bytes, at)?;
                            if (0xdc00..0xe000).contains(&low) {
                                let joined = 0x1_0000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                                out.push(char::from_u32(joined).unwrap_or('\u{fffd}'));
                                continue;
                            }
                            // Not a low surrogate after all; emit both as
                            // replacements rather than losing the second.
                            out.push('\u{fffd}');
                            out.push(char::from_u32(low).unwrap_or('\u{fffd}'));
                            continue;
                        }
                        out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                    }
                    other => return Err(format!("unknown escape `\\{other}`")),
                }
            }
            other => out.push(other),
        }
    }
}

fn hex4(bytes: &[char], at: &mut usize) -> Result<u32, String> {
    let mut value = 0u32;
    for _ in 0..4 {
        let Some(&digit) = bytes.get(*at) else {
            return Err("truncated \\u escape".to_string());
        };
        let Some(nibble) = digit.to_digit(16) else {
            return Err(format!("`{digit}` is not a hex digit"));
        };
        value = value * 16 + nibble;
        *at += 1;
    }
    Ok(value)
}

fn parse_array(bytes: &[char], at: &mut usize) -> Result<Json, String> {
    *at += 1; // `[`
    let mut items = Vec::new();
    skip_space(bytes, at);
    if bytes.get(*at) == Some(&']') {
        *at += 1;
        return Ok(Json::Array(items));
    }
    loop {
        items.push(parse_value(bytes, at)?);
        skip_space(bytes, at);
        match bytes.get(*at) {
            Some(&',') => *at += 1,
            Some(&']') => {
                *at += 1;
                return Ok(Json::Array(items));
            }
            _ => return Err(format!("expected `,` or `]` at {at}")),
        }
    }
}

fn parse_object(bytes: &[char], at: &mut usize) -> Result<Json, String> {
    *at += 1; // `{`
    let mut map = BTreeMap::new();
    skip_space(bytes, at);
    if bytes.get(*at) == Some(&'}') {
        *at += 1;
        return Ok(Json::Object(map));
    }
    loop {
        skip_space(bytes, at);
        let key = parse_string(bytes, at)?;
        skip_space(bytes, at);
        if bytes.get(*at) != Some(&':') {
            return Err(format!("expected `:` at {at}"));
        }
        *at += 1;
        map.insert(key, parse_value(bytes, at)?);
        skip_space(bytes, at);
        match bytes.get(*at) {
            Some(&',') => *at += 1,
            Some(&'}') => {
                *at += 1;
                return Ok(Json::Object(map));
            }
            _ => return Err(format!("expected `,` or `}}` at {at}")),
        }
    }
}

fn parse_number(bytes: &[char], at: &mut usize) -> Result<Json, String> {
    let start = *at;
    if bytes.get(*at) == Some(&'-') {
        *at += 1;
    }
    while bytes
        .get(*at)
        .is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
    {
        *at += 1;
    }
    let text: String = bytes[start..*at].iter().collect();
    text.parse::<f64>()
        .map(Json::Number)
        .map_err(|_| format!("`{text}` is not a number"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(text: &str) -> String {
        Json::parse(text).expect("parses").encode()
    }

    #[test]
    fn every_kind_round_trips() {
        assert_eq!(round_trip("null"), "null");
        assert_eq!(round_trip("true"), "true");
        assert_eq!(round_trip("false"), "false");
        assert_eq!(round_trip("42"), "42");
        assert_eq!(round_trip("-1.5"), "-1.5");
        assert_eq!(round_trip(r#""hello""#), r#""hello""#);
        assert_eq!(round_trip("[]"), "[]");
        assert_eq!(round_trip("{}"), "{}");
        assert_eq!(round_trip("[1,2,3]"), "[1,2,3]");
    }

    /// A page's text reaches this encoder, and pages hold stranger bytes than
    /// anyone expects. Anything below 0x20 must be escaped or the output is not
    /// valid JSON at all.
    #[test]
    fn control_characters_are_escaped() {
        let value = Json::String("a\nb\tc\"d\\e\u{1}f".to_string());
        let encoded = value.encode();
        assert!(encoded.contains("\\n"));
        assert!(encoded.contains("\\t"));
        assert!(encoded.contains("\\\""));
        assert!(encoded.contains("\\\\"));
        assert!(encoded.contains("\\u0001"), "{encoded}");
        assert_eq!(Json::parse(&encoded).expect("re-parses"), value);
    }

    /// An emoji in a page title arrives as two `\u` escapes. Keeping the halves
    /// separate produces text that means nothing.
    #[test]
    fn a_surrogate_pair_becomes_one_character() {
        let value = Json::parse(r#""😀""#).expect("parses");
        assert_eq!(value.as_str(), Some("\u{1f600}"));
        // And a lone surrogate does not panic.
        assert!(Json::parse(r#""\ud83d""#).is_ok());
    }

    #[test]
    fn nested_structures_parse() {
        let value =
            Json::parse(r#"{"result":{"result":{"type":"string","value":"the answer"}},"id":7}"#)
                .expect("parses");
        assert_eq!(
            value
                .path(&["result", "result", "value"])
                .and_then(Json::as_str),
            Some("the answer")
        );
        assert_eq!(value.get("id").and_then(Json::as_i64), Some(7));
        assert_eq!(value.path(&["result", "nope"]), None);
    }

    /// Objects serialise in a stable order, so a protocol trace is diffable and
    /// a test can assert on the text.
    #[test]
    fn object_key_order_is_stable() {
        let built = Json::from_pairs(vec![
            ("zebra", Json::from(1_i64)),
            ("apple", Json::from(2_i64)),
        ]);
        assert_eq!(built.encode(), r#"{"apple":2,"zebra":1}"#);
        // The same value built the other way round encodes identically.
        let other = Json::from_pairs(vec![
            ("apple", Json::from(2_i64)),
            ("zebra", Json::from(1_i64)),
        ]);
        assert_eq!(built.encode(), other.encode());
    }

    #[test]
    fn whitespace_between_tokens_is_ignored() {
        let value = Json::parse("  { \"a\" : [ 1 , 2 ] }  ").expect("parses");
        assert_eq!(value.encode(), r#"{"a":[1,2]}"#);
    }

    /// Malformed input is an error with a place in it, not a panic. Everything
    /// here is a shape a real protocol stream produces when it is truncated.
    #[test]
    fn malformed_input_is_refused_rather_than_guessed_at() {
        for bad in [
            "",
            "{",
            "}",
            "[",
            "[1,",
            r#"{"a"}"#,
            r#"{"a":}"#,
            r#""unterminated"#,
            "tru",
            "nul",
            "{} extra",
            r#"{"a":1,}"#,
        ] {
            assert!(Json::parse(bad).is_err(), "{bad:?} was accepted");
        }
    }

    /// JSON has no infinity, and a receiver must still be able to parse what we
    /// send.
    #[test]
    fn non_finite_numbers_encode_as_null() {
        assert_eq!(Json::Number(f64::NAN).encode(), "null");
        assert_eq!(Json::Number(f64::INFINITY).encode(), "null");
    }

    #[test]
    fn text_is_readable_whatever_the_kind() {
        assert_eq!(Json::from("hi").to_text(), "hi");
        assert_eq!(Json::Null.to_text(), "");
        assert_eq!(Json::from(3_i64).to_text(), "3");
        assert_eq!(Json::Bool(true).to_text(), "true");
    }
}
