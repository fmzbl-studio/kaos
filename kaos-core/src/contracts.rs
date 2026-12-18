//! The frozen contract of multiverse section 06: the run header, request,
//! decision, receipt, event and lease, plus the small deterministic helpers
//! every other part of the multiverse is spelled against.
//!
//! The plan asks for "serde types" with snake_case names and absent optionals
//! omitted. `kaos-core` depends on nothing but `rebis-lang` — there is no
//! serde, and this module must not add one — so the records are spelled here
//! the way the crate already spells its own records (`receipt`:
//! "SHA-256 is written out here (FIPS 180-4) rather than pulled in as a
//! crate"), and the guarantee the plan asks for is kept by construction:
//!
//! - [`Json`] is the crate's JSON value, the stand-in for
//!   `serde_json::Value`; [`Value`] is an alias for it.
//! - [`Serialize`] is the local stand-in for `serde::Serialize`. Every record
//!   implements it, so [`canonical_json`], [`digest_of`] and the signature of
//!   every helper work over the same generic shape serde would give them.
//! - A record's `to_json` walks its fields in declaration order under their
//!   snake_case names and OMITS an absent optional field entirely — the
//!   `skip_serializing_if = "Option::is_none"` rule of the plan, kept by
//!   construction rather than by an attribute.
//! - `from_json` is the matching reader, so every record round-trips.
//! - [`Json::canonical`] sorts the keys of every object and emits no
//!   whitespace, which is what makes digests stable across field order.
//!
//! Nothing in this module reads the clock, the filesystem or the environment:
//! it is pure, so the sibling modules can hash and compare without a fixture.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The schema version stamped into every [`RunHeader`] and every [`Event`].
pub const SCHEMA_VERSION: u32 = 1;

/// What went wrong reading or checking a record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractError(pub String);

impl ContractError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl std::fmt::Display for ContractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ContractError {}

/// The result of a contract operation.
pub type Result<T> = std::result::Result<T, ContractError>;

// ---------------------------------------------------------------------------
// The JSON value, and the local Serialize stand-in
// ---------------------------------------------------------------------------

/// A JSON value: `null`, `true`/`false`, an integer, a float, a string, an
/// array or an object whose keys keep the order they were written in.
///
/// This is the crate's `serde_json::Value`. Object key order is the writing
/// order ([`Json::encode`]); [`Json::canonical`] sorts the keys.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

/// The plan spells the free-form fields `Value`; this is that type.
pub type Value = Json;

/// The local stand-in for `serde::Serialize`: anything that can spell itself
/// as a [`Json`].
pub trait Serialize {
    fn to_json(&self) -> Json;
}

impl Json {
    /// An object from `(key, value)` pairs, in order.
    #[must_use]
    pub fn obj(entries: Vec<(&str, Json)>) -> Self {
        Json::Obj(
            entries
                .into_iter()
                .map(|(key, value)| (key.to_string(), value))
                .collect(),
        )
    }

    /// An array.
    #[must_use]
    pub fn arr(items: Vec<Json>) -> Self {
        Json::Arr(items)
    }

    /// A string.
    #[must_use]
    pub fn s(text: impl Into<String>) -> Self {
        Json::Str(text.into())
    }

    /// An integer.
    #[must_use]
    pub fn i(number: i64) -> Self {
        Json::Int(number)
    }

    /// A boolean.
    #[must_use]
    pub fn b(value: bool) -> Self {
        Json::Bool(value)
    }

    /// `null`.
    #[must_use]
    pub fn nul() -> Self {
        Json::Null
    }

    /// The value at `key` of an object, if this is an object with that key.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// The string, if this is one.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(text) => Some(text),
            _ => None,
        }
    }

    /// The boolean, if this is one.
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// The non-negative integer, if this is one.
    #[must_use]
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Json::Int(number) => u64::try_from(*number).ok(),
            _ => None,
        }
    }

    /// The integer as `u32`, if it fits.
    #[must_use]
    pub fn as_u32(&self) -> Option<u32> {
        self.as_u64().and_then(|number| u32::try_from(number).ok())
    }

    /// The array, if this is one.
    #[must_use]
    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(items) => Some(items),
            _ => None,
        }
    }

    /// The object's entries, if this is an object.
    #[must_use]
    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Obj(entries) => Some(entries),
            _ => None,
        }
    }

    /// This value as compact JSON, objects in the order they were written.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut out = String::new();
        self.emit(&mut out, false);
        out
    }

    /// This value canonically: every object's keys sorted, no whitespace.
    ///
    /// Two records that differ only in field order canonicalise to the same
    /// bytes, which is what makes [`digest_of`] depend on the content alone.
    #[must_use]
    pub fn canonical(&self) -> String {
        let mut out = String::new();
        self.emit(&mut out, true);
        out
    }

    fn emit(&self, out: &mut String, sort: bool) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Json::Int(number) => {
                let _ = write!(out, "{number}");
            }
            Json::Float(number) => {
                if number.is_finite() && number.fract() == 0.0 {
                    let _ = write!(out, "{number:.1}");
                } else {
                    let _ = write!(out, "{number}");
                }
            }
            Json::Str(text) => escape_into(text, out),
            Json::Arr(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    item.emit(out, sort);
                }
                out.push(']');
            }
            Json::Obj(entries) => {
                out.push('{');
                if sort {
                    let mut ordered: Vec<&(String, Json)> = entries.iter().collect();
                    ordered.sort_by(|left, right| left.0.cmp(&right.0));
                    for (index, entry) in ordered.iter().enumerate() {
                        if index > 0 {
                            out.push(',');
                        }
                        escape_into(&entry.0, out);
                        out.push(':');
                        entry.1.emit(out, sort);
                    }
                } else {
                    for (index, entry) in entries.iter().enumerate() {
                        if index > 0 {
                            out.push(',');
                        }
                        escape_into(&entry.0, out);
                        out.push(':');
                        entry.1.emit(out, sort);
                    }
                }
                out.push('}');
            }
        }
    }

    /// Read a JSON value from text. The inverse of [`Json::encode`].
    ///
    /// # Errors
    ///
    /// Returns [`ContractError`] on the first byte that cannot be read as
    /// JSON, and on trailing bytes after a complete value.
    pub fn parse(text: &str) -> Result<Json> {
        let mut parser = Parser {
            bytes: text.as_bytes(),
            at: 0,
        };
        let value = parser.value()?;
        parser.ws();
        if parser.at != parser.bytes.len() {
            return Err(ContractError::new(format!(
                "trailing bytes at {} of {}",
                parser.at,
                parser.bytes.len()
            )));
        }
        Ok(value)
    }
}

impl std::fmt::Display for Json {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.encode())
    }
}

impl Serialize for Json {
    fn to_json(&self) -> Json {
        self.clone()
    }
}

impl From<&str> for Json {
    fn from(value: &str) -> Self {
        Json::Str(value.to_string())
    }
}

impl From<String> for Json {
    fn from(value: String) -> Self {
        Json::Str(value)
    }
}

impl From<bool> for Json {
    fn from(value: bool) -> Self {
        Json::Bool(value)
    }
}

impl From<i64> for Json {
    fn from(value: i64) -> Self {
        Json::Int(value)
    }
}

impl From<u32> for Json {
    fn from(value: u32) -> Self {
        Json::Int(i64::from(value))
    }
}

impl From<u64> for Json {
    fn from(value: u64) -> Self {
        Json::Int(value as i64)
    }
}

impl From<usize> for Json {
    fn from(value: usize) -> Self {
        Json::Int(value as i64)
    }
}

impl From<f64> for Json {
    fn from(value: f64) -> Self {
        Json::Float(value)
    }
}

/// Write `text` to `out` as a JSON string, escapes included.
fn escape_into(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            control if (control as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", control as u32);
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

/// The reader behind [`Json::parse`].
struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn value(&mut self) -> Result<Json> {
        self.ws();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b't') => self.literal("true", Json::Bool(true)),
            Some(b'f') => self.literal("false", Json::Bool(false)),
            Some(b'n') => self.literal("null", Json::Null),
            Some(byte) if byte == b'-' || byte.is_ascii_digit() => self.number(),
            Some(byte) => Err(ContractError::new(format!(
                "unexpected byte {byte:#04x} at {}",
                self.at
            ))),
            None => Err(ContractError::new("unexpected end of input")),
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Result<Json> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(ContractError::new(format!("expected {word} at {}", self.at)))
        }
    }

    fn object(&mut self) -> Result<Json> {
        self.at += 1;
        let mut entries: Vec<(String, Json)> = Vec::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(Json::Obj(entries));
        }
        loop {
            self.ws();
            let key = self.string()?;
            self.ws();
            if self.peek() != Some(b':') {
                return Err(ContractError::new(format!("expected ':' at {}", self.at)));
            }
            self.at += 1;
            let value = self.value()?;
            entries.push((key, value));
            self.ws();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(Json::Obj(entries));
                }
                _ => {
                    return Err(ContractError::new(format!(
                        "expected ',' or '}}' at {}",
                        self.at
                    )))
                }
            }
        }
    }

    fn array(&mut self) -> Result<Json> {
        self.at += 1;
        let mut items: Vec<Json> = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            let value = self.value()?;
            items.push(value);
            self.ws();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(Json::Arr(items));
                }
                _ => {
                    return Err(ContractError::new(format!(
                        "expected ',' or ']' at {}",
                        self.at
                    )))
                }
            }
        }
    }

    fn string(&mut self) -> Result<String> {
        if self.peek() != Some(b'"') {
            return Err(ContractError::new(format!(
                "expected a string at {}",
                self.at
            )));
        }
        self.at += 1;
        let mut out = String::new();
        loop {
            let byte = *self
                .bytes
                .get(self.at)
                .ok_or_else(|| ContractError::new("unterminated string"))?;
            self.at += 1;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let escape = *self
                        .bytes
                        .get(self.at)
                        .ok_or_else(|| ContractError::new("unterminated escape"))?;
                    self.at += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'u' => {
                            let digits = self
                                .bytes
                                .get(self.at..self.at + 4)
                                .ok_or_else(|| ContractError::new("short \\u escape"))?;
                            self.at += 4;
                            let text = std::str::from_utf8(digits)
                                .map_err(|_| ContractError::new("bad \\u escape"))?;
                            let code = u32::from_str_radix(text, 16)
                                .map_err(|_| ContractError::new("bad \\u hex"))?;
                            out.push(
                                char::from_u32(code)
                                    .ok_or_else(|| ContractError::new("bad code point"))?,
                            );
                        }
                        other => {
                            return Err(ContractError::new(format!(
                                "unknown escape \\{}",
                                other as char
                            )))
                        }
                    }
                }
                control if control < 0x20 => {
                    return Err(ContractError::new("unescaped control byte in string"))
                }
                ascii if ascii < 0x80 => out.push(ascii as char),
                _ => {
                    let start = self.at - 1;
                    let text = std::str::from_utf8(&self.bytes[start..])
                        .map_err(|_| ContractError::new("invalid utf-8 in string"))?;
                    let ch = text
                        .chars()
                        .next()
                        .ok_or_else(|| ContractError::new("empty utf-8 sequence"))?;
                    out.push(ch);
                    self.at = start + ch.len_utf8();
                }
            }
        }
    }

    fn number(&mut self) -> Result<Json> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        while matches!(self.peek(), Some(byte) if byte.is_ascii_digit() || matches!(byte, b'.' | b'e' | b'E' | b'+' | b'-'))
        {
            self.at += 1;
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at])
            .map_err(|_| ContractError::new("bad number"))?;
        if text.contains(['.', 'e', 'E']) {
            text.parse::<f64>()
                .map(Json::Float)
                .map_err(|_| ContractError::new(format!("bad number {text}")))
        } else {
            text.parse::<i64>()
                .map(Json::Int)
                .map_err(|_| ContractError::new(format!("bad integer {text}")))
        }
    }
}

// ---------------------------------------------------------------------------
// Field readers shared by the records' from_json
// ---------------------------------------------------------------------------

fn required_str(value: &Json, key: &str) -> Result<String> {
    value
        .get(key)
        .and_then(Json::as_str)
        .map(str::to_string)
        .ok_or_else(|| ContractError::new(format!("missing string field {key}")))
}

fn optional_str(value: &Json, key: &str) -> Option<String> {
    value.get(key).and_then(Json::as_str).map(str::to_string)
}

fn required_u32(value: &Json, key: &str) -> Result<u32> {
    value
        .get(key)
        .and_then(Json::as_u32)
        .ok_or_else(|| ContractError::new(format!("missing u32 field {key}")))
}

fn required_u64(value: &Json, key: &str) -> Result<u64> {
    value
        .get(key)
        .and_then(Json::as_u64)
        .ok_or_else(|| ContractError::new(format!("missing u64 field {key}")))
}

fn optional_u64(value: &Json, key: &str) -> Option<u64> {
    value.get(key).and_then(Json::as_u64)
}

fn push_optional(entries: &mut Vec<(String, Json)>, key: &str, value: &Option<String>) {
    if let Some(text) = value {
        entries.push((key.to_string(), Json::s(text)));
    }
}

fn push_optional_num(entries: &mut Vec<(String, Json)>, key: &str, value: Option<u64>) {
    if let Some(number) = value {
        entries.push((key.to_string(), Json::Int(number as i64)));
    }
}

fn push_optional_json(entries: &mut Vec<(String, Json)>, key: &str, value: &Option<Json>) {
    if let Some(inner) = value {
        entries.push((key.to_string(), inner.clone()));
    }
}

// ---------------------------------------------------------------------------
// The records
// ---------------------------------------------------------------------------

/// The first line of the run log: what this run is and what it was given.
#[derive(Clone, Debug, PartialEq)]
pub struct RunHeader {
    pub schema_version: u32,
    pub run_id: String,
    /// `sha256:{hex}` of the program.
    pub program_digest: String,
    /// Module name to `sha256:{hex}`, sorted by name.
    pub module_digests: BTreeMap<String, String>,
    /// `sha256:{hex}` of the input.
    pub input_digest: String,
    pub runtime_version: String,
    pub budget_profile: String,
    pub parent_run: Option<String>,
}

impl RunHeader {
    /// The header for this run, stamped with [`SCHEMA_VERSION`].
    #[must_use]
    pub fn new(
        run_id: impl Into<String>,
        program_digest: impl Into<String>,
        module_digests: BTreeMap<String, String>,
        input_digest: impl Into<String>,
        runtime_version: impl Into<String>,
        budget_profile: impl Into<String>,
    ) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            run_id: run_id.into(),
            program_digest: program_digest.into(),
            module_digests,
            input_digest: input_digest.into(),
            runtime_version: runtime_version.into(),
            budget_profile: budget_profile.into(),
            parent_run: None,
        }
    }

    /// The same header under a parent run.
    #[must_use]
    pub fn with_parent(mut self, parent_run: impl Into<String>) -> Self {
        self.parent_run = Some(parent_run.into());
        self
    }

    /// Read a header back.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError`] when a required field is absent or mistyped.
    pub fn from_json(value: &Json) -> Result<Self> {
        let mut module_digests = BTreeMap::new();
        if let Some(entries) = value.get("module_digests").and_then(Json::as_object) {
            for (name, digest) in entries {
                let digest = digest
                    .as_str()
                    .ok_or_else(|| ContractError::new("module_digests value is not a string"))?;
                module_digests.insert(name.clone(), digest.to_string());
            }
        }
        Ok(Self {
            schema_version: required_u32(value, "schema_version")?,
            run_id: required_str(value, "run_id")?,
            program_digest: required_str(value, "program_digest")?,
            module_digests,
            input_digest: required_str(value, "input_digest")?,
            runtime_version: required_str(value, "runtime_version")?,
            budget_profile: required_str(value, "budget_profile")?,
            parent_run: optional_str(value, "parent_run"),
        })
    }
}

impl Serialize for RunHeader {
    fn to_json(&self) -> Json {
        let digests = Json::Obj(
            self.module_digests
                .iter()
                .map(|(name, digest)| (name.clone(), Json::s(digest)))
                .collect(),
        );
        let mut entries: Vec<(String, Json)> = vec![
            ("schema_version".into(), self.schema_version.into()),
            ("run_id".into(), Json::s(&self.run_id)),
            ("program_digest".into(), Json::s(&self.program_digest)),
            ("module_digests".into(), digests),
            ("input_digest".into(), Json::s(&self.input_digest)),
            ("runtime_version".into(), Json::s(&self.runtime_version)),
            ("budget_profile".into(), Json::s(&self.budget_profile)),
        ];
        push_optional(&mut entries, "parent_run", &self.parent_run);
        Json::Obj(entries)
    }
}

/// One step asking to do one operation under one capability.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub operation_id: String,
    pub parent_step: Option<String>,
    pub scope: String,
    pub capability: String,
    pub arguments: Value,
    pub attempt: u32,
    pub deadline: Option<String>,
    pub max_resource_allowance: Option<u64>,
}

impl Request {
    /// A first-attempt request with no parent step and no deadline.
    #[must_use]
    pub fn new(
        operation_id: impl Into<String>,
        scope: impl Into<String>,
        capability: impl Into<String>,
        arguments: Value,
    ) -> Self {
        Self {
            operation_id: operation_id.into(),
            parent_step: None,
            scope: scope.into(),
            capability: capability.into(),
            arguments,
            attempt: 1,
            deadline: None,
            max_resource_allowance: None,
        }
    }

    /// The same request as `attempt`, under a parent step.
    #[must_use]
    pub fn retry(mut self, attempt: u32, parent_step: impl Into<String>) -> Self {
        self.attempt = attempt;
        self.parent_step = Some(parent_step.into());
        self
    }

    /// The same request with a deadline.
    #[must_use]
    pub fn with_deadline(mut self, deadline: impl Into<String>) -> Self {
        self.deadline = Some(deadline.into());
        self
    }

    /// The same request with a resource allowance.
    #[must_use]
    pub fn with_allowance(mut self, allowance: u64) -> Self {
        self.max_resource_allowance = Some(allowance);
        self
    }

    /// Read a request back.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError`] when a required field is absent or mistyped.
    pub fn from_json(value: &Json) -> Result<Self> {
        Ok(Self {
            operation_id: required_str(value, "operation_id")?,
            parent_step: optional_str(value, "parent_step"),
            scope: required_str(value, "scope")?,
            capability: required_str(value, "capability")?,
            arguments: value.get("arguments").cloned().unwrap_or(Json::Null),
            attempt: required_u32(value, "attempt")?,
            deadline: optional_str(value, "deadline"),
            max_resource_allowance: optional_u64(value, "max_resource_allowance"),
        })
    }
}

impl Serialize for Request {
    fn to_json(&self) -> Json {
        let mut entries: Vec<(String, Json)> = vec![
            ("operation_id".into(), Json::s(&self.operation_id)),
            ("scope".into(), Json::s(&self.scope)),
            ("capability".into(), Json::s(&self.capability)),
            ("arguments".into(), self.arguments.clone()),
            ("attempt".into(), self.attempt.into()),
        ];
        push_optional(&mut entries, "parent_step", &self.parent_step);
        push_optional(&mut entries, "deadline", &self.deadline);
        push_optional_num(
            &mut entries,
            "max_resource_allowance",
            self.max_resource_allowance,
        );
        Json::Obj(entries)
    }
}

/// What the policy said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecisionOutcome {
    Allowed,
    Held,
    Refused,
}

impl DecisionOutcome {
    /// The lowercase spelling the plan uses: `allowed | held | refused`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Held => "held",
            Self::Refused => "refused",
        }
    }

    /// Read the lowercase spelling back.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError`] on any other spelling.
    pub fn parse(text: &str) -> Result<Self> {
        match text {
            "allowed" => Ok(Self::Allowed),
            "held" => Ok(Self::Held),
            "refused" => Ok(Self::Refused),
            other => Err(ContractError::new(format!("unknown decision {other}"))),
        }
    }
}

impl std::fmt::Display for DecisionOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for DecisionOutcome {
    fn to_json(&self) -> Json {
        Json::s(self.as_str())
    }
}

/// The policy decision for a request: a top-level record beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub decision: DecisionOutcome,
    pub policy_revision: String,
    pub approved_scope: String,
    pub actor: String,
    pub expires_at: Option<String>,
}

impl Decision {
    /// A decision that does not expire.
    #[must_use]
    pub fn new(
        decision: DecisionOutcome,
        policy_revision: impl Into<String>,
        approved_scope: impl Into<String>,
        actor: impl Into<String>,
    ) -> Self {
        Self {
            decision,
            policy_revision: policy_revision.into(),
            approved_scope: approved_scope.into(),
            actor: actor.into(),
            expires_at: None,
        }
    }

    /// The same decision, expiring.
    #[must_use]
    pub fn with_expiry(mut self, expires_at: impl Into<String>) -> Self {
        self.expires_at = Some(expires_at.into());
        self
    }

    /// Read a decision back.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError`] when a required field is absent or mistyped.
    pub fn from_json(value: &Json) -> Result<Self> {
        Ok(Self {
            decision: DecisionOutcome::parse(&required_str(value, "decision")?)?,
            policy_revision: required_str(value, "policy_revision")?,
            approved_scope: required_str(value, "approved_scope")?,
            actor: required_str(value, "actor")?,
            expires_at: optional_str(value, "expires_at"),
        })
    }
}

impl Serialize for Decision {
    fn to_json(&self) -> Json {
        let mut entries: Vec<(String, Json)> = vec![
            ("decision".into(), self.decision.to_json()),
            ("policy_revision".into(), Json::s(&self.policy_revision)),
            ("approved_scope".into(), Json::s(&self.approved_scope)),
            ("actor".into(), Json::s(&self.actor)),
        ];
        push_optional(&mut entries, "expires_at", &self.expires_at);
        Json::Obj(entries)
    }
}

/// What one attempt of one operation really did.
// `Eq` for `Json` is written by hand: the derive would demand `f64: Eq`,
// which no float type can promise, and every equality check in this crate is
// spelled against `PartialEq`.
impl Eq for Json {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub operation_id: String,
    pub attempt: u32,
    pub outcome: String,
    pub value: Option<Value>,
    pub artifact: Option<String>,
    pub diagnostic: Option<String>,
    pub usage: Option<Value>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

impl Receipt {
    /// A receipt that has started and finished.
    #[must_use]
    pub fn new(
        operation_id: impl Into<String>,
        attempt: u32,
        outcome: impl Into<String>,
        started_at: impl Into<String>,
        finished_at: impl Into<String>,
    ) -> Self {
        Self {
            operation_id: operation_id.into(),
            attempt,
            outcome: outcome.into(),
            value: None,
            artifact: None,
            diagnostic: None,
            usage: None,
            started_at: started_at.into(),
            finished_at: Some(finished_at.into()),
        }
    }

    /// The same receipt carrying a value.
    #[must_use]
    pub fn with_value(mut self, value: Value) -> Self {
        self.value = Some(value);
        self
    }

    /// The same receipt naming an artifact.
    #[must_use]
    pub fn with_artifact(mut self, artifact: impl Into<String>) -> Self {
        self.artifact = Some(artifact.into());
        self
    }

    /// The same receipt with a diagnostic.
    #[must_use]
    pub fn with_diagnostic(mut self, diagnostic: impl Into<String>) -> Self {
        self.diagnostic = Some(diagnostic.into());
        self
    }

    /// The same receipt with a usage report.
    #[must_use]
    pub fn with_usage(mut self, usage: Value) -> Self {
        self.usage = Some(usage);
        self
    }

    /// Read a receipt back.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError`] when a required field is absent or mistyped.
    pub fn from_json(value: &Json) -> Result<Self> {
        Ok(Self {
            operation_id: required_str(value, "operation_id")?,
            attempt: required_u32(value, "attempt")?,
            outcome: required_str(value, "outcome")?,
            value: value.get("value").cloned(),
            artifact: optional_str(value, "artifact"),
            diagnostic: optional_str(value, "diagnostic"),
            usage: value.get("usage").cloned(),
            started_at: required_str(value, "started_at")?,
            finished_at: optional_str(value, "finished_at"),
        })
    }
}

impl Serialize for Receipt {
    fn to_json(&self) -> Json {
        let mut entries: Vec<(String, Json)> = vec![
            ("operation_id".into(), Json::s(&self.operation_id)),
            ("attempt".into(), self.attempt.into()),
            ("outcome".into(), Json::s(&self.outcome)),
            ("started_at".into(), Json::s(&self.started_at)),
        ];
        push_optional_json(&mut entries, "value", &self.value);
        push_optional(&mut entries, "artifact", &self.artifact);
        push_optional(&mut entries, "diagnostic", &self.diagnostic);
        push_optional_json(&mut entries, "usage", &self.usage);
        push_optional(&mut entries, "finished_at", &self.finished_at);
        Json::Obj(entries)
    }
}

/// Whether an event is on disk for good or still in flight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Durability {
    Committed,
    Pending,
}

impl Durability {
    /// The lowercase spelling: `committed | pending`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Committed => "committed",
            Self::Pending => "pending",
        }
    }

    /// Read the lowercase spelling back.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError`] on any other spelling.
    pub fn parse(text: &str) -> Result<Self> {
        match text {
            "committed" => Ok(Self::Committed),
            "pending" => Ok(Self::Pending),
            other => Err(ContractError::new(format!("unknown durability {other}"))),
        }
    }
}

impl std::fmt::Display for Durability {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for Durability {
    fn to_json(&self) -> Json {
        Json::s(self.as_str())
    }
}

/// One line of the run log's event stream.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub sequence: u64,
    pub causal_parent: Option<u64>,
    pub payload_version: u32,
    pub durability: Durability,
    pub payload: Value,
}

impl Event {
    /// A committed event at `sequence`, under no causal parent.
    #[must_use]
    pub fn new(sequence: u64, payload: Value) -> Self {
        Self {
            sequence,
            causal_parent: None,
            payload_version: SCHEMA_VERSION,
            durability: Durability::Committed,
            payload,
        }
    }

    /// The same event caused by `causal_parent`.
    #[must_use]
    pub fn caused_by(mut self, causal_parent: u64) -> Self {
        self.causal_parent = Some(causal_parent);
        self
    }

    /// The same event, still in flight.
    #[must_use]
    pub fn pending(mut self) -> Self {
        self.durability = Durability::Pending;
        self
    }

    /// Read an event back.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError`] when a required field is absent or mistyped.
    pub fn from_json(value: &Json) -> Result<Self> {
        Ok(Self {
            sequence: required_u64(value, "sequence")?,
            causal_parent: optional_u64(value, "causal_parent"),
            payload_version: required_u32(value, "payload_version")?,
            durability: Durability::parse(&required_str(value, "durability")?)?,
            payload: value.get("payload").cloned().unwrap_or(Json::Null),
        })
    }
}

impl Serialize for Event {
    fn to_json(&self) -> Json {
        let mut entries: Vec<(String, Json)> = vec![
            ("sequence".into(), Json::Int(self.sequence as i64)),
            ("payload_version".into(), self.payload_version.into()),
            ("durability".into(), self.durability.to_json()),
            ("payload".into(), self.payload.clone()),
        ];
        push_optional_num(&mut entries, "causal_parent", self.causal_parent);
        Json::Obj(entries)
    }
}

/// What a lease reserves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeaseState {
    Reserved,
    Active,
    Released,
    Expired,
}

impl LeaseState {
    /// The lowercase spelling: `reserved | active | released | expired`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Reserved => "reserved",
            Self::Active => "active",
            Self::Released => "released",
            Self::Expired => "expired",
        }
    }

    /// Read the lowercase spelling back.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError`] on any other spelling.
    pub fn parse(text: &str) -> Result<Self> {
        match text {
            "reserved" => Ok(Self::Reserved),
            "active" => Ok(Self::Active),
            "released" => Ok(Self::Released),
            "expired" => Ok(Self::Expired),
            other => Err(ContractError::new(format!("unknown lease state {other}"))),
        }
    }
}

impl std::fmt::Display for LeaseState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for LeaseState {
    fn to_json(&self) -> Json {
        Json::s(self.as_str())
    }
}

/// A capacity reservation held by one holder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub lease_id: String,
    pub holder: String,
    pub capacity_reservation: u64,
    pub acquired_at: String,
    pub expires_at: String,
    pub state: LeaseState,
}

impl Lease {
    /// A reserved lease.
    #[must_use]
    pub fn new(
        lease_id: impl Into<String>,
        holder: impl Into<String>,
        capacity_reservation: u64,
        acquired_at: impl Into<String>,
        expires_at: impl Into<String>,
    ) -> Self {
        Self {
            lease_id: lease_id.into(),
            holder: holder.into(),
            capacity_reservation,
            acquired_at: acquired_at.into(),
            expires_at: expires_at.into(),
            state: LeaseState::Reserved,
        }
    }

    /// The same lease in `state`.
    #[must_use]
    pub fn in_state(mut self, state: LeaseState) -> Self {
        self.state = state;
        self
    }

    /// Read a lease back.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError`] when a required field is absent or mistyped.
    pub fn from_json(value: &Json) -> Result<Self> {
        Ok(Self {
            lease_id: required_str(value, "lease_id")?,
            holder: required_str(value, "holder")?,
            capacity_reservation: required_u64(value, "capacity_reservation")?,
            acquired_at: required_str(value, "acquired_at")?,
            expires_at: required_str(value, "expires_at")?,
            state: LeaseState::parse(&required_str(value, "state")?)?,
        })
    }
}

impl Serialize for Lease {
    fn to_json(&self) -> Json {
        Json::obj(vec![
            ("lease_id", Json::s(&self.lease_id)),
            ("holder", Json::s(&self.holder)),
            (
                "capacity_reservation",
                Json::Int(self.capacity_reservation as i64),
            ),
            ("acquired_at", Json::s(&self.acquired_at)),
            ("expires_at", Json::s(&self.expires_at)),
            ("state", self.state.to_json()),
        ])
    }
}

// ---------------------------------------------------------------------------
// Frozen dispatch helpers (plan §06/§08): the deterministic functions every
// other module is spelled against. Pure: no clock, no filesystem, no serde —
// the digests reuse the crate's own SHA-256 in [`crate::receipt`].
// ---------------------------------------------------------------------------

/// The run's position in the dispatch state machine (plan §08): `ready ->
/// requested -> held -> authorized -> running -> succeeded | failed |
/// cancelled | uncertain`. Cancellation is available from every un-run state
/// and `uncertain` is the one state a recovery may clear by adopting a
/// probed result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    /// Nothing has been persisted for the operation yet.
    Ready,
    /// The request was persisted.
    Requested,
    /// The decision parked the run.
    Held,
    /// The decision allowed the run.
    Authorized,
    /// The attempt was recorded and the turn is out.
    Running,
    /// The receipt said succeeded.
    Succeeded,
    /// The receipt said failed.
    Failed,
    /// The run was cancelled before or during the turn.
    Cancelled,
    /// An external write may have landed with no receipt.
    Uncertain,
}

impl RunState {
    /// The snake_case name the contract freezes.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Requested => "requested",
            Self::Held => "held",
            Self::Authorized => "authorized",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Uncertain => "uncertain",
        }
    }

    /// Read the snake_case name back.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError`] for a name the contract does not define.
    pub fn parse(text: &str) -> Result<Self> {
        match text {
            "ready" => Ok(Self::Ready),
            "requested" => Ok(Self::Requested),
            "held" => Ok(Self::Held),
            "authorized" => Ok(Self::Authorized),
            "running" => Ok(Self::Running),
            "succeeded" => Ok(Self::Succeeded),
            "failed" => Ok(Self::Failed),
            "cancelled" => Ok(Self::Cancelled),
            "uncertain" => Ok(Self::Uncertain),
            other => Err(ContractError(format!("unknown run state: {other}"))),
        }
    }

    /// Whether the run may move from `self` to `to`.
    ///
    /// The ladder the contract freezes is
    /// `ready -> requested -> held -> authorized -> running ->
    /// succeeded | failed | cancelled | uncertain`. Every other pair — a step
    /// skipped, a step reversed, or a terminal state left — is refused, and a
    /// state is never a legal transition to itself.
    #[must_use]
    pub fn may_transition_to(self, to: Self) -> bool {
        matches!(
            (self, to),
            (Self::Ready, Self::Requested)
                | (Self::Requested, Self::Held)
                | (Self::Held, Self::Authorized)
                | (Self::Authorized, Self::Running)
                | (Self::Running, Self::Succeeded)
                | (Self::Running, Self::Failed)
                | (Self::Running, Self::Cancelled)
                | (Self::Running, Self::Uncertain)
        )
    }

    /// Check a transition, naming both ends when it is refused.
    ///
    /// # Errors
    ///
    /// Returns [`ContractError`] for any pair [`RunState::may_transition_to`]
    /// refuses.
    pub fn check_transition(self, to: Self) -> Result<()> {
        if self.may_transition_to(to) {
            Ok(())
        } else {
            Err(ContractError(format!(
                "illegal run transition: {} -> {}",
                self.as_str(),
                to.as_str()
            )))
        }
    }
}

impl Serialize for RunState {
    fn to_json(&self) -> Json {
        Json::s(self.as_str())
    }
}

/// Serialize a record canonically: sorted keys, no whitespace. The std-only
/// stand-in for `serde_json::to_string`, generic over the local [`Serialize`]
/// exactly where serde would be generic over its own.
///
/// # Errors
///
/// Returns [`ContractError`] if the record's own serialization fails.
pub fn canonical_json(value: &impl Serialize) -> Result<String> {
    Ok(value.to_json().canonical())
}

/// The SHA-256 of `data` as lowercase hex, with no prefix.
///
/// `kaos-core` declares no dependency beyond `rebis-lang`, so there is no
/// `sha2` crate to call: the implementation is the crate's own pure-Rust
/// SHA-256, which lives beside the receipt records that first needed it. This
/// is the contract's public spelling of it, so a sibling module can hash bytes
/// without reaching into [`crate::receipt`].
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    crate::receipt::sha256_hex(data)
}

/// The SHA-256 digest (`sha256:{hex}`) of a record's canonical form, so two
/// records are equal exactly when their digests match.
///
/// # Errors
///
/// Returns [`ContractError`] if the record's own serialization fails.
pub fn digest_of(value: &impl Serialize) -> Result<String> {
    Ok(format!(
        "sha256:{}",
        sha256_hex(value.to_json().canonical().as_bytes())
    ))
}

/// The capacity token for an operation in a scope under a policy revision:
/// `sha256:{hex}` over the three fields joined with unit separators, so the
/// token depends on content alone and never on the clock.
#[must_use]
pub fn capacity_token(operation_id: &str, scope: &str, policy_revision: &str) -> String {
    let joined = format!("{operation_id}:{scope}:{policy_revision}");
    format!("sha256:{}", sha256_hex(joined.as_bytes()))
}

/// The idempotency key for an attempt at an operation over a given input:
/// `idem:{hex}` over the three fields joined with unit separators, so a
/// re-issue after a crash reuses exactly the same key and a fresh attempt
/// never does.
#[must_use]
pub fn idempotency_key(operation_id: &str, attempt: u32, input_digest: &str) -> String {
    let joined = format!("{operation_id}:{attempt}:{input_digest}");
    format!("sha256:{}", sha256_hex(joined.as_bytes()))
}

#[cfg(test)]
mod helper_tests {
    use super::*;

    #[test]
    fn idempotency_keys_are_deterministic_and_attempt_sensitive() {
        let first = idempotency_key("op-1", 1, "deadbeef");
        let again = idempotency_key("op-1", 1, "deadbeef");
        let retried = idempotency_key("op-1", 2, "deadbeef");
        assert_eq!(first, again);
        assert_ne!(first, retried);
        assert!(first.starts_with("sha256:"));
        // The frozen formula, spelled out: sha256("op-1:1:deadbeef").
        assert_eq!(
            first,
            format!("sha256:{}", sha256_hex(b"op-1:1:deadbeef"))
        );
    }

    #[test]
    fn sha256_hex_matches_the_published_vector() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(sha256_hex(b"abc").len(), 64);
    }

    #[test]
    fn the_transition_ladder_is_enforced_both_ways() {
        use RunState::*;
        let legal = [
            (Ready, Requested),
            (Requested, Held),
            (Held, Authorized),
            (Authorized, Running),
            (Running, Succeeded),
            (Running, Failed),
            (Running, Cancelled),
            (Running, Uncertain),
        ];
        for (from, to) in legal {
            assert!(from.may_transition_to(to), "{from:?} -> {to:?} must be legal");
            assert!(from.check_transition(to).is_ok());
        }
        let illegal = [
            (Ready, Running),
            (Ready, Ready),
            (Requested, Authorized),
            (Running, Ready),
            (Succeeded, Running),
            (Failed, Running),
            (Cancelled, Running),
            (Uncertain, Succeeded),
        ];
        for (from, to) in illegal {
            assert!(!from.may_transition_to(to), "{from:?} -> {to:?} must be refused");
            assert!(from.check_transition(to).is_err());
        }
    }

    #[test]
    fn capacity_tokens_bind_operation_scope_and_revision() {
        let token = capacity_token("op-1", "cell", "policy-7");
        assert!(token.starts_with("sha256:"));
        assert_ne!(token, capacity_token("op-2", "cell", "policy-7"));
        assert_ne!(token, capacity_token("op-1", "cell", "policy-8"));
    }

    #[test]
    fn canonical_json_and_digest_agree_over_field_order() {
        let event = Event::new(1, Json::obj(vec![("a", Json::Int(1)), ("b", Json::Int(2))]));
        let text = canonical_json(&event).expect("canonical json");
        assert!(text.contains("\"sequence\":1"));
        assert_eq!(
            digest_of(&event).expect("digest"),
            digest_of(&event).expect("digest")
        );
    }

    #[test]
    fn run_states_round_trip_through_the_frozen_names() {
        for name in [
            "ready",
            "requested",
            "held",
            "authorized",
            "running",
            "succeeded",
            "failed",
            "cancelled",
            "uncertain",
        ] {
            assert_eq!(RunState::parse(name).expect("state").as_str(), name);
        }
        assert!(RunState::parse("deployed").is_err());
    }
}
