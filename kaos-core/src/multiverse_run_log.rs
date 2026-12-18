//! The versioned run log — Kaos's durable record of a Multiverse run
//! (MULTIVERSE sections 03, 06 and 08).
//!
//! A Rebis program emits typed requests; the host records what it authorized,
//! the work it dispatched, and the receipts that came back. This module owns
//! the serialized contract for that record. It sits beside the existing
//! workspace and journal layout: one JSON line per record, appended in run
//! order, with a frozen run header first.
//!
//! The field names below are the frozen typed contract. Nothing here invents
//! a name: the run header, dispatch record, budget profile and idempotency
//! key spellings come from the plan verbatim (snake_case, absent fields
//! omitted). `module_digests` is deliberately PENDING — the field is built
//! and settable, but no digest is recorded until the exact module path list
//! and the runtime version string arrive from the Rebis Portable Library
//! manager.
//!
//! Digests are SHA-256 over canonical JSON (sorted keys, no whitespace),
//! lowercase hex, written with a `sha256:` prefix. The hash itself is
//! implemented in this file because kaos-core is the dependency-free heart
//! of the workspace; verified against the published test vectors below.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::Path;

/// Current schema version of the run log contract.
pub const SCHEMA_VERSION: u64 = 1;

// ---------------------------------------------------------------------------
// Canonical JSON and SHA-256
// ---------------------------------------------------------------------------

/// A small JSON value, enough for the frozen contract: objects with string
/// keys, arrays, strings, integers, booleans and null. Floats are not part of
/// the contract (counts, attempts and millisecond stamps are integers), so a
/// non-integer number has no representation and cannot sneak in.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    Arr(Vec<Json>),
    /// Key order is preserved in memory but canonical output sorts by key.
    Obj(Vec<(String, Json)>),
}

impl Json {
    /// Convenience constructor for objects.
    pub fn obj(entries: Vec<(&str, Json)>) -> Json {
        Json::Obj(
            entries
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        )
    }

    /// Look a key up in an object.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The string content of a `Json::Str`.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The integer content of a `Json::Int`.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Json::Int(i) => Some(*i),
            _ => None,
        }
    }
}

impl fmt::Display for Json {
    /// Canonical form: the same bytes a digest is taken over.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&canonical_json(self))
    }
}

/// Canonical JSON: sorted object keys, compact separators, minimal string
/// escapes. Two values that mean the same thing serialize to the same bytes,
/// which is what makes a digest over them meaningful.
pub fn canonical_json(value: &Json) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

fn write_canonical(value: &Json, out: &mut String) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Int(i) => out.push_str(&i.to_string()),
        Json::Str(s) => write_json_string(s, out),
        Json::Arr(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        Json::Obj(entries) => {
            let mut sorted: Vec<&(String, Json)> = entries.iter().collect();
            sorted.sort_by(|a, b| a.0.cmp(&b.0));
            out.push('{');
            for (i, (k, v)) in sorted.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json_string(k, out);
                out.push(':');
                write_canonical(v, out);
            }
            out.push('}');
        }
    }
}

fn write_json_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// SHA-256 (FIPS 180-4), implemented here so the crate keeps zero
/// dependencies beyond the language. Checked against the published vectors
/// in the tests below.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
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

    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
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

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Lowercase hex of a SHA-256 digest.
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = sha256(data);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{:02x}", byte));
    }
    hex
}

/// Digest over canonical JSON: `sha256:` + lowercase hex.
pub fn digest_canonical(value: &Json) -> String {
    format!("sha256:{}", sha256_hex(canonical_json(value).as_bytes()))
}

/// The idempotency key format from the plan, spelled exactly:
/// `sha256:{operation_id}:{attempt}:{input_digest}`.
pub fn idempotency_key(operation_id: &str, attempt: u64, input_digest: &str) -> String {
    format!("sha256:{}:{}:{}", operation_id, attempt, input_digest)
}

/// The capacity reservation format from the plan, spelled exactly:
/// `sha256:{operation_id}:{scope}:{policy_revision}`. Two calls with the
/// same arguments return byte-identical strings, which is what makes a
/// duplicate reservation detectable by equality.
pub fn capacity_reservation(operation_id: &str, scope: &str, policy_revision: &str) -> String {
    format!("sha256:{}:{}:{}", operation_id, scope, policy_revision)
}

// ---------------------------------------------------------------------------
// State machine
// ---------------------------------------------------------------------------

/// The run state machine from the plan:
/// `ready -> requested -> held -> authorized -> running` and
/// `running -> succeeded | failed | cancelled | uncertain`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunState {
    Ready,
    Requested,
    Held,
    Authorized,
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Uncertain,
}

impl RunState {
    pub const fn label(self) -> &'static str {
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

    pub const fn terminal(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Failed | Self::Cancelled | Self::Uncertain
        )
    }

    /// Whether `from -> to` is a legal transition. A decision may authorize a
    /// request immediately (`requested -> authorized`); recovery may hold a
    /// request for review and authorize it later (`held -> authorized`); an
    /// explicit retry after a failed, cancelled or uncertain attempt starts
    /// the same logical operation again under a new attempt number. A
    /// succeeded operation does not restart.
    pub const fn can_transition(from: Self, to: Self) -> bool {
        use RunState::*;
        matches!(
            (from, to),
            (Ready, Requested)
                | (Requested, Held)
                | (Requested, Authorized)
                | (Requested, Failed) // refused request ends that attempt
                | (Held, Authorized)
                | (Held, Cancelled)
                | (Authorized, Running)
                | (Authorized, Cancelled)
                | (Running, Succeeded)
                | (Running, Failed)
                | (Running, Cancelled)
                | (Running, Uncertain)
                | (Failed, Requested)
                | (Cancelled, Requested)
                | (Uncertain, Requested)
        )
    }
}

impl fmt::Display for RunState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

// ---------------------------------------------------------------------------
// Frozen contract records
// ---------------------------------------------------------------------------

/// The budget profile from the plan, spelled exactly:
/// `budget_profile` with `queued_ms`, `held_ms`, `working_ms`,
/// `max_attempts`, `max_cells`. The millisecond buckets are measured by the
/// scheduler (section 08: distinguish queued, held and working time in the
/// trace) and are omitted while unknown; the two bounds are host policy and
/// are always present.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BudgetProfile {
    pub queued_ms: Option<u64>,
    pub held_ms: Option<u64>,
    pub working_ms: Option<u64>,
    pub max_attempts: u64,
    pub max_cells: u64,
}

impl BudgetProfile {
    pub fn to_json(&self) -> Json {
        let mut entries: Vec<(String, Json)> = Vec::new();
        if let Some(q) = self.queued_ms {
            entries.push(("queued_ms".into(), Json::Int(q as i64)));
        }
        if let Some(h) = self.held_ms {
            entries.push(("held_ms".into(), Json::Int(h as i64)));
        }
        if let Some(w) = self.working_ms {
            entries.push(("working_ms".into(), Json::Int(w as i64)));
        }
        entries.push(("max_attempts".into(), Json::Int(self.max_attempts as i64)));
        entries.push(("max_cells".into(), Json::Int(self.max_cells as i64)));
        Json::Obj(entries)
    }

    pub fn from_json(value: &Json) -> Option<Self> {
        let int_at = |key: &str| -> Option<u64> {
            value
                .get(key)
                .and_then(|v| v.as_int())
                .and_then(|i| u64::try_from(i).ok())
        };
        Some(Self {
            queued_ms: int_at("queued_ms"),
            held_ms: int_at("held_ms"),
            working_ms: int_at("working_ms"),
            max_attempts: int_at("max_attempts")?,
            max_cells: int_at("max_cells")?,
        })
    }
}

/// `module_digests` — PENDING. The field is built and fillable through
/// [`RunHeader::set_module_digests`], but until the exact module path list
/// and the runtime version string arrive from the Rebis Portable Library
/// manager, it holds nothing and serializes as absent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModuleDigests {
    /// Module path -> digest, in `sha256:...` form once known.
    pub entries: BTreeMap<String, String>,
}

impl ModuleDigests {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn to_json(&self) -> Json {
        Json::Obj(
            self.entries
                .iter()
                .map(|(k, v)| (k.clone(), Json::Str(v.clone())))
                .collect(),
        )
    }
}

/// The run header from the plan, spelled exactly: `schema_version`, `run_id`,
/// `program_digest`, `module_digests`, `input_digest`, `runtime_version`,
/// `budget_profile`, `parent_run`. Absent fields are omitted.
#[derive(Clone, Debug, PartialEq)]
pub struct RunHeader {
    pub schema_version: u64,
    pub run_id: String,
    /// `sha256:...` over the canonical program source.
    pub program_digest: String,
    /// PENDING until the module list arrives; serialized only when filled.
    pub module_digests: Option<ModuleDigests>,
    /// `sha256:...` over the canonical input record.
    pub input_digest: String,
    /// PENDING until the Rebis Portable Library manager supplies the string.
    pub runtime_version: Option<String>,
    pub budget_profile: BudgetProfile,
    pub parent_run: Option<String>,
}

impl RunHeader {
    pub fn to_json(&self) -> Json {
        let mut entries: Vec<(String, Json)> = Vec::new();
        entries.push(("schema_version".into(), Json::Int(self.schema_version as i64)));
        entries.push(("run_id".into(), Json::Str(self.run_id.clone())));
        entries.push(("program_digest".into(), Json::Str(self.program_digest.clone())));
        if let Some(digests) = &self.module_digests {
            if !digests.is_empty() {
                entries.push(("module_digests".into(), digests.to_json()));
            }
        }
        entries.push(("input_digest".into(), Json::Str(self.input_digest.clone())));
        if let Some(version) = &self.runtime_version {
            entries.push(("runtime_version".into(), Json::Str(version.clone())));
        }
        entries.push(("budget_profile".into(), self.budget_profile.to_json()));
        if let Some(parent) = &self.parent_run {
            entries.push(("parent_run".into(), Json::Str(parent.clone())));
        }
        Json::Obj(entries)
    }
}

/// A request from the program, per section 06: a stable operation ID, parent
/// step, scope, capability, typed arguments, attempt number, deadline and
/// maximum resource allowance.
#[derive(Clone, Debug, PartialEq)]
pub struct RequestRecord {
    pub operation_id: String,
    pub parent_step: Option<String>,
    pub scope: String,
    pub capability: String,
    pub arguments: Json,
    pub attempt: u64,
    pub deadline_ms: Option<u64>,
    pub max_resource_ms: Option<u64>,
}

impl RequestRecord {
    pub fn to_json(&self) -> Json {
        let mut entries: Vec<(String, Json)> = Vec::new();
        entries.push(("operation_id".into(), Json::Str(self.operation_id.clone())));
        if let Some(step) = &self.parent_step {
            entries.push(("parent_step".into(), Json::Str(step.clone())));
        }
        entries.push(("scope".into(), Json::Str(self.scope.clone())));
        entries.push(("capability".into(), Json::Str(self.capability.clone())));
        entries.push(("arguments".into(), self.arguments.clone()));
        entries.push(("attempt".into(), Json::Int(self.attempt as i64)));
        if let Some(d) = self.deadline_ms {
            entries.push(("deadline_ms".into(), Json::Int(d as i64)));
        }
        if let Some(m) = self.max_resource_ms {
            entries.push(("max_resource_ms".into(), Json::Int(m as i64)));
        }
        Json::Obj(entries)
    }
}

/// A decision per section 06: allowed, held or refused, the applicable
/// policy revision, approved scope, actor and expiration. Private
/// credentials stay outside the record by construction — there is no field
/// for them.
#[derive(Clone, Debug, PartialEq)]
pub enum DecisionOutcome {
    Allowed,
    Held,
    Refused,
}

impl DecisionOutcome {
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Held => "held",
            Self::Refused => "refused",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecisionRecord {
    pub operation_id: String,
    pub attempt: u64,
    pub outcome: DecisionOutcome,
    pub policy_revision: String,
    pub approved_scope: String,
    pub actor: String,
    pub expires_at_ms: Option<u64>,
}

impl DecisionRecord {
    pub fn to_json(&self) -> Json {
        Json::obj(vec![
            ("operation_id", Json::Str(self.operation_id.clone())),
            ("attempt", Json::Int(self.attempt as i64)),
            ("outcome", Json::Str(self.outcome.label().to_string())),
            ("policy_revision", Json::Str(self.policy_revision.clone())),
            ("approved_scope", Json::Str(self.approved_scope.clone())),
            ("actor", Json::Str(self.actor.clone())),
            (
                "expires_at_ms",
                self.expires_at_ms
                    .map(|ms| Json::Int(i64::try_from(ms).unwrap_or(i64::MAX)))
                    .unwrap_or(Json::Null),
            ),
        ])
    }
}

/// The lease from the plan, spelled exactly: `lease_id`, `holder`,
/// `capacity_reservation`, `acquired_at`, `expires_at`, `state` with state in
/// `reserved | active | released | expired`.
#[derive(Clone, Debug, PartialEq)]
pub enum LeaseState {
    Reserved,
    Active,
    Released,
    Expired,
}

impl LeaseState {
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Reserved => "reserved",
            Self::Active => "active",
            Self::Released => "released",
            Self::Expired => "expired",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lease {
    pub lease_id: String,
    pub holder: String,
    pub capacity_reservation: String,
    pub acquired_at_ms: u64,
    pub expires_at_ms: u64,
    pub state: LeaseState,
}

impl Lease {
    pub fn to_json(&self) -> Json {
        Json::obj(vec![
            ("lease_id", Json::Str(self.lease_id.clone())),
            ("holder", Json::Str(self.holder.clone())),
            (
                "capacity_reservation",
                Json::Str(self.capacity_reservation.clone()),
            ),
            ("acquired_at", Json::Int(self.acquired_at_ms as i64)),
            ("expires_at", Json::Int(self.expires_at_ms as i64)),
            ("state", Json::Str(self.state.label().to_string())),
        ])
    }
}

/// The dispatch record from the plan, spelled exactly: a TOP-LEVEL record
/// beside the request, NOT inside it —
/// `{"dispatch":{"lease":{...},"idempotency_key":...,"operation_id":...,"attempt":...}}`.
#[derive(Clone, Debug, PartialEq)]
pub struct DispatchRecord {
    pub lease: Lease,
    pub idempotency_key: String,
    pub operation_id: String,
    pub attempt: u64,
}

impl DispatchRecord {
    pub fn to_json(&self) -> Json {
        // Serialized as the top-level record the plan freezes: a single
        // "dispatch" key whose value carries the lease beside the request.
        Json::obj(vec![
            ("lease", self.lease.to_json()),
            ("idempotency_key", Json::Str(self.idempotency_key.clone())),
            ("operation_id", Json::Str(self.operation_id.clone())),
            ("attempt", Json::Int(self.attempt as i64)),
        ])
    }

    /// The exact line appended to the log for a dispatch record.
    pub fn log_line(&self) -> Json {
        Json::obj(vec![("dispatch", self.to_json())])
    }
}

/// The terminal receipt per section 06: operation and attempt, outcome,
/// value or artifact reference, diagnostic, usage and start and finish
/// times.
#[derive(Clone, Debug, PartialEq)]
pub struct ReceiptRecord {
    pub operation_id: String,
    pub attempt: u64,
    /// `succeeded | failed | cancelled | uncertain`.
    pub outcome: String,
    pub value: Option<Json>,
    pub artifact_ref: Option<String>,
    pub diagnostic: Option<String>,
    pub usage: Option<Json>,
    pub started_at_ms: u64,
    pub finished_at_ms: u64,
}

impl ReceiptRecord {
    pub fn to_json(&self) -> Json {
        let mut entries: Vec<(String, Json)> = Vec::new();
        entries.push(("operation_id".into(), Json::Str(self.operation_id.clone())));
        entries.push(("attempt".into(), Json::Int(self.attempt as i64)));
        entries.push(("outcome".into(), Json::Str(self.outcome.clone())));
        if let Some(v) = &self.value {
            entries.push(("value".into(), v.clone()));
        }
        if let Some(a) = &self.artifact_ref {
            entries.push(("artifact_ref".into(), Json::Str(a.clone())));
        }
        if let Some(d) = &self.diagnostic {
            entries.push(("diagnostic".into(), Json::Str(d.clone())));
        }
        if let Some(u) = &self.usage {
            entries.push(("usage".into(), u.clone()));
        }
        entries.push(("started_at_ms".into(), Json::Int(self.started_at_ms as i64)));
        entries.push(("finished_at_ms".into(), Json::Int(self.finished_at_ms as i64)));
        Json::Obj(entries)
    }
}

/// An attempt is recorded before Pneuma or an external tool is invoked
/// (section 08 dispatch protocol, step 2).
#[derive(Clone, Debug, PartialEq)]
pub struct AttemptRecord {
    pub operation_id: String,
    pub attempt: u64,
    pub idempotency_key: String,
    pub lease_id: String,
    pub started_at_ms: u64,
    /// The provider's own request identifier, when the receipt supplied one.
    /// Stored on the attempt record path so the idempotency key shape and the
    /// dispatch contract are untouched; `None` stays absent in the JSON.
    pub provider_request_id: Option<String>,
}

impl AttemptRecord {
    pub fn to_json(&self) -> Json {
        let mut entries = vec![
            ("operation_id", Json::Str(self.operation_id.clone())),
            ("attempt", Json::Int(self.attempt as i64)),
            ("idempotency_key", Json::Str(self.idempotency_key.clone())),
            ("lease_id", Json::Str(self.lease_id.clone())),
            ("started_at_ms", Json::Int(self.started_at_ms as i64)),
        ];
        if let Some(id) = &self.provider_request_id {
            entries.push(("provider_request_id", Json::Str(id.clone())));
        }
        Json::obj(entries)
    }
}

/// A budget trace entry from the scheduler: queued, held and working time
/// distinguished (section 08). Absent phases are omitted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TraceRecord {
    pub operation_id: String,
    pub queued_ms: Option<u64>,
    pub held_ms: Option<u64>,
    pub working_ms: Option<u64>,
}

impl TraceRecord {
    pub fn to_json(&self) -> Json {
        let mut entries: Vec<(String, Json)> = Vec::new();
        entries.push(("operation_id".into(), Json::Str(self.operation_id.clone())));
        if let Some(q) = self.queued_ms {
            entries.push(("queued_ms".into(), Json::Int(q as i64)));
        }
        if let Some(h) = self.held_ms {
            entries.push(("held_ms".into(), Json::Int(h as i64)));
        }
        if let Some(w) = self.working_ms {
            entries.push(("working_ms".into(), Json::Int(w as i64)));
        }
        Json::Obj(entries)
    }
}

/// One appended log record. Each variant serializes under its own top-level
/// key, so a request line reads `{"request":{...}}` and a dispatch line reads
/// `{"dispatch":{...}}` — the dispatch record really is beside the request,
/// never inside it.
#[derive(Clone, Debug, PartialEq)]
pub enum LogRecord {
    Request(RequestRecord),
    Decision(DecisionRecord),
    Attempt(AttemptRecord),
    Dispatch(DispatchRecord),
    Receipt(ReceiptRecord),
    Trace(TraceRecord),
}

impl LogRecord {
    pub fn to_line(&self) -> Json {
        let (key, value) = match self {
            Self::Request(r) => ("request", r.to_json()),
            Self::Decision(d) => ("decision", d.to_json()),
            Self::Attempt(a) => ("attempt", a.to_json()),
            Self::Dispatch(d) => ("dispatch", d.to_json()),
            Self::Receipt(r) => ("receipt", r.to_json()),
            Self::Trace(t) => ("trace", t.to_json()),
        };
        Json::obj(vec![(key, value)])
    }
}

// ---------------------------------------------------------------------------
// The log itself
// ---------------------------------------------------------------------------

/// A versioned run log: the frozen run header first, then one JSON line per
/// record in append order. The file format is JSON Lines so a reader can
/// follow a partially written tail without parsing the whole file.
#[derive(Clone, Debug)]
pub struct RunLog {
    pub header: RunHeader,
    pub records: Vec<LogRecord>,
    /// The latest state of the run's primary operation, per the state
    /// machine above.
    pub state: RunState,
}

impl RunLog {
    pub fn new(header: RunHeader) -> Self {
        Self {
            header,
            records: Vec::new(),
            state: RunState::Ready,
        }
    }

    /// Append a record, checking the primary-operation state machine for
    /// state-bearing records. The returned bool is false when the transition
    /// was rejected (the record is not appended).
    pub fn append(&mut self, record: LogRecord) -> bool {
        let next = match &record {
            LogRecord::Request(_) => Some(RunState::Requested),
            LogRecord::Decision(d) => match d.outcome {
                DecisionOutcome::Allowed => Some(RunState::Authorized),
                DecisionOutcome::Held => Some(RunState::Held),
                DecisionOutcome::Refused => Some(RunState::Failed),
            },
            LogRecord::Attempt(_) => Some(RunState::Running),
            LogRecord::Dispatch(_) => None, // the lease record; state unchanged
            LogRecord::Receipt(r) => match r.outcome.as_str() {
                "succeeded" => Some(RunState::Succeeded),
                "failed" => Some(RunState::Failed),
                "cancelled" => Some(RunState::Cancelled),
                "uncertain" => Some(RunState::Uncertain),
                _ => None,
            },
            LogRecord::Trace(_) => None,
        };
        if let Some(next) = next {
            if next != self.state && !RunState::can_transition(self.state, next) {
                return false;
            }
            self.state = next;
        }
        self.records.push(record);
        true
    }

    /// The full log as JSON Lines: the header line, then one line per record.
    pub fn to_jsonl(&self) -> String {
        let mut out = String::new();
        out.push_str(&canonical_json(&self.header.to_json()));
        out.push('\n');
        for record in &self.records {
            out.push_str(&canonical_json(&record.to_line()));
            out.push('\n');
        }
        out
    }

    /// Persist atomically: write a temporary file, then rename it over the
    /// destination, so a reader never observes a half-written log.
    pub fn write_atomic(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("jsonl.tmp");
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = fs::File::create(&tmp)?;
        file.write_all(self.to_jsonl().as_bytes())?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    /// The committed receipt for an operation and attempt, if any. Used by
    /// dispatch (dedup) and recovery (replay).
    pub fn committed_receipt(&self, operation_id: &str, attempt: u64) -> Option<&ReceiptRecord> {
        self.records.iter().rev().find_map(|r| match r {
            LogRecord::Receipt(r)
                if r.operation_id == operation_id && r.attempt == attempt =>
            {
                Some(r)
            }
            _ => None,
        })
    }

    /// The latest allowed decision for an operation, if any.
    pub fn allowed_decision(&self, operation_id: &str) -> Option<&DecisionRecord> {
        self.records.iter().rev().find_map(|r| match r {
            LogRecord::Decision(d)
                if d.operation_id == operation_id && d.outcome == DecisionOutcome::Allowed =>
            {
                Some(d)
            }
            _ => None,
        })
    }

    /// The latest request for an operation, if any.
    pub fn latest_request(&self, operation_id: &str) -> Option<&RequestRecord> {
        self.records.iter().rev().find_map(|r| match r {
            LogRecord::Request(r) if r.operation_id == operation_id => Some(r),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA256_EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    const SHA256_ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn sha256_matches_published_vectors() {
        assert_eq!(sha256_hex(b""), SHA256_EMPTY);
        assert_eq!(sha256_hex(b"abc"), SHA256_ABC);
        // A 56-byte input sits exactly on the padding boundary that broke a
        // draft of the length handling.
        assert_eq!(
            sha256_hex(&[b'a'; 55]),
            "9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318"
        );
        assert_eq!(
            sha256_hex(&[b'a'; 56]),
            "b35439a4ac6f0948b6d6f9e3c6af0f5f590ce20f1bde7090ef7970686ec6738a"
        );
    }

    #[test]
    fn canonical_json_sorts_keys_and_is_compact() {
        let value = Json::obj(vec![
            ("b", Json::Int(2)),
            ("a", Json::Int(1)),
            ("c", Json::Arr(vec![Json::Str("x\"y".into()), Json::Null])),
        ]);
        assert_eq!(canonical_json(&value), r#"{"a":1,"b":2,"c":["x\"y",null]}"#);
    }

    #[test]
    fn digest_is_prefixed_lowercase_hex_over_canonical_bytes() {
        let value = Json::obj(vec![("k", Json::Str("v".into()))]);
        let d = digest_canonical(&value);
        assert!(d.starts_with("sha256:"));
        let hex = &d["sha256:".len()..];
        assert_eq!(hex.len(), 64);
        assert_eq!(hex, hex.to_lowercase());
        // Deterministic and input-sensitive.
        assert_eq!(d, digest_canonical(&value));
        assert_ne!(d, digest_canonical(&Json::obj(vec![("k", Json::Str("w".into()))])));
    }

    #[test]
    fn frozen_key_formats_match_the_plan() {
        assert_eq!(
            idempotency_key("op-1", 2, "sha256:abcd"),
            "sha256:op-1:2:sha256:abcd"
        );
        let r1 = capacity_reservation("op-1", "cell", "rev-7");
        let r2 = capacity_reservation("op-1", "cell", "rev-7");
        assert_eq!(r1, r2, "duplicate reservation must be detectable by equality");
        assert_eq!(r1, "sha256:op-1:cell:rev-7");
        assert_ne!(r1, capacity_reservation("op-2", "cell", "rev-7"));
        assert_ne!(r1, capacity_reservation("op-1", "other", "rev-7"));
    }

    #[test]
    fn state_machine_follows_the_plan_exactly() {
        use RunState::*;
        // The spine.
        assert!(RunState::can_transition(Ready, Requested));
        assert!(RunState::can_transition(Requested, Held));
        assert!(RunState::can_transition(Held, Authorized));
        assert!(RunState::can_transition(Authorized, Running));
        for end in [Succeeded, Failed, Cancelled, Uncertain] {
            assert!(RunState::can_transition(Running, end));
            assert!(end.terminal());
        }
        // A decision may authorize immediately.
        assert!(RunState::can_transition(Requested, Authorized));
        // Refusal ends the attempt.
        assert!(RunState::can_transition(Requested, Failed));
        // Retry re-enters requested; success does not.
        assert!(RunState::can_transition(Failed, Requested));
        assert!(RunState::can_transition(Uncertain, Requested));
        assert!(!RunState::can_transition(Succeeded, Requested));
        // No jumps.
        assert!(!RunState::can_transition(Ready, Running));
        assert!(!RunState::can_transition(Requested, Succeeded));
        assert!(!RunState::can_transition(Held, Running));
    }

    fn sample_header() -> RunHeader {
        RunHeader {
            schema_version: SCHEMA_VERSION,
            run_id: "run-17".into(),
            program_digest: "sha256:prog".into(),
            module_digests: None,
            input_digest: "sha256:input".into(),
            runtime_version: None,
            budget_profile: BudgetProfile {
                queued_ms: None,
                held_ms: None,
                working_ms: None,
                max_attempts: 3,
                max_cells: 8,
            },
            parent_run: None,
        }
    }

    #[test]
    fn header_serializes_frozen_names_and_omits_absent_fields() {
        let json = sample_header().to_json();
        let line = canonical_json(&json);
        // Sorted keys, snake_case, nothing invented, nothing absent present.
        assert_eq!(
            line,
            r#"{"budget_profile":{"max_attempts":3,"max_cells":8},"input_digest":"sha256:input","program_digest":"sha256:prog","run_id":"run-17","schema_version":1}"#
        );
    }

    #[test]
    fn header_round_trips_budget_profile_and_fills_pending_fields() {
        let mut header = sample_header();
        header.module_digests = Some(ModuleDigests {
            entries: BTreeMap::from([("m/roles.rebis".into(), "sha256:abc".into())]),
        });
        header.runtime_version = Some("rebis-867b54a".into());
        header.parent_run = Some("run-16".into());
        header.budget_profile.queued_ms = Some(12);
        header.budget_profile.held_ms = Some(34);
        header.budget_profile.working_ms = Some(56);

        let line = canonical_json(&header.to_json());
        assert!(line.contains(r#""module_digests":{"m/roles.rebis":"sha256:abc"}"#));
        assert!(line.contains(r#""runtime_version":"rebis-867b54a""#));
        assert!(line.contains(r#""parent_run":"run-16""#));
        assert!(line.contains(r#""queued_ms":12"#));
        assert!(line.contains(r#""held_ms":34"#));
        assert!(line.contains(r#""working_ms":56"#));

        let parsed = Json::obj(vec![]); // from_json exercised directly below
        let _ = parsed;
        let bp = BudgetProfile::from_json(&header.to_json().get("budget_profile").unwrap());
        assert_eq!(bp, Some(header.budget_profile.clone()));
    }

    #[test]
    fn dispatch_record_is_a_top_level_record_beside_the_request() {
        let dispatch = DispatchRecord {
            lease: Lease {
                lease_id: "lease-1".into(),
                holder: "cell-a".into(),
                capacity_reservation: capacity_reservation("op-1", "cell", "rev-7"),
                acquired_at_ms: 100,
                expires_at_ms: 200,
                state: LeaseState::Active,
            },
            idempotency_key: idempotency_key("op-1", 1, "sha256:input"),
            operation_id: "op-1".into(),
            attempt: 1,
        };
        let line = canonical_json(&dispatch.log_line());
        assert_eq!(
            line,
            r#"{"dispatch":{"attempt":1,"idempotency_key":"sha256:op-1:1:sha256:input","lease":{"acquired_at":100,"capacity_reservation":"sha256:op-1:cell:rev-7","expires_at":200,"holder":"cell-a","lease_id":"lease-1","state":"active"},"operation_id":"op-1"}}"#
        );
        // The lease is INSIDE dispatch, and dispatch is the whole record.
        assert!(line.starts_with(r#"{"dispatch":"#));
    }

    #[test]
    fn log_append_enforces_the_state_machine() {
        let mut log = RunLog::new(sample_header());
        let request = LogRecord::Request(RequestRecord {
            operation_id: "op-1".into(),
            parent_step: None,
            scope: "cell".into(),
            capability: "agent.turn".into(),
            arguments: Json::obj(vec![("task", Json::Str("inspect test".into()))]),
            attempt: 1,
            deadline_ms: Some(5_000),
            max_resource_ms: Some(60_000),
        });
        assert!(log.append(request.clone()));
        assert_eq!(log.state, RunState::Requested);
        // Cannot skip straight to running.
        assert!(!log.append(LogRecord::Attempt(AttemptRecord {
            operation_id: "op-1".into(),
            attempt: 1,
            idempotency_key: idempotency_key("op-1", 1, "sha256:input"),
            lease_id: "lease-1".into(),
            started_at_ms: 1,
            provider_request_id: None,
        })));
        assert_eq!(log.state, RunState::Requested);
        // Authorized, then running, then succeeded.
        assert!(log.append(LogRecord::Decision(DecisionRecord {
            operation_id: "op-1".into(),
            attempt: 1,
            outcome: DecisionOutcome::Allowed,
            policy_revision: "rev-7".into(),
            approved_scope: "cell".into(),
            actor: "host".into(),
            expires_at_ms: None,
        })));
        assert_eq!(log.state, RunState::Authorized);
        assert!(!log.append(LogRecord::Receipt(ReceiptRecord {
            operation_id: "op-1".into(),
            attempt: 1,
            outcome: "succeeded".into(),
            value: Some(Json::Str("ok".into())),
            artifact_ref: None,
            diagnostic: None,
            usage: None,
            started_at_ms: 10,
            finished_at_ms: 20,
        })));
        // The receipt only applies once running; from authorized a receipt is
        // not a legal terminal transition.
        assert_eq!(log.state, RunState::Authorized);
    }

    #[test]
    fn run_log_persists_and_reads_back_as_jsonl() {
        let mut log = RunLog::new(sample_header());
        log.append(LogRecord::Request(RequestRecord {
            operation_id: "op-1".into(),
            parent_step: Some("step-3".into()),
            scope: "cell".into(),
            capability: "agent.turn".into(),
            arguments: Json::obj(vec![("task", Json::Str("t".into()))]),
            attempt: 1,
            deadline_ms: None,
            max_resource_ms: None,
        }));
        let dir = std::env::temp_dir().join(format!("kaos-run-log-test-{}", std::process::id()));
        let path = dir.join("runs/run-17/run_log.jsonl");
        log.write_atomic(&path).expect("write run log");
        let text = fs::read_to_string(&path).expect("read back");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "header line plus one record line");
        assert!(lines[0].starts_with(r#"{"budget_profile""#));
        assert!(lines[1].starts_with(r#"{"request":"#));
        assert!(lines[1].contains(r#""parent_step":"step-3""#));
        // Absent fields stay absent.
        assert!(!lines[0].contains("module_digests"));
        assert!(!lines[0].contains("runtime_version"));
        assert!(!lines[1].contains("deadline_ms"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn committed_receipt_lookup_and_dedup_basis() {
        let mut log = RunLog::new(sample_header());
        assert!(log.committed_receipt("op-1", 1).is_none());
        log.records.push(LogRecord::Receipt(ReceiptRecord {
            operation_id: "op-1".into(),
            attempt: 1,
            outcome: "succeeded".into(),
            value: Some(Json::Int(7)),
            artifact_ref: None,
            diagnostic: None,
            usage: None,
            started_at_ms: 1,
            finished_at_ms: 2,
        }));
        assert!(log.committed_receipt("op-1", 1).is_some());
        assert!(log.committed_receipt("op-1", 2).is_none());
        assert!(log.committed_receipt("op-2", 1).is_none());
    }
}
