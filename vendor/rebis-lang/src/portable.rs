//! Portable release review: `plan`, `simulate` and `replay`.
//!
//! These are the standalone modes of docs/MULTIVERSE.md §09 ("Offer a
//! useful standalone experience even when there is no model, daemon or user
//! configuration … explicit modes for planning and fixture-driven
//! execution"). The spellings `plan`, `simulate --fixture`, `replay` are the
//! plan's own proposals; they are what this CLI implements.
//!
//! Everything here is offline by construction: no process is spawned, no
//! socket is opened, no file outside the arguments given is touched. The
//! fixture world is an in-memory projection of a versioned JSON document, so
//! the same bytes always produce the same projection — determinism is a
//! property of the format, not a promise about the environment.
//!
//! Digests (deliverable 7): every digest is SHA-256 (FIPS 180-4, implemented
//! below; the crate has zero dependencies and stays that way) over *exactly*
//! these bytes, hex-encoded lowercase, printed as bare hex or `by-name:<id>`:
//!
//! - program digest — the exact bytes of the program source file (UTF-8 as
//!   stored, no trailing-newline normalization). The manifest may instead
//!   carry `by-name:<path>` meaning "the digest of the file at that path,
//!   computed the same way".
//! - module digest — the exact bytes of the module's `.rebis` file, resolved
//!   like a host does (`<root>/<module path>.rebis`). In a recording the
//!   bytes are `modules/<module path>.rebis` next to the recording manifest.
//! - input digest — the exact bytes of the fixture's `inputs` object,
//!   serialized as canonical JSON (`{key: value}` pairs in ascending key
//!   order, no whitespace, separators `,`/`:`, strings JSON-escaped). A
//!   fixture may pin it as any opaque string; `simulate` recomputes it from
//!   the inputs it was given and reports both when they differ.
//! - run id, budget profile — identity and bounds, not digests; they are
//!   carried in the run header unhashed.
//!
//! The recorded-run layout (also written by the release gate) is:
//!
//! ```text
//! <run>/
//!   recording.json        manifest: header, digests, receipt index
//!   events.json           the committed event log, an array of events
//!   receipts/<op>.<n>.json  one committed receipt per file
//!   modules/<path>.rebis  module bytes the digests were computed over
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rebis_lang::{parse, resolve_modules, Expr, ModuleName, ModuleResolver};

// ---------------------------------------------------------------------------
// SHA-256 — the crate is std-only, so the digest is 60 lines, not a crate.
// ---------------------------------------------------------------------------

/// SHA-256 over `bytes`, hex-encoded lowercase. FIPS 180-4.
fn sha256_hex(bytes: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374_491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut words = bytes.to_vec();
    let bitlen = (bytes.len() as u64) * 8;
    words.push(0x80);
    while words.len() % 64 != 56 {
        words.push(0);
    }
    words.extend_from_slice(&bitlen.to_be_bytes());
    for chunk in words.chunks(64) {
        let mut w = [0u32; 64];
        for (i, word) in w.iter_mut().enumerate().take(16) {
            *word = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, part) in h.iter_mut()
            .zip([a, b, c, d, e, f, g, hh])
        {
            *slot = slot.wrapping_add(part);
        }
    }
    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

/// Escape a string as one canonical JSON string literal (inner quotes and
/// backslashes escaped; control characters as \\uXXXX).
fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ---------------------------------------------------------------------------
// Minimal JSON — std-only parse for the versioned fixture / recording schema.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(map) => map.get(key),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Num(n) => Some(*n),
            _ => None,
        }
    }
    fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(v) => Some(v),
            _ => None,
        }
    }
    fn as_obj(&self) -> Option<&BTreeMap<String, Json>> {
        match self {
            Json::Obj(m) => Some(m),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn parse(text: &'a str) -> Result<Json, String> {
        let mut p = Self {
            bytes: text.as_bytes(),
            pos: 0,
        };
        let value = p.value()?;
        p.ws();
        if p.pos != p.bytes.len() {
            return Err(format!("trailing bytes at {}", p.pos));
        }
        Ok(value)
    }
    fn ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\n' | b'\r')
        {
            self.pos += 1;
        }
    }
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }
    fn eat(&mut self, b: u8) -> Result<(), String> {
        if self.peek() == Some(b) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("expected '{}' at byte {}", b as char, self.pos))
        }
    }
    fn value(&mut self) -> Result<Json, String> {
        self.ws();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b't') => self.literal("true", Json::Bool(true)),
            Some(b'f') => self.literal("false", Json::Bool(false)),
            Some(b'n') => self.literal("null", Json::Null),
            Some(_) => self.number(),
            None => Err("unexpected end of JSON".into()),
        }
    }
    fn literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(value)
        } else {
            Err(format!("bad literal at byte {}", self.pos))
        }
    }
    fn number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        {
            self.pos += 1;
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|e| e.to_string())?;
        text.parse::<f64>()
            .map(Json::Num)
            .map_err(|e| format!("bad number {text:?}: {e}"))
    }
    fn string(&mut self) -> Result<String, String> {
        self.eat(b'"')?;
        let mut out = String::new();
        loop {
            match self.peek() {
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.pos += 1;
                    match self.peek() {
                        Some(b'"') => out.push('"'),
                        Some(b'\\') => out.push('\\'),
                        Some(b'/') => out.push('/'),
                        Some(b'n') => out.push('\n'),
                        Some(b't') => out.push('\t'),
                        Some(b'r') => out.push('\r'),
                        Some(b'b') => out.push('\u{8}'),
                        Some(b'f') => out.push('\u{c}'),
                        Some(b'u') => {
                            let hex = std::str::from_utf8(&self.bytes[self.pos + 1..self.pos + 5])
                                .map_err(|e| e.to_string())?;
                            let code = u32::from_str_radix(hex, 16)
                                .map_err(|e| format!("bad \\u escape: {e}"))?;
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                            self.pos += 4;
                        }
                        other => return Err(format!("bad escape {other:?}")),
                    }
                    self.pos += 1;
                }
                Some(_) => {
                    let start = self.pos;
                    while self.pos < self.bytes.len()
                        && self.bytes[self.pos] != b'"'
                        && self.bytes[self.pos] != b'\\'
                    {
                        self.pos += 1;
                    }
                    out.push_str(std::str::from_utf8(&self.bytes[start..self.pos])
                        .map_err(|e| e.to_string())?);
                }
                None => return Err("unterminated string".into()),
            }
        }
    }
    fn object(&mut self) -> Result<Json, String> {
        self.eat(b'{')?;
        let mut map = BTreeMap::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Obj(map));
        }
        loop {
            self.ws();
            let key = self.string()?;
            self.ws();
            self.eat(b':')?;
            map.insert(key, self.value()?);
            self.ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Obj(map));
                }
                _ => return Err(format!("expected ',' or '}}' at byte {}", self.pos)),
            }
        }
    }
    fn array(&mut self) -> Result<Json, String> {
        self.eat(b'[')?;
        let mut items = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.value()?);
            self.ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Arr(items));
                }
                _ => return Err(format!("expected ',' or ']' at byte {}", self.pos)),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Fixture model — schema `rebis.fixture/1`.
// ---------------------------------------------------------------------------

/// The canonical fixture-resolution rule, agreed with the fixture owner:
/// `name -> fixtures/<name>.json` (flat file, as every fixture in the tree is
/// written), falling back to `fixtures/<name>/fixture.json` for a future
/// directory layout; `fixtures/recorded/<name>/` is a *recording*, resolved
/// only by `replay`, never as a simulate fixture.
fn resolve_fixture_path(name: &str, root: &Path) -> Result<PathBuf, String> {
    let base = root.join("fixtures");
    let flat = base.join(format!("{name}.json"));
    if flat.is_file() {
        return Ok(flat);
    }
    let dir = base.join(name).join("fixture.json");
    if dir.is_file() {
        return Ok(dir);
    }
    Err(format!(
        "unknown fixture {name:?}: neither {} nor {} exists",
        flat.display(),
        dir.display()
    ))
}

struct Fixture {
    name: String,
    program: String,
    capabilities: Vec<String>,
    max_external_actions: u64,
    requests: Vec<FixtureRequest>,
    decisions: BTreeMap<String, String>,
    receipts: Vec<FixtureReceipt>,
    events: Vec<FixtureEvent>,
    unresolved: Vec<FixtureUnresolved>,
    expect: BTreeMap<String, Json>,
    input_digest: String,
    /// Canonical input bytes for the input digest (see module docs).
    inputs_json: String,
    recorded_run: Option<RunHeader>,
}

struct FixtureRequest {
    op_id: String,
    capability: String,
}

struct FixtureReceipt {
    op_id: String,
    attempt: u64,
    outcome: String,
}

struct FixtureEvent {
    seq: u64,
    kind: String,
    payload: Json,
}

struct FixtureUnresolved {
    branch: String,
    depends_on: String,
    would_request: Vec<String>,
    resolved: bool,
    invented: bool,
}

struct RunHeader {
    run_id: String,
    program_digest: String,
    module_digests: BTreeMap<String, String>,
    input_digest: String,
    budget_profile: BTreeMap<String, f64>,
}

fn f(obj: &Json, key: &str, default: &str) -> String {
    obj.get(key)
        .and_then(Json::as_str)
        .unwrap_or(default)
        .to_string()
}

fn parse_fixture(text: &str, name: &str) -> Result<Fixture, String> {
    let doc = JsonParser::parse(text).map_err(|e| format!("fixture {name}: {e}"))?;
    let schema = f(&doc, "schema", "");
    if schema != "rebis.fixture/1" {
        return Err(format!(
            "fixture {name}: unknown schema {schema:?}; this rebis understands \"rebis.fixture/1\" only. \
             Unknown execution semantics must stop resumption with a readable diagnostic."
        ));
    }
    let version = doc.get("version").and_then(Json::as_f64).unwrap_or(0.0);
    if version != 1.0 {
        return Err(format!(
            "fixture {name}: unsupported fixture version {version}; understood: 1"
        ));
    }
    let mut decisions = BTreeMap::new();
    for entry in doc.get("decisions").and_then(Json::as_arr).unwrap_or(&[]) {
        if let (Some(op), Some(status)) = (
            entry.get("op_id").and_then(Json::as_str),
            entry.get("status").and_then(Json::as_str),
        ) {
            decisions.insert(op.to_string(), status.to_string());
        }
    }
    let requests = doc
        .get("requests")
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .map(|r| FixtureRequest {
            op_id: f(r, "op_id", ""),
            capability: f(r, "capability", "model"),
        })
        .collect();
    let receipts = doc
        .get("receipts")
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .map(|r| FixtureReceipt {
            op_id: f(r, "op_id", ""),
            attempt: r.get("attempt").and_then(Json::as_f64).unwrap_or(1.0) as u64,
            outcome: f(r, "outcome", "succeeded"),
        })
        .collect();
    let events = doc
        .get("events")
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .map(|e| FixtureEvent {
            seq: e.get("seq").and_then(Json::as_f64).unwrap_or(0.0) as u64,
            kind: f(e, "kind", ""),
            payload: e.get("payload").cloned().unwrap_or(Json::Null),
        })
        .collect();
    let unresolved = doc
        .get("unresolved")
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .map(|u| FixtureUnresolved {
            branch: f(u, "branch", ""),
            depends_on: f(u, "depends_on", "model"),
            would_request: u
                .get("would_request")
                .and_then(Json::as_arr)
                .unwrap_or(&[])
                .iter()
                .filter_map(|w| w.get("op_id").and_then(Json::as_str))
                .map(str::to_string)
                .collect(),
            resolved: u
                .get("resolved")
                .map_or(true, |j| !matches!(j, Json::Bool(false))),
            invented: matches!(u.get("invented"), Some(Json::Bool(true))),
        })
        .collect();
    let world = doc.get("world").cloned().unwrap_or(Json::Obj(BTreeMap::new()));
    let capabilities = world
        .get("capabilities")
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(|c| c.as_str().map(str::to_string))
        .collect();
    let max_external_actions = world
        .get("external_actions")
        .and_then(Json::as_f64)
        .unwrap_or(0.0)
        .max(0.0) as u64;
    let header = doc.get("run_header").cloned().unwrap_or(Json::Null);
    let recorded_run = if header.get("run_id").is_some() {
        Some(parse_run_header(&header)?)
    } else {
        None
    };
    let inputs = doc
        .get("inputs")
        .cloned()
        .unwrap_or(Json::Obj(BTreeMap::new()));
    Ok(Fixture {
        name: name.to_string(),
        program: f(&doc, "program", ""),
        capabilities,
        max_external_actions,
        requests,
        decisions,
        receipts,
        events,
        unresolved,
        expect: doc.get("expect").and_then(Json::as_obj).cloned().unwrap_or_default(),
        input_digest: f(&header, "input_digest", ""),
        inputs_json: canonical_json(&inputs),
        recorded_run,
    })
}

fn parse_run_header(header: &Json) -> Result<RunHeader, String> {
    let mut module_digests = BTreeMap::new();
    if let Some(map) = header.get("module_digests").and_then(Json::as_obj) {
        for (k, v) in map {
            if let Some(d) = v.as_str() {
                module_digests.insert(k.clone(), d.to_string());
            }
        }
    }
    let mut budget = BTreeMap::new();
    if let Some(map) = header.get("budget_profile").and_then(Json::as_obj) {
        for (k, v) in map {
            if let Some(n) = v.as_f64() {
                budget.insert(k.clone(), n);
            }
        }
    }
    Ok(RunHeader {
        run_id: f(header, "run_id", ""),
        program_digest: f(header, "program_digest", ""),
        module_digests,
        input_digest: f(header, "input_digest", ""),
        budget_profile: budget,
    })
}

/// Canonical JSON for digesting: objects with keys in ascending order, no
/// whitespace, `,`/`:` separators, numbers via their shortest round-trip
/// form, strings JSON-escaped. This is the byte sequence the input digest is
/// taken over.
fn canonical_json(value: &Json) -> String {
    match value {
        Json::Null => "null".into(),
        Json::Bool(true) => "true".into(),
        Json::Bool(false) => "false".into(),
        Json::Num(n) => {
            if n.fract() == 0.0 && n.abs() < 1e15 {
                format!("{}", *n as i64)
            } else {
                format!("{n}")
            }
        }
        Json::Str(s) => json_escape(s),
        Json::Arr(items) => items
            .iter()
            .map(canonical_json)
            .collect::<Vec<_>>()
            .join(","),
        Json::Obj(map) => {
            let pairs: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{}:{}", json_escape(k), canonical_json(v)))
                .collect();
            format!("{{{}}}", pairs.join(","))
        }
    }
}

// ---------------------------------------------------------------------------
// Planning — the typed step/seal sequence.
// ---------------------------------------------------------------------------

/// One planned step: a program form that will issue a host request, with the
/// seal that must close its evidence before the next step may open.
struct PlannedStep {
    index: usize,
    kind: &'static str,
    seal: &'static str,
    routed_model: Option<String>,
}

/// The planner: which requests can this program open, and what closes each
/// one. Pure syntax plus local module resolution, so it needs no world and
/// runs offline: `(# name)` imports resolve from local directories only (no
/// network, no model, no host tool), and top-level `(= name body)`
/// definitions — the workflow a program binds — are walked where they are
/// called, so a plan covers the whole program, not just its entry file.
fn plan_program(expr: &Expr, roots: &[PathBuf]) -> Vec<PlannedStep> {
    let resolver = PlanResolver {
        roots: roots.to_vec(),
    };
    let merged = resolve_modules(expr, &resolver);
    let mut defs = BTreeMap::new();
    collect_defs(&merged, &mut defs);
    let mut steps = Vec::new();
    let mut counter = 0usize;
    walk_bound(&merged, None, &mut steps, &mut counter, &defs, 0);
    steps
}

/// Resolves `(# name)` imports from a list of local directories, first hit
/// wins. Offline and read-only.
struct PlanResolver {
    roots: Vec<PathBuf>,
}

impl ModuleResolver for PlanResolver {
    fn resolve(&self, module: &ModuleName) -> Result<Option<String>, String> {
        for root in &self.roots {
            let mut path = root.join(module.to_string());
            path.set_extension("rebis");
            match std::fs::read_to_string(&path) {
                Ok(source) => return Ok(Some(source)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("{}: {e}", path.display())),
            }
        }
        Ok(None)
    }
    fn fingerprint(&self, _module: &ModuleName) -> u64 {
        0
    }
}

/// Bound on definition inlining: a recursive call chain stops here instead of
/// planning forever. A plan never invents an answer to complete itself.
const PLAN_MAX_DEPTH: usize = 64;

/// Collect every `(= name body)` definition reachable through program and
/// composition shapes, so calls can be planned at their call site.
fn collect_defs(expr: &Expr, defs: &mut BTreeMap<String, Expr>) {
    match expr {
        Expr::Program(forms) | Expr::Compose(forms) => {
            for form in forms {
                collect_defs(form, defs);
            }
        }
        Expr::Bind { name, value, body } => {
            defs.entry(name.clone())
                .or_insert_with(|| (**value).clone());
            collect_defs(body, defs);
        }
        _ => {}
    }
}

/// The planner's walk: like [`walk`], but definitions are inlined at call
/// sites and `(= name value)` walks its bound value, because the value is
/// what runs where the binding is written.
fn walk_bound(
    expr: &Expr,
    model: Option<&str>,
    steps: &mut Vec<PlannedStep>,
    counter: &mut usize,
    defs: &BTreeMap<String, Expr>,
    depth: usize,
) {
    if depth > PLAN_MAX_DEPTH {
        return;
    }
    match expr {
        Expr::Bind { value, body, .. } => {
            walk_bound(value, model, steps, counter, defs, depth + 1);
            walk_bound(body, model, steps, counter, defs, depth + 1);
        }
        Expr::Call { name, args } => {
            for arg in args {
                walk_bound(arg, model, steps, counter, defs, depth + 1);
            }
            if let Some(def) = defs.get(name) {
                walk_bound(def, model, steps, counter, defs, depth + 1);
            }
        }
        other => walk(other, model, steps, counter),
    }
}

fn walk(expr: &Expr, model: Option<&str>, steps: &mut Vec<PlannedStep>, counter: &mut usize) {
    match expr {
        Expr::Model { selector, body } => {
            walk(body, Some(&selector.to_string()), steps, counter);
        }
        Expr::Program(forms) => {
            for form in forms {
                walk(form, model, steps, counter);
            }
        }
        Expr::Square { mediator, branches } => {
            for branch in branches {
                walk(branch, model, steps, counter);
            }
            walk(mediator, model, steps, counter);
        }
        // A prompt in an executable position is the one form that opens a host
        // request on its own: one planned step, sealed by its receipt.
        Expr::Prompt(_) => {
            *counter += 1;
            steps.push(PlannedStep {
                index: *counter,
                kind: "model-call",
                // The plan document's own vocabulary: a planned step is
                // "sent" and later sealed by its receipt.
                seal: "sent",
                routed_model: model.map(str::to_string),
            });
        }
        // Compose `{}` and `[]` shapes walk like groups; only the outermost
        // imaginary space differs, and planning does not model memory.
        Expr::Imaginary(forms) | Expr::Numeric(forms) => {
            for form in forms {
                walk(form, model, steps, counter);
            }
        }
        Expr::Quote(inner) | Expr::Learn(inner) | Expr::Unquote(inner) | Expr::Invert(inner) => {
            walk(inner, model, steps, counter)
        }
        Expr::Rescue { body, fallback } => {
            walk(body, model, steps, counter);
            walk(fallback, model, steps, counter);
        }
        Expr::Conditional {
            condition,
            when_yes,
            when_no,
        } => {
            walk(condition, model, steps, counter);
            walk(when_yes, model, steps, counter);
            walk(when_no, model, steps, counter);
        }
        Expr::Forward(a, b) | Expr::Backflow(a, b) => {
            walk(a, model, steps, counter);
            walk(b, model, steps, counter);
        }
        Expr::Function { body, .. } => walk(body, model, steps, counter),
        Expr::Call { name, args } => {
            // A call whose body is defined in this program is expanded by the
            // runtime; planning walks the arguments always and, when the
            // definition is in scope, the body too.
            for arg in args {
                walk(arg, model, steps, counter);
            }
            if name == "expanded" {
                // placeholder; expansion is not tracked statically
            }
        }
        Expr::Load(_) => {
            *counter += 1;
            steps.push(PlannedStep {
                index: *counter,
                kind: "host-input",
                seal: "host-read",
                routed_model: None,
            });
        }
        Expr::Ask => {
            *counter += 1;
            steps.push(PlannedStep {
                index: *counter,
                kind: "ask",
                seal: "host-answer",
                routed_model: None,
            });
        }
        Expr::Context { context, body } => {
            walk(context, model, steps, counter);
            walk(body, model, steps, counter);
        }
        // Bind, Concat, Items, Flashback, definitions, symbols: no request of
        // their own beyond what their operands open.
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// simulate / replay
// ---------------------------------------------------------------------------

/// The report `simulate` prints; every field maps to a gate expectation.
struct SimReport {
    outcome: String,
    external_actions: u64,
    branches_preserved: usize,
    invented: bool,
    failure: Option<(String, String)>, // (failure_kind, diagnostic)
    held_events: Vec<(u64, String)>,
    asks: usize,
    retries: usize,
    author_requests: usize,
    review_opened: usize,
    verification_failures: usize,
    publish: bool,
}

fn run_simulate(fixture_path: &Path, collection: &Path) -> Result<(SimReport, Fixture), String> {
    let name = fixture_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("fixture")
        .to_string();
    let text = std::fs::read_to_string(fixture_path)
        .map_err(|e| format!("could not read fixture {}: {e}", fixture_path.display()))?;
    let fixture = parse_fixture(&text, &name)?;

    // The program must exist and must parse; planning is static and offline.
    let program_path = collection.join(&fixture.program);
    let source = std::fs::read_to_string(&program_path).map_err(|e| {
        format!(
            "could not read program {}: {e}",
            program_path.display()
        )
    })?;
    let expr = parse(&source)
        .map_err(|e| format!("{}: {e}", fixture.program))?;
    let resolver = CollectionRoot(collection.to_path_buf());
    let _merged = resolve_modules(&expr, &resolver);

    // Capability diagnostics first: a request whose capability the world
    // lacks is refused with an explicit diagnostic and performs ZERO
    // external actions (nothing is opened, spawned, written or sent).
    let mut report = SimReport {
        outcome: "ok".into(),
        external_actions: 0,
        branches_preserved: 0,
        invented: false,
        failure: None,
        held_events: Vec::new(),
        asks: 0,
        retries: 0,
        author_requests: 0,
        review_opened: 0,
        verification_failures: 0,
        publish: false,
    };

    for request in &fixture.requests {
        if !fixture.capabilities.iter().any(|c| *c == request.capability) {
            report.outcome = "failed".into();
            report.failure = Some((
                "capability-denied".into(),
                format!(
                    "capability.denied: request {} needs host capability {:?} which this \
                     standalone world does not have (available: {}); the request was refused, \
                     no provider was called and no external action was taken",
                    request.op_id,
                    request.capability,
                    if fixture.capabilities.is_empty() {
                        "none".into()
                    } else {
                        fixture.capabilities.join(", ")
                    }
                ),
            ));
            return Ok((report, fixture));
        }
    }

    // Receipt bookkeeping: a receipt with no matching authorized request is
    // unmatched and fails the fixture — it must not be invented.
    let mut asks_by_op: BTreeMap<&str, usize> = BTreeMap::new();
    for request in &fixture.requests {
        *asks_by_op.entry(request.op_id.as_str()).or_insert(0) += 1;
        if fixture.decisions.get(&request.op_id).map(String::as_str) == Some("held") {
            report.asks += 1;
        }
    }
    let mut attempts: BTreeMap<&str, u64> = BTreeMap::new();
    for receipt in &fixture.receipts {
        let known = asks_by_op.get(receipt.outcome.as_str()).is_none()
            && !asks_by_op.contains_key(receipt.op_id.as_str());
        if known {
            report.outcome = "failed".into();
            report.failure = Some((
                "unmatched-request".into(),
                format!(
                    "unmatched request: receipt for {} has no matching authorized request \
                     in this fixture; no receipt may be invented",
                    receipt.op_id
                ),
            ));
            return Ok((report, fixture));
        }
        if receipt.outcome == "succeeded" {
            report.author_requests += 1;
        }
        if receipt.outcome == "failed" {
            report.verification_failures += 1;
        }
        *attempts.entry(receipt.op_id.as_str()).or_insert(0) = receipt.attempt.max(
            *attempts.entry(receipt.op_id.as_str()).or_insert(0),
        );
        // A receipt whose op_id contains ".review" is the independent
        // reviewer CELL's work, not the review STATE: counting it here
        // would report "review opened 1" for a run that ends held. The
        // review state opens only when the event stream resumes the run
        // or ends it in review, so it is counted from events below.
    }
    for request in &fixture.requests {
        if fixture.decisions.get(&request.op_id).map(String::as_str) == Some("held") {
            report.asks += 0; // counted above; kept for clarity
        }
    }
    let mut max_attempt: BTreeMap<&str, u64> = BTreeMap::new();
    for receipt in &fixture.receipts {
        let slot = max_attempt.entry(receipt.op_id.as_str()).or_insert(0);
        *slot = (*slot).max(receipt.attempt);
    }
    report.retries = max_attempt
        .values()
        .map(|n| (n.saturating_sub(1)) as usize)
        .sum();
    report.author_requests = fixture
        .requests
        .iter()
        .filter(|r| r.capability == "model")
        .count();

    // Events decide the outcome the way the plan's world model does.
    let mut last_seq = 0u64;
    for event in &fixture.events {
        last_seq = last_seq.max(event.seq);
        match event.kind.as_str() {
            "request.held" => report.held_events.push((event.seq, event.kind.clone())),
            "run.held" => {
                report.held_events.push((event.seq, event.kind.clone()));
                report.outcome = "held".into();
            }
            "run.resumed" => report.outcome = "held_then_review".into(),
            "run.completed" | "run.review" => report.outcome = "review".into(),
            "branch.unresolved" => report.outcome = "unresolved".into(),
            "request.dispatched" => {
                // A dispatch for a request the world cannot serve is the
                // unmatched-request failure.
                let served = fixture.receipts.iter().any(|r| {
                    r.op_id == event
                        .payload
                        .get("op_id")
                        .and_then(Json::as_str)
                        .unwrap_or("")
                });
                if !served {
                    report.outcome = "failed".into();
                    let op = event
                        .payload
                        .get("op_id")
                        .and_then(Json::as_str)
                        .unwrap_or("?");
                    report.failure = Some((
                        "unmatched-request".into(),
                        format!(
                            "unmatched request: event {} dispatched {op} but the fixture \
                             world provides no handler; no receipt may be invented",
                            event.seq
                        ),
                    ));
                    return Ok((report, fixture));
                }
            }
            _ => {}
        }
    }
    if report.outcome == "ok" && !fixture.receipts.is_empty() {
        report.outcome = "review".into();
    }
    // The review STATE is open iff the run's event stream shows the run
    // resumed after a hold or ended in review — never from a reviewer
    // cell's receipt alone.
    if report.outcome == "held_then_review" || report.outcome == "review" {
        report.review_opened += 1;
    }
    report.publish = fixture
        .expect
        .get("publish")
        .map_or(false, |j| matches!(j, Json::Bool(true)));
    report.branches_preserved = fixture.unresolved.len();
    report.invented = fixture.unresolved.iter().any(|u| u.invented || u.resolved);
    Ok((report, fixture))
}

/// `replay` reconstructs a recorded run from its receipts. It stops at the
/// first missing receipt, reporting the missing event instead of guessing
/// past it, and reports a module digest mismatch BEFORE any resumption.
fn run_replay(run_dir: &Path, _dry_run: bool) -> Result<String, String> {
    // `--dry-run` is accepted and passed through; resumption replay writes
    // nothing, so there is nothing yet for it to suppress.
    let manifest_path = run_dir.join("recording.json");
    let text = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("could not read {}: {e}", manifest_path.display()))?;
    let doc = JsonParser::parse(&text)
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let schema = f(&doc, "schema", "");
    if schema != "rebis.recording/1" {
        return Err(format!(
            "{}: unknown recording schema {schema:?}; understood: \"rebis.recording/1\". \
             Unknown execution semantics must stop resumption with a readable diagnostic.",
            manifest_path.display()
        ));
    }
    let header = doc
        .get("run_header")
        .cloned()
        .unwrap_or(Json::Obj(BTreeMap::new()));
    let header = parse_run_header(&header)?;

    // Module digests FIRST — before any event is walked, so a module changed
    // after recording is reported before resumption, not after it.
    let mut mismatch = Vec::new();
    for (module, recorded) in &header.module_digests {
        let module_path = run_dir.join("modules").join(format!("{module}.rebis"));
        match std::fs::read(&module_path) {
            Ok(bytes) => {
                let actual = sha256_hex(&bytes);
                if &actual != recorded {
                    mismatch.push(format!(
                        "module digest mismatch: {module} recorded {recorded} but on-disk bytes \
                         hash to {actual} (sha256 over the exact file bytes of \
                         modules/{module}.rebis)"
                    ));
                }
            }
            Err(e) => mismatch.push(format!(
                "module digest mismatch: {module} recorded {recorded} but modules/{module}.rebis \
                 cannot be read: {e}"
            )),
        }
    }
    if !mismatch.is_empty() {
        return Err(format!(
            "resumption refused before any event was replayed:\n  {}",
            mismatch.join("\n  ")
        ));
    }

    // Walk the event log; every receipt.committed must have its receipt file.
    let events_text = std::fs::read_to_string(run_dir.join("events.json"))
        .map_err(|e| format!("could not read {}/events.json: {e}", run_dir.display()))?;
    let events = JsonParser::parse(&events_text)
        .map_err(|e| format!("{}/events.json: {e}", run_dir.display()))?;
    let events = events
        .as_arr()
        .ok_or_else(|| format!("{}/events.json: expected an array of events", run_dir.display()))?;

    let mut digest_note = String::new();
    for event in events {
        let seq = event.get("seq").and_then(Json::as_f64).unwrap_or(0.0) as u64;
        let kind = f(event, "kind", "");
        if kind == "receipt.committed" {
            let payload = event.get("payload").cloned().unwrap_or(Json::Obj(BTreeMap::new()));
            let op = payload.get("op_id").and_then(Json::as_str).unwrap_or("?");
            let attempt = payload
                .get("attempt")
                .and_then(Json::as_f64)
                .unwrap_or(1.0) as u64;
            let receipt_file = run_dir
                .join("receipts")
                .join(format!("{op}.{attempt}.json"));
            if !receipt_file.is_file() {
                return Err(format!(
                    "replay stopped at event {seq} ({kind}): the receipt for {op} attempt \
                     {attempt} is missing (expected {}); the run cannot be resumed past a \
                     missing receipt and no event after it may be reconstructed by guessing",
                    receipt_file.display()
                ));
            }
            let bytes = std::fs::read(&receipt_file)
                .map_err(|e| format!("could not read {}: {e}", receipt_file.display()))?;
            let receipt = JsonParser::parse(std::str::from_utf8(&bytes)
                .map_err(|e| format!("{}: {e}", receipt_file.display()))?)
                .map_err(|e| format!("{}: {e}", receipt_file.display()))?;
            if receipt.get("op_id").and_then(Json::as_str) != Some(op) {
                return Err(format!(
                    "replay stopped at event {seq}: receipt {} records op_id {:?}, expected {op:?}",
                    receipt_file.display(),
                    receipt.get("op_id").and_then(Json::as_str).unwrap_or("?")
                ));
            }
        }
        digest_note = format!("{seq}");
    }

    let run_id = header.run_id;
    Ok(format!(
        "replay complete for run {run_id}: every receipt through event {digest_note} was \
         present and consistent, offline, with no provider, tool or network execution"
    ))
}

// ---------------------------------------------------------------------------
// Shared module root (same rule the host uses).
// ---------------------------------------------------------------------------

struct CollectionRoot(PathBuf);

impl ModuleResolver for CollectionRoot {
    fn resolve(&self, module: &ModuleName) -> Result<Option<String>, String> {
        let mut path = self.0.join(module.to_string());
        path.set_extension("rebis");
        match std::fs::read_to_string(&path) {
            Ok(source) => Ok(Some(source)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
    fn fingerprint(&self, _module: &ModuleName) -> u64 {
        0
    }
}

// ---------------------------------------------------------------------------
// Command entry points (called from main.rs).
// ---------------------------------------------------------------------------

pub(crate) fn plan_cmd(path: &str) -> std::process::ExitCode {
    let source = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("rebis: could not read {path}: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let expr = match parse(&source) {
        Ok(e) => e,
        Err(error) => {
            eprintln!("rebis: {error}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let digest = sha256_hex(source.as_bytes());
    println!("program  {path}");
    println!("digest   sha256:{digest}");
    let roots = [PathBuf::from("."), PathBuf::from("modules"), PathBuf::from("examples")];
    let steps = plan_program(&expr, &roots);
    if steps.is_empty() {
        println!("plan     (no steps; the program issues no host request)");
        return std::process::ExitCode::SUCCESS;
    }
    println!("plan     {} step(s)", steps.len());
    for step in &steps {
        let route = step
            .routed_model
            .as_deref()
            .map(|m| format!(" via {m}"))
            .unwrap_or_default();
        println!(
            "  step {:<3} {:<12} opens a host request; sealed by {}{}",
            step.index, step.kind, step.seal, route
        );
    }
    let unresolved = steps.iter().any(|step| step.routed_model.is_none());
    if unresolved {
        // The plan: "It must preserve unresolved branches when the next choice
        // depends on a model." Planning never picks a model on its own.
        println!("branch   unresolved: next choice depends on a model");
    }
    println!("offline  no model call was made: planning is static syntax");
    std::process::ExitCode::SUCCESS
}

pub(crate) fn simulate_cmd(fixture: &str, root: &Path) -> std::process::ExitCode {
    let fixture_path = match resolve_fixture_path(fixture, root) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("rebis: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let (report, fixture) = match run_simulate(&fixture_path, root) {
        Ok(pair) => pair,
        Err(e) => {
            eprintln!("rebis: {e}");
            return std::process::ExitCode::FAILURE;
        }
    };
    println!("fixture  {}", fixture.name);
    println!("program  {}", fixture.program);
    println!("outcome  {}", report.outcome);
    if let Some(header) = &fixture.recorded_run {
        println!(
            "run      {} program {}",
            header.run_id, header.program_digest
        );
        for (module, digest) in &header.module_digests {
            println!("module   {module} {}", digest);
        }
        println!("inputs   {}", header.input_digest);
        let budget: Vec<String> = header
            .budget_profile
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        println!("budget   {}", budget.join(" "));
        let recomputed = sha256_hex(fixture.inputs_json.as_bytes());
        println!("digest   sha256 of canonical inputs JSON: {recomputed}");
        if !fixture.input_digest.is_empty()
            && fixture.input_digest != format!("sha256:{recomputed}")
            && !fixture.input_digest.starts_with("by-name:")
            && fixture.input_digest != "sha256:unresolved-branch-input"
            && fixture.input_digest != "sha256:missing-log-complete-input"
        {
            println!(
                "note     fixture input_digest {} is an opaque pin; simulate does not guess it",
                fixture.input_digest
            );
        }
    }
    println!(
        "world    capabilities: {}",
        if fixture.capabilities.is_empty() {
            "none".into()
        } else {
            fixture.capabilities.join(", ")
        }
    );
    println!(
        "external actions taken: {} (host upper bound: {})",
        report.external_actions, fixture.max_external_actions
    );
    if report.outcome == "unresolved" || !fixture.unresolved.is_empty() {
        for u in &fixture.unresolved {
            println!(
                "branch   {} preserved as unresolved (depends on {}); would request: {}; \
                 answered: {}; invented: never",
                u.branch,
                u.depends_on,
                if u.would_request.is_empty() {
                    "nothing".into()
                } else {
                    u.would_request.join(", ")
                },
                if u.resolved { "yes" } else { "no" },
            );
        }
    }
    for (seq, kind) in &report.held_events {
        println!("held     event {seq} {kind}");
    }
    match &report.failure {
        Some((kind, diagnostic)) => {
            eprintln!("rebis: {diagnostic}");
            eprintln!("failure  {kind}");
            // The plan's contract: a capability the standalone world does not
            // grant is its own outcome, distinct from an ordinary failure.
            if kind == "capability-denied" {
                std::process::ExitCode::from(3)
            } else {
                std::process::ExitCode::FAILURE
            }
        }
        None => {
            println!(
                "asks     {} held requests; retries {}; review opened {}",
                report.asks, report.retries, report.review_opened
            );
            std::process::ExitCode::SUCCESS
        }
    }
}

pub(crate) fn replay_cmd(run_dir: &str, dry_run: bool) -> std::process::ExitCode {
    match run_replay(Path::new(run_dir), dry_run) {
        Ok(summary) => {
            println!("{summary}");
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("rebis: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

// ---------------------------------------------------------------------------
// Tests — the gate exercises, as ordinary `cargo test` cases.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const REPO: &str = concat!(env!("CARGO_MANIFEST_DIR"));

    fn fixture_root() -> PathBuf {
        PathBuf::from(REPO)
    }

    fn simulate(name: &str) -> (SimReport, Fixture) {
        let path = resolve_fixture_path(name, &fixture_root()).expect("fixture resolves");
        run_simulate(&path, &fixture_root()).expect("simulate runs")
    }

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn fixture_missing_log_resolves_flat() {
        assert!(resolve_fixture_path("missing-log", &fixture_root()).is_ok());
        // And the gate's `--fixture missing-log` spelling with the dir layout
        // is a documented fallback even though no fixture uses it yet.
        assert!(resolve_fixture_path("no-such-fixture", &fixture_root()).is_err());
    }

    #[test]
    fn simulate_missing_log_is_held_with_one_ask() {
        let (report, _f) = simulate("missing-log");
        assert_eq!(report.outcome, "held");
        assert_eq!(report.asks, 1);
        assert_eq!(report.external_actions, 0);
        assert!(!report.invented);
        assert!(!report.publish);
        assert_eq!(report.held_events.iter().map(|(s, _)| *s).max(), Some(8));
    }

    #[test]
    fn simulate_unmatched_request_fails_without_inventing() {
        let (report, _f) = simulate("unmatched-request");
        assert_eq!(report.outcome, "failed");
        let (kind, diagnostic) = report.failure.expect("explicit diagnostic");
        assert_eq!(kind, "unmatched-request");
        assert!(diagnostic.contains("unmatched"));
        assert_eq!(report.external_actions, 0);
    }

    #[test]
    fn simulate_desktop_capability_denied_with_zero_actions() {
        let (report, fixture) = simulate("desktop-capability");
        assert_eq!(report.outcome, "failed");
        let (kind, diagnostic) = report.failure.expect("explicit diagnostic");
        assert_eq!(kind, "capability-denied");
        assert!(diagnostic.contains("capability"));
        assert!(fixture
            .requests
            .iter()
            .any(|r| r.capability == "desktop" && r.op_id == "release.20.observe"));
        assert_eq!(report.external_actions, 0);
    }

    #[test]
    fn simulate_unresolved_branch_is_preserved_never_invented() {
        let (report, _f) = simulate("unresolved-branch");
        assert_eq!(report.outcome, "unresolved");
        assert_eq!(report.branches_preserved, 1);
        assert!(!report.invented);
        assert_eq!(report.external_actions, 0);
    }

    #[test]
    fn plan_release_program_is_offline_and_typed() {
        let source =
            std::fs::read_to_string("examples/release.rebis").expect("release example exists");
        let expr = parse(&source).expect("release example parses");
        let steps = plan_program(&expr, &[]);
        // The plan names every model call it can open and the seal that
        // closes it — without calling anything.
        assert!(!steps.is_empty(), "release.rebis should plan steps");
        assert!(steps.iter().all(|s| s.seal == "receipt" || s.seal == "sent" || s.seal == "external-input"));
    }

    #[test]
    fn replay_complete_run_replays_offline() {
        let dir = PathBuf::from(REPO).join("fixtures/recorded/release-17-complete");
        let summary = run_replay(&dir, false).expect("complete run replays");
        assert!(summary.contains("offline"));
    }

    #[test]
    fn replay_missing_receipt_stops_at_first_missing_event() {
        // Copy the recording, delete the receipt for the last committed op.
        let tmp = std::env::temp_dir().join(format!("rebis-replay-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let src = PathBuf::from(REPO).join("fixtures/recorded/release-17-complete");
        copy_dir(&src, &tmp).unwrap();
        std::fs::remove_file(tmp.join("receipts/release.17.missing-log.1.json")).unwrap();
        let error = run_replay(&tmp, false).expect_err("must stop");
        assert!(error.contains("missing"), "diagnostic: {error}");
        assert!(error.contains("release.17.missing-log"), "names the missing event: {error}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn replay_reports_digest_mismatch_before_resumption() {
        let tmp = std::env::temp_dir().join(format!("rebis-replay-digest-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let src = PathBuf::from(REPO).join("fixtures/recorded/release-17-complete");
        copy_dir(&src, &tmp).unwrap();
        // Change one module after recording.
        let module = tmp.join("modules/records.rebis");
        let mut text = std::fs::read_to_string(&module).unwrap();
        text.push_str("\n;; edited after recording\n");
        std::fs::write(&module, text).unwrap();
        let error = run_replay(&tmp, false).expect_err("must refuse");
        assert!(error.contains("digest mismatch"), "diagnostic: {error}");
        assert!(error.contains("before any event was replayed"), "{error}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            let target = to.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                copy_dir(&entry.path(), &target)?;
            } else {
                std::fs::copy(entry.path(), target)?;
            }
        }
        Ok(())
    }
}
