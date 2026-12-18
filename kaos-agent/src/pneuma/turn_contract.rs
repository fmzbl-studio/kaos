//! The turn's own persist-then-act state machine, read back as a receipt.
//!
//! Pneuma sections 09–11 of the frozen design
//! (`agents/188/pneuma-loop-design-188.md`) name the sequence a long coding
//! loop follows for one turn: reserve capacity, lease with an idempotency key,
//! persist the request and the authorization, record the attempt, commit the
//! receipt, and only then wake dependents. This module holds the two records
//! that sequence persists — the request (§09) and the authorization (§10) —
//! plus the transition law between the run's states (§11).
//!
//! Wire names are frozen: the design's internal `value_ref` serializes as
//! `value`, and the four numeric fields carry their run-log spellings
//! (`deadline_ms`, `max_resource_ms`, `expires_at_ms`, `sequence`) because
//! they are the same figures `kaos_core::multiverse_run_log` already persists.
//! Keys are snake_case, no field is ever `null` — a count the turn never
//! learned is omitted, not zeroed — and digests are SHA-256 over canonical
//! JSON, prefixed `sha256:`.
//!
//! Token and cost counters live in `receipt.usage` and nowhere else — the
//! frozen spelling of one call's counters is [`usage_json`], plain integers
//! under snake_case keys; a receipt that learned no usage omits the key.
//!
//! Model id strings (`codex:luna`, `openrouter:z-ai/glm-5.3-flash`) are
//! opaque: nothing here parses or branches on them, they are only carried
//! and hashed.
//!
//! Serialization goes through [`kaos_core::contracts::Serialize`], the
//! crate's own `to_json` trait — the same one the run log's frozen records
//! implement — so the shapes here embed without a second JSON dialect.

use kaos_core::contracts::{digest_of, idempotency_key, ContractError, Json, RunState, Serialize};
use kaos_core::tokens::Usage;

/// A value that names its type, so a persisted figure can be interpreted
/// without out-of-band knowledge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    /// Tokens, as the provider reports them.
    Tokens,
    /// Wall-clock milliseconds.
    Milliseconds,
    /// An undimensioned count, e.g. attempts.
    Count,
}

impl ValueKind {
    /// The snake_case spelling the record carries.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tokens => "tokens",
            Self::Milliseconds => "milliseconds",
            Self::Count => "count",
        }
    }
}

impl Serialize for ValueKind {
    fn to_json(&self) -> Json {
        Json::s(self.as_str())
    }
}

/// A limit or allowance as the turn persists it: one integer in its own
/// units, plus the kind that says which units.
///
/// The field is named `value_ref` in the design and serializes as `value` —
/// the run log's public spelling of the same figure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueRef {
    /// What the integer counts.
    pub kind: ValueKind,
    /// The integer itself.
    pub value_ref: u64,
}

impl Serialize for ValueRef {
    fn to_json(&self) -> Json {
        Json::obj(vec![
            ("kind", Json::s(self.kind.as_str())),
            ("value", Json::i(self.value_ref as i64)),
        ])
    }
}

/// What the turn was asked for, persisted before anything acts on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnRequest {
    /// The run this turn belongs to.
    pub run_id: String,
    /// The step this turn is.
    pub step_id: String,
    /// Stable operation id, the same across retries of this step.
    pub operation_id: String,
    /// Which try this is, from 1.
    pub attempt: u32,
    /// The model asked to answer, an opaque string.
    pub model_id: String,
    /// Hard stop for the whole turn, in milliseconds.
    pub deadline_ref: ValueRef,
    /// The most this turn may consume across all its attempts.
    pub max_resource_ref: ValueRef,
    /// The scope the turn's calls run under.
    pub scope: String,
    /// The SHA-256 digest of the turn's input, `sha256:{hex}`.
    pub input_digest: String,
}

impl Serialize for TurnRequest {
    fn to_json(&self) -> Json {
        Json::obj(vec![
            ("run_id", Json::s(&self.run_id)),
            ("step_id", Json::s(&self.step_id)),
            ("operation_id", Json::s(&self.operation_id)),
            ("attempt", Json::i(i64::from(self.attempt))),
            ("model_id", Json::s(&self.model_id)),
            ("deadline_ms", Json::i(self.deadline_ref.value_ref as i64)),
            ("max_resource_ms", Json::i(self.max_resource_ref.value_ref as i64)),
            ("scope", Json::s(&self.scope)),
            ("input_digest", Json::s(&self.input_digest)),
        ])
    }
}

impl TurnRequest {
    /// The idempotency key for this attempt, frozen shape:
    /// `sha256:{operation_id}:{attempt}:{input_digest}` hashed.
    #[must_use]
    pub fn idempotency_key(&self) -> String {
        idempotency_key(&self.operation_id, self.attempt, &self.input_digest)
    }
}

/// What the host decided, persisted before the turn is dispatched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authorization {
    /// The operation this authorization covers, across all its attempts.
    pub operation_id: String,
    /// The allowance the host granted, already clamped by
    /// [`crate::pneuma::allowance`] to the host bound.
    pub allowance: ValueRef,
    /// When the authorization stops being usable, in milliseconds.
    pub expires_at_ref: ValueRef,
    /// Position in the dispatch stream, monotone.
    pub sequence_ref: u64,
    /// `true` only when the host let the turn run.
    pub granted: bool,
}

impl Serialize for Authorization {
    fn to_json(&self) -> Json {
        Json::obj(vec![
            ("operation_id", Json::s(&self.operation_id)),
            ("allowance", self.allowance.to_json()),
            ("expires_at_ms", Json::i(self.expires_at_ref.value_ref as i64)),
            ("sequence", Json::i(self.sequence_ref as i64)),
            ("granted", Json::Bool(self.granted)),
        ])
    }
}

/// The turn's run-state law, over the frozen [`RunState`].
///
/// `ready -> requested -> (held | authorized) -> running ->
/// (succeeded | failed | cancelled)`, with `uncertain` terminal and never
/// retried — an external write may have landed with no receipt, so no other
/// state may follow it.
///
/// # Errors
///
/// Returns a [`ContractError`] for a transition the law refuses.
pub fn check_run_transition(from: RunState, to: RunState) -> Result<(), ContractError> {
    let allowed: [(&RunState, &[RunState]); 9] = [
        (&RunState::Ready, &[RunState::Requested]),
        (&RunState::Requested, &[RunState::Held, RunState::Authorized]),
        (&RunState::Held, &[RunState::Ready, RunState::Cancelled]),
        (&RunState::Authorized, &[RunState::Running, RunState::Cancelled]),
        (
            &RunState::Running,
            &[RunState::Succeeded, RunState::Failed, RunState::Cancelled],
        ),
        // Uncertain is terminal: nothing follows it.
        (&RunState::Uncertain, &[]),
        // Settled states stay put; only a failed turn re-enters through
        // Ready, at a new attempt.
        (&RunState::Succeeded, &[]),
        (&RunState::Failed, &[RunState::Ready]),
        (&RunState::Cancelled, &[]),
    ];
    let ok = allowed
        .iter()
        .any(|(f, tos)| *f == &from && tos.contains(&to));
    if ok {
        Ok(())
    } else {
        Err(ContractError(format!(
            "run state {} -> {}",
            from.as_str(),
            to.as_str()
        )))
    }
}

/// What the turn's own record says when read back: the persisted request and
/// authorization, plus the state the run was left in.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnReceipt {
    /// The request as persisted.
    pub request: TurnRequest,
    /// The authorization as persisted, absent when none was recorded yet.
    pub authorization: Option<Authorization>,
    /// Token and cost counters the turn learned, in [`usage_json`]'s frozen
    /// spelling; absent when none was learned — omitted on the wire, never
    /// `null`.
    pub usage: Option<Json>,
    /// The state the run was left in.
    pub state: RunState,
}

impl Serialize for TurnReceipt {
    fn to_json(&self) -> Json {
        let mut entries: Vec<(&str, Json)> = vec![
            ("request", self.request.to_json()),
            ("state", Json::s(self.state.as_str())),
        ];
        // An absent authorization is OMITTED, not null.
        if let Some(auth) = &self.authorization {
            entries.push(("authorization", auth.to_json()));
        }
        // Usage lives in receipt.usage; omitted when the turn learned none.
        if let Some(usage) = &self.usage {
            entries.push(("usage", usage.clone()));
        }
        Json::obj(entries)
    }
}

impl TurnReceipt {
    /// The receipt's SHA-256 digest over its canonical form, `sha256:{hex}`.
    ///
    /// # Errors
    ///
    /// Returns a [`ContractError`] if canonicalization fails.
    pub fn digest(&self) -> Result<String, ContractError> {
        digest_of(self)
    }
}

/// The frozen snake_case spelling of one call's token counters, for
/// `receipt.usage`: plain integers under `prompt`, `output`, `calls`,
/// `cached`, `written` — never `null`, never a second dialect.
#[must_use]
pub fn usage_json(usage: Usage) -> Json {
    Json::obj(vec![
        ("prompt", Json::i(usage.prompt as i64)),
        ("output", Json::i(usage.output as i64)),
        ("calls", Json::i(usage.calls as i64)),
        ("cached", Json::i(usage.cached as i64)),
        ("written", Json::i(usage.written as i64)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> TurnRequest {
        TurnRequest {
            run_id: "run-1".into(),
            step_id: "step-1".into(),
            operation_id: "op-1".into(),
            attempt: 1,
            model_id: "codex:luna".into(),
            deadline_ref: ValueRef {
                kind: ValueKind::Milliseconds,
                value_ref: 120_000,
            },
            max_resource_ref: ValueRef {
                kind: ValueKind::Tokens,
                value_ref: 32_000,
            },
            scope: "kaos".into(),
            input_digest: "sha256:abc".into(),
        }
    }

    #[test]
    fn value_ref_serializes_as_value_and_request_keys_are_wire_spelled() {
        // The design-internal `value_ref` name maps to the wire field
        // `value` wherever a ValueRef is persisted on its own; the request
        // carries the run-log's numeric spellings directly.
        let value = ValueRef { kind: ValueKind::Tokens, value_ref: 32_000 }.to_json().canonical();
        assert_eq!(value, r#"{"kind":"tokens","value":32000}"#);
        let text = request().to_json().canonical();
        assert!(text.contains("\"deadline_ms\":120000"), "{text}");
        assert!(text.contains("\"max_resource_ms\":32000"), "{text}");
        assert!(text.contains("\"model_id\":\"codex:luna\""), "{text}");
    }

    #[test]
    fn authorization_keys_use_the_frozen_wire_spellings() {
        let auth = Authorization {
            operation_id: "op-1".into(),
            allowance: ValueRef {
                kind: ValueKind::Tokens,
                value_ref: 8_000,
            },
            expires_at_ref: ValueRef {
                kind: ValueKind::Milliseconds,
                value_ref: 1_000,
            },
            sequence_ref: 7,
            granted: true,
        };
        let text = auth.to_json().canonical();
        assert!(text.contains("\"expires_at_ms\":1000"), "{text}");
        assert!(text.contains("\"sequence\":7"), "{text}");
        assert!(text.contains("\"granted\":true"), "{text}");
        assert!(text.contains("\"allowance\":{\"kind\":\"tokens\",\"value\":8000}"), "{text}");
    }

    #[test]
    fn request_digest_is_stable_prefixed_and_content_bound() {
        let first = digest_of(&request()).expect("digest");
        let again = digest_of(&request()).expect("digest");
        assert_eq!(first, again);
        assert!(first.starts_with("sha256:"));
        let mut changed = request();
        changed.input_digest = "sha256:def".into();
        assert_ne!(first, digest_of(&changed).expect("digest"));
    }

    #[test]
    fn idempotency_key_binds_operation_attempt_and_input() {
        let a = request();
        let key = a.idempotency_key();
        assert!(key.starts_with("sha256:"));
        let mut retried = request();
        retried.attempt = 2;
        assert_ne!(key, retried.idempotency_key());
        let mut other_input = request();
        other_input.input_digest = "sha256:def".into();
        assert_ne!(key, other_input.idempotency_key());
    }

    #[test]
    fn the_turn_walks_the_documented_state_law() {
        use RunState::*;
        for (from, to) in [
            (Ready, Requested),
            (Requested, Held),
            (Requested, Authorized),
            (Held, Ready),
            (Authorized, Running),
            (Running, Succeeded),
            (Running, Failed),
            (Running, Cancelled),
            (Failed, Ready),
        ] {
            check_run_transition(from, to)
                .unwrap_or_else(|e| panic!("{from:?} -> {to:?}: {e}"));
        }
    }

    #[test]
    fn uncertain_is_terminal_and_never_retried() {
        use RunState::*;
        for to in [
            Ready,
            Requested,
            Held,
            Authorized,
            Running,
            Succeeded,
            Failed,
            Cancelled,
            Uncertain,
        ] {
            assert!(
                check_run_transition(Uncertain, to).is_err(),
                "uncertain -> {to:?} must be refused"
            );
        }
    }

    #[test]
    fn settled_states_do_not_wake_again() {
        use RunState::*;
        for from in [Succeeded, Cancelled, Uncertain] {
            for to in [
                Ready,
                Requested,
                Held,
                Authorized,
                Running,
                Succeeded,
                Failed,
                Cancelled,
            ] {
                assert!(
                    check_run_transition(from, to).is_err(),
                    "{from:?} -> {to:?} must be refused"
                );
            }
        }
    }

    #[test]
    fn receipt_json_omits_unlearned_fields_and_never_carries_null() {
        let receipt = TurnReceipt {
            request: request(),
            authorization: None,
            usage: None,
            state: RunState::Requested,
        };
        let text = receipt.to_json().canonical();
        assert!(!text.contains("null"), "{text}");
        assert!(!text.contains("authorization"), "{text}");
        assert!(!text.contains("usage"), "{text}");
        assert!(text.contains("\"state\":\"requested\""), "{text}");

        let learned = TurnReceipt {
            authorization: Some(Authorization {
                operation_id: "op-1".into(),
                allowance: ValueRef {
                    kind: ValueKind::Tokens,
                    value_ref: 8_000,
                },
                expires_at_ref: ValueRef {
                    kind: ValueKind::Milliseconds,
                    value_ref: 1_000,
                },
                sequence_ref: 1,
                granted: true,
            }),
            usage: Some(usage_json(Usage {
                prompt: 1_200,
                output: 800,
                calls: 1,
                ..Usage::default()
            })),
            ..receipt
        };
        let text = learned.to_json().canonical();
        assert!(text.contains("\"authorization\""), "{text}");
        assert!(
            // Canonical JSON sorts keys alphabetically: cached < calls.
            text.contains(
                "\"usage\":{\"cached\":0,\"calls\":1,\"output\":800,\"prompt\":1200,\"written\":0}"
            ),
            "{text}"
        );
    }

    #[test]
    fn usage_json_spells_the_counters_snake_case_with_no_nulls() {
        let text = usage_json(Usage {
            prompt: 10,
            output: 2,
            calls: 1,
            cached: 4,
            written: 6,
        })
        .canonical();
        // Canonical JSON sorts keys alphabetically: cached < calls.
        assert_eq!(
            text,
            r#"{"cached":4,"calls":1,"output":2,"prompt":10,"written":6}"#
        );
    }
}
