//! Backends — where a charged sigil actually fires.
//!
//! The simulation core never needs this: [`kaos_pact::gnosis::charge`] samples the
//! outcome from Carroll's equation, offline and deterministically. But the live
//! app can fire a charged intent at a *real* model. Live minds reach a model
//! through the HTTP providers in [`crate::provider`], or through the local
//! `ollama` server. Keeping the executor behind this seam means the
//! orchestration (routing, sigilization, banishing, the egregore) is identical
//! whether reward is simulated or real; swapping in a test-harness verifier is the
//! documented next step.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kaos_core::think::Think;

/// A completion that arrived empty is a FAILURE, named the same way whoever
/// produced it.
///
/// Two of the seven minds already knew this — `provider::parse_claude_response`
/// answers "no text in response" and the ollama path answers "empty response" —
/// and the other five did not, so the same nothing meant two different things
/// depending on which wire delivered it. A CLI that exits 0 having printed no
/// answer, and an HTTP 200 whose `content` is the empty string, were both
/// reported as a successful turn that said nothing. That is what a turn
/// "exiting with no output" looks like from the outside: no error, no answer,
/// and nothing to retry because nothing was wrong.
///
/// Worded so that [`crate::pause::retryable_model_error`] recognises it, because
/// this is the textbook transient: the request was well formed, the provider
/// accepted it, and the same request very often answers on the next attempt.
/// The bounded ladders above already know what to do with a transient — they
/// were simply never told this was one.
pub fn answered(who: &str, text: String) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err(format!("{who}: the model answered nothing"));
    }
    Ok(text)
}

/// Sampling controls for a local ollama completion.
///
/// The audit's finding: the conclave's whole premise is *k diverse samples*, but the
/// bare `ollama run` CLI exposes no `temperature`/`seed`, so diversity was accidental
/// (whatever the server default happened to be) and non-reproducible. `Sampling`
/// makes both explicit — a fixed `temperature` for controlled diversity and a
/// per-sample `seed` so a conclave is diverse *and* reproducible.
#[derive(Clone, Copy, Debug)]
pub struct Sampling {
    /// Keep `think` exactly as set, ignoring the configured default.
    ///
    /// `Think::or` reads `Think::Off` as "asked for nothing", so a caller
    /// cannot otherwise say *deliberately* off — a `KAOS_THINK = max` session
    /// would override it. Rebis's `>-<` needs to say precisely that, so the
    /// pin is what distinguishes silence from a decision.
    pub think_pinned: bool,
    pub temperature: f32,
    /// A concrete seed makes the draw reproducible; vary it per conclave member so
    /// the k samples genuinely differ instead of collapsing to one.
    pub seed: Option<u64>,
    /// How hard a reasoning model (qwen3, deepseek-r1) may think before
    /// answering. Off by default — realbench showed suppression is right for
    /// terse Q&A — but an agent step may benefit from deliberation; devbench
    /// measures that.
    ///
    /// A level rather than a boolean because reasoning and the answer share one
    /// token budget, so asking for less deliberation is the only way to leave
    /// more room for the reply. See [`kaos_core::think::Think`].
    pub think: Think,
    /// Constrain the completion to valid JSON (ollama's `format: "json"`). Off by
    /// default. A small model asked for JSON often spends its whole token budget
    /// on a prose preamble and never emits the object; this makes the sampler
    /// only produce JSON, so a caller that needs to parse the reply gets one it
    /// can. Honoured on the HTTP path; the CLI fallback ignores it.
    pub json: bool,
    /// Hard cap on generated tokens for THIS call (ollama's `num_predict`). `None`
    /// falls back to the `KAOS_NUM_PREDICT` env, and then to NO CAP — ollama does
    /// not impose one of its own. A caller that knows its answer is short sets
    /// this so a small model that loops or rambles cannot burn the whole timeout;
    /// leaving it unset is the right default, because what a long reply actually
    /// runs out of is window, not permission — `num_ctx` covers the prompt and
    /// the reply together, so a long prompt is what leaves a long answer no
    /// room. Nothing reserves a slice of the window for the answer: the fitted
    /// path that used to (`ANSWER_HEADROOM`) is gone, replaced by asking the
    /// server for the model'"'"'s full window.
    pub num_predict: Option<i64>,
    /// Context window for THIS call (ollama's `num_ctx`). `None` keeps the
    /// server default — which ollama ships at a small 4096: a long transcript
    /// plus a thinking model's monologue overflows it and generation is cut
    /// mid-sentence. A caller with a growing prompt or a long answer sets this.
    pub num_ctx: Option<i64>,
}

impl Default for Sampling {
    fn default() -> Self {
        // A middling temperature: diverse enough for self-consistency voting to have
        // something to vote on, low enough to stay on-task.
        Sampling {
            think_pinned: false,
            temperature: 0.7,
            seed: None,
            think: Think::Off,
            json: false,
            num_predict: None,
            num_ctx: None,
        }
    }
}

impl Sampling {
    /// A reproducible draw at the default temperature with an explicit seed.
    pub fn seeded(seed: u64) -> Self {
        Sampling {
            think_pinned: false,
            temperature: 0.7,
            seed: Some(seed),
            think: Think::Off,
            json: false,
            num_predict: None,
            num_ctx: None,
        }
    }

    /// The same draw at a level the configured default may not override.
    ///
    /// What `<->` and `>-<` compile to: the program stated a modality, and a
    /// session-wide `KAOS_THINK` is a default rather than an instruction.
    #[must_use]
    pub fn pin_think(mut self, level: Think) -> Self {
        self.think = level;
        self.think_pinned = true;
        self
    }

    /// The same draw with reasoning enabled, at the model's own default effort.
    pub fn thinking(mut self) -> Self {
        self.think = Think::On;
        self
    }

    /// The same draw at a named reasoning effort.
    pub fn thinking_at(mut self, level: Think) -> Self {
        self.think = level;
        self
    }

    /// The same draw constrained to emit valid JSON.
    pub fn json(mut self) -> Self {
        self.json = true;
        self
    }

    /// The same draw with a hard token cap, so a short answer can't run away.
    pub fn capped(mut self, tokens: i64) -> Self {
        self.num_predict = Some(tokens);
        self
    }

    /// The same draw with an explicit context window (ollama's `num_ctx`), for
    /// calls whose transcript or answer outgrows the server's small default.
    pub fn context(mut self, tokens: i64) -> Self {
        self.num_ctx = Some(tokens);
        self
    }
}

/// Run a prompt through ollama with *explicit* sampling control (temperature + seed).
///
/// Prefers the HTTP `/api/generate` endpoint (built with the `api` feature), which is
/// the only way to actually pin `temperature`/`seed` — `ollama run` on the CLI cannot.
/// If HTTP is unavailable (feature off, or the call fails) it falls back to the CLI
/// path, which ignores the sampling knobs but still returns a completion. `OLLAMA_HOST`
/// overrides the endpoint (default `http://127.0.0.1:11434`).
pub fn ollama_generate(
    model: &str,
    prompt: &str,
    timeout: Duration,
    sampling: Sampling,
) -> Result<String, String> {
    ollama_generate_attached(model, prompt, &[], timeout, sampling)
}

/// A local completion carrying images, for a vision model.
///
/// The HTTP path only: the `ollama run` CLI fallback takes a prompt on stdin
/// and has nowhere to put a picture, so a request with files that cannot reach
/// the endpoint fails rather than silently answering about nothing.
///
/// # Errors
///
/// Whatever the endpoint returns, or a message when files are present and the
/// endpoint is unreachable.
pub fn ollama_generate_attached(
    model: &str,
    prompt: &str,
    files: &[rebis_lang::Attachment],
    timeout: Duration,
    sampling: Sampling,
) -> Result<String, String> {
    #[cfg(feature = "api")]
    if !files.is_empty() {
        return ollama_http_attached(model, prompt, files, timeout, sampling);
    }
    let _ = files;
    ollama_generate_text(model, prompt, timeout, sampling)
}

/// The original text-only path, unchanged.
fn ollama_generate_text(
    model: &str,
    prompt: &str,
    timeout: Duration,
    sampling: Sampling,
) -> Result<String, String> {
    #[cfg(feature = "api")]
    {
        match ollama_http(model, prompt, timeout, sampling) {
            Ok(text) => Ok(text),
            // The server may be down or the endpoint absent on an old ollama; the CLI
            // path below still works via `ollama run`, so degrade rather than fail.
            // Preserve the HTTP error if the fallback fails too: otherwise a
            // remote model problem becomes an opaque `exit 1`.
            //
            // Only when the ENDPOINT failed. A model that answered badly —
            // spent its budget reasoning, returned nothing — has already been
            // paid for, and a second generation cannot improve it. The CLI
            // does honour its documented thinking and JSON controls, so keep
            // those on the fallback; temperature, seed, and context remain
            // HTTP-only and are never claimed otherwise.
            Err(http_error) if endpoint_failed(&http_error) => {
                ollama_complete_sampled(model, prompt, timeout, sampling)
                    .map_err(|cli_error| format!("{cli_error}; HTTP attempt: {http_error}"))
            }
            Err(model_error) => Err(explain_ollama_error(
                model,
                &crate::provider::configured_ollama_host()
                    .unwrap_or_else(|| "http://127.0.0.1:11434".into()),
                &model_error,
            )),
        }
    }
    #[cfg(not(feature = "api"))]
    {
        ollama_complete_sampled(model, prompt, timeout, sampling)
    }
}

/// Room kept for the model's own reply inside an explicitly-sized window.
///
/// This — not `num_predict` — is what actually bounds a local generation here.
/// Left empty, ollama imposes no token cap of its own (measured: a request with
/// no `num_predict` ran to 1492 tokens and stopped because the model was
/// finished, not because it was cut). What stops it early is running out of
/// WINDOW, which the prompt and the reply share. So the reply's share is
/// reserved up front, and it is sized for a reasoning model: the monologue is
/// generated tokens too, and 2k left one barely enough to think, let alone
/// think and then answer.
/// Dead since the window became the model'"'"'s own maximum rather than a fitted
/// size. Kept as the record of what was reserved when a slice of the window was
/// held back for the answer; nothing consults it now.
#[cfg(feature = "api")]
#[allow(dead_code)]
const ANSWER_HEADROOM: i64 = 8_192;

/// The context window to ask for, given what THIS prompt needs.
///
/// ollama's own default is 4096 tokens, and it does not fail when a prompt
/// exceeds it — it silently drops the front and generates in what is left. For
/// a one-shot completion that is survivable. For an agent it is fatal and
/// invisible: the transcript grows every turn, crosses the line, and from then
/// on the mind is answering a truncated question with no room to finish, so its
/// reply arrives cut mid-thought and holds no executable action. That is a
/// context failure wearing the mask of a model that "won't follow the format".
///
/// So the window is named rather than inherited — but it is named with the SAME
/// number every time, and that stability is the whole design.
///
/// ollama keys a resident model on its options: change `num_ctx` and it evicts
/// the model and loads it again. A window sized to each prompt therefore looks
/// reasonable and behaves terribly — every turn whose transcript crosses a
/// threshold pays a full reload of a multi-gigabyte model, which on a remote
/// box reads as `timed out reading response` and looks like the network. So one
/// window is chosen up front, big enough for an agent's whole conversation, and
/// held: the model is loaded once and stays.
///
/// A prompt that outgrows the server's own window gets the honest truncation
/// error rather than a bespoke allocation. `KAOS_NUM_CTX` (or an explicit
/// `num_ctx` from the caller) replaces the choice entirely, for someone who
/// knows what their hardware will hold.
/// `KAOS_OLLAMA_KEEP_ALIVE`, trimmed and read only when non-empty — empty
/// leaves Ollama's own default (five minutes) untouched, the same
/// empty-means-default convention every other Ollama knob here follows.
/// Split out from the request builder so it is testable without a live
/// server, same as [`context_window`].
pub(crate) fn ollama_keep_alive() -> Option<String> {
    kaos_core::config::setting("KAOS_OLLAMA_KEEP_ALIVE")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

#[cfg(feature = "api")]
pub(crate) fn context_window(explicit: Option<i64>, prompt_chars: usize) -> Option<i64> {
    if let Some(n) = explicit {
        return Some(n);
    }
    if let Some(n) = kaos_core::config::setting("KAOS_NUM_CTX")
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|n| *n > 0)
    {
        return Some(n);
    }
    // Nothing, unless the prompt genuinely will not fit without it.
    //
    // Measured, on a remote 36B model, same prompt, warm both times:
    //
    //     no num_ctx        4.7s   (load 0.5s)
    //     num_ctx 32768    59.5s   (load 54.6s)
    //
    // The 54.6s is a full model reload, and the only thing that provoked it was
    // asking for a window different from the one already loaded. A constant
    // here therefore costs a reload every time anything else touches the same
    // server — and the constant was reached on every call, including a
    // one-line greeting that needed none of it.
    //
    // So: ask for nothing, and let the server use the window it chose for this
    // model on this hardware. It knows both; this process knows neither, and
    // any number named here is applied identically to a 1B model on a laptop
    // and a 400B model on a server.
    //
    // The exception is the reason the constant existed. A server's default is
    // small — ollama's is 4096 tokens — and it does not fail when a prompt
    // exceeds it, it silently drops the front and answers from what is left.
    // A long agent transcript would lose its beginning with nothing said. So a
    // prompt that will not fit does name a window, sized to fit it, and pays
    // the one reload knowingly. Short prompts, which is nearly all of them,
    // stay on the fast path.
    //
    // `num_ctx` is a KV-cache allocation, and the only party that can size one
    // well is the one holding the weights. It knows the model's native window
    // and how much memory the machine has; this process knows neither, and any
    // number it names is a guess applied identically to a 1B model on a laptop
    // and a 400B model on a server.
    //
    // A wrong guess is not merely suboptimal, and it is wrong in three ways at
    // once. It CAPS the window, so a model with a large native context is
    // silently reduced to whatever constant this file happened to hold. It
    // EVICTS weights, because a cache sized past what is left over pushes model
    // layers out of device memory and every later token is computed on the CPU.
    // And it RELOADS, because a server reloads whenever the requested window
    // differs from the loaded one — so alternating between Kaos and any other
    // client pays a full reload each way.
    //
    // Observed: a model whose native window was eight times this default,
    // loaded at the requested size with a third of its weights displaced, took
    // minutes to answer a greeting. Nothing about that is specific to the
    // model — the same arithmetic applies to any of them.
    //
    // `KAOS_NUM_CTX`, or an explicit per-call value, remains for a caller who
    // does know their hardware.
    let _ = prompt_chars;
    None
}

/// The window to ask for, having asked the server what the model allows.
///
/// One value per model — its own maximum — which is the choice that keeps a
/// session off the reload path. What provokes a reload is asking for a window
/// different from the loaded one, so the cost of consistency is one reload on
/// the first call and none after it, however the transcript grows.
///
/// It is also the only value that never silently truncates. A server default is
/// small (ollama's is 4096) and an oversized prompt is not refused — the front
/// is dropped and the answer comes back from what is left, with nothing said.
///
/// Falls back to naming nothing when the server cannot say, which leaves the
/// server's own choice in place rather than substituting a guess.
#[cfg(feature = "api")]
pub(crate) fn window_for(
    base: &str,
    model: &str,
    explicit: Option<i64>,
    prompt_chars: usize,
) -> Option<i64> {
    if let Some(named) = context_window(explicit, prompt_chars) {
        return Some(named);
    }
    let max = model_max_context(base, model)?;
    let ladder = fib_window(max, prompt_chars);
    // A rung this model already had to climb is a floor, not a fact to
    // rediscover. See `note_escalation`.
    Some(match escalated_rung(base, model) {
        Some(floor) => ladder.max(floor).min(max),
        None => ladder,
    })
}

/// The rung a call at this model has already been forced up to, this process.
///
/// The ladder in `fib_window` sizes the window from the PROMPT, which is the
/// right first guess and is wrong in a way that repeats: two calls with
/// similarly-sized prompts land on the same rung, so a retry of a call that was
/// cut off starts at the window that cut it off, is cut off again in the same
/// place, and escalates again.
///
/// That is not a wasted request, it is a wasted MODEL LOAD. Ollama reloads
/// whenever the requested window differs from the loaded one, so the pair costs
/// a cut-off generation, an evict, and a reload of the whole model — measured at
/// 54.6s for a 36B and considerably worse for a 27B at 34816. A log showed the
/// identical cut-off/escalate pair twice in one step, either side of a transient
/// timeout, with the second one starting from scratch because nothing had
/// written down what the first one learned.
///
/// Keyed by host and model, held for the process, and only ever a FLOOR — the
/// operator's `KAOS_NUM_CTX` and an explicit per-call value are read before this
/// and still win outright, and the model's own maximum still caps it.
#[cfg(feature = "api")]
fn escalated_rung(base: &str, model: &str) -> Option<i64> {
    climbed()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&rung_key(base, model))
        .copied()
}

/// Write down a rung the ladder had to climb, so the next call starts there.
///
/// Monotonic: a later call that needed less does not lower the floor, because
/// what is being remembered is what this model has been SEEN to need, and
/// dropping back down is how the reload gets paid a second time.
#[cfg(feature = "api")]
fn note_escalation(base: &str, model: &str, window: i64) {
    let mut climbed = climbed()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let seen = climbed.entry(rung_key(base, model)).or_insert(window);
    *seen = (*seen).max(window);
}

/// The one map both of the above use. A host and a model name make the key; the
/// separator is a byte neither can contain.
#[cfg(feature = "api")]
fn climbed() -> &'static std::sync::Mutex<std::collections::HashMap<String, i64>> {
    static CLIMBED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, i64>>> =
        std::sync::OnceLock::new();
    CLIMBED.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[cfg(feature = "api")]
fn rung_key(base: &str, model: &str) -> String {
    format!("{base}\u{1}{model}")
}

/// The window to ask for: the smallest rung of a Fibonacci ladder that holds
/// this prompt.
///
/// Three designs have stood here and the first two each fixed the other's bug.
///
/// A FITTED window — sized to each prompt — reloads the model on every call,
/// because ollama reloads whenever the requested window differs from the loaded
/// one. Measured at 54.6s a call.
///
/// A FIXED SHARE of the model's maximum fixed that: every call asks for the
/// same number, so the model loads once and stays. But half of a 256K model is
/// 131072, and a KV cache that large is gigabytes. On a 16GB card holding a
/// 17.7GB model it displaced the weights — `ollama ps` showed 43% resident, the
/// rest computing on the CPU, and a one-word prompt took ten minutes. The
/// doc-comment two functions up predicted exactly this ("a cache sized past
/// what is left over pushes model layers out of device memory") and the default
/// caused it anyway.
///
/// Both failures are the same mistake from opposite ends: treating the window
/// as one number when it is a TRADE between reload frequency and resident cost.
/// A fitted size minimises the cache and maximises reloads; a fixed share does
/// the reverse. What the trade wants is a small number of COARSE rungs — few
/// enough that a growing transcript crosses one rarely, and low enough at the
/// bottom that a short prompt does not allocate for a transcript it will never
/// have.
///
/// Fibonacci is the ladder for that, and it is already this codebase's answer
/// to the same shape of question — see `spiral::budgets`, whose restart
/// schedule grows by φ for the same reason: each rung is ~1.618× the last, so a
/// handful of them span three orders of magnitude. Eight rungs reach from 8K to
/// past 500K. A conversation that grows all session crosses maybe three of
/// them, so it pays three reloads instead of one per call — and never holds a
/// cache sized for a context it has not reached.
///
/// The floor is 8192 for the reason `spiral::budgets` seeds at fib(5): below it
/// the window cannot hold an honest transcript, and a rung that cannot finish
/// the work is not a rung. The ceiling is the model's own maximum.
///
/// `KAOS_NUM_CTX` still pins an absolute size and skips the ladder entirely —
/// for someone who knows what their hardware holds, which is the one thing this
/// process cannot know.
// Reached only from the `api` provider paths (and the tests).
#[cfg_attr(not(feature = "api"), allow(dead_code))]
fn fib_window(max: i64, prompt_chars: usize) -> i64 {
    context_rung(prompt_chars)
        .min(max)
        .max(CONTEXT_FLOOR.min(max))
}

/// The rung above this one.
///
/// Not `context_rung(window * 4)`, which was the first attempt and was wrong by
/// a whole rung: `context_rung` DOUBLES its input to leave room for the reply,
/// so feeding it a window that already includes that room applies the doubling
/// twice and lands two rungs up (2.62x rather than 1.618x). A test caught it;
/// the arithmetic looked right.
///
/// Walks the ladder instead, which is what "one rung up" means.
#[must_use]
pub fn next_rung(window: i64) -> i64 {
    let mut rung = CONTEXT_FLOOR;
    let mut previous = CONTEXT_FLOOR * 5 / 8;
    while rung <= window {
        let next = rung.saturating_add(previous);
        previous = rung;
        rung = next;
    }
    rung
}

/// The smallest rung of the ladder, and the bottom of it.
///
/// 8192 for the reason `spiral::budgets` seeds at fib(5): below it the window
/// cannot hold an honest transcript, and a rung that cannot finish the work is
/// not a rung.
pub const CONTEXT_FLOOR: i64 = 8_192;

/// Which rung of the context ladder a prompt of this size sits on, before any
/// model's maximum is applied.
///
/// Public because the window is not the only thing that should move with it.
/// A turn's TIMEOUT has to as well: a larger window is a larger KV cache to
/// allocate when the model loads and more tokens to read before the first one
/// is written, and a turn allowed the same wall-clock at 8K and at 500K is
/// being asked to fail at one end of that. Both quantities read the same ladder
/// here rather than each growing on its own curve, so they cannot drift.
#[must_use]
pub fn context_rung(prompt_chars: usize) -> i64 {
    // Four characters to a token is the same estimate `turn_timeout_for` uses.
    // Doubled, because the window covers the prompt AND the reply, and a window
    // that exactly fits the question leaves no room for the answer.
    let needed = (prompt_chars as i64 / 4).saturating_mul(2);
    let mut rung = CONTEXT_FLOOR;
    let mut previous = CONTEXT_FLOOR * 5 / 8; // the rung below, so the ratio starts at φ
    while rung < needed {
        let next = rung.saturating_add(previous);
        previous = rung;
        rung = next;
    }
    rung
}

/// The largest window a model will accept, asked of the server that holds it.
///
/// `/api/show` reports it under `model_info`, keyed by the model's own
/// architecture — `qwen35moe.context_length`, `llama.context_length`, and so on
/// — so the family is matched by suffix rather than by a list of names this
/// file would have to keep current.
///
/// Cached per model: the answer cannot change while a model is loaded, and a
/// lookup before every completion would add a round trip to each one.
#[cfg(feature = "api")]
pub fn model_max_context(base: &str, model: &str) -> Option<i64> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    static SEEN: OnceLock<Mutex<HashMap<String, Option<i64>>>> = OnceLock::new();
    let cache = SEEN.get_or_init(|| Mutex::new(HashMap::new()));
    let key = format!("{base}\u{1}{model}");
    if let Some(known) = cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&key)
    {
        return *known;
    }

    let found = (|| {
        let response = ureq::agent()
            .post(&format!("{base}/api/show"))
            .timeout(Duration::from_secs(10))
            .send_json(serde_json::json!({ "model": model }))
            .ok()?;
        let body: serde_json::Value = response.into_json().ok()?;
        body.get("model_info")?
            .as_object()?
            .iter()
            .find(|(name, _)| name.ends_with(".context_length"))
            .and_then(|(_, value)| value.as_i64())
            .filter(|window| *window > 0)
    })();

    cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(key, found);
    found
}

/// Say when a model has been pushed off the GPU, once per model per process.
///
/// The context ladder grows the window to hold the prompt, which is what it
/// must do — a window that does not fit is not refused by ollama, it silently
/// drops the front of the prompt and answers from the rest. But the KV cache
/// that window allocates comes out of the same memory the WEIGHTS live in, so
/// on a card with no room to spare a larger context evicts layers to the CPU,
/// and inference falls off a cliff: the same 27B model measured 76% resident
/// and 10.1 tok/s at a window of 8192, and 43% resident at 131072, where a
/// one-word prompt took ten minutes.
///
/// That trade is real and cannot be optimised away here — the context a prompt
/// needs is not negotiable, and how much memory the card has is not this
/// process's business. What was wrong is that it was INVISIBLE. A run got
/// slower, the cause was a number chosen three layers down, and the symptom
/// looked like a slow model, a bad network, or a wedged host. Every diagnosis
/// in this session started by not knowing this.
///
/// So it is reported rather than handled. `ollama ps` already knows; nobody was
/// asking.
#[cfg(feature = "api")]
fn note_if_displaced(base: &str, model: &str) {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};

    // Below this a model is meaningfully computing on the CPU. Not 100%:
    // a few percent off the card is ordinary and says nothing.
    const RESIDENT_ENOUGH: f64 = 0.90;

    static SAID: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let said = SAID.get_or_init(|| Mutex::new(HashSet::new()));
    let key = format!("{base}\u{1}{model}");
    if !said
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(key)
    {
        return;
    }

    let found = (|| {
        let response = ureq::agent()
            .get(&format!("{base}/api/ps"))
            .timeout(Duration::from_secs(5))
            .call()
            .ok()?;
        let body: serde_json::Value = response.into_json().ok()?;
        let loaded = body.get("models")?.as_array()?;
        let entry = loaded
            .iter()
            .find(|entry| entry.get("model").and_then(|m| m.as_str()) == Some(model))?;
        let total = entry.get("size")?.as_f64()?;
        let on_gpu = entry.get("size_vram")?.as_f64()?;
        let window = entry.get("context_length").and_then(|c| c.as_i64());
        (total > 0.0).then_some((on_gpu / total, total, window))
    })();

    let Some((share, total, window)) = found else {
        return;
    };
    if share >= RESIDENT_ENOUGH {
        return;
    }
    eprintln!(
        "note     {model} is {:.0}% on the GPU ({:.1} GB{}) — the rest is \
         computing on the CPU, which is typically 5-30x slower. The context \
         window is what sizes the part that does not fit; KAOS_NUM_CTX pins it \
         smaller, or a smaller model fits whole.",
        share * 100.0,
        total / 1e9,
        window.map_or(String::new(), |window| format!(" at a window of {window}")),
    );
}

/// Did the ENDPOINT fail, as opposed to the model failing at it?
///
/// The `ollama run` fallback exists for one case: an ollama that cannot serve
/// this request over HTTP (down, too old to know the endpoint, answering
/// something that is not JSON). Everything else in the error vocabulary of
/// [`ollama_http`] is a verdict on the completion itself and must not be paid
/// for twice. A timeout is on this side of the line too: the same model on the
/// same box, asked the same question through a subprocess, is not faster.
#[cfg(feature = "api")]
fn endpoint_failed(error: &str) -> bool {
    let slow = error.contains("timed out") || error.contains("timeout");
    // A 404 from `/api/generate` is the server answering, correctly, that it
    // has no such model. Retrying that through the CLI is worse than useless:
    // `ollama run` PULLS a model it does not have, so a mistyped name starts a
    // multi-gigabyte download nobody asked for and reports it as a spinner
    // animation embedded in an error message. The endpoint did not fail; the
    // name was wrong, and saying so is the whole of the right answer.
    let unknown_model = error.contains("status code 404");
    (error.starts_with("ollama http:") || error.starts_with("ollama: bad json:"))
        && !slow
        && !unknown_model
}

/// Turn a raw endpoint error into something a person can act on.
///
/// A 404 here means one thing and it is not "not found": it is "that host has
/// no model by that name", which is nearly always a typo and is fixed by
/// looking at the list rather than by reading an HTTP status.
#[cfg(feature = "api")]
fn explain_ollama_error(model: &str, host: &str, error: &str) -> String {
    if error.contains("status code 404") {
        let known = crate::provider::ollama_models()
            .ok()
            .filter(|models| !models.is_empty())
            .map(|models| {
                let shown: Vec<String> = models.iter().take(12).cloned().collect();
                format!("\navailable there: {}", shown.join(", "))
            })
            .unwrap_or_default();
        return format!("`{model}` is not a model on {host}{known}");
    }
    error.to_string()
}

/// The HTTP path to ollama (`/api/generate`), used directly by callers that must
/// NOT fall back to spawning an `ollama run` subprocess — a degraded server then
/// returns its real error instead of silently degrading to the CLI. This is also
/// the preferred inner path of [`ollama_generate`].
#[cfg(feature = "api")]
pub fn ollama_http(
    model: &str,
    prompt: &str,
    timeout: Duration,
    sampling: Sampling,
) -> Result<String, String> {
    ollama_http_attached(model, prompt, &[], timeout, sampling)
}

/// The real builder: `ollama_http` is this with nothing attached.
///
/// # Errors
///
/// Whatever the endpoint returns.
#[cfg(feature = "api")]
pub fn ollama_http_attached(
    model: &str,
    prompt: &str,
    files: &[rebis_lang::Attachment],
    timeout: Duration,
    sampling: Sampling,
) -> Result<String, String> {
    // Take this server's turn first when calls run one at a time, so the wait
    // is not spent from the allowance below.
    let _turn = crate::inference::wait(&crate::provider::ollama_base(model));
    // The allowance becomes a DEADLINE here, at the one place a caller hands one
    // in, and every rung below shares it. See `ollama_http_attached_inner`.
    ollama_http_attached_inner(
        model,
        prompt,
        files,
        Instant::now() + timeout,
        sampling,
        false,
    )
}

/// The body, plus whether this is already the wider second attempt.
///
/// Split so a reply the context window cut off can be asked again one rung up
/// without the retry being able to retry itself.
///
/// # Why a deadline and not a duration
///
/// This function has two ladders below it — one rung up in `num_ctx` when the
/// window cut the reply off, and one rung DOWN in `think` when the model
/// deliberated and never answered — and each of them calls back in here. While
/// what was threaded through was a `Duration`, every rung started a fresh
/// allowance, so a call the caller had granted ten minutes could legitimately
/// hold the provider for an hour: the printed limit bounded one HTTP request,
/// not the work the caller asked for.
///
/// That is not hypothetical. A run was found seven hours in, three seconds of
/// CPU spent, blocked in `recvfrom` on a 27B, having twice walked the same
/// cut-off/escalate pair — and every individual deadline in it was being
/// honoured. Nothing was hung; the bound was simply not a bound.
///
/// An `Instant` fixes it by construction. The ladders are Kaos's own choice, so
/// they belong inside the allowance the caller granted rather than beside it,
/// and a rung that starts with nothing left fails instead of asking again.
/// Tokens one local generation may spend while reasoning is on and no cap was
/// configured. Uncapped, a looping quantized model reasoned for twenty minutes
/// on one agent turn and would have run until the window filled; an ordinary
/// turn on the same model wrote under three thousand. A generation stopped here
/// with no answer walks the thinking ladder down rather than failing.
pub const REASONING_GUARD_TOKENS: i64 = 16_384;

pub fn reasoning_guard(num_predict: Option<i64>, think: Think) -> Option<i64> {
    (num_predict.is_none() && think.enabled()).then_some(REASONING_GUARD_TOKENS)
}

#[cfg(feature = "api")]
fn ollama_http_attached_inner(
    model: &str,
    prompt: &str,
    files: &[rebis_lang::Attachment],
    deadline: Instant,
    sampling: Sampling,
    retried_wider: bool,
) -> Result<String, String> {
    // Worded as a timeout deliberately: `pause::retryable_model_error` reads
    // this vocabulary as transient, which is correct — this call spent the
    // allowance it was given, and whether to spend more is the caller's
    // decision, taken in `Spec::retry_transient` where the total is bounded.
    let Some(remaining) = deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
    else {
        return Err(format!(
            "ollama http: {model}: timed out — the call's whole allowance went \
             on retrying inside it"
        ));
    };
    // Kept whole for the one path that calls this again: the `\host` suffix is
    // stripped immediately below, and a retry handed the stripped name would go
    // to whatever host the configuration names instead of the one asked for.
    let selector = model;
    let (model, selector_host) = match model.rsplit_once('\\') {
        Some((name, host)) if !host.is_empty() => (name, Some(host.to_string())),
        _ => (model, None),
    };
    let host = selector_host
        .or_else(crate::provider::configured_ollama_host)
        .unwrap_or_else(|| "http://127.0.0.1:11434".into());
    // Accept a bare host:port (as `OLLAMA_HOST` is often set) by adding a scheme.
    let base = if host.starts_with("http") {
        host
    } else {
        format!("http://{host}")
    };
    let mut options = serde_json::json!({ "temperature": sampling.temperature });
    if let Some(seed) = sampling.seed {
        // ollama takes an i64/i32 seed; fold u64 into the positive i32 range.
        options["seed"] = serde_json::json!((seed % (i32::MAX as u64)) as i64);
    }
    // Opt-in generation cap: a runaway local model (a reasoning model that won't
    // stop, on slow CPU) can otherwise burn the whole wall clock producing tokens
    // no one reads. A per-call `Sampling::capped` wins; else `KAOS_NUM_PREDICT`;
    // unset ⇒ ollama's own default.
    let num_predict = sampling.num_predict.or_else(|| {
        kaos_core::config::setting("KAOS_NUM_PREDICT").and_then(|v| v.trim().parse::<i64>().ok())
    });
    let guard = reasoning_guard(num_predict, sampling.think);
    if let Some(n) = num_predict.or(guard) {
        options["num_predict"] = serde_json::json!(n);
    }
    let window = window_for(&base, model, sampling.num_ctx, prompt.len());
    if let Some(n) = window {
        options["num_ctx"] = serde_json::json!(n);
    }
    // Reads the state the PREVIOUS call left, which is the honest moment: the
    // question is what this model is actually doing on this machine, and the
    // answer only exists once it has been loaded at least once.
    note_if_displaced(&base, model);
    let mut body = serde_json::json!({
        "model": model,
        "prompt": prompt,
        "stream": false,
        // Reasoning at the source: off for terse Q&A, on when asked, and at a
        // named effort when one was named. A level only when the caller chose
        // one, so a plain "yes" puts the same boolean it always put on the wire.
        "think": think_wire(sampling.think),
        "options": options,
    });
    // Empty leaves Ollama's own default (five minutes) untouched. Set only
    // when a caller wants a longer-lived model — see `KAOS_OLLAMA_KEEP_ALIVE`'s
    // own docs for why: the prompt-processing state Ollama already reuses
    // across calls sharing a prefix is lost the moment the model unloads, so a
    // run with gaps longer than the default pays a reload AND loses that
    // reuse, not just the reload.
    if let Some(keep_alive) = ollama_keep_alive() {
        body["keep_alive"] = serde_json::json!(keep_alive);
    }
    // This endpoint keeps the prompt a flat string and takes pictures beside
    // it. See `crate::attach` for why the shape lives there and not here.
    let images = crate::attach::Wire::Ollama.images(files);
    if !images.is_empty() {
        body["images"] = serde_json::json!(images);
    }
    // Structured output, when the caller asked for it: constrain the sampler to
    // valid JSON so a model can't burn its budget on a prose preamble.
    if sampling.json {
        body["format"] = serde_json::json!("json");
    }
    let resp = ureq::agent()
        .post(&format!("{base}/api/generate"))
        .timeout(remaining)
        .send_json(body)
        .map_err(|e| format!("ollama http: {e}"))?;
    let v: serde_json::Value = resp
        .into_json()
        .map_err(|e| format!("ollama: bad json: {e}"))?;
    // Ollama reports what the call cost on every response. Recorded here, at
    // the one place every ollama completion passes through, so a step, a turn
    // and a run can all be priced without threading counts through signatures.
    //
    // Before the branches below rather than after them, which is where it used
    // to be: a reply that was all reasoning returned early, so a call that
    // spent thousands of tokens deliberating and answered nothing was priced at
    // zero. That is how a run's own accounting comes to disagree with an error
    // telling the reader their budget ran out.
    if let (Some(input), Some(output)) = (v["prompt_eval_count"].as_u64(), v["eval_count"].as_u64())
    {
        kaos_core::tokens::record(input, output);
    }
    let guard_hit = guard.is_some_and(|cap| v["eval_count"].as_i64().unwrap_or(0) >= cap);
    match read_reply(&v) {
        // The reasoning guard stopped a generation that had already written
        // part of its answer: the monologue before it is what ran out the
        // room, so less of it is the correction, not a wider window.
        Reply::Answer {
            cut_short: true, ..
        } if guard_hit && sampling.think.reduced().is_some() => {
            let think = sampling.think.reduced().unwrap_or(sampling.think);
            ollama_http_attached_inner(
                selector,
                prompt,
                files,
                deadline,
                Sampling { think, ..sampling },
                retried_wider,
            )
        }
        // A cut answer is not an answer, and the ladder can usually fix it.
        //
        // `num_ctx` covers the prompt AND the reply together, so a window that
        // fits the question can still leave the model no room to finish — the
        // reply stops mid-sentence and `done_reason` says `length`. Kaos used
        // to hand that back with a `[CUT OFF]` marker and let the caller cope,
        // which for a Rebis program means a gate reading half a verdict or a
        // tool agent acting on half an instruction.
        //
        // The window is Kaos's own choice now (see `fib_window`), so a cut
        // caused by it is Kaos's to correct: step one rung up the ladder and
        // ask again. One rung is phi times the room, which is the right size of
        // correction — and the retry is bounded to a single attempt so a model
        // that would ramble through any window cannot walk the whole ladder.
        //
        // Only when the window was the constraint. An explicit `num_predict` is
        // a caller saying how long an answer may be, and overriding that would
        // be answering a different question than the one asked.
        Reply::Answer { cut_short, .. }
            if cut_short && num_predict.is_none() && !guard_hit && !retried_wider =>
        {
            let wider = window.map(next_rung);
            eprintln!(
                "note     the reply was cut off by the {} context window; retrying at {}",
                window.map_or("model's".to_string(), |w| w.to_string()),
                wider.map_or("a wider one".to_string(), |w| w.to_string()),
            );
            // Written down BEFORE the retry, not after it succeeds: what makes
            // the next call cheaper is knowing this window was not enough, and
            // that is already established here. A retry that then fails
            // transiently is exactly the case the memo exists for.
            if let Some(rung) = wider {
                note_escalation(&base, model, rung);
            }
            let mut wider_sampling = sampling;
            wider_sampling.num_ctx = wider;
            ollama_http_attached_inner(selector, prompt, files, deadline, wider_sampling, true)
        }
        Reply::Answer { text, cut_short } => Ok(if cut_short {
            format!("{text}{}", cap_notice(num_predict))
        } else {
            text
        }),
        // The model reasoned and never reached an answer. Two unlike failures
        // wear this one shape — a generation a limit cut off mid-thought, and a
        // model that finished deliberating and then wrote nothing — and both
        // used to be a single error whose wording ("token budget") put it in the
        // pause protocol's retryable vocabulary. So a hosted run paused,
        // resumed, and retried THE SAME CALL, which deliberated its way to the
        // same nothing and paused again. That loop is the bug: a retry has to
        // change something about the request, or it is the request.
        //
        // Less deliberation is the change, and it addresses the cause rather
        // than the symptom. Reasoning and the answer share ONE budget — ollama
        // reports a single `eval_count` for the pair and `num_predict` caps them
        // together, so there is no share to redistribute — and the monologue is
        // what consumed it. So walk DOWN the ladder: `low`, then `off`. The
        // prompt is untouched, and the walk terminates, which is the property
        // that distinguishes this from what it replaced.
        Reply::OnlyReasoning { salvage } => {
            let mut level = sampling.think;
            while let Some(next) = level.reduced() {
                level = next;
                // `_inner`, not the public entry: that one mints a fresh
                // deadline, which is exactly how a bounded call became an
                // unbounded one. A rung walked from `max` is four more calls.
                match ollama_http_attached_inner(
                    selector,
                    prompt,
                    files,
                    deadline,
                    Sampling {
                        think: level,
                        ..sampling
                    },
                    retried_wider,
                ) {
                    Ok(answer) => return Ok(answer),
                    // A retry that failed transiently — the server went away, the
                    // call timed out — is surfaced AS transient, so the pause
                    // protocol can wait it out. Collapsing it into the final
                    // error below would turn a server hiccup into a verdict
                    // about the prompt.
                    Err(error) if crate::pause::retryable_model_error(&error) => return Err(error),
                    // This server does not know the level names. Nothing about
                    // the request is worth keeping at this rung, so step past it
                    // — the bottom of the ladder is a plain boolean, which every
                    // version understands.
                    Err(error) if level_unsupported(&error) => continue,
                    Err(_) => {}
                }
            }
            // The ladder is exhausted: thinking was already off, or every rung
            // below it answered nothing either. What the monologue offers
            // depends on why it stopped, which `read_reply` has already decided.
            if let Some(recovered) = salvage {
                return Ok(recovered);
            }
            // Deliberately not worded as an exhausted allowance: the pause
            // protocol reads that vocabulary as transient and would suspend the
            // run to retry a call that has already been retried the only way
            // that could have helped. And it names the limit actually in force
            // rather than `num_predict`, which is unset on a default install.
            Err(format!(
                "ollama: {model} filled its generation with reasoning and never answered, \
                 with thinking off as well{} — shorten the prompt, or give the reply more \
                 room with KAOS_NUM_CTX",
                match (num_predict, window) {
                    (Some(cap), _) => format!(" (num_predict {cap})"),
                    (None, Some(size)) => format!(" (num_ctx {size})"),
                    (None, None) => " (the server's own default window)".to_string(),
                }
            ))
        }
        // Already guarded, and now guarded in the same words as every other
        // wire — which is what makes it one condition rather than seven.
        Reply::Empty => answered("ollama", String::new()),
    }
}

/// The `think` field as ollama takes it: a boolean, or a level name.
///
/// `Think::Max` is Kaos's provider-neutral highest tier. Ollama templates do
/// not share one named ladder: this Qwen3.8 template calls its default `xhigh`
/// and rejects the server's `high` spelling. `max` therefore maps to boolean
/// `true`, asking the model for its own highest default while Kaos still grants
/// the larger Max timeout and reply budget. Without the mapping an explicit max
/// run is rejected before the model sees the task.
///
/// The remaining values are accepted as a boolean or a level name:
///
/// ```text
/// invalid think value: "wombat" (must be "high", "medium", "low", "max", true, or false)
/// ```
///
/// A level goes on the wire only when one was asked for. That is deliberate: a
/// server too old to know the level names rejects the whole request, so a
/// configuration that never named a level must be byte-identical to what it was
/// before levels existed.
#[cfg(feature = "api")]
pub(crate) fn think_wire(level: Think) -> serde_json::Value {
    if level == Think::Max {
        return serde_json::json!(true);
    }
    match level.level() {
        Some(named) => serde_json::json!(named),
        None => serde_json::json!(level.enabled()),
    }
}

/// Did the server reject the request because it does not know a level name?
///
/// An ollama predating thinking levels answers `invalid think value: "low"` to
/// what a newer one accepts. It is not a verdict on the prompt and not
/// transient, so it is neither retried as one nor reported as one — the ladder
/// simply steps past it to a rung that server understands.
#[cfg(feature = "api")]
fn level_unsupported(error: &str) -> bool {
    error.contains("invalid think value")
}

/// What arrived in an ollama response, once the reasoning is accounted for.
#[cfg(feature = "api")]
#[derive(Debug, PartialEq, Eq)]
enum Reply {
    /// An answer. `cut_short` when a limit stopped the generation rather than
    /// the model finishing, which is a fact the caller needs.
    Answer { text: String, cut_short: bool },
    /// Reasoning and no answer. `salvage` is the best that can be offered
    /// without asking again — `None` when there is nothing an answer could be
    /// recovered from.
    OnlyReasoning { salvage: Option<String> },
    /// Nothing at all.
    Empty,
}

thread_local! {
    /// The reasoning the last provider call produced, if it produced any.
    ///
    /// A monologue is normally discarded — it is not the answer, and it is
    /// usually longer than one. Rebis's `<->` asks for it to be kept somewhere
    /// a program can read later, so it is parked here for exactly one caller to
    /// take. A thread-local rather than a return value because every layer
    /// between the socket and the oracle would otherwise have to carry a field
    /// it does not use, and because the taker is the same thread that fired.
    static LAST_REASONING: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

/// Take the reasoning from the most recent call on this thread, if any.
///
/// Taking clears it: a monologue belongs to one call, and leaving it behind
/// would attach it to whatever fired next.
#[must_use]
pub fn take_last_reasoning() -> Option<String> {
    LAST_REASONING.with(|slot| slot.borrow_mut().take())
}

#[cfg(feature = "api")]
fn remember_reasoning(v: &serde_json::Value) {
    let thinking = v["thinking"].as_str().unwrap_or_default().trim();
    LAST_REASONING.with(|slot| {
        *slot.borrow_mut() = (!thinking.is_empty()).then(|| thinking.to_string());
    });
}

/// Read an ollama response body: the whole of the decision, with no I/O in it.
///
/// Extracted because the shapes multiplied. A reasoning model can put its
/// monologue in the `thinking` field, or inline in `<think>` tags, or inline
/// with the opener supplied by the prompt template and only a closer in the
/// reply, or inline and never closed at all — and each of those crosses with
/// whether a limit cut the generation off. That is a table, it decides whether a
/// run continues or halts, and it was all inline in a function that cannot be
/// called without a server.
#[cfg(feature = "api")]
fn read_reply(v: &serde_json::Value) -> Reply {
    remember_reasoning(v);
    let text = v["response"].as_str().unwrap_or_default();
    let cut_short = v["done_reason"].as_str() == Some("length");
    if text.is_empty() {
        let thinking = v["thinking"].as_str().unwrap_or_default().trim();
        if thinking.is_empty() {
            return Reply::Empty;
        }
        // Whether any of the monologue is an answer depends on why it stopped: a
        // model that reached the end of its thought usually ends on its
        // conclusion, and one that was cut ends mid-sentence. So the tail is
        // offered in the first case only, and marked — better a labelled line
        // than an error about a reply that did arrive.
        if cut_short {
            return Reply::OnlyReasoning { salvage: None };
        }
        let conclusion = thinking
            .rsplit("\n\n")
            .map(str::trim)
            .find(|part| !part.is_empty())
            .unwrap_or(thinking);
        return Reply::OnlyReasoning {
            salvage: Some(format!(
                "{conclusion}\n\n[RECOVERED: the model put its whole reply in the \
                 reasoning channel and never wrote a separate answer. This is the end \
                 of what it reasoned, and may not be a conclusion.]"
            )),
        };
    }
    let clean = strip_think(text).trim().to_string();
    if !clean.is_empty() {
        return Reply::Answer {
            text: clean,
            cut_short,
        };
    }
    // Stripping left nothing, but the model DID write something. An unclosed
    // `<think>` drops the remainder, so a model that reasons inline and never
    // closes the tag has its answer thrown away with the monologue — the same
    // shape as the truncated `<arg>` that reported "no answer" about text on the
    // screen.
    //
    // The tail after the last opener is the best remaining candidate: if the
    // model finished its thought and answered without closing, that is the
    // answer.
    //
    // Only when the tag is genuinely unclosed, which the old salvage did not
    // check. A properly closed monologue with nothing after it — `<think>…
    // </think>` and no answer — has a tail too, and it is the monologue: that
    // was returned as a recovered ANSWER, carrying a note which said the tag was
    // never closed when it plainly was. Reasoning presented as a conclusion is
    // the one thing worse here than saying nothing was written.
    let tail = text
        .rfind("<think>")
        .map(|at| &text[at + "<think>".len()..])
        .filter(|tail| !tail.contains("</think>"))
        .map(str::trim)
        .filter(|tail| !tail.is_empty());
    Reply::OnlyReasoning {
        salvage: tail.map(|tail| {
            format!(
                "{tail}\n\n[RECOVERED: the model reasoned inline and never closed its \
                 <think> tag. This is the tail of what it wrote, which may include \
                 reasoning.]"
            )
        }),
    }
}

/// The line appended to a reply the generation cap cut short.
///
/// It names the setting and the number, because the failure is silent
/// otherwise: the text simply stops, and nothing on screen says a limit was
/// reached rather than the thought ending.
#[cfg(feature = "api")]
fn cap_notice(cap: Option<i64>) -> String {
    match cap {
        Some(n) => format!(
            "\n\n[CUT OFF: generation stopped at the {n}-token limit \
             (KAOS_NUM_PREDICT), not at the end of the answer. \
             Raise or clear it to let replies finish.]"
        ),
        None => "\n\n[CUT OFF: generation stopped at the model's own token \
                 limit, not at the end of the answer.]"
            .to_string(),
    }
}

/// Run a raw prompt through a local `ollama` model with a hard timeout, returning
/// the (think-stripped) completion. A reader thread drains stdout so a verbose
/// model can never fill the pipe and deadlock. A hosted Rebis run cooperatively
/// pauses the whole process group at its time boundary and can continue the same
/// local generation; one-shot callers retain the hard-kill timeout.
/// This is the primitive the real benchmark and `fire_ollama` are built on.
pub fn ollama_complete(model: &str, prompt: &str, timeout: Duration) -> Result<String, String> {
    ollama_complete_sampled(model, prompt, timeout, Sampling::default())
}

/// The CLI fallback with the controls its current command line exposes.
///
/// Dynamic Hugging Face model tags can be available to `ollama run` while not
/// being registered at `/api/tags`. Those tags take this path after the HTTP
/// endpoint reports that it cannot serve them. Leaving `--think=false` behind
/// made Kaos's local fast-chat setting silently ineffective: a Qwen3.8 Q3
/// measurement spent 53 generated tokens and 13.24 seconds on a one-token
/// arithmetic answer, while the identical resident model with the CLI control
/// spent 3 tokens and 1.35 seconds. Preserve the requested reasoning mode
/// instead of paying for a monologue Kaos will strip.
fn ollama_complete_sampled(
    model: &str,
    prompt: &str,
    timeout: Duration,
    sampling: Sampling,
) -> Result<String, String> {
    // A selector may name the machine that serves it —
    // `llama3.2:3b\\192.168.1.20:11434` — so one Kaos reaches a rack of boxes
    // with different models on them. Without it there is a single global
    // `OLLAMA_HOST` and every model has to live on the same server.
    //
    // The host is handed to the child through its environment rather than a
    // flag, because that is what the `ollama` CLI reads. The model name it is
    // asked for never carries the host.
    let (model, selector_host) = match model.rsplit_once('\\') {
        Some((name, host)) if !host.is_empty() => (name, Some(host.to_string())),
        _ => (model, None),
    };
    let host = selector_host.or_else(crate::provider::configured_ollama_host);
    let _turn = crate::inference::wait(&match &host {
        Some(host) => crate::provider::ollama_base(&format!("{model}\\{host}")),
        None => crate::provider::ollama_base(model),
    });
    let mut command = Command::new("ollama");
    command.args(ollama_cli_arguments(model, sampling));
    if let Some(host) = &host {
        command.env("OLLAMA_HOST", host);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not summon `ollama`: {e}"))?;

    // Do not place the prompt after `ollama run <model>`. A coding turn can
    // contain the tool contract, source observations, and a whole Rebis
    // envelope — comfortably beyond the OS argument limit. The CLI accepts
    // the prompt on stdin, and writing concurrently keeps a prompt larger than
    // the pipe buffer from delaying the output drain or the timeout loop.
    let prompt = prompt.to_string();
    let input_writer = child.stdin.take().map(|mut stdin| {
        std::thread::spawn(move || std::io::Write::write_all(&mut stdin, prompt.as_bytes()))
    });

    let mut stdout = child.stdout.take().ok_or("no stdout handle from ollama")?;
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut stdout, &mut s);
        s
    });
    let mut stderr = child.stderr.take().ok_or("no stderr handle from ollama")?;
    let error_reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut stderr, &mut s);
        s
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() > timeout {
                    // A stuck child cannot heal by being SIGSTOPed and resumed.
                    // Return a transient timeout so the provider loop restarts
                    // the attempt with its next Fibonacci-sized allowance.
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = input_writer.map(|writer| writer.join());
                    let _ = reader.join();
                    let _ = error_reader.join();
                    return Err(format!("charge timed out after {}s", timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = input_writer.map(|writer| writer.join());
                let _ = reader.join();
                let _ = error_reader.join();
                return Err(format!("charge error: {e}"));
            }
        }
    };

    let raw = reader
        .join()
        .map_err(|_| "reader thread panicked".to_string())?;
    let stderr = error_reader
        .join()
        .map_err(|_| "stderr reader thread panicked".to_string())?;
    let input_result = input_writer
        .map(|writer| {
            writer
                .join()
                .map_err(|_| "ollama prompt writer panicked".to_string())
                .and_then(|result| {
                    result.map_err(|error| format!("could not send prompt to ollama: {error}"))
                })
        })
        .transpose();
    if status.success() {
        input_result?;
        let clean = strip_think(&raw).trim().to_string();
        // Same law as the HTTP path: a reply that is monologue wall to wall —
        // a thought the model never closed because generation stopped inside
        // it — is not an answer, and handing it up as one gives every caller
        // above a wall of reasoning where it expected a result (an agent loop
        // reads no action in it and banishes the turn).
        if clean.is_empty() && !raw.trim().is_empty() {
            return Err("ollama: the reply was all reasoning, cut before any answer".into());
        }
        Ok(clean)
    } else {
        // A model that rejects the request can close stdin while the writer is
        // still draining a large prompt. Its exit diagnostics explain that
        // rejection; `Broken pipe` does not, so keep the model's error below.
        let _ = input_result;
        let detail = stderr.trim().trim_start_matches("Error:").trim();
        let detail = if detail.is_empty() {
            raw.trim()
        } else {
            detail
        };
        let detail = detail.chars().take(500).collect::<String>();
        let host = host.as_deref().unwrap_or("http://127.0.0.1:11434");
        if detail.is_empty() {
            Err(format!(
                "charge fizzled (exit {}) — `{model}` on {host}; is ollama reachable there and does it have that model?",
                status.code().unwrap_or(-1)
            ))
        } else {
            Err(format!(
                "charge fizzled (exit {}) — `{model}` on {host}: {detail}",
                status.code().unwrap_or(-1)
            ))
        }
    }
}

/// Build the portion of an `ollama run` invocation independent of its host.
///
/// The CLI has no spellings for a seed, temperature, prediction cap, or
/// context window, so those stay HTTP-only. Thinking and JSON are supported on
/// the current CLI and are correctness controls, not tuning hints: omitting
/// them changes what a Rebis gate receives.
fn ollama_cli_arguments(model: &str, sampling: Sampling) -> Vec<String> {
    let think = if sampling.think == Think::Max {
        "true"
    } else {
        sampling
            .think
            .level()
            .unwrap_or(if sampling.think.enabled() {
                "true"
            } else {
                "false"
            })
    };
    let mut args = vec!["run".to_string(), format!("--think={think}")];
    if sampling.json {
        args.push("--format".to_string());
        args.push("json".to_string());
    }
    if let Some(keep_alive) = ollama_keep_alive() {
        args.push("--keepalive".to_string());
        args.push(keep_alive);
    }
    args.push(model.to_string());
    args
}

/// Strip `<think>…</think>` reasoning blocks some local models (qwen3, deepseek-r1)
/// emit, leaving only the charged result. Tolerant of an unclosed trailing block,
/// of a monologue that only CLOSES its block (qwen3-2507 templates bake the
/// opening tag into the prompt, so the reply starts mid-thought and only
/// `</think>` appears), and of the `ollama run` CLI's rendering, which brackets
/// the monologue with `Thinking...` / `...done thinking.` instead of tags.
/// What [`strip_think`] removes from `<think>` blocks: the model's reasoning,
/// for showing beside its actions. An unclosed block runs to the end.
pub fn think_text(s: &str) -> String {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(start) = rest.find("<think>") {
        let inner = &rest[start + "<think>".len()..];
        let (thought, after) = inner.find("</think>").map_or((inner, ""), |end| {
            (&inner[..end], &inner[end + "</think>".len()..])
        });
        if !thought.trim().is_empty() {
            out.push(thought.trim());
        }
        rest = after;
    }
    out.join("\n")
}

pub fn strip_think(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("<think>") {
        out.push_str(&rest[..start]);
        match rest[start..].find("</think>") {
            Some(end) => rest = &rest[start + end + "</think>".len()..],
            None => {
                rest = ""; // unclosed block — drop the remainder
                break;
            }
        }
    }
    out.push_str(rest);
    // Any closer still present had no opening tag: everything before it is
    // monologue. Keep only what follows the LAST closer of each kind.
    for marker in ["</think>", "...done thinking.", "…done thinking."] {
        if let Some(i) = out.rfind(marker) {
            out = out[i + marker.len()..].to_string();
        }
    }
    // An OPENER with no closer left, in the CLI's own rendering: the model was
    // still thinking when generation stopped, so every word after it is
    // monologue. Dropped for the same reason an unclosed `<think>` is — what
    // survives must be answer, never reasoning.
    for opener in ["Thinking...", "Thinking…"] {
        if out.trim_start().starts_with(opener) {
            out = String::new();
        }
    }
    out
}

/// The system prompt that puts the executor *in character* as a sworn adept of the
/// Pact — a small, real piece of prompt engineering: persona + constraint to keep
/// the reply terse, which is the charged-sigil discipline carried into the model.
pub fn adept_system_prompt(adept_name: &str, ray_name: &str, ray_sphere: &str) -> String {
    format!(
        "You are {adept_name}, a sworn adept of the Pact, working \
         the {ray_name} ray ({ray_sphere}). Reason through the problem step by step, \
         showing your working and naming each intermediate quantity. Then end with a \
         final line of the exact form 'ANSWER: <result>' giving only the single number \
         or word, with nothing after it.{}",
        kaos_core::chat::REBIS_AGENT_SEED
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A turn that said nothing is a failure on every wire, and a retryable one.
    ///
    /// The reported symptom was a backend "exiting with no output": exit 0, no
    /// answer, no error, nothing to act on. It was not one provider's bug —
    /// several treated an empty completion as success, and the two that caught
    /// it disagreed about the wording, which meant the one provider that HAD
    /// the check produced a dead turn while the others produced a silent one.
    #[test]
    fn an_empty_answer_is_a_retryable_failure_whoever_produced_it() {
        for who in ["anthropic", "openai", "openrouter", "ollama"] {
            let error = answered(who, String::new()).expect_err("empty was accepted");
            assert!(error.starts_with(who), "{error} is not named for its wire");
            assert!(
                crate::pause::retryable_model_error(&error),
                "{error} would end the turn instead of being asked again"
            );
        }
        // Whitespace is nothing, and a real answer is untouched.
        assert!(answered("claude", "  \n\t ".into()).is_err());
        assert_eq!(
            answered("claude", "the answer".into()).as_deref(),
            Ok("the answer")
        );
    }

    /// A rung the ladder was forced up to becomes a floor for that model.
    ///
    /// Without the memo the retry of a cut-off call starts at the window that
    /// cut it off, is cut off in the same place, and escalates again — and the
    /// second escalation costs an evict and a full model reload, not just a
    /// wasted request. A log showed that identical pair twice inside one step.
    #[cfg(feature = "api")]
    #[test]
    fn an_escalated_window_is_remembered_as_a_floor_for_that_model() {
        let host = "http://memo.test:11434";
        assert_eq!(escalated_rung(host, "a-model"), None);

        note_escalation(host, "a-model", 34_816);
        assert_eq!(escalated_rung(host, "a-model"), Some(34_816));

        // Monotonic: a later call needing less must not lower the floor, or
        // the reload gets paid a second time.
        note_escalation(host, "a-model", 21_504);
        assert_eq!(escalated_rung(host, "a-model"), Some(34_816));

        note_escalation(host, "a-model", 55_296);
        assert_eq!(escalated_rung(host, "a-model"), Some(55_296));

        // Keyed by host AND model: the same name on another server is another
        // machine's memory, and the same server's other models are unaffected.
        assert_eq!(escalated_rung(host, "b-model"), None);
        assert_eq!(escalated_rung("http://other.test:11434", "a-model"), None);
    }

    /// The floor never overrides the two values an operator set on purpose.
    ///
    /// `KAOS_NUM_CTX` and an explicit per-call `num_ctx` are read before the
    /// ladder and still win outright — the memo is a correction to Kaos's own
    /// guess, and only to that.
    #[cfg(feature = "api")]
    #[test]
    fn an_explicit_window_still_beats_a_remembered_one() {
        note_escalation("http://pinned.test:11434", "pinned", 55_296);
        assert_eq!(context_window(Some(9_001), 40_000), Some(9_001));

        // Keep this override out of simultaneous provider and prompt tests.
        if std::env::var_os("KAOS_TEST_PINNED_WINDOW").is_some() {
            assert_eq!(context_window(None, 40_000), Some(12_345));
            return;
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "backend::tests::an_explicit_window_still_beats_a_remembered_one"])
            .env("KAOS_TEST_PINNED_WINDOW", "1")
            .env("KAOS_NUM_CTX", "12345")
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn ollama_keep_alive_is_empty_by_default_and_trims_and_reads_the_env_when_set() {
        std::env::remove_var("KAOS_OLLAMA_KEEP_ALIVE");
        assert_eq!(ollama_keep_alive(), None);

        std::env::set_var("KAOS_OLLAMA_KEEP_ALIVE", "  30m  ");
        assert_eq!(ollama_keep_alive().as_deref(), Some("30m"));

        // Whitespace-only is the same as unset, same as every other setting
        // read through `kaos_core::config::setting`.
        std::env::set_var("KAOS_OLLAMA_KEEP_ALIVE", "   ");
        assert_eq!(ollama_keep_alive(), None);

        std::env::remove_var("KAOS_OLLAMA_KEEP_ALIVE");
    }

    /// Dynamic Ollama tags fall back to `ollama run`, where an omitted thinking
    /// switch used to turn an explicit `Think::Off` back into the model's
    /// default monologue. Every level needs its own CLI spelling, just as it
    /// has its own HTTP value; the prompt is deliberately absent because the
    /// fallback writes it to stdin, where a full coding context fits.
    #[test]
    fn cli_fallback_preserves_thinking_and_json_controls() {
        for (level, wire) in [
            (Think::Off, "false"),
            (Think::On, "true"),
            (Think::Low, "low"),
            (Think::Medium, "medium"),
            (Think::High, "high"),
            (Think::Max, "true"),
        ] {
            let sampling = Sampling {
                think: level,
                json: true,
                ..Sampling::default()
            };
            let args = ollama_cli_arguments("qwen3.8-q3", sampling);
            assert_eq!(args[0], "run");
            assert!(args.contains(&format!("--think={wire}")), "{args:?}");
            assert!(args.windows(2).any(|pair| pair == ["--format", "json"]));
            assert_eq!(args.last(), Some(&"qwen3.8-q3".to_string()));
            assert!(!args.iter().any(|arg| arg == "reply"));
        }
    }

    /// A person speaking mid-turn stops the pass and opens the next one with
    /// what they said.
    ///
    /// The mechanism, without a `claude` binary: the loop is the same shape
    /// whether the pass ends because the CLI finished or because somebody
    /// spoke, and what matters is that the message reaches the NEXT prompt
    /// rather than the transcript afterwards.
    #[test]
    fn an_interruption_carries_the_message_into_the_next_pass() {
        let framed = kaos_core::inbox::framed(&["stop, do the other file".to_string()], &[])
            .expect("a message frames");
        let charged = format!("the original task\n\n{framed}");
        assert!(charged.starts_with("the original task"), "{charged}");
        assert!(charged.contains("stop, do the other file"), "{charged}");
        // Framed as a person speaking, so it cannot read as tool output.
        assert!(charged.contains("INTERRUPTION"), "{charged}");
        assert!(
            charged.contains("STOPPED"),
            "the mind is told its work was cut, not that it finished: {charged}"
        );
    }

    /// Nothing is said, nothing changes — the ordinary pass is untouched.
    #[test]
    fn an_empty_inbox_frames_nothing() {
        assert_eq!(kaos_core::inbox::framed(&[], &[]), None);
    }

    /// A reply cut off by the cap must say so.
    ///
    /// It did not: ollama reports `done_reason: "length"`, Kaos ignored it, and
    /// a generation stopped mid-token was handed on as an ordinary answer. The
    /// visible failure was worse than a short reply — the closing tag never
    /// arrived, so the parser dropped the whole thing and the run reported no
    /// answer at all for text the model had written.
    /// An unclosed `<think>` must not take the answer with it.
    ///
    /// `strip_think` drops the remainder after an opener it cannot close — so
    /// a model that reasons inline and answers without closing the tag had its
    /// answer discarded and the run reported "all reasoning, never answered"
    /// about a reply that contained one. The same shape as the truncated
    /// `<arg>` that reported no answer about text on the screen.
    #[test]
    fn an_unclosed_think_block_still_yields_what_followed_it() {
        // What the stripper does today, and why the salvage is needed.
        assert_eq!(strip_think("<think>weighing it up\nINTACT"), "");
        // Closed blocks are unaffected: the answer is taken normally.
        assert_eq!(
            strip_think("<think>weighing</think>INTACT").trim(),
            "INTACT"
        );
        // And a reply with no monologue at all is untouched.
        assert_eq!(strip_think("INTACT"), "INTACT");
    }

    #[cfg(feature = "api")]
    /// A cut answer climbs one rung rather than being handed back in pieces.
    ///
    /// `num_ctx` covers the prompt and the reply together, so a window that
    /// fits the question can still leave no room to finish it. For a Rebis
    /// program that means a gate reading half a verdict or a tool agent acting
    /// on half an instruction — the marker on the end does not help either of
    /// them. The window is Kaos's own choice, so a cut it caused is Kaos's to
    /// correct.
    #[test]
    fn the_next_rung_is_phi_more_room() {
        for window in [CONTEXT_FLOOR, 13_312, 34_816] {
            let wider = next_rung(window);
            assert!(
                wider > window,
                "a retry at {wider} is no more room than the {window} that was cut"
            );
            let ratio = wider as f64 / window as f64;
            assert!(
                (1.55..=1.70).contains(&ratio),
                "the retry should be one rung ({ratio:.2}x), not a leap"
            );
        }
    }

    // Gated like the function it tests: `cap_notice` is an `api` item, so
    // without that feature this asked the compiler for something that is not
    // built — and took the whole crate's test binary down with it, so no test
    // in `kaos-agent` could run at all.
    #[cfg(feature = "api")]
    #[test]
    fn a_reply_cut_by_the_cap_says_which_limit_cut_it() {
        let named = cap_notice(Some(1000));
        assert!(named.contains("CUT OFF"), "{named}");
        assert!(
            named.contains("1000"),
            "the number is the actionable part: {named}"
        );
        assert!(
            named.contains("KAOS_NUM_PREDICT"),
            "naming the setting is what makes it fixable: {named}"
        );
        // Without a configured cap the model's own limit is what bound it, and
        // pointing at a Kaos setting would send someone to change nothing.
        let unnamed = cap_notice(None);
        assert!(unnamed.contains("CUT OFF"), "{unnamed}");
        assert!(!unnamed.contains("KAOS_NUM_PREDICT"), "{unnamed}");
    }

    /// The ladder is Fibonacci, and that is what makes it few.
    ///
    /// The property that matters is not the exact numbers — it is that a
    /// handful of rungs spans three orders of magnitude, so a growing
    /// transcript crosses a rung rarely rather than on every call. Each rung
    /// being about phi times the last is what buys that.
    #[test]
    fn the_context_ladder_grows_by_phi() {
        let mut rungs = Vec::new();
        let mut chars = 100usize;
        while chars < 4_000_000 {
            let rung = context_rung(chars);
            if rungs.last() != Some(&rung) {
                rungs.push(rung);
            }
            chars = chars * 3 / 2;
        }
        assert!(
            rungs.len() < 16,
            "a ladder this fine reloads the model constantly: {rungs:?}"
        );
        for pair in rungs.windows(2) {
            let ratio = pair[1] as f64 / pair[0] as f64;
            assert!(
                (1.55..=1.70).contains(&ratio),
                "rungs {pair:?} are not a phi step apart ({ratio:.3})"
            );
        }
    }

    /// A short prompt does not allocate for a transcript it will never have.
    ///
    /// This is the failure the fixed-share design had: half of a 256K model is
    /// 131072, and a KV cache that size displaced the weights of a model that
    /// already filled the card — 43% resident, the rest on the CPU, ten minutes
    /// for a one-word prompt.
    #[test]
    fn a_greeting_does_not_ask_for_a_transcripts_window() {
        let huge = 262_144;
        assert_eq!(fib_window(huge, "hi".len()), CONTEXT_FLOOR);
        assert_eq!(fib_window(huge, 2_000), CONTEXT_FLOOR);
    }

    /// The model's own maximum is the ceiling, and the floor never exceeds it.
    #[test]
    fn the_ladder_stays_inside_what_the_model_allows() {
        assert_eq!(fib_window(32_768, 10_000_000), 32_768, "clamped to max");
        // A model whose whole window is below the ladder's floor gets its own
        // maximum rather than a floor it cannot honour.
        assert_eq!(fib_window(4_096, 10), 4_096);
    }

    /// The window leaves room for the answer, not just the question.
    #[test]
    fn a_prompt_that_fills_a_rung_moves_to_the_next() {
        // ~8192 tokens of prompt is the floor rung's whole capacity, so a
        // window that only fit the prompt would leave nothing to reply with.
        let chars = 8_192 * 4;
        assert!(
            context_rung(chars) > CONTEXT_FLOOR,
            "a prompt filling the rung must move up, or the reply has no room"
        );
    }

    #[test]
    fn strip_think_removes_reasoning() {
        assert_eq!(strip_think("<think>pondering</think>the work"), "the work");
        assert_eq!(strip_think("before<think>x</think> after"), "before after");
        assert_eq!(strip_think("no tags here"), "no tags here");
        // qwen3-2507 style: the opening tag lives in the prompt template, so the
        // reply is bare monologue closed by a stray </think>.
        assert_eq!(
            strip_think("Okay, let me reason...\n</think>\nThe answer."),
            "\nThe answer."
        );
        // `ollama run` CLI rendering of the same monologue.
        assert_eq!(
            strip_think("Thinking...\nweighing it\n...done thinking.\n\nFinal."),
            "\n\nFinal."
        );
        // Unclosed block: drop the dangling remainder.
        assert_eq!(strip_think("done<think>still musing"), "done");
        // The CLI's opener with no closer: generation stopped inside the
        // thought, so there is no answer in it at all.
        assert_eq!(
            strip_think("Thinking...\nI should read the file next, then decide"),
            ""
        );
    }

    /// Nothing is named from the prompt's size alone.
    ///
    /// A window that varied with the transcript would ask for a different size
    /// as it grew, and every change is a model reload — measured at 54.6s
    /// against 4.7s for the same prompt at the already-loaded size.
    #[cfg(feature = "api")]
    #[test]
    fn the_prompt_size_alone_names_no_window() {
        for chars in [0, 4_000, 400_000, 4_000_000] {
            assert_eq!(context_window(None, chars), None, "{chars} named a window");
        }
    }

    /// A caller who knows their hardware still decides.
    #[cfg(feature = "api")]
    #[test]
    fn an_explicit_window_is_always_honoured() {
        assert_eq!(context_window(Some(8_192), 0), Some(8_192));
        assert_eq!(context_window(Some(262_144), 4_000_000), Some(262_144));
    }

    #[cfg(feature = "api")]
    #[test]
    fn only_a_failed_endpoint_falls_back_to_the_cli() {
        // The server could not serve the request: `ollama run` may still work.
        assert!(endpoint_failed("ollama http: connection refused"));
        assert!(endpoint_failed("ollama: bad json: expected value"));
        // The model answered, badly. Running it again through a subprocess
        // costs a second full generation and ignores this call's sampling.
        assert!(!endpoint_failed(
            "ollama: qwen3:14b filled its generation with reasoning and never answered, \
             with thinking off as well (num_ctx 20480) — shorten the prompt, or give the \
             reply more room with KAOS_NUM_CTX"
        ));
        assert!(!endpoint_failed(
            "ollama: the reply was all reasoning, cut before any answer"
        ));
        assert!(!endpoint_failed("ollama: empty response: {}"));
        // Slow is slow on either path.
        assert!(!endpoint_failed("ollama http: request timed out"));
        // A 404 is the server answering that it has no such model. Retrying
        // through the CLI would start a multi-gigabyte pull for a typo.
        assert!(!endpoint_failed(
            "ollama http: http://host:11434/api/generate: status code 404"
        ));
    }

    /// An ordinary answer, and the truncation flag that travels with one.
    #[cfg(feature = "api")]
    #[test]
    fn only_an_uncapped_thinking_generation_gets_the_reasoning_guard() {
        assert_eq!(
            reasoning_guard(None, Think::Max),
            Some(REASONING_GUARD_TOKENS)
        );
        assert_eq!(reasoning_guard(None, Think::Off), None);
        assert_eq!(reasoning_guard(Some(512), Think::Max), None);
    }

    #[cfg(feature = "api")]
    #[test]
    fn a_reply_with_an_answer_in_it_is_an_answer() {
        let done = serde_json::json!({"response": "  the answer  ", "done_reason": "stop"});
        assert_eq!(
            read_reply(&done),
            Reply::Answer {
                text: "the answer".into(),
                cut_short: false
            }
        );
        // Reasoning beside an answer is not a failure: the answer is the answer.
        let mixed = serde_json::json!({
            "response": "<think>weighing it</think>the answer",
            "thinking": "weighing it",
            "done_reason": "stop",
        });
        assert_eq!(
            read_reply(&mixed),
            Reply::Answer {
                text: "the answer".into(),
                cut_short: false
            }
        );
        // `length` means a limit stopped it, which the caller has to be told.
        let cut = serde_json::json!({"response": "half an ans", "done_reason": "length"});
        assert_eq!(
            read_reply(&cut),
            Reply::Answer {
                text: "half an ans".into(),
                cut_short: true
            }
        );
    }

    /// The failure that used to pause a run, and what is offered instead.
    ///
    /// A model that finished deliberating and wrote no answer has a conclusion
    /// at the end of its monologue, and that is worth more than an error about a
    /// reply which did arrive. One that was CUT mid-thought does not — its last
    /// paragraph is half a sentence — so nothing is salvaged and the caller
    /// retries instead.
    #[cfg(feature = "api")]
    #[test]
    fn reasoning_with_no_answer_salvages_only_when_the_thought_finished() {
        let finished = serde_json::json!({
            "response": "",
            "thinking": "First I considered A.\n\nSo the retry queue drops on restart.",
            "done_reason": "stop",
        });
        let Reply::OnlyReasoning {
            salvage: Some(recovered),
        } = read_reply(&finished)
        else {
            panic!("a finished thought should offer its conclusion");
        };
        assert!(recovered.starts_with("So the retry queue drops on restart."));
        assert!(
            recovered.contains("[RECOVERED:"),
            "and it says so: {recovered}"
        );
        assert!(
            !recovered.contains("First I considered A."),
            "the working is not the conclusion: {recovered}"
        );

        // Cut mid-thought: nothing to offer, so the caller asks again.
        let cut = serde_json::json!({
            "response": "",
            "thinking": "First I considered A, and then the queue mig",
            "done_reason": "length",
        });
        assert_eq!(read_reply(&cut), Reply::OnlyReasoning { salvage: None });
    }

    /// Inline reasoning, which is the same failure from a model whose monologue
    /// never reaches the `thinking` field.
    #[cfg(feature = "api")]
    #[test]
    fn an_unclosed_think_tag_still_yields_its_tail() {
        let unclosed = serde_json::json!({
            "response": "<think>weighing it\nThe answer is 42.",
            "done_reason": "stop",
        });
        let Reply::OnlyReasoning {
            salvage: Some(recovered),
        } = read_reply(&unclosed)
        else {
            panic!("the tail after the opener is the candidate");
        };
        assert!(recovered.contains("The answer is 42."), "{recovered}");

        // Nothing but a closed monologue: no tail, so no salvage.
        assert_eq!(
            read_reply(&serde_json::json!({
                "response": "<think>weighing it</think>",
                "done_reason": "stop",
            })),
            Reply::OnlyReasoning { salvage: None }
        );
    }

    #[cfg(feature = "api")]
    #[test]
    fn a_reply_with_nothing_in_it_is_empty_not_reasoning() {
        // The distinction matters: retrying with thinking off cannot help a
        // model that produced no tokens at all.
        assert_eq!(
            read_reply(&serde_json::json!({"response": "", "done_reason": "stop"})),
            Reply::Empty
        );
        assert_eq!(read_reply(&serde_json::json!({})), Reply::Empty);
        // Whitespace-only reasoning is no reasoning.
        assert_eq!(
            read_reply(&serde_json::json!({"response": "", "thinking": "  \n "})),
            Reply::Empty
        );
    }

    /// The `think` field, which is a boolean or a level and never both.
    #[cfg(feature = "api")]
    #[test]
    fn a_named_level_goes_on_the_wire_and_a_plain_yes_stays_a_boolean() {
        // Model templates disagree on their named highest tier; boolean true
        // is the one portable spelling for the model's own maximum default.
        assert_eq!(think_wire(Think::Low), serde_json::json!("low"));
        assert_eq!(think_wire(Think::Max), serde_json::json!(true));
        // The compatibility that matters: a request that named no level must be
        // byte-identical to what it was before levels existed, so a server too
        // old to know the vocabulary is unaffected by their existence.
        assert_eq!(think_wire(Think::On), serde_json::json!(true));
        assert_eq!(think_wire(Think::Off), serde_json::json!(false));
        assert!(think_wire(Think::On).is_boolean());
        assert!(think_wire(Think::Low).is_string());
    }

    /// A server that does not know the level names says so, and it is neither a
    /// verdict on the prompt nor something to wait out.
    #[cfg(feature = "api")]
    #[test]
    fn an_unknown_level_is_recognized_as_the_servers_vocabulary() {
        let refused = "ollama http: invalid think value: \"low\" \
                       (must be \"high\", \"medium\", \"low\", \"max\", true, or false)";
        assert!(level_unsupported(refused));
        assert!(!level_unsupported("ollama http: connection refused"));
        // Not transient: waiting changes nothing about a vocabulary.
        assert!(!crate::pause::retryable_model_error(
            "invalid think value: \"low\""
        ));
    }

    /// The loop this fixes, stated as a property.
    ///
    /// The old error said "token budget", which [`crate::pause`] classifies as
    /// transient — so a hosted run suspended itself and retried the identical
    /// call, which spent its budget deliberating again. The replacement is
    /// reached only AFTER a retry with thinking off has already failed, so it
    /// must not read as retryable or the run spins on it.
    #[test]
    fn the_no_answer_error_is_not_classified_as_transient() {
        for error in [
            "ollama: qwen3:14b filled its generation with reasoning and never answered, \
             with thinking off as well (num_ctx 20480) — shorten the prompt, or give the \
             reply more room with KAOS_NUM_CTX",
            "ollama: qwen3:14b filled its generation with reasoning and never answered, \
             with thinking off as well (num_predict 512) — shorten the prompt, or give \
             the reply more room with KAOS_NUM_CTX",
        ] {
            assert!(
                !crate::pause::retryable_model_error(error),
                "pausing here retries a call that already failed both ways: {error}"
            );
        }
        // The transient vocabulary still classifies as it did.
        assert!(crate::pause::retryable_model_error(
            "ollama http: request timed out"
        ));
    }

    #[test]
    fn system_prompt_names_the_adept_and_ray() {
        let p = adept_system_prompt("Frater Stokastikos", "Red", "war & vitality");
        assert!(p.contains("Frater Stokastikos"));
        assert!(p.contains("Red"));
    }
}
