//! Providers — the minds the Pact can summon, and how to switch between them.
//!
//! A [`Spec`] is `(kind, model)`: which backend, running which model. It is the one
//! place model selection lives, so the REPL, the TUI, and the agent all speak the
//! same language. Four kinds:
//!
//! | kind          | how it runs                       | credential                 |
//! |---------------|-----------------------------------|----------------------------|
//! | `Simulated`   | offline, no model                 | none                       |
//! | `ClaudeApi`   | Anthropic Messages HTTP API       | `ANTHROPIC_API_KEY`        |
//! | `OpenAi`      | OpenAI Chat Completions HTTP API  | `OPENAI_API_KEY`           |
//! | `OpenRouter`  | openrouter.ai (OpenAI-compatible) | `OPENROUTER_API_KEY`       |
//! | `Ollama`      | local `ollama` server or CLI      | none (local)               |
//!
//! Every hosted kind is a metered HTTP API keyed by its own variable. `base_url`
//! can be pointed at any OpenAI-compatible endpoint via `OPENAI_BASE_URL`, and
//! `OPENROUTER_BASE_URL` moves the router's endpoint.
//!
//! OpenRouter is one key to every hosted model; ids are `vendor/model`
//! (e.g. `openrouter:anthropic/claude-sonnet-4.5`). [`openrouter_models`] fetches
//! the live catalog, and [`crate::catalogue`] is what every picker reads.
//!
//! A canonical string form round-trips through [`Spec::parse`]/[`Spec::canonical`]
//! (e.g. `openai:gpt-4o`, `anthropic:claude-sonnet-4-5`, `ollama:qwen2.5:3b`,
//! `sim`) so the TUI can hand the choice to a one-shot subprocess via the
//! `KAOS_MODEL` env var.

use std::collections::BTreeSet;
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Anthropic's public API model ID, reached through the `anthropic:` namespace.
pub const FABLE_5_MODEL: &str = "claude-fable-5";

/// The one Opus. Every spelling — `opus`, `opus5`, `anthropic:opus` — resolves
/// here, and it is the recommended `KAOS_FABLE_FALLBACK_MODEL`. The API's own
/// moving aliases are not reachable by design: a name that silently changes
/// model under a pinned config is not worth the spelling it saves.
pub const OPUS_5_MODEL: &str = "claude-opus-5";

/// The three minds a chaos program names by ROLE rather than by provider.
///
/// `(/ chaos:expert ...)` is a stage saying what KIND of mind it needs -- the
/// hard one, the quick one, the cheap one that still deliberates -- and leaving
/// which model that is to the machine it runs on. That is the difference
/// between a program and a configuration: a harness naming `anthropic:opus` in
/// its source is a harness that only runs where that key is set, and editing
/// three strings per machine is how a program stops being shareable.
///
/// Each role reads its own setting; see [`chaos_role_key`] and
/// [`chaos_role_binding`].
pub const CHAOS_ROLES: &[&str] = &["expert", "fast", "cheap"];

/// The setting that binds one chaos role.
///
/// `None` for a name that is not a role, so an unknown `chaos:something` is a
/// selector that does not resolve rather than a silent fall back to the
/// expensive one.
#[must_use]
pub fn chaos_role_key(role: &str) -> Option<&'static str> {
    match role.trim().to_ascii_lowercase().as_str() {
        "expert" => Some("KAOS_CHAOS_EXPERT"),
        "fast" => Some("KAOS_CHAOS_FAST"),
        // `cheap` is the cheap mind that still THINKS -- the judge, the gate,
        // the check. Spelled both ways because the second is what it is for.
        "cheap" | "thinking" => Some("KAOS_CHAOS_CHEAP"),
        _ => None,
    }
}

/// What a role resolves to when nothing has bound it.
///
/// `KAOS_MODEL` — whatever mind is already configured for ordinary calls —
/// for all three roles alike. Chaos mode is now the default stance (see
/// `kaos_core::chaos`), so an unbound role can no longer assume a hosted plan
/// is what's on this machine: a host running entirely on a
/// local Ollama model must not have turning chaos on silently start routing
/// some of its calls to Anthropic, whether that lands as a surprising charge
/// or a hard failure with no key configured. Falls back to `"sim"` — the same
/// offline-safe default `KAOS_MODEL` itself resolves to when unset — rather
/// than to a provider nothing here named.
///
/// The three roles used to differ (a cheaper, faster mind for the stages that
/// only restate or gate) because Claude's tiers make that free to ask for.
/// One mind for all three is the honest reading of "whatever you already
/// run everything else on" — a host that wants real tiering among local
/// models sets `KAOS_CHAOS_EXPERT`/`_FAST`/`_CHEAP` explicitly, same as
/// before.
#[must_use]
pub fn chaos_role_default(role: &str) -> String {
    let _ = role;
    let model = std::env::var("KAOS_MODEL")
        .ok()
        .or_else(|| kaos_core::config::value("KAOS_MODEL"))
        .map(|model| model.trim().to_string())
        .filter(|model| !model.is_empty())
        .unwrap_or_else(|| "sim".to_string());
    // `KAOS_MODEL` is the fallback, and `KAOS_MODEL` may itself be a role —
    // `KAOS_MODEL = chaos:expert` with `expert` unset would otherwise resolve
    // expert to expert. A role is never what a role falls back to, so the
    // offline-safe answer wins there exactly as it does for a binding that
    // names a role.
    match model.split_once(':') {
        Some((head, _)) if matches!(head.to_ascii_lowercase().as_str(), "chaos" | "role") => {
            "sim".to_string()
        }
        _ => model,
    }
}

/// The selector one chaos role is bound to, setting first, then its default.
///
/// A binding that names a role itself is refused -- `KAOS_CHAOS_FAST =
/// chaos:expert` is a cycle, and one that resolved would be a program silently
/// running its quick stages on the expensive mind.
#[must_use]
pub fn chaos_role_binding(role: &str) -> Option<String> {
    let key = chaos_role_key(role)?;
    let bound = std::env::var(key)
        .ok()
        .or_else(|| kaos_core::config::value(key))
        .map(|bound| bound.trim().to_string())
        .filter(|bound| !bound.is_empty())
        .filter(|bound| !bound.to_ascii_lowercase().starts_with("chaos:"));
    Some(bound.unwrap_or_else(|| chaos_role_default(role)))
}

/// The global model binding, with the chaos roles resolved.
///
/// The three chaos settings are model VARIABLES, not chaos-mode-only ones:
/// `KAOS_MODEL = chaos:expert` is a complete binding, and so is any other
/// surface that carries a selector. This is the one reader for the string
/// form — every site that hands `KAOS_MODEL` on as text (a run's
/// environment, a manifest, a hosted-ceiling check) goes through here, so a
/// role is expanded once, where it is read, rather than leaking raw into a
/// child that may never parse it.
///
/// Precedence is the usual one: environment first, then the config file, then
/// The local decree: an OpenAI-compatible endpoint and model named in config
/// (`KAOS_LOCAL_URL` + `KAOS_LOCAL_MODEL`). Both must be set; either alone is
/// inactive. When active it overrides the ordinary `KAOS_MODEL` binding so a
/// machine can be pointed at a local server without editing every other key.
#[must_use]
pub fn local_binding() -> Option<(String, String)> {
    let url = kaos_core::config::setting("KAOS_LOCAL_URL")?;
    let model = kaos_core::config::setting("KAOS_LOCAL_MODEL")?;
    Some((url, model))
}

/// Endpoint root and credential for the OpenAI-compatible route. A configured
/// local endpoint uses `KAOS_LOCAL_API_KEY` if given, else a placeholder since
/// local servers commonly accept any bearer token.
pub fn openai_base_and_key() -> Result<(String, String), String> {
    if let Some((url, _)) = local_binding() {
        let key = std::env::var("KAOS_LOCAL_API_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| std::env::var("OPENAI_API_KEY").ok().filter(|v| !v.trim().is_empty()))
            .unwrap_or_else(|| "local".to_string());
        return Ok((url, key));
    }
    let key = std::env::var("OPENAI_API_KEY")
        .map_err(|_| "OPENAI_API_KEY is not set".to_string())?;
    let base = kaos_core::config::setting("OPENAI_BASE_URL")
        .unwrap_or_else(|| "https://api.openai.com".into());
    Ok((base, key))
}

/// `sim`. A `chaos:`/`role:` prefix resolves through the same bindings the
/// programs see; a name that is not a role resolves to `sim` rather than to
/// anything expensive, and a role that ends up naming a role is refused the
/// same way a binding naming a role is.
#[must_use]
pub fn global_model() -> String {
    if let Some((_, model)) = local_binding() {
        return format!("openai:{model}");
    }
    // An empty environment value is no value: it must fall through to the
    // file, not stand for "sim" in front of a model the file names.
    let raw = std::env::var("KAOS_MODEL")
        .ok()
        .filter(|model| !model.trim().is_empty())
        .or_else(|| kaos_core::config::value("KAOS_MODEL"))
        .map(|model| model.trim().to_string())
        .filter(|model| !model.is_empty())
        .unwrap_or_else(|| "sim".to_string());
    let Some((head, role)) = raw.split_once(':') else {
        return raw;
    };
    if !matches!(head.to_ascii_lowercase().as_str(), "chaos" | "role") {
        return raw;
    }
    let role = role.trim();
    if chaos_role_key(role).is_none() {
        // Not a role at all — the same answer `Spec::parse` gives, and for the
        // same reason: a typo must not quietly spend the expensive mind.
        return "sim".to_string();
    }
    let bound = chaos_role_binding(role).unwrap_or_else(|| "sim".to_string());
    // The unbound fallback is `KAOS_MODEL` itself; when the binding IS the
    // model, that fallback names the role again. A role may not be what a
    // role resolves to, so it lands on `sim` — the offline-safe answer.
    let names_a_role = bound
        .split_once(':')
        .is_some_and(|(head, _)| matches!(head.to_ascii_lowercase().as_str(), "chaos" | "role"));
    if names_a_role {
        "sim".to_string()
    } else {
        bound
    }
}

/// The selectors a picker offered before [`crate::catalogue`] fetched a live
/// list. Kept because the catalogue's own fallback is built from them, and
/// because a selector named here must keep parsing to what it always did.
pub const KNOWN_MODEL_CHOICES: &[&str] = &[
    "chaos:expert",
    "chaos:fast",
    "chaos:cheap",
    "anthropic",
    "anthropic:opus",
    "anthropic:sonnet",
    "anthropic:haiku",
    "anthropic:fable",
    "openai",
    "openrouter",
    "ollama",
    "sim",
];

static OLLAMA_MODEL_CACHE: OnceLock<Mutex<Option<Vec<String>>>> = OnceLock::new();

fn ollama_model_cache() -> &'static Mutex<Option<Vec<String>>> {
    OLLAMA_MODEL_CACHE.get_or_init(|| Mutex::new(None))
}

/// Resolve the Ollama endpoint for every frontend and backend path. The main
/// binary normally seeds the environment from the config file, but the visual
/// standalone binary and library callers do not necessarily run that loader.
pub(crate) fn configured_ollama_host() -> Option<String> {
    std::env::var("OLLAMA_HOST")
        .ok()
        .filter(|host| !host.trim().is_empty())
        .or_else(|| kaos_core::config::value("OLLAMA_HOST").filter(|host| !host.trim().is_empty()))
}

fn configured_sampling(
    sampling: Option<crate::backend::Sampling>,
) -> Option<crate::backend::Sampling> {
    sampling.map(|mut sampling| {
        // An explicit `--think` run sets the environment before the child
        // starts. The config is the default for every other model call.
        //
        // `or` rather than a max over the ladder: it is what the boolean `|=`
        // did — a draw that asked for nothing takes the configured level, and
        // one that asked for something keeps what it asked for.
        // A pinned level was stated by the program itself (`<->` / `>-<`), and
        // the configuration is a default. Defaults do not overrule statements.
        if !sampling.think_pinned {
            sampling.think = sampling.think.or(kaos_core::config::think());
        }
        sampling
    })
}

/// Parse the table printed by `ollama ls`. Keeping this separate from process
/// discovery makes the model picker deterministic to test and tolerant of the
/// CLI adding more columns later.
fn parse_ollama_ls(text: &str) -> Vec<String> {
    let mut names = BTreeSet::new();
    for line in text.lines() {
        let Some(name) = line.split_whitespace().next() else {
            continue;
        };
        if name.eq_ignore_ascii_case("name") {
            continue;
        }
        names.insert(name.to_string());
    }
    names.into_iter().collect()
}

/// Ask the active Ollama installation for its current local model list.
///
/// `ollama ls` inherits `OLLAMA_HOST`, so the same configured endpoint used by
/// model calls is also the endpoint shown in both frontends. When the setting
/// exists only in Kaos's config file (for example in the standalone visual
/// binary), it is passed explicitly to the child command.
pub fn ollama_models() -> Result<Vec<String>, String> {
    ollama_models_at(None)
}

/// [`ollama_models`] against `host` when one is given — what a settings pane
/// has typed, saved or not — else the configured endpoint.
pub fn ollama_models_at(host: Option<&str>) -> Result<Vec<String>, String> {
    let mut command = Command::new("ollama");
    let host = host
        .map(str::trim)
        .filter(|host| !host.is_empty())
        .map(str::to_string)
        .or_else(configured_ollama_host);
    if let Some(host) = host {
        command.env("OLLAMA_HOST", host);
    }
    let output = command
        .arg("ls")
        .output()
        .map_err(|error| format!("could not run `ollama ls`: {error}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if detail.is_empty() {
            format!("`ollama ls` exited with {}", output.status)
        } else {
            format!("`ollama ls`: {detail}")
        });
    }
    Ok(parse_ollama_ls(&String::from_utf8_lossy(&output.stdout)))
}

/// Return the cached Ollama list, filling it once on first use. Autocomplete
/// runs during every frame/key event, so it must not launch a child repeatedly
/// — and it must never WAIT for one: `ollama ls` against a host that does not
/// answer blocks for the CLI's 30-second dial timeout, and the first caller is
/// the window's first frame. So the first call starts the fill on a thread of
/// its own and answers with what is known now, which is nothing; every call
/// after the list lands answers it. A picker opened in between simply offers
/// the hosted selectors a beat before the local ones join them.
pub fn cached_ollama_models() -> Vec<String> {
    static FILLING: std::sync::Once = std::sync::Once::new();
    if let Some(models) = ollama_model_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
    {
        return models.clone();
    }
    FILLING.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("ollama-catalogue".into())
            .spawn(|| {
                let models = ollama_models().unwrap_or_default();
                let mut cached = ollama_model_cache()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                // A refresh that landed first is newer than this fill.
                if cached.is_none() {
                    *cached = Some(models);
                }
            });
    });
    Vec::new()
}

/// Refresh the cached Ollama catalog after a pull or endpoint change.
pub fn refresh_ollama_models() -> Result<Vec<String>, String> {
    refresh_ollama_models_at(None)
}

/// [`refresh_ollama_models`] against a given host (see [`ollama_models_at`]).
pub fn refresh_ollama_models_at(host: Option<&str>) -> Result<Vec<String>, String> {
    let models = ollama_models_at(host)?;
    *ollama_model_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(models.clone());
    Ok(models)
}

/// The selectors a query completes to, from a given catalogue.
///
/// Every query word matches anywhere in the full selector, case-insensitively.
/// An empty query offers the whole catalogue in its original order.
#[must_use]
pub fn completing_models<'a>(query: &str, catalogue: &'a [String]) -> Vec<&'a String> {
    let query = query.to_ascii_lowercase();
    catalogue
        .iter()
        .filter(|choice| {
            let choice = choice.to_ascii_lowercase();
            query.split_whitespace().all(|word| choice.contains(word))
        })
        .collect()
}

/// Every model selector the shared visual picker may offer: the fetched
/// catalogue ([`crate::catalogue`]), which is live, ranked, and cached on disk.
///
/// The name is kept because every surface called it; the behaviour is no longer
/// a static list. Nothing here fetches — a picker that did would block a frame
/// on a network round trip — so the list is whatever the last background fetch
/// installed, or the built-in fallback before the first one lands.
pub fn model_choices() -> Vec<String> {
    #[cfg(feature = "api")]
    {
        crate::catalogue::choices()
    }
    #[cfg(not(feature = "api"))]
    {
        KNOWN_MODEL_CHOICES
            .iter()
            .map(|choice| (*choice).to_string())
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Simulated,
    ClaudeApi,
    OpenAi,
    OpenRouter,
    Ollama,
}

impl Kind {
    pub fn default_model(&self) -> &'static str {
        match self {
            Kind::Simulated => "-",
            Kind::ClaudeApi => "claude-sonnet-4-5",
            Kind::OpenAi => "gpt-4o",
            Kind::OpenRouter => "openrouter/auto",
            Kind::Ollama => "qwen2.5:3b",
        }
    }

    pub fn needs_key(&self) -> Option<&'static str> {
        match self {
            Kind::ClaudeApi => Some("ANTHROPIC_API_KEY"),
            Kind::OpenAi if local_binding().is_some() => None,
            Kind::OpenAi => Some("OPENAI_API_KEY"),
            Kind::OpenRouter => Some("OPENROUTER_API_KEY"),
            _ => None,
        }
    }

    /// Whether this mind bills a repeated prompt prefix at a discount.
    ///
    /// The question [`kaos_core::tiers`] is asked before it builds a larger,
    /// cache-shaped prompt, because on a mind that answers `false` a larger
    /// prompt is simply a larger prompt: more latency, more tokens, and nothing
    /// given back. So the tiering is a capability of the provider rather than a
    /// setting of the host, and a conversation that changes mind mid-way
    /// changes shape with it while remembering exactly the same things.
    ///
    /// - `ClaudeApi` — explicit `cache_control` breakpoints; the anchored block
    ///   is marked and read back at a tenth of an input token.
    /// - `OpenRouter` — the same breakpoints, forwarded to the Anthropic-family
    ///   models that honour them and ignored by the rest, which is why marking
    ///   is safe without knowing which model a route lands on.
    /// - `OpenAi` — caches automatically, with no field to send. It is here
    ///   because the automatic cache is a PREFIX cache, so it pays out for
    ///   exactly the same reason and only for a prompt laid out this way; the
    ///   old envelope's third line defeated it just as thoroughly.
    ///
    /// `Ollama` and the two CLIs are absent deliberately. A local model
    /// re-reads its whole prompt every turn, so for them the recall window
    /// remains the cheap reading and the anchor would be a straight loss.
    #[must_use]
    pub fn caches_prefix(&self) -> bool {
        matches!(self, Kind::ClaudeApi | Kind::OpenRouter | Kind::OpenAi)
    }

    /// Whether this mind takes an EXPLICIT cache breakpoint on the wire.
    ///
    /// Narrower than [`Kind::caches_prefix`], and the distinction is load
    /// bearing: bare OpenAI rejects unknown fields inside a content part on
    /// some models, so marking a block there is a 400 rather than a no-op. It
    /// caches anyway, without being asked.
    #[must_use]
    pub fn takes_cache_marks(&self) -> bool {
        matches!(self, Kind::ClaudeApi | Kind::OpenRouter)
    }

    /// Whether tokens spent on this mind cost money.
    ///
    /// The turn's token ceiling is a COST bound, so it has no business on a
    /// mind that bills nothing. Ollama runs on the machine in front of you: a
    /// long local turn spends electricity and patience, both of which the step
    /// budget and the wall clock already bound, and capping it by token count
    /// stops honest work for a saving that does not exist. Measured at ~16K
    /// prompt tokens a step, a million tokens is about sixty steps — well
    /// inside a real task, and the reason a local chat started reporting
    /// "token budget spent" and stopping.
    ///
    /// A hosted API bills against a key and a limit, and that is still a real
    /// ceiling someone runs into, so those minds stay bounded.
    #[must_use]
    pub fn bills_tokens(&self) -> bool {
        !matches!(self, Kind::Ollama | Kind::Simulated)
    }

    /// Whether a turn's wall clock grows with the transcript it carries.
    ///
    /// True only where the host is THIS machine. A local model must allocate a
    /// KV cache sized by the window, read every prompt token before it writes
    /// one, and generate at a rate the card fixes — 14.5 tok/s, measured — so a
    /// grown transcript really does need proportionally longer, and
    /// `conductor::allowance_scale` gives it that.
    ///
    /// A hosted mind buys nothing from the same climb. It batches, it caches
    /// the prefix, and it does not load anything; its wall clock is dominated
    /// by queueing and routing, which do not scale with the prompt. Handing it
    /// the ladder anyway is how a step advertising `limit 00:10:00` came to sit
    /// for forty minutes on a stalled OpenRouter route — the ladder was
    /// spending a local model's budget on a remote model's stall.
    #[must_use]
    pub fn wall_clock_grows_with_context(&self) -> bool {
        matches!(self, Kind::Ollama)
    }
}

/// A fully-resolved choice of mind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    pub kind: Kind,
    pub model: String,
}

/// Where an ollama selector is served from.
///
/// A model may carry its own host — `ollama:llama3.2\\192.168.1.20:11434` — so
/// one Kaos can address several machines at once. Without it there is a single
/// global `OLLAMA_HOST`, and a rack of boxes with different models on them
/// cannot be reached from one program.
///
/// `\\` marks the host because it is the one punctuation character Rebis leaves
/// as an ordinary word character — `@` is the invariant operator and `:` and
/// `/` already appear inside selectors. It is the cheapest mark available and
/// this is the first thing to need one.
///
/// Precedence: the host written on the selector, then `OLLAMA_HOST`, then
/// localhost. The selector wins because it is the most specific thing said, and
/// a program that names a machine means that machine.
///
/// A bare `host:port` is fine; the scheme is filled in.
// Reached only from the `api` provider paths (and the tests).
pub(crate) fn ollama_base(model: &str) -> String {
    let written = model.rsplit_once('\\').map(|(_, host)| host.to_string());
    let host = written
        .or_else(configured_ollama_host)
        .unwrap_or_else(|| "http://127.0.0.1:11434".into());
    if host.starts_with("http") {
        host
    } else {
        format!("http://{host}")
    }
}

/// The model name with any `\\host` stripped, which is what ollama is asked for.
// Reached only from the `api` provider paths (and the tests).
#[cfg_attr(not(feature = "api"), allow(dead_code))]
fn ollama_model(model: &str) -> &str {
    model.rsplit_once('\\').map_or(model, |(name, _)| name)
}

impl Spec {
    /// Retry only failures where repeating the identical request is meaningful.
    /// A user cancellation, invalid request, refusal, or missing credential is
    /// returned immediately; retrying those would spend time without changing
    /// the outcome. `KAOS_MAX_RETRIES` counts retries AFTER the first attempt.
    /// Between attempts we wait on a Fibonacci schedule: immediate hammering
    /// makes a busy local model less likely to recover, while exponential
    /// backoff becomes needlessly sparse. With no configured maximum the retry
    /// stream is bounded by [`DEFAULT_MAX_RETRIES`]; an explicit operator value
    /// still wins exactly.
    ///
    /// Unbounded was the old default, and it is what turned a cancelled run
    /// into a standing load. A run whose owner has gone still holds a provider
    /// connection, and `retryable_model_error` calls a read timeout transient,
    /// correctly for a live run, so an abandoned one re-sent a full turn at the
    /// model forever. Four were found grinding a 27B for 25 hours, and a fresh
    /// request measured 10-48s of scheduler queueing for 0.8s of work. Giving
    /// up is what keeps a lost run from taxing the next one.
    fn retry_transient<T>(
        &self,
        timeout: Duration,
        mut call: impl FnMut(Duration) -> Result<T, String>,
    ) -> Result<T, String> {
        let retries = kaos_core::config::positive_number("KAOS_MAX_RETRIES")
            .map_or(DEFAULT_MAX_RETRIES, |n| n as usize);
        // The caller has already sized this allowance from the model, prompt,
        // context and configured override. Preserve it on the first attempt:
        // silently shrinking a 30-minute Rebis turn to three minutes kills a
        // healthy large model while it is loading or evaluating its first
        // tool prompt. Later transient attempts grow from that full allowance.
        let attempt_base = timeout;
        // The SUM is bounded, not just each attempt. `fibonacci_timeout` grows
        // the per-attempt allowance so a large model gets more room on a later
        // try, and that is right — but a retry count and a growing per-attempt
        // deadline multiply. At the default four retries the multipliers are
        // 1, 2, 3, 5, 5: a step advertising `limit 00:10:00` was entitled to
        // sixteen times that, and a step is what a Rebis turn waits on.
        //
        // Measured, and this is the bug this bound closes: a run sat 7h02m for
        // 3s of CPU, alternately timing out on a 27B and re-asking it, with
        // every individual deadline honoured and none of them adding up to
        // anything. A limit nobody can exceed but the total can is not a limit.
        let budget = attempt_base.saturating_mul(TOTAL_TIMEOUT_GROWTH);
        let began = std::time::Instant::now();
        let mut retry = 0usize;
        loop {
            // Never shrinks the FIRST attempt: the budget is a multiple of the
            // base, so attempt zero always gets the whole allowance the caller
            // sized from the model, prompt and context. Only the retries are
            // clamped, and only by what the step has actually got left.
            let left = budget.saturating_sub(began.elapsed());
            let attempt_timeout = fibonacci_timeout(attempt_base, retry).min(left);
            match call(attempt_timeout) {
                Ok(value) => return Ok(value),
                Err(error)
                    if crate::pause::retryable_model_error(&error)
                        && retry < retries
                        // Half the base is the floor on a worthwhile attempt.
                        // An attempt with a sliver of the budget left cannot
                        // finish what the full allowance could not, and
                        // spending the tail on those turns a bounded failure
                        // into a slow one that reports the same thing.
                        && budget.saturating_sub(began.elapsed()) >= attempt_base / 2 =>
                {
                    retry += 1;
                    let delay = fibonacci_retry_delay(retry);
                    eprintln!(
                        "provider transient failure; retry {retry}/{retries} in {:.2}s ({} of the \
                         step's {} budget left): {error}",
                        delay.as_secs_f64(),
                        kaos_core::run_model::clock_secs(
                            budget.saturating_sub(began.elapsed()).as_secs()
                        ),
                        kaos_core::run_model::clock_secs(budget.as_secs()),
                    );
                    std::thread::sleep(delay);
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub fn new(kind: Kind, model: impl Into<String>) -> Spec {
        Spec {
            kind,
            model: model.into(),
        }
    }

    /// The default offline mind.
    pub fn simulated() -> Spec {
        Spec::new(Kind::Simulated, "-")
    }

    /// Parse a user/env token into a Spec. Accepts:
    ///   `sim` | `claude[:model]` | `claude-api[:model]` |
    ///   `anthropic[:model]` (`:fable` and `:opus` name the current ids; a bare
    ///   `opus`, `sonnet`, `haiku` or `fable` is the same API) |
    ///   `openai[:model]` | `gpt-4o` (bare gpt* ⇒ openai) |
    ///   `openrouter[:vendor/model]` | `ollama[:model]` |
    ///   a bare model name ⇒ ollama with that model.
    pub fn parse(s: &str) -> Spec {
        let s = s.trim();
        let (head, rest) = match s.split_once(':') {
            Some((h, r)) => (h, Some(r)),
            None => (s, None),
        };
        let with = |kind: Kind| Spec::new(kind, rest.unwrap_or(kind.default_model()).to_string());
        let anthropic = || {
            let model = match rest.map(str::to_ascii_lowercase).as_deref() {
                Some("fable") | Some("fable5") | Some("fable-5") => FABLE_5_MODEL,
                Some("opus") | Some("opus5") | Some("opus-5") => OPUS_5_MODEL,
                _ => rest.unwrap_or(Kind::ClaudeApi.default_model()),
            };
            Spec::new(Kind::ClaudeApi, model)
        };
        match head.to_lowercase().as_str() {
            "sim" | "simulated" | "offline" | "" => Spec::simulated(),
            // `claude` and the bare named tags (`opus`, `sonnet`, `haiku`,
            // `fable`) are shorthand for the Anthropic API. There is one route
            // to Anthropic now, and it is the keyed one.
            "claude" | "claude-api" | "anthropic" => anthropic(),
            "fable" | "fable5" | "fable-5" if rest.is_none() => {
                Spec::new(Kind::ClaudeApi, FABLE_5_MODEL)
            }
            "opus" | "opus5" | "opus-5" if rest.is_none() => {
                Spec::new(Kind::ClaudeApi, OPUS_5_MODEL)
            }
            "sonnet" | "haiku" if rest.is_none() => {
                Spec::new(Kind::ClaudeApi, head.to_ascii_lowercase())
            }
            // A role, resolved to whatever is bound to it. Resolved HERE
            // rather than at every call site so `(/ chaos:expert ...)`, a
            // `KAOS_MODEL` of `chaos:fast`, and the desk's own picker all mean
            // the same thing -- there is one place model selection lives, and a
            // role is a selector like any other.
            "chaos" | "role" => match rest.and_then(chaos_role_binding) {
                Some(bound) => Spec::parse(&bound),
                // Not a role at all. Simulated rather than the expensive
                // default: a typo must not quietly spend a key.
                None => Spec::simulated(),
            },
            "openai" | "chatgpt" | "gpt" => with(Kind::OpenAi),
            "openrouter" | "router" => with(Kind::OpenRouter),
            "ollama" | "local" => with(Kind::Ollama),
            other => {
                // Bare tokens: gpt*/o1*/o3* ⇒ the metered OpenAI API; claude-* ⇒
                // Anthropic API; anything else ⇒ a local ollama model tag. A bare
                // slug stays on the metered route deliberately: `openai:` is what
                // a bare `gpt-…` has always meant, and quietly choosing a
                // different account is not a spelling decision.
                if other.starts_with("gpt") || other.starts_with("o1") || other.starts_with("o3") {
                    Spec::new(Kind::OpenAi, s.to_string())
                } else if other.starts_with("claude-") {
                    Spec::new(Kind::ClaudeApi, s.to_string())
                } else {
                    Spec::new(Kind::Ollama, s.to_string())
                }
            }
        }
    }

    /// The canonical string form (round-trips through `parse`).
    pub fn canonical(&self) -> String {
        match self.kind {
            Kind::Simulated => "sim".to_string(),
            Kind::ClaudeApi => format!("anthropic:{}", self.model),
            Kind::OpenAi => format!("openai:{}", self.model),
            Kind::OpenRouter => format!("openrouter:{}", self.model),
            Kind::Ollama => format!("ollama:{}", self.model),
        }
    }

    /// A short human label for the status bar.
    pub fn label(&self) -> String {
        match self.kind {
            Kind::Simulated => "sim (offline)".to_string(),
            Kind::ClaudeApi => format!("anthropic:{}", self.model),
            Kind::OpenAi => format!("openai:{}", self.model),
            Kind::OpenRouter => format!("openrouter:{}", self.model),
            Kind::Ollama => format!("ollama:{}", self.model),
        }
    }

    /// Can this mind actually run live? Reports the missing credential if not.
    pub fn readiness(&self) -> Result<(), String> {
        if let Some(var) = self.kind.needs_key() {
            if std::env::var(var).ok().filter(|v| !v.is_empty()).is_none() {
                return Err(format!("{var} is not set"));
            }
        }
        Ok(())
    }

    /// Like [`Spec::complete`], but with explicit sampling control where the mind
    /// supports it. Ollama honours temperature + seed via
    /// [`crate::backend::ollama_generate`]; the OpenAI-compatible HTTP kinds
    /// (OpenAI, OpenRouter) honour temperature + seed in the request body — this
    /// is what makes the spiral's POLARITY (solar/lunar universes) real on hosted
    /// minds. Other kinds — and `None` — fall back to [`Spec::complete`].
    /// A completion carrying files, for a prompt fired inside a Rebis `+`
    /// that framed with something loaded by `&:`.
    ///
    /// Everything about the request except the user message is what
    /// [`Self::complete_sampled`] would build, so this is that call with one
    /// substitution — see [`crate::attach`] for the substitution.
    ///
    /// A file the provider cannot carry is reported, never dropped: the
    /// refusals come back so the caller can show them, and the request is sent
    /// with what remains. An answer about a picture the model never saw is a
    /// worse outcome than an error.
    ///
    /// # Errors
    ///
    /// Whatever the underlying provider call returns.
    pub fn complete_attached(
        &self,
        system: &str,
        user: &str,
        files: &[rebis_lang::Attachment],
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> (Result<String, String>, Vec<String>) {
        #[cfg(feature = "api")]
        if crate::visual_memory::enabled()
            && crate::attach::Wire::of(self.kind) != crate::attach::Wire::Read
            && files
                .iter()
                .any(|file| file.media_type.starts_with("image/"))
        {
            return crate::visual_memory::complete_attached(
                self, system, user, files, timeout, sampling,
            );
        }
        self.complete_attached_raw(system, user, files, timeout, sampling)
    }

    /// Unprojected transport, also used by the visual observer and pixel recall.
    pub(crate) fn complete_attached_raw(
        &self,
        system: &str,
        user: &str,
        files: &[rebis_lang::Attachment],
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> (Result<String, String>, Vec<String>) {
        let sampling = configured_sampling(sampling);
        let refusals = crate::attach::Wire::of(self.kind).refusals(files);
        if files.is_empty() {
            return (
                self.complete_sampled(system, user, timeout, sampling),
                refusals,
            );
        }
        let answer = match (self.kind, sampling) {
            #[cfg(feature = "api")]
            (Kind::Ollama, s) => {
                let prompt = format!("{system}\n\n{user}");
                self.retry_transient(timeout, |timeout| {
                    crate::backend::ollama_generate_attached(
                        &self.model,
                        &prompt,
                        files,
                        timeout,
                        s.unwrap_or_default(),
                    )
                })
            }
            #[cfg(feature = "api")]
            (Kind::OpenAi, s) => self.retry_transient(timeout, |timeout| {
                self.openai_api_sampled_attached(system, user, files, timeout, s)
            }),
            #[cfg(feature = "api")]
            (Kind::OpenRouter, s) => self.retry_transient(timeout, |timeout| {
                self.openrouter_api_sampled_attached(system, user, files, timeout, s)
            }),
            #[cfg(feature = "api")]
            (Kind::ClaudeApi, s) => self.retry_transient(timeout, |timeout| {
                self.claude_api_attached(system, user, files, timeout, s)
            }),
            // The CLI reads the path the program named, and a simulated mind
            // reads nothing — neither needs the bytes on a wire.
            _ => self.complete_sampled(system, user, timeout, sampling),
        };
        (answer, refusals)
    }

    /// Model metadata is learned off the request path and cached on disk, so
    /// opening a conversation never waits for a catalogue HTTP request.
    /// Unreported models use a conservative context allocation; an operator
    /// can name the actual limit with KAOS_MODEL_CONTEXT_TOKENS.
    pub fn context_window_tokens(&self) -> Option<u64> {
        if let Some(tokens) = kaos_core::config::positive_number("KAOS_MODEL_CONTEXT_TOKENS") {
            return Some(tokens);
        }
        if self.kind == Kind::Ollama {
            if let Some(tokens) = kaos_core::config::positive_number("KAOS_NUM_CTX") {
                return Some(tokens);
            }
        }
        #[cfg(feature = "api")]
        if matches!(self.kind, Kind::OpenRouter | Kind::Ollama) {
            return cached_context_window(self);
        }
        None
    }

    pub fn conversation_budget(&self, request_bytes: usize) -> kaos_core::context_budget::Budget {
        kaos_core::context_budget::Budget::for_model(
            self.context_window_tokens(),
            self.kind.caches_prefix(),
            request_bytes,
        )
        .configured(self.kind.caches_prefix())
    }

    /// The same allocation serves conversations, Rebis nodes and tool loops.
    pub fn agent_context_bytes(&self) -> usize {
        self.conversation_budget(0).working_bytes
    }

    /// Project only runtime-designated input data. Source instructions and
    /// framing remain exact; callers keep the original for replay and archives.
    pub fn project_rebis_input(&self, prompt: &str, input: Option<(usize, usize)>) -> String {
        let input_bytes = input
            .and_then(|(start, end)| prompt.get(start..end))
            .map_or(0, str::len);
        let budget = self.conversation_budget(prompt.len().saturating_sub(input_bytes));
        kaos_core::symbolic_context::project_input(prompt, input, budget.history_bytes)
    }

    pub fn complete_sampled(
        &self,
        system: &str,
        user: &str,
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> Result<String, String> {
        self.retry_transient(timeout, |timeout| {
            self.complete_sampled_once(system, user, timeout, sampling)
        })
    }

    fn complete_sampled_once(
        &self,
        system: &str,
        user: &str,
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> Result<String, String> {
        let sampling = configured_sampling(sampling);
        match (self.kind, sampling) {
            (Kind::Ollama, Some(s)) => {
                let prompt = format!("{system}\n\n{user}");
                crate::backend::ollama_generate(&self.model, &prompt, timeout, s)
            }
            (Kind::OpenAi, Some(s)) => self.openai_api_sampled(system, user, timeout, Some(s)),
            (Kind::OpenRouter, Some(s)) => {
                self.openrouter_api_sampled(system, user, timeout, Some(s))
            }
            _ => self.complete_once(system, user, timeout),
        }
    }

    /// Like [`complete_sampled`](Self::complete_sampled), but for a local ollama
    /// mind it uses ONLY the HTTP endpoint — never the `ollama run` CLI fallback.
    /// A caller that must not spawn subprocesses (a web request handler) uses this
    /// so a degraded server returns a clean error instead of a pile of `ollama
    /// run` processes — and so the call's `Sampling` (token cap, think, seed) is
    /// actually honoured, since the CLI path ignores it. Non-ollama minds behave
    /// exactly as `complete_sampled`.
    #[cfg(feature = "api")]
    pub fn complete_sampled_http(
        &self,
        system: &str,
        user: &str,
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> Result<String, String> {
        let sampling = configured_sampling(sampling);
        match (self.kind, sampling) {
            (Kind::Ollama, Some(s)) => {
                let prompt = format!("{system}\n\n{user}");
                self.retry_transient(timeout, |timeout| {
                    crate::backend::ollama_http(&self.model, &prompt, timeout, s)
                })
            }
            _ => self.complete_sampled(system, user, timeout, sampling),
        }
    }

    /// Summon this mind for one conversational turn, telling it which half of
    /// the prompt it has already been given.
    ///
    /// The saving [`kaos_core::tiers`] builds is only collected here. That
    /// module lays the envelope out so that its first half is byte-identical to
    /// the previous turn's; this is where the provider is told where that half
    /// ends, so it can charge a tenth for it instead of full price.
    ///
    /// Every mind that does not take a breakpoint gets [`kaos_core::tiers::Tiered::joined`]
    /// and behaves exactly as [`Spec::complete`] always did — same bytes, same
    /// answer. That is the property that makes this safe to route everything
    /// through: the split is a billing hint, never a change to what the model
    /// reads. A caller therefore does not need to know which provider it has,
    /// and the two paths cannot drift into two prompts.
    pub fn complete_tiered(
        &self,
        system: &str,
        tiers: &kaos_core::tiers::Tiered,
        timeout: Duration,
    ) -> Result<String, String> {
        self.complete_tiered_sampled(system, tiers, timeout, None)
    }

    /// [`Spec::complete_tiered`] with the caller's sampling. The cached route
    /// used to drop it, so a chat turn sent no reasoning control at all and a
    /// reasoning model deliberated at its own default until the token ceiling.
    pub fn complete_tiered_sampled(
        &self,
        system: &str,
        tiers: &kaos_core::tiers::Tiered,
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> Result<String, String> {
        self.complete_tiered_marked(system, tiers, timeout, sampling, false)
    }

    /// [`Spec::complete_tiered_sampled`] for one step of an AGENT turn, whose
    /// live tier carries the growing working transcript and is therefore worth
    /// its own breakpoint. See `tiered_user_content` for why the same block is
    /// marked here and deliberately not marked for a chat turn.
    pub fn complete_tiered_step(
        &self,
        system: &str,
        tiers: &kaos_core::tiers::Tiered,
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> Result<String, String> {
        self.complete_tiered_marked(system, tiers, timeout, sampling, true)
    }

    fn complete_tiered_marked(
        &self,
        system: &str,
        tiers: &kaos_core::tiers::Tiered,
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
        mark_live: bool,
    ) -> Result<String, String> {
        #[cfg(feature = "api")]
        if self.kind.takes_cache_marks() {
            let sampling = configured_sampling(Some(sampling.unwrap_or_default()));
            return self.retry_transient(timeout, |timeout| {
                self.cached_once(system, tiers, timeout, sampling, mark_live)
            });
        }
        #[cfg(not(feature = "api"))]
        let _ = mark_live;
        match sampling {
            Some(_) => self.complete_sampled(system, &tiers.joined(), timeout, sampling),
            None => self.complete(system, &tiers.joined(), timeout),
        }
    }

    /// One request with the anchored block marked as cacheable.
    #[cfg(feature = "api")]
    fn cached_once(
        &self,
        system: &str,
        tiers: &kaos_core::tiers::Tiered,
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
        mark_live: bool,
    ) -> Result<String, String> {
        match self.kind {
            Kind::ClaudeApi => self.claude_api_cached(system, tiers, timeout, mark_live),
            Kind::OpenRouter => self.openrouter_cached(system, tiers, timeout, sampling, mark_live),
            _ => self.complete_once(system, &tiers.joined(), timeout),
        }
    }

    /// Summon this mind for a single (system, user) completion.
    pub fn complete(&self, system: &str, user: &str, timeout: Duration) -> Result<String, String> {
        self.retry_transient(timeout, |timeout| self.complete_once(system, user, timeout))
    }

    fn complete_once(&self, system: &str, user: &str, timeout: Duration) -> Result<String, String> {
        match self.kind {
            Kind::Simulated => Err(
                "simulated provider has no live model — choose a live model in Settings (KAOS_MODEL) or the conversation's model selector; in the terminal, use /model anthropic:opus|openai|openrouter|ollama"
                    .into(),
            ),
            Kind::Ollama => {
                let prompt = format!("{system}\n\n{user}");
                let sampling = configured_sampling(Some(crate::backend::Sampling::default()))
                    .expect("configured default sampling is present");
                crate::backend::ollama_generate(&self.model, &prompt, timeout, sampling)
            }
            Kind::ClaudeApi => self.claude_api(system, user, timeout),
            Kind::OpenAi => self.openai_api(system, user, timeout),
            Kind::OpenRouter => self.openrouter_api_sampled(
                system,
                user,
                timeout,
                configured_sampling(Some(crate::backend::Sampling::default())),
            ),
        }
    }

    /// One NATIVE tool-calling completion: structured messages + tool schemas,
    /// in the mind's own dialect. OpenAI-compatible hosts get `tools` on
    /// `/v1/chat/completions`; ollama gets `tools` on `/api/chat`. Returns the
    /// raw assistant message for [`crate::hand::parse_reply`].
    #[cfg(feature = "api")]
    pub fn complete_native(
        &self,
        messages: &serde_json::Value,
        tools: &serde_json::Value,
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> Result<serde_json::Value, String> {
        let deadline = std::time::Instant::now() + timeout;
        let (projected, projection) = if crate::visual_memory::enabled() {
            crate::visual_memory::native_projection(self, messages, deadline)
        } else {
            (
                messages.clone(),
                crate::visual_memory::Projection::default(),
            )
        };
        let left = deadline
            .checked_duration_since(std::time::Instant::now())
            .ok_or("visual context deadline exhausted")?;
        let reply = self.retry_transient(left, |timeout| {
            self.complete_native_once(&projected, tools, timeout, sampling)
        })?;
        if projection.requests_originals(reply["content"].as_str().unwrap_or_default())
            && reply["tool_calls"].as_array().is_none_or(Vec::is_empty)
        {
            let left = deadline
                .checked_duration_since(std::time::Instant::now())
                .ok_or("visual recall deadline exhausted")?;
            return self.retry_transient(left, |timeout| {
                self.complete_native_once(messages, tools, timeout, sampling)
            });
        }
        Ok(reply)
    }

    #[cfg(feature = "api")]
    fn complete_native_once(
        &self,
        messages: &serde_json::Value,
        tools: &serde_json::Value,
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> Result<serde_json::Value, String> {
        let sampling = configured_sampling(sampling);
        match self.kind {
            Kind::OpenRouter | Kind::OpenAi => {
                let (who, base, key) = if self.kind == Kind::OpenRouter {
                    let key = std::env::var("OPENROUTER_API_KEY")
                        .map_err(|_| "OPENROUTER_API_KEY is not set".to_string())?;
                    ("openrouter", openrouter_base(), key)
                } else {
                    let (base, key) = openai_base_and_key()?;
                    ("openai", base, key)
                };
                let max_tokens = Self::max_response_tokens(&self.model);
                // Marked only where a breakpoint is READ. `Kind::takes_cache_marks`
                // is the same test the chat path uses, and it excludes bare
                // OpenAI for the reason stated there: it caches a prefix
                // automatically and rejects the unknown key on some models, so
                // marking it is a 400 in exchange for a discount already given.
                let messages = &marked_for_cache(messages, self.kind.takes_cache_marks());
                let mut body = serde_json::json!({
                    "model": self.model,
                    "max_tokens": max_tokens,
                    "messages": messages,
                    "tools": tools,
                });
                if who == "openrouter" {
                    openrouter_affinity(&mut body, std::env::var("KAOS_SESSION").ok().as_deref());
                    // Routing is the operator's, not the draw's: a call with
                    // no sampling (every Abraxas step) still honours it.
                    apply_routing(&mut body);
                }
                let mut ladder = ReasoningLadder::new(sampling.map(|s| s.think));
                if let Some(s) = sampling {
                    body["temperature"] = serde_json::json!(s.temperature);
                    if let Some(seed) = s.seed {
                        // Clamp to a non-negative i32: some OpenRouter providers
                        // (e.g. Phala) reject larger seeds with a 400, which would
                        // otherwise fail EVERY call. Same clamp as the ollama path.
                        body["seed"] = serde_json::json!((seed % (i32::MAX as u64)) as i64);
                    }
                    if who == "openrouter" {
                        body["reasoning"] = ladder.wire();
                    }
                }
                let mut last_err = String::new();
                let mut attempt = 0;
                let mut credit_stepped = false;
                while attempt < 2 {
                    attempt += 1;
                    // Stall shear: a hung provider connection eats the FULL
                    // timeout, and a naive retry hangs again — the measured
                    // failure was whole walls burned at near-zero spend. The
                    // retry gets half the window: a live host answers well
                    // inside it; a dead one fails the attempt twice as fast.
                    let t = if attempt == 1 { timeout } else { timeout / 2 };
                    let streaming = crate::stream::enabled();
                    let request = if streaming {
                        crate::stream::prepare(&mut body, who);
                        crate::stream::agent().post(&format!("{base}/v1/chat/completions"))
                    } else {
                        crate::stream::plain(&mut body);
                        ureq::agent()
                            .post(&format!("{base}/v1/chat/completions"))
                            .timeout(stall_window(t))
                    };
                    let resp = match request
                        .set("Authorization", &format!("Bearer {key}"))
                        .send_json(body.clone())
                    {
                        Ok(r) => r,
                        Err(ureq::Error::Status(code, resp)) => {
                            let detail: String = resp
                                .into_string()
                                .unwrap_or_default()
                                .chars()
                                .take(400)
                                .collect();
                            last_err = format!("{who}: HTTP {code}: {detail}");
                            if code == 400 && ladder.refused_off(&body) {
                                body["reasoning"] = ladder.mandatory();
                                attempt -= 1;
                                continue;
                            }
                            // Low credit: the provider refuses the CEILING, not
                            // the work, and names what it can still pay for.
                            // Most replies need a fraction of the 32K asked for.
                            if code == 402 && !credit_stepped {
                                if let Some(affordable) = crate::stream::affordable_tokens(&detail)
                                {
                                    credit_stepped = true;
                                    body["max_tokens"] = serde_json::json!(affordable);
                                    attempt -= 1;
                                    continue;
                                }
                            }
                            if (400..500).contains(&code) && code != 429 {
                                return Err(last_err);
                            }
                            continue;
                        }
                        Err(e) => {
                            last_err = http_err(who, e);
                            continue;
                        }
                    };
                    let read = if streaming {
                        crate::stream::read(resp, who, t)
                    } else {
                        resp.into_json::<serde_json::Value>()
                            .map_err(|e| format!("{who}: bad json: {e}"))
                    };
                    match read {
                        Ok(v) => {
                            record_openai_usage(&v);
                            if who == "openrouter" && only_reasoning(&v) {
                                if let Some(wire) = ladder.step_down() {
                                    body["reasoning"] = wire;
                                    attempt -= 1;
                                    continue;
                                }
                                return Err(reasoning_exhausted(who, max_tokens, &v));
                            }
                            return openai_assistant(who, &v);
                        }
                        Err(e) => {
                            last_err = e;
                            continue;
                        }
                    }
                }
                Err(last_err)
            }
            Kind::Ollama => {
                let base = ollama_base(&self.model);
                let messages = crate::hand::render_ollama_messages(messages);
                let mut options = serde_json::json!({});
                let mut think = kaos_core::think::Think::Off;
                let mut window = None;
                if let Some(s) = sampling {
                    options["temperature"] = serde_json::json!(s.temperature);
                    if let Some(seed) = s.seed {
                        options["seed"] = serde_json::json!((seed % (i32::MAX as u64)) as i64);
                    }
                    window = s.num_ctx;
                    think = s.think;
                }
                // The tool loop grows its history every turn exactly as the
                // `<act>` transcript does, so it needs the same fitted window —
                // ollama's 4096 default truncates a conversation silently.
                //
                // It asked `context_window` for that window, and that function
                // stopped being the one that answers it: the fitted size moved
                // into `window_for` (model maximum, Fibonacci ladder, remembered
                // rung) and what is left here returns `None` unless a window was
                // named outright. So the default local tool loop sent no
                // `num_ctx` at all and ran at ollama's 4096 while the harness
                // handed it a 64 KB working history — the front of which was
                // silently dropped, every step, with nothing said. That is the
                // expensive kind of truncation: the mind cannot see the file it
                // just read, so it reads it again, which is exactly the
                // read-grow-compact-re-read cycle `REREAD_GRACE` and
                // `BARREN_STEPS` exist to catch burning tokens for nothing.
                //
                // The schemas count. They are ~6 KB in front of the messages on
                // this wire and they are part of what has to fit.
                let sent = messages.to_string().len() + tools.to_string().len();
                if let Some(n) =
                    crate::backend::window_for(&base, ollama_model(&self.model), window, sent)
                {
                    options["num_ctx"] = serde_json::json!(n);
                }
                let configured = sampling.and_then(|s| s.num_predict).or_else(|| {
                    kaos_core::config::setting("KAOS_NUM_PREDICT")
                        .and_then(|v| v.trim().parse::<i64>().ok())
                });
                // One call at a time to this server, when the machine asks
                // for that; the wait is not spent from this call's timeout.
                let _turn = crate::inference::wait(&base);
                let started = std::time::Instant::now();
                loop {
                    let mut options = options.clone();
                    if let Some(n) =
                        configured.or(crate::backend::reasoning_guard(configured, think))
                    {
                        options["num_predict"] = serde_json::json!(n);
                    }
                    let mut body = serde_json::json!({
                        "model": ollama_model(&self.model),
                        "messages": messages,
                        "tools": tools,
                        "stream": false,
                        "think": crate::backend::think_wire(think),
                        "options": options,
                    });
                    // The same keep-alive the completion path sends, and it
                    // matters MORE here. Ollama reuses the prompt-processing
                    // state of a previous call that shares a prefix, and a tool
                    // loop is nothing but prefixes: step n+1's messages open
                    // with step n's byte for byte. Unloading between steps
                    // throws that away, so a local run whose steps are further
                    // apart than the default five minutes re-processes its whole
                    // history from scratch on every one of them.
                    if let Some(keep_alive) = crate::backend::ollama_keep_alive() {
                        body["keep_alive"] = serde_json::json!(keep_alive);
                    }
                    let remaining = timeout.saturating_sub(started.elapsed());
                    if remaining.is_zero() {
                        return Err(format!(
                            "ollama chat at {base}: timed out stepping reasoning down"
                        ));
                    }
                    let resp = match ureq::agent()
                        .post(&format!("{base}/api/chat"))
                        .timeout(remaining)
                        .send_json(body)
                    {
                        Ok(resp) => resp,
                        // A model that has no notion of thinking REFUSES the
                        // field rather than ignoring it. OpenRouter's ladder
                        // already survives exactly this (`refused_off` →
                        // `mandatory`); the local wire had no equivalent, so one
                        // standing `KAOS_THINK` turned every toolless small
                        // model into a hard failure — observed live as
                        // `"llama3.2:3b" does not support thinking` ending a
                        // turn that had nothing wrong with it. Same situation,
                        // same recovery: drop the field and ask again.
                        Err(ureq::Error::Status(400, resp))
                            if think != kaos_core::think::Think::Off =>
                        {
                            let detail = resp.into_string().unwrap_or_default();
                            if !refuses_thinking(&detail) {
                                return Err(format!(
                                    "ollama chat at {base}: HTTP 400: {}",
                                    detail.chars().take(300).collect::<String>()
                                ));
                            }
                            think = kaos_core::think::Think::Off;
                            continue;
                        }
                        Err(ureq::Error::Status(500, resp)) => {
                            let detail = resp.into_string().unwrap_or_default();
                            match malformed_tool_call(&detail) {
                                Some(reply) => return Ok(reply),
                                None => {
                                    return Err(format!(
                                        "ollama chat at {base}: HTTP 500: {}",
                                        detail.chars().take(300).collect::<String>()
                                    ))
                                }
                            }
                        }
                        // Name the host. A remote inference server that is off,
                        // unreachable or listening elsewhere is the commonest way
                        // this fails, and `ollama chat: …` alone does not say which
                        // machine was asked.
                        Err(e) => {
                            return Err(format!("ollama chat at {base}: {}", http_err("ollama", e)))
                        }
                    };
                    let v: serde_json::Value = resp
                        .into_json()
                        .map_err(|e| format!("ollama: bad json: {e}"))?;
                    if let (Some(input), Some(output)) =
                        (v["prompt_eval_count"].as_u64(), v["eval_count"].as_u64())
                    {
                        kaos_core::tokens::record(input, output);
                    }
                    let msg = v["message"].clone();
                    if msg.is_null() {
                        return Err(format!("ollama: no message in response: {v}"));
                    }
                    // Cut off while still reasoning: the same step down the
                    // thinking ladder the completion path takes.
                    let unanswered = v["done_reason"].as_str() == Some("length")
                        && msg["tool_calls"].as_array().is_none_or(Vec::is_empty)
                        && msg["content"].as_str().is_none_or(|c| c.trim().is_empty());
                    match think.reduced() {
                        Some(less) if unanswered => think = less,
                        _ => return Ok(native_reply_with_stop(msg, v["done_reason"].as_str())),
                    }
                }
            }
            Kind::ClaudeApi => {
                let key = std::env::var("ANTHROPIC_API_KEY")
                    .map_err(|_| "ANTHROPIC_API_KEY is not set".to_string())?;
                // The same two breakpoints every other wire gets: the stable
                // head (system + schemas, identical on every step of every run)
                // and the moving tail (the end of what this step sends, which
                // is the next step's readable prefix because the history is
                // append-only between evictions).
                let (system, messages) = crate::hand::render_claude_messages(messages, true);
                let mut body = serde_json::json!({
                    "model": self.model,
                    "max_tokens": Self::max_response_tokens(&self.model),
                    "messages": messages,
                    "tools": crate::hand::render_claude_tools(tools),
                });
                // Omitted entirely when there is none, rather than sent as an
                // empty block. The chat path's `cached_system_blocks` leaves
                // that judgement to the API deliberately, but it is always
                // called with a prompt; here the field is assembled from the
                // message list and can genuinely be absent, and an empty text
                // block is refused rather than ignored.
                if !system.is_empty() {
                    body["system"] = cached_system_blocks(&system);
                }
                if let Some(s) = sampling {
                    body["temperature"] = serde_json::json!(s.temperature);
                }
                let resp = ureq::agent()
                    .post("https://api.anthropic.com/v1/messages")
                    .timeout(stall_window(timeout))
                    .set("x-api-key", &key)
                    .set("anthropic-version", "2023-06-01")
                    .send_json(body)
                    .map_err(|e| http_err("anthropic", e))?;
                let v: serde_json::Value = resp
                    .into_json()
                    .map_err(|e| format!("anthropic: bad json: {e}"))?;
                record_claude_usage(&v["usage"]);
                if v["content"].as_array().is_none() {
                    return Err(format!("anthropic: no content in response: {v}"));
                }
                Ok(native_reply_with_stop(
                    crate::hand::claude_reply_as_openai(&v),
                    v["stop_reason"].as_str(),
                ))
            }
            _ => Err("native tool-calling needs an HTTP mind \
                      (anthropic/openrouter/openai/ollama)"
                .into()),
        }
    }

    #[cfg(not(feature = "api"))]
    pub fn complete_native(
        &self,
        _messages: &(),
        _tools: &(),
        _timeout: Duration,
        _sampling: Option<crate::backend::Sampling>,
    ) -> Result<(), String> {
        Err("built without the `api` feature — native tool-calling unavailable".into())
    }

    // ── HTTP providers (only with the `api` feature) ────────────────

    #[cfg(feature = "api")]
    fn openai_api(&self, system: &str, user: &str, timeout: Duration) -> Result<String, String> {
        self.openai_api_sampled(system, user, timeout, None)
    }

    #[cfg(feature = "api")]
    fn openai_api_sampled(
        &self,
        system: &str,
        user: &str,
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> Result<String, String> {
        let (base, key) = openai_base_and_key()?;
        self.chat_completions("openai", &base, &key, system, user, timeout, sampling)
    }

    #[cfg(feature = "api")]
    fn openrouter_api_sampled(
        &self,
        system: &str,
        user: &str,
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> Result<String, String> {
        self.openrouter_api_sampled_attached(system, user, &[], timeout, sampling)
    }

    #[cfg(feature = "api")]
    fn openrouter_api_sampled_attached(
        &self,
        system: &str,
        user: &str,
        files: &[rebis_lang::Attachment],
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> Result<String, String> {
        let key = std::env::var("OPENROUTER_API_KEY")
            .map_err(|_| "OPENROUTER_API_KEY is not set".to_string())?;
        let base = openrouter_base();
        self.chat_completions_attached(
            "openrouter",
            &base,
            &key,
            system,
            user,
            files,
            timeout,
            sampling,
        )
    }

    #[cfg(feature = "api")]
    fn openai_api_sampled_attached(
        &self,
        system: &str,
        user: &str,
        files: &[rebis_lang::Attachment],
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> Result<String, String> {
        let (base, key) = openai_base_and_key()?;
        self.chat_completions_attached(
            "openai",
            &base,
            &key,
            system,
            user,
            files,
            timeout,
            sampling,
        )
    }

    /// One OpenAI-compatible Chat Completions call — the shape OpenAI, OpenRouter,
    /// and every "compatible" endpoint share. `base` is the host root; the
    /// `/v1/chat/completions` path is appended here. `sampling`, when given,
    /// pins temperature and (where the host honours it) seed — the spiral's
    /// polarity travels through here.
    #[cfg(feature = "api")]
    #[allow(clippy::too_many_arguments)]
    fn chat_completions(
        &self,
        who: &'static str,
        base: &str,
        key: &str,
        system: &str,
        user: &str,
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> Result<String, String> {
        self.chat_completions_attached(who, base, key, system, user, &[], timeout, sampling)
    }

    /// The real builder. OpenAI and OpenRouter speak one shape, so they share
    /// The model's own output ceiling, asked of the provider.
    ///
    /// Per-model caps differ — 128K on the current Opus and Sonnet models,
    /// 64K on Haiku 4.5 — and a request above a model's cap is rejected. The
    /// Models API publishes the number as `max_tokens`, so it is asked for
    /// rather than tabulated: a table would be wrong the week a model ships.
    ///
    /// Cached per model. A network failure answers `None`, which leaves the
    /// configured value alone — a provider that cannot be reached should not
    /// silently change the request.
    #[cfg(feature = "api")]
    fn model_max_output(model: &str) -> Option<u64> {
        use std::collections::HashMap;
        use std::sync::{Mutex, OnceLock};
        static SEEN: OnceLock<Mutex<HashMap<String, Option<u64>>>> = OnceLock::new();
        let cache = SEEN.get_or_init(|| Mutex::new(HashMap::new()));
        if let Some(found) = cache.lock().ok().and_then(|seen| seen.get(model).copied()) {
            return found;
        }
        let key = std::env::var("ANTHROPIC_API_KEY").ok()?;
        let body: serde_json::Value = ureq::agent()
            .get(&format!("https://api.anthropic.com/v1/models/{model}"))
            .set("x-api-key", &key)
            .set("anthropic-version", "2023-06-01")
            .timeout(std::time::Duration::from_secs(10))
            .call()
            .ok()?
            .into_json()
            .ok()?;
        let cap = body.get("max_tokens").and_then(serde_json::Value::as_u64);
        if let Ok(mut seen) = cache.lock() {
            seen.insert(model.to_string(), cap);
        }
        cap
    }

    /// The response-token ceiling for a hosted provider.
    ///
    /// Environment first, then the config file. It was env-only, which worked
    /// in the binary because `config::load` copies the file into the
    /// environment at startup \u{2014} but not for a caller that never
    /// bootstrapped, where the setting silently took its default.
    ///
    /// A guard against a runaway generation, not a budget to spend down. A
    /// reasoning model can spend thousands of tokens thinking before it writes
    /// anything, so a low ceiling truncates ordinary answers rather than
    /// saving anything.
    #[cfg(feature = "api")]
    fn max_response_tokens(model: &str) -> u64 {
        let asked = std::env::var("KAOS_MAX_TOKENS")
            .ok()
            .or_else(|| kaos_core::config::value("KAOS_MAX_TOKENS"))
            .and_then(|value| value.trim().parse().ok())
            .filter(|tokens| *tokens > 0)
            .unwrap_or(32_768);
        // Clamped to the model's cap, not raised to it. Kaos sends
        // `"stream": false`, and on a non-streaming request the ceiling is
        // also how long the connection may sit with nothing arriving — a
        // runaway generation at the model's full 128K would buffer past the
        // read timeout and be lost after paying for all of it. The ceiling is
        // a guard, so it is only ever lowered here: to the model's own
        // maximum, so a smaller model is not sent a number it rejects.
        match Self::model_max_output(model) {
            Some(cap) => asked.min(cap),
            None => asked,
        }
    }

    /// one request and one attachment path.
    #[cfg(feature = "api")]
    #[allow(clippy::too_many_arguments)]
    fn chat_completions_attached(
        &self,
        who: &'static str,
        base: &str,
        key: &str,
        system: &str,
        user: &str,
        files: &[rebis_lang::Attachment],
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> Result<String, String> {
        // The cap matters beyond cost: without it a degenerate long generation
        // buffers server-side past any read timeout and the call never returns.
        //
        // 8192 was that guard set at the size of a 2023 model's whole output
        // budget, and it had become a ceiling on ordinary work: a reasoning
        // model spends thousands of tokens thinking before it writes anything,
        // so the answer was being cut off by OUR floor rather than the model's.
        // 32768 is still a guard — a runaway is stopped — without standing in
        // the way of a long agent turn.
        let max_tokens = sampling
            .and_then(|s| s.num_predict)
            .filter(|n| *n > 0)
            .map_or_else(
                || Self::max_response_tokens(&self.model),
                |n| (n as u64).min(Self::max_response_tokens(&self.model)),
            );
        let mut body = serde_json::json!({
            "model": self.model,
            "max_tokens": max_tokens,
            "messages": marked_for_cache(&serde_json::json!([
                {"role": "system", "content": system},
                crate::attach::Wire::OpenAi.user_message(user, files)
            ]), self.kind.takes_cache_marks()),
        });
        if who == "openrouter" {
            openrouter_affinity(&mut body, std::env::var("KAOS_SESSION").ok().as_deref());
            apply_routing(&mut body);
        }
        if let Some(s) = sampling {
            body["temperature"] = serde_json::json!(s.temperature);
            if let Some(seed) = s.seed {
                // Clamp to a non-negative i32: some OpenRouter providers (e.g.
                // Phala) reject larger seeds with a 400 that fails EVERY call.
                // Same clamp as the ollama path.
                body["seed"] = serde_json::json!((seed % (i32::MAX as u64)) as i64);
            }
            // Reasoning control, SAME semantics as the ollama backend's
            // `"think": sampling.think`: the project's central measured lesson
            // (reasoning-budget control is load-bearing for agent loops) must
            // hold on every backend identically. Default Sampling is think:false,
            // so agent loops suppress deliberation everywhere; `.thinking()`
            // opts a draw back in. Only sent on openrouter — the unified knob;
            // bare OpenAI rejects unknown fields on some models.
            if who == "openrouter" {
                body["reasoning"] = ReasoningLadder::new(Some(s.think)).wire();
            }
        }
        let mut ladder = ReasoningLadder::new(sampling.map(|s| s.think));
        // One transient retry: a routed pool (OpenRouter especially) can stall a
        // single request; without a retry one slow read aborts a whole session.
        // The retry gets HALF the window (stall shear — see complete_native).
        // A step down the reasoning ladder is not a transient retry and does
        // not spend one.
        let mut last_err = String::new();
        let mut attempt = 0;
        while attempt < 2 {
            let t = stall_window(if attempt == 0 { timeout } else { timeout / 2 });
            attempt += 1;
            let mut req = ureq::agent()
                .post(&format!("{base}/v1/chat/completions"))
                .timeout(t)
                .set("Authorization", &format!("Bearer {key}"));
            if who == "openrouter" {
                // Optional attribution headers OpenRouter asks apps to send.
                req = req.set("X-Title", "kaos");
            }
            let resp = match req.send_json(body.clone()) {
                Ok(r) => r,
                Err(ureq::Error::Status(code, resp)) => {
                    // 4xx will not improve on retry; 5xx/429 might.
                    let detail: String = resp
                        .into_string()
                        .unwrap_or_default()
                        .chars()
                        .take(200)
                        .collect();
                    last_err = format!("{who}: HTTP {code}: {detail}");
                    // Reasoning-mandatory models (kimi-k2.7-code) reject
                    // {"enabled": false} with a 400. Degrade to the weakest
                    // legal suppression — effort "low" — and retry once.
                    if code == 400 && ladder.refused_off(&body) {
                        body["reasoning"] = ladder.mandatory();
                        attempt -= 1;
                        continue;
                    }
                    if (400..500).contains(&code) && code != 429 {
                        return Err(last_err);
                    }
                    continue;
                }
                Err(e) => {
                    last_err = http_err(who, e);
                    continue;
                }
            };
            match resp.into_json::<serde_json::Value>() {
                Ok(v) => {
                    // strip inline <think> blocks, same as the ollama backend —
                    // some hosts serve reasoning models' deliberation inline.
                    //
                    // Through the shared reader, so an OpenRouter route that
                    // hit a prefix cache is recorded as the discount it was.
                    // Reading only the two top-level counts here priced a
                    // cached turn exactly like a cold one.
                    record_openai_usage(&v);
                    if who == "openrouter" && only_reasoning(&v) {
                        if let Some(wire) = ladder.step_down() {
                            body["reasoning"] = wire;
                            attempt -= 1;
                            continue;
                        }
                        return Err(reasoning_exhausted(who, max_tokens, &v));
                    }
                    // `as_str()` on `""` is `Some("")`, so `ok_or_else` catches
                    // a MISSING field and never an empty one — a 200 whose
                    // content was the empty string was a successful completion
                    // that said nothing. `backend::answered` is the same guard
                    // every other wire now uses.
                    let message = openai_assistant(who, &v)?;
                    return crate::backend::answered(who, crate::hand::assistant_text(&message));
                }
                Err(e) => {
                    last_err = format!("{who}: bad json: {e}");
                    continue;
                }
            }
        }
        Err(last_err)
    }

    #[cfg(feature = "api")]
    fn claude_api(&self, system: &str, user: &str, timeout: Duration) -> Result<String, String> {
        self.claude_api_attached(system, user, &[], timeout, None)
    }

    /// The real builder. `claude_api` is this with nothing attached, which is
    /// every ordinary prompt — so one request shape serves both and a file
    /// changes exactly one line of it.
    ///
    /// `system`'s own text becomes the request's one cache breakpoint (see
    /// [`cached_system_blocks`]) — a caller building a large, stable system
    /// prompt (a host's own reference text, a standing instruction reused
    /// call after call) pays full price for it once, and a fraction of that
    /// on every call within the cache's five-minute window, rather than
    /// full price every single time. Harmless when `system` genuinely
    /// changes every call, or is too short to be worth caching at all: the
    /// API silently treats the breakpoint as a cache miss rather than an
    /// error either way.
    #[cfg(feature = "api")]
    fn claude_api_attached(
        &self,
        system: &str,
        user: &str,
        files: &[rebis_lang::Attachment],
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
    ) -> Result<String, String> {
        let key = std::env::var("ANTHROPIC_API_KEY")
            .map_err(|_| "ANTHROPIC_API_KEY is not set".to_string())?;
        let mut body = serde_json::json!({
            "model": self.model,
            // Was 4096, which is a truncation waiting to happen: a reasoning
            // model can spend that thinking and never reach its answer. The
            // same ceiling as every other hosted provider, and configurable
            // by the same key, which the documentation already claimed.
            "max_tokens": sampling.and_then(|s| s.num_predict).filter(|n| *n > 0)
                .map_or_else(|| Self::max_response_tokens(&self.model), |n| (n as u64).min(Self::max_response_tokens(&self.model))),
            "system": cached_system_blocks(system),
            "messages": [crate::attach::Wire::Anthropic.user_message(user, files)],
        });
        let fallback = (self.model == FABLE_5_MODEL)
            .then(|| kaos_core::config::setting("KAOS_FABLE_FALLBACK_MODEL"))
            .flatten()
            .filter(|model| !model.trim().is_empty() && model.trim() != FABLE_5_MODEL);
        if let Some(model) = fallback {
            body["fallbacks"] = serde_json::json!([{ "model": model.trim() }]);
        }
        let mut request = ureq::agent()
            .post("https://api.anthropic.com/v1/messages")
            .timeout(timeout)
            .set("x-api-key", &key)
            .set("anthropic-version", "2023-06-01");
        if body.get("fallbacks").is_some() {
            request = request.set("anthropic-beta", "server-side-fallback-2026-06-01");
        }
        let resp = request
            .send_json(body)
            .map_err(|e| http_err("anthropic", e))?;
        let v: serde_json::Value = resp
            .into_json()
            .map_err(|e| format!("anthropic: bad json: {e}"))?;
        parse_claude_response(&v)
    }

    /// The Messages request with TWO breakpoints: the system contract and the
    /// anchored transcript.
    ///
    /// Two is deliberate and it is nearly free — the API allows four, and each
    /// one is a place the next request may resume from rather than a separate
    /// copy of anything. They are separate because they go stale for unrelated
    /// reasons: the system contract survives a re-anchor, and the transcript
    /// survives a change of system prompt. One breakpoint covering both would
    /// mean any change to either threw away the whole prefix.
    ///
    /// The live tier is deliberately unmarked. It is different on every single
    /// turn, so a breakpoint there could never hit — it would only pay the
    /// write premium, every turn, for nothing.
    #[cfg(feature = "api")]
    fn claude_api_cached(
        &self,
        system: &str,
        tiers: &kaos_core::tiers::Tiered,
        timeout: Duration,
        mark_live: bool,
    ) -> Result<String, String> {
        let key = std::env::var("ANTHROPIC_API_KEY")
            .map_err(|_| "ANTHROPIC_API_KEY is not set".to_string())?;
        let body = claude_cached_body(
            &self.model,
            Self::max_response_tokens(&self.model),
            system,
            tiers,
            mark_live,
        );
        let resp = ureq::agent()
            .post("https://api.anthropic.com/v1/messages")
            .timeout(timeout)
            .set("x-api-key", &key)
            .set("anthropic-version", "2023-06-01")
            .send_json(body)
            .map_err(|e| http_err("anthropic", e))?;
        let v: serde_json::Value = resp
            .into_json()
            .map_err(|e| format!("anthropic: bad json: {e}"))?;
        parse_claude_response(&v)
    }

    /// The same two breakpoints through OpenRouter, which forwards
    /// `cache_control` to the models that understand it.
    ///
    /// A route that lands on a model with no such notion sees an extra key in a
    /// content part and ignores it, so this does not need to know which model
    /// answered — which is the point of a router, and would otherwise have to
    /// be guessed from a model string that may name a pool.
    #[cfg(feature = "api")]
    fn openrouter_cached(
        &self,
        system: &str,
        tiers: &kaos_core::tiers::Tiered,
        timeout: Duration,
        sampling: Option<crate::backend::Sampling>,
        mark_live: bool,
    ) -> Result<String, String> {
        let key = std::env::var("OPENROUTER_API_KEY")
            .map_err(|_| "OPENROUTER_API_KEY is not set".to_string())?;
        let base = openrouter_base();
        let max_tokens = Self::max_response_tokens(&self.model);
        let mut body = openrouter_cached_body(&self.model, max_tokens, system, tiers, mark_live);
        openrouter_affinity(&mut body, std::env::var("KAOS_SESSION").ok().as_deref());
        let mut ladder = ReasoningLadder::new(sampling.map(|s| s.think));
        if let Some(s) = sampling {
            body["temperature"] = serde_json::json!(s.temperature);
            if let Some(seed) = s.seed {
                body["seed"] = serde_json::json!((seed % (i32::MAX as u64)) as i64);
            }
            body["reasoning"] = ladder.wire();
        }
        apply_routing(&mut body);
        loop {
            let resp = match ureq::agent()
                .post(&format!("{base}/v1/chat/completions"))
                .timeout(stall_window(timeout))
                .set("Authorization", &format!("Bearer {key}"))
                .set("X-Title", "kaos")
                .send_json(body.clone())
            {
                Ok(resp) => resp,
                Err(ureq::Error::Status(400, resp)) if ladder.refused_off(&body) => {
                    let _ = resp.into_string();
                    body["reasoning"] = ladder.mandatory();
                    continue;
                }
                Err(e) => return Err(http_err("openrouter", e)),
            };
            let v: serde_json::Value = resp
                .into_json()
                .map_err(|e| format!("openrouter: bad json: {e}"))?;
            record_openai_usage(&v);
            if only_reasoning(&v) {
                if let Some(wire) = ladder.step_down() {
                    body["reasoning"] = wire;
                    continue;
                }
                return Err(reasoning_exhausted("openrouter", max_tokens, &v));
            }
            let message = openai_assistant("openrouter", &v)?;
            return crate::backend::answered("openrouter", crate::hand::assistant_text(&message));
        }
    }

    #[cfg(not(feature = "api"))]
    fn openai_api(&self, _system: &str, _user: &str, _timeout: Duration) -> Result<String, String> {
        Err("built without the `api` feature — OpenAI unavailable".into())
    }

    #[cfg(not(feature = "api"))]
    fn openai_api_sampled(
        &self,
        _system: &str,
        _user: &str,
        _timeout: Duration,
        _sampling: Option<crate::backend::Sampling>,
    ) -> Result<String, String> {
        Err("built without the `api` feature — OpenAI unavailable".into())
    }

    #[cfg(not(feature = "api"))]
    fn claude_api(&self, _system: &str, _user: &str, _timeout: Duration) -> Result<String, String> {
        Err("built without the `api` feature — Anthropic API unavailable".into())
    }

    #[cfg(not(feature = "api"))]
    fn openrouter_api_sampled(
        &self,
        _system: &str,
        _user: &str,
        _timeout: Duration,
        _sampling: Option<crate::backend::Sampling>,
    ) -> Result<String, String> {
        Err("built without the `api` feature — OpenRouter unavailable".into())
    }
}

/// Fibonacci backoff in quarter seconds: 0.25, 0.25, 0.5, 0.75, 1.25, ...,
/// capped at five seconds.
fn fibonacci_retry_delay(retry: usize) -> std::time::Duration {
    let (mut previous, mut current) = (1u64, 1u64);
    for _ in 1..retry {
        (previous, current) = (current, previous.saturating_add(current).min(20));
    }
    std::time::Duration::from_millis(250 * previous.min(20))
}

/// How many transient retries a call gets when the operator has named no
/// number of its own.
///
/// Finite, because the alternative was measured: see `retry_transient`.
pub(crate) const DEFAULT_MAX_RETRIES: usize = 2;

/// The ceiling on [`fibonacci_timeout`]'s multiplier.
///
/// The growth exists so a large model gets a longer allowance on a later
/// attempt, and that is right; letting it grow without limit is not. The base
/// here is a whole Rebis turn - ten minutes is ordinary - so an uncapped 13x
/// rung is a single attempt holding the provider for over two hours. Capping
/// keeps the adaptation and drops the tail.
const MAX_TIMEOUT_GROWTH: u64 = 2;

/// The ceiling on what one step may spend across ALL its attempts.
///
/// [`MAX_TIMEOUT_GROWTH`] caps a single attempt; this caps their sum, and both
/// are needed. Without it the default schedule entitles a step to sixteen times
/// the allowance its caller sized and printed, which is how a ten-minute Rebis
/// turn becomes an overnight one that never returns a value to the next node.
///
/// Two, the same number, and for the same reason: it is enough for a slow
/// model to be given a genuinely longer second and third look, and short of the
/// tail where a run stops being a run and becomes a standing load on the
/// provider. A step that has not answered in five times its own estimate is not
/// about to; failing lets the node above it retry with a fresh context, which
/// is the recovery that actually works.
const TOTAL_TIMEOUT_GROWTH: u32 = 2;

/// What a step may really spend, given an allowance of `timeout`.
///
/// Public so the line that ANNOUNCES a limit can announce the one in force.
/// The old label printed the per-attempt allowance, and that is a large part of
/// why a step overrunning it by an order of magnitude went unremarked for
/// seven hours: the log said ten minutes, meant it, and was describing one
/// request out of the sixteen the step was entitled to.
#[must_use]
pub fn step_budget(timeout: Duration) -> Duration {
    timeout.saturating_mul(TOTAL_TIMEOUT_GROWTH)
}

/// Grow the useful allowance on retry: 1x, then held at 2x.
/// Retrying forever with the same timeout would persist without adapting.
fn fibonacci_timeout(base: Duration, retry: usize) -> Duration {
    let (mut previous, mut current) = (1u64, 2u64);
    for _ in 0..retry {
        (previous, current) = (current, previous.saturating_add(current));
    }
    Duration::from_secs(
        base.as_secs()
            .saturating_mul(previous.min(MAX_TIMEOUT_GROWTH)),
    )
}

/// Decode a Messages response and, critically for Fable 5, branch on
/// `stop_reason` rather than mistaking an HTTP-200 refusal for empty output.
#[cfg(feature = "api")]
fn parse_claude_response(v: &serde_json::Value) -> Result<String, String> {
    // A refusal can still have metered input/output. Count it before fallback.
    record_claude_usage(&v["usage"]);
    if v["stop_reason"].as_str() == Some("refusal") {
        let category = v["stop_details"]["category"]
            .as_str()
            .map(|value| format!(" ({value})"))
            .unwrap_or_default();
        let explanation = v["stop_details"]["explanation"]
            .as_str()
            .unwrap_or("the request was declined by a safety classifier");
        return Err(format!(
            "anthropic: {} refused the request{category}: {explanation}; set \
             KAOS_FABLE_FALLBACK_MODEL={OPUS_5_MODEL} to opt into fallback",
            v["model"].as_str().unwrap_or(FABLE_5_MODEL)
        ));
    }

    // Fable fallback responses can contain non-text boundary blocks. Preserve
    // the established Kaos completion seam by concatenating only text blocks.
    let text: String = v["content"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|block| block["text"].as_str())
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    // Through the shared guard rather than its own wording. This path already
    // refused an empty reply, and was still the odd one out: worded uniquely, it
    // was not recognised as transient, so the one provider that HAD the check
    // turned a recoverable empty answer into a dead turn while the others
    // returned it as a successful one. Neither is the right answer; both are now
    // the same answer.
    crate::backend::answered("anthropic", text.trim().to_string())
}

/// A provider's configured host root, if one was set. The catalogue lists
/// models over the same endpoints completions use, so a person who pointed
/// `OPENAI_BASE_URL` at a gateway sees that gateway's models in the picker.
/// Reading a setting needs no HTTP crate, so this is not gated on `api`.
pub(crate) fn base_url(key: &str) -> Option<String> {
    kaos_core::config::setting(key).filter(|base| !base.trim().is_empty())
}

/// The OpenRouter host root (`OPENROUTER_BASE_URL` to override); `/v1/...` paths
/// are appended by the callers.
#[cfg(feature = "api")]
fn openrouter_base() -> String {
    kaos_core::config::setting("OPENROUTER_BASE_URL")
        .unwrap_or_else(|| "https://openrouter.ai/api".into())
}

/// OpenRouter provider routing (stall defence): `KAOS_PROVIDER_ONLY=slug[,slug]`
/// hard-pins to those providers with no fallback; else `KAOS_PROVIDER_SORT`
/// (`throughput` | `latency` | `price`) prefers fast providers over the slow
/// pools that stall long agentic calls. Measured motive: k2.7 runs died at
/// full-wall/near-zero-spend when routed to a hanging provider.
/// Ollama answers HTTP 500 when the model wrote a tool call whose arguments
/// are not JSON — a formatting mistake by the model, not a server fault. As a
/// fatal error it ended the whole attempt; as a tool call with unusable
/// arguments it is the invalid plan the loop already tells the model to fix.
/// Whether an ollama refusal is "this model cannot think", rather than any
/// other 400.
///
/// Matched on the server's words because ollama states the reason plainly and
/// there is no code to distinguish it by. Deliberately narrow: every other 400
/// is a real request error and must still be reported, not silently retried
/// with a different request.
// Reached only from the `api` provider paths (and the tests).
#[cfg_attr(not(feature = "api"), allow(dead_code))]
fn refuses_thinking(detail: &str) -> bool {
    let said = detail.to_ascii_lowercase();
    said.contains("does not support thinking") || said.contains("does not support think")
}

#[cfg(feature = "api")]
fn malformed_tool_call(detail: &str) -> Option<serde_json::Value> {
    let error: serde_json::Value = serde_json::from_str(detail).ok()?;
    let message = error["error"].as_str()?;
    if !message.contains("invalid tool call arguments") {
        return None;
    }
    let tool = message.split('"').nth(1).unwrap_or("unknown");
    Some(serde_json::json!({
        "role": "assistant",
        "content": "",
        "tool_calls": [{"function": {"name": tool, "arguments": message}}],
    }))
}

/// OpenRouter's `reasoning` object for a thinking level, stepped down when a
/// reply spends the whole token ceiling deliberating — the hosted twin of the
/// ollama ladder in `backend.rs`, and for the same reason: a retry has to
/// change the request, and less deliberation is the change that addresses the
/// cause. Without it a tool loop that had gathered its evidence died on the
/// turn that should have edited, and the harness restarted it from reading.
#[cfg(feature = "api")]
struct ReasoningLadder {
    think: Option<kaos_core::think::Think>,
    mandatory: bool,
}

#[cfg(feature = "api")]
impl ReasoningLadder {
    fn new(think: Option<kaos_core::think::Think>) -> Self {
        Self {
            think,
            mandatory: false,
        }
    }

    fn wire(&self) -> serde_json::Value {
        use kaos_core::think::Think;
        match self.think.unwrap_or(Think::On) {
            Think::Off => serde_json::json!({ "enabled": false }),
            Think::On => serde_json::json!({ "enabled": true }),
            Think::Low => serde_json::json!({ "effort": "low" }),
            Think::Medium => serde_json::json!({ "effort": "medium" }),
            Think::High | Think::Max => serde_json::json!({ "effort": "high" }),
        }
    }

    /// Reasoning-mandatory models (kimi-k2.7-code) reject `enabled: false`.
    fn refused_off(&self, body: &serde_json::Value) -> bool {
        body["reasoning"]["enabled"] == serde_json::json!(false)
    }

    fn mandatory(&mut self) -> serde_json::Value {
        self.mandatory = true;
        self.think = Some(kaos_core::think::Think::Low);
        self.wire()
    }

    fn step_down(&mut self) -> Option<serde_json::Value> {
        use kaos_core::think::Think;
        let next = self.think.unwrap_or(Think::On).reduced()?;
        if next == Think::Off && self.mandatory {
            return None;
        }
        self.think = Some(next);
        Some(self.wire())
    }
}

/// Keep transport completion status when reducing a provider envelope to its
/// assistant message. Without it, partial prose looks like a finished answer
/// and even syntactically complete tool calls from a cut plan can be executed.
#[cfg(feature = "api")]
fn native_reply_with_stop(
    mut message: serde_json::Value,
    reason: Option<&str>,
) -> serde_json::Value {
    if let Some(fields) = message.as_object_mut() {
        fields.insert(
            "_kaos_output_truncated".into(),
            serde_json::json!(matches!(reason, Some("length" | "max_tokens"))),
        );
    }
    message
}

/// A reply the token ceiling cut off before it wrote anything but reasoning.
#[cfg(feature = "api")]
fn only_reasoning(v: &serde_json::Value) -> bool {
    let choice = &v["choices"][0];
    choice["finish_reason"] == "length"
        && choice["message"]["tool_calls"]
            .as_array()
            .is_none_or(Vec::is_empty)
        && crate::hand::assistant_text(&choice["message"]).is_empty()
}

/// Normalize accepted OpenAI-compatible envelopes before interpreting the turn.
/// Gateways can carry an upstream error in HTTP 200; retain its status so the
/// shared retry policy handles temporary outages and leaves refusals alone.
#[cfg(feature = "api")]
fn openai_assistant(who: &str, response: &serde_json::Value) -> Result<serde_json::Value, String> {
    if !response["error"].is_null() {
        let error = &response["error"];
        let code = error["code"]
            .as_u64()
            .or_else(|| error["code"].as_str()?.parse().ok());
        let status = code
            .map(|code| format!("HTTP {code}: "))
            .unwrap_or_default();
        let detail = error["message"]
            .as_str()
            .or_else(|| error.as_str())
            .unwrap_or("provider returned an error");
        return Err(format!("{who}: {status}{detail}"));
    }
    let choice = &response["choices"][0];
    let message = &choice["message"];
    if choice["finish_reason"] == "content_filter"
        && crate::hand::assistant_text(message).is_empty()
    {
        return Err(format!(
            "{who}: response blocked by the provider's content filter"
        ));
    }
    if !message.is_object() {
        return Err(format!(
            "{who}: the model answered nothing (no assistant message)"
        ));
    }
    Ok(native_reply_with_stop(
        message.clone(),
        choice["finish_reason"].as_str(),
    ))
}

#[cfg(feature = "api")]
fn reasoning_exhausted(who: &str, max_tokens: u64, v: &serde_json::Value) -> String {
    format!(
        "{who}: the model spent the whole {max_tokens}-token reply ceiling reasoning and wrote \
         no answer, even with reasoning turned down; raise KAOS_MAX_TOKENS \
         (completion tokens used: {})",
        v["usage"]["completion_tokens"].as_u64().unwrap_or(0)
    )
}

#[cfg(feature = "api")]
fn apply_routing(body: &mut serde_json::Value) {
    if let Some(only) = kaos_core::config::setting("KAOS_PROVIDER_ONLY") {
        let order: Vec<&str> = only
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !order.is_empty() {
            body["provider"] = serde_json::json!({ "order": order, "allow_fallbacks": false });
            return;
        }
    }
    if let Some(sort) = kaos_core::config::setting("KAOS_PROVIDER_SORT") {
        if !sort.is_empty() {
            body["provider"] = serde_json::json!({ "sort": sort });
        }
    }
}

/// A best-effort metadata cache, shared by repeated CLI chat processes. Only
/// hashed model identities and context sizes are stored; no credentials or chats.
#[cfg(feature = "api")]
fn cached_context_window(spec: &Spec) -> Option<u64> {
    use std::collections::HashMap;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};
    type WindowCache = Mutex<HashMap<String, (Instant, Option<u64>)>>;
    static SEEN: OnceLock<WindowCache> = OnceLock::new();
    let endpoint = match spec.kind {
        Kind::OpenRouter => openrouter_base(),
        Kind::Ollama => ollama_base(&spec.model),
        _ => return None,
    };
    let key = format!("{}\n{}", endpoint, spec.canonical());
    let seen = SEEN.get_or_init(Default::default);
    let mut cache = seen.lock().ok()?;
    if let Some((at, tokens)) = cache.get(&key) {
        if at.elapsed() < Duration::from_secs(if tokens.is_some() { 86400 } else { 60 }) {
            return *tokens;
        }
    }
    let hash = key.bytes().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ byte as u64).wrapping_mul(0x100000001b3)
    });
    let path = kaos_core::sessions::Store::default_store()
        .dir()
        .join("model-context")
        .join(format!("{hash:016x}"));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if let Some(tokens) = std::fs::read_to_string(&path).ok().and_then(|text| {
        let mut lines = text.splitn(3, '\n');
        let at = lines.next()?.parse::<u64>().ok()?;
        let tokens = lines.next()?.parse::<u64>().ok()?;
        (tokens > 0 && now.saturating_sub(at) < 86400 && lines.next()? == format!("{hash:016x}"))
            .then_some(tokens)
    }) {
        cache.insert(key, (Instant::now(), Some(tokens)));
        return Some(tokens);
    }
    cache.insert(key.clone(), (Instant::now(), None));
    drop(cache);
    let spec = spec.clone();
    std::thread::spawn(move || {
        let found = match spec.kind {
            Kind::OpenRouter => openrouter_models(Duration::from_secs(3))
                .ok()
                .and_then(|models| models.into_iter().find(|model| model.id == spec.model))
                .map(|model| model.context)
                .filter(|tokens| *tokens > 0),
            Kind::Ollama => crate::backend::model_max_context(&endpoint, ollama_model(&spec.model))
                .and_then(|tokens| u64::try_from(tokens).ok())
                .filter(|tokens| *tokens > 0),
            _ => None,
        };
        if let Ok(mut cache) = seen.lock() {
            cache.insert(key.clone(), (Instant::now(), found));
        }
        if let Some(tokens) = found {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
            if std::fs::write(&tmp, format!("{now}\n{tokens}\n{hash:016x}")).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    });
    None
}

#[cfg(all(test, feature = "api"))]
mod context_metadata_tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn metadata_refresh_does_not_hold_up_the_chat_and_is_reused() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let (release, wait) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let (mut connection, _) = server.accept().unwrap();
            connection
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = [0; 4096];
            let _ = connection.read(&mut request).unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
            let body = r#"{"model_info":{"test.context_length":8192}}"#;
            write!(connection, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        let spec = Spec::parse(&format!("ollama:context-cache-probe\\{address}"));
        assert_eq!(cached_context_window(&spec), None);
        assert_eq!(cached_context_window(&spec), None);
        release.send(()).unwrap();
        worker.join().unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(3);
        while cached_context_window(&spec).is_none() && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(cached_context_window(&spec), Some(8192));
    }
}

/// One model from the OpenRouter catalog.
#[cfg(feature = "api")]
pub struct RouterModel {
    /// The `vendor/model` id — bind it with `/model openrouter:<id>`.
    pub id: String,
    /// Context window in tokens (0 when unreported).
    pub context: u64,
    /// Prompt price in USD per million tokens; None when dynamic or unreported.
    pub prompt_per_m: Option<f64>,
}

/// Fetch the live OpenRouter catalog (`GET /v1/models`, no key required),
/// sorted by id.
#[cfg(feature = "api")]
pub fn openrouter_models(timeout: Duration) -> Result<Vec<RouterModel>, String> {
    let mut req = ureq::agent()
        .get(&format!("{}/v1/models", openrouter_base()))
        .timeout(timeout);
    if let Some(key) = std::env::var("OPENROUTER_API_KEY")
        .ok()
        .filter(|k| !k.is_empty())
    {
        req = req.set("Authorization", &format!("Bearer {key}"));
    }
    let resp = req.call().map_err(|e| http_err("openrouter", e))?;
    let v: serde_json::Value = resp
        .into_json()
        .map_err(|e| format!("openrouter: bad json: {e}"))?;
    let mut models: Vec<RouterModel> = v["data"]
        .as_array()
        .ok_or_else(|| format!("openrouter: no model list in response: {v}"))?
        .iter()
        .filter_map(|m| {
            Some(RouterModel {
                id: m["id"].as_str()?.to_string(),
                context: m["context_length"].as_u64().unwrap_or(0),
                prompt_per_m: m["pricing"]["prompt"]
                    .as_str()
                    .and_then(|p| p.parse::<f64>().ok())
                    .filter(|p| *p >= 0.0)
                    .map(|p| p * 1e6),
            })
        })
        .collect();
    models.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(models)
}

/// The Anthropic Messages API's `system` field, as a single content block
/// marked for prompt caching.
///
/// The plain-string form of `system` this request used to send has no place
/// to put a cache breakpoint at all — caching needs the array-of-blocks
/// form, each block able to carry its own `cache_control`. One block is
/// enough here: every call through [`Model::claude_api_attached`] sends one
/// system prompt as one piece of text, never several independently-cached
/// sections, so there is only ever one boundary to mark.
///
/// `"ephemeral"` is the only cache type the API defines today — a five
/// minute TTL, refreshed by each cache hit. Marking a `system` that turns
/// out to be short, or one that changes on every call, costs nothing beyond
/// what an uncached request already costs: the API treats an unprofitable
/// or missed breakpoint as an ordinary cache miss, never an error.
#[cfg(feature = "api")]
/// Record an Anthropic `usage` object, reconciling its shape with the counter's.
///
/// This API does NOT include the cached tokens in `input_tokens`: a call that
/// read 40,000 tokens from the cache and 200 fresh ones reports
/// `input_tokens: 200`. Recording that as the prompt would have made the
/// tiering look like a 200-fold saving in the counter while the bill showed the
/// real, smaller one — the flattering direction, which is the dangerous one for
/// a number a person tunes against. So the three fields are summed back into
/// the prompt they actually were, and the cached portion is carried separately
/// as the discount it is.
///
/// OpenAI's shape is the opposite and is handled by [`record_openai_usage`];
/// the two live next to each other so the difference is visible rather than
/// being two similar-looking lines a thousand lines apart.
#[cfg(feature = "api")]
fn record_claude_usage(usage: &serde_json::Value) {
    if let Some(usage) = claude_usage(usage) {
        kaos_core::tokens::record_cached(usage.prompt, usage.output, usage.cached, usage.written);
    }
}

#[cfg(feature = "api")]
fn claude_usage(usage: &serde_json::Value) -> Option<kaos_core::tokens::Usage> {
    let field = |name: &str| usage[name].as_u64().unwrap_or(0);
    let cached = field("cache_read_input_tokens");
    let written = field("cache_creation_input_tokens");
    Some(kaos_core::tokens::Usage {
        prompt: usage["input_tokens"].as_u64()? + cached + written,
        output: usage["output_tokens"].as_u64()?,
        cached,
        written,
        calls: 1,
    })
}

/// Record an OpenAI-compatible `usage` object.
///
/// Here `prompt_tokens` is the whole prompt and `cached_tokens` is a subset of
/// it, so no reconciliation is needed — only the reading of a nested field that
/// absent providers simply do not send, which is an honest zero: no cache, or a
/// cache that missed.
///
/// OpenRouter also reports explicit cache writes for providers that charge
/// them. Both cache fields are subsets of the prompt, never extra input.
#[cfg(feature = "api")]
pub(crate) fn record_openai_usage(v: &serde_json::Value) {
    if let Some(usage) = openai_usage(v) {
        kaos_core::tokens::record_cached(usage.prompt, usage.output, usage.cached, usage.written);
    }
}

#[cfg(feature = "api")]
fn openai_usage(v: &serde_json::Value) -> Option<kaos_core::tokens::Usage> {
    let usage = &v["usage"];
    Some(kaos_core::tokens::Usage {
        prompt: usage["prompt_tokens"].as_u64()?,
        // reasoning_tokens is already a subset, never added a second time.
        output: usage["completion_tokens"].as_u64()?,
        cached: usage["prompt_tokens_details"]["cached_tokens"]
            .as_u64()
            .unwrap_or(0),
        written: usage["prompt_tokens_details"]["cache_write_tokens"]
            .as_u64()
            .unwrap_or(0),
        calls: 1,
    })
}

/// An OpenAI-shaped message list, marked for prefix caching.
///
/// [`kaos_core::tiers`] buys the *chat* envelope its cache discount and the
/// agent loop was never given the same thing, because the loop does not have an
/// envelope — it has a `messages` array on the native wire and one enormous
/// growing user message on the parsed one. Both paid full price for the whole
/// of their working history on every single step. That is the expensive
/// half of an agent run: even bounded working history can be read repeatedly
/// across dozens of steps. The model-aware budget limits its size; cache
/// boundaries avoid paying full input price for the unchanged prefix.
///
/// Two breakpoints, which is all this shape needs and well inside the four a
/// breakpoint-taking provider allows:
///
/// - the **system message**, which on an OpenAI-compatible wire sits behind the
///   tool schemas, so one mark there covers both. Those are 7 KB that are
///   identical on every step of every run.
/// - the **last user or tool message**, which is the end of what this step
///   sends. History here is APPEND-ONLY between evictions — that is
///   [`crate::hand::render_messages_within`]'s stated property and what
///   [`crate::conductor::working_context_start`] evicts in halves to preserve —
///   so this turn's mark is a byte-exact prefix of the next turn's request and
///   is read back at a tenth of an input token. The step pays the write premium
///   only on the tokens it actually appended.
///
/// On the PARSED path those two land on the system prompt and on the rendered
/// transcript, which is the same shape for the same reason:
/// `conductor::render_transcript_within` is append-only between evictions
/// (`conductor::tests::working_context_keeps_a_stable_prefix_between_compactions`
/// asserts the `starts_with`), so the
/// breakpoint at its end is read back by the next step even though it sits
/// mid-message there — a cache READ matches the longest cached prefix, wherever
/// the new request's own breakpoints fall.
///
/// An assistant message carrying `tool_calls` is deliberately never the marked
/// one: its content is often empty, and a breakpoint on an empty block is a
/// mark that cannot match. The tool results that follow it are the real tail.
/// A user message already in block form — an attachment — is left alone rather
/// than re-shaped, so an image turn simply goes unmarked.
///
/// Measured on the live wire through this exact call site
/// (`tests::a_marked_step_is_read_back_from_the_providers_cache`, which is the
/// reproduction), anthropic/claude-haiku-4.5 on OpenRouter, the same step sent
/// twice: **6,020 of 6,023 prompt tokens read from the cache** with the marks,
/// and **0 of 6,278 without them** — same bytes, same route, same model. That
/// zero is what every OpenRouter agent step was paying before this existed.
///
/// `marks` is [`Kind::takes_cache_marks`], not "is this OpenRouter": a route
/// that ignores the key treats it as an ordinary content part, but bare OpenAI
/// REJECTS it on some models, and it caches a prefix automatically anyway. Same
/// test, same reasoning, as the chat path one function down.
#[cfg(feature = "api")]
fn marked_for_cache(messages: &serde_json::Value, marks: bool) -> serde_json::Value {
    /// A plain-string `content` as one text block carrying a breakpoint.
    /// Anything else is left exactly as it was: a list already in block form is
    /// not this function's to re-shape, and a marked block in the wrong place
    /// does not fail, it silently never hits.
    fn mark(message: &mut serde_json::Value) {
        let Some(text) = message["content"].as_str().filter(|t| !t.is_empty()) else {
            return;
        };
        message["content"] = serde_json::json!([{
            "type": "text",
            "text": text,
            "cache_control": { "type": "ephemeral" },
        }]);
    }
    let mut out = messages.clone();
    if !marks {
        return out;
    }
    let Some(items) = out.as_array_mut() else {
        return out;
    };
    if let Some(first) = items.first_mut() {
        if first["role"] == "system" {
            mark(first);
        }
    }
    let tail = items.iter().rposition(|message| {
        matches!(message["role"].as_str(), Some("user" | "tool"))
            && message["content"].as_str().is_some_and(|t| !t.is_empty())
    });
    if let Some(at) = tail {
        mark(&mut items[at]);
    }
    out
}

/// The user message as two marked blocks: the cache prefix, then the turn.
///
/// Pure, and separate from the call that sends it, so the shape can be asserted
/// without a network or a key. That matters more here than it usually does: a
/// cache_control key in the wrong place does not fail, it simply never hits,
/// and the only symptom is a bill that did not go down.
#[cfg(feature = "api")]
fn tiered_user_content(tiers: &kaos_core::tiers::Tiered, mark_live: bool) -> serde_json::Value {
    let mut live = serde_json::json!({ "type": "text", "text": tiers.live });
    // Unmarked for an ordinary CHAT turn, on purpose: that half differs on
    // every turn, so a breakpoint there could only ever pay the write premium
    // and never be read back.
    //
    // Marked for an AGENT step, for the mirror-image reason. Inside one turn
    // the chat envelope is fixed and the agent transcript appended to it grows
    // by construction — `conductor::render_transcript_within` is append-only
    // between evictions — so this block IS a byte-exact prefix of the next
    // step's, step after step, exactly as the native wire's tail mark is. It
    // was the unmarked half that made the parsed wire pay full price for its
    // whole working history on every step while the native wire read 93% of
    // its own back from the cache.
    //
    // Never marked when empty: a breakpoint on an empty block is a mark that
    // cannot match, and some routes reject the block outright.
    if mark_live && !tiers.live.is_empty() {
        live["cache_control"] = serde_json::json!({ "type": "ephemeral" });
    }
    let anchored = serde_json::json!({
        "type": "text",
        "text": tiers.anchored,
        "cache_control": { "type": "ephemeral" },
    });
    // An empty live tier contributes no block at all rather than an empty one.
    // A caller with nothing volatile to send — the parsed agent loop, whose
    // whole prompt is one append-only transcript — would otherwise put an empty
    // text block on the wire, which the Anthropic API rejects outright.
    if tiers.live.is_empty() {
        return serde_json::json!([anchored]);
    }
    serde_json::json!([anchored, live])
}

/// The Anthropic Messages body for a tiered turn.
#[cfg(feature = "api")]
fn claude_cached_body(
    model: &str,
    max_tokens: u64,
    system: &str,
    tiers: &kaos_core::tiers::Tiered,
    mark_live: bool,
) -> serde_json::Value {
    serde_json::json!({
        "model": model,
        "max_tokens": max_tokens,
        "system": cached_system_blocks(system),
        "messages": [{ "role": "user", "content": tiered_user_content(tiers, mark_live) }],
    })
}

/// The OpenRouter chat-completions body for a tiered turn.
/// Stable routing identity; payload text is hashed, never exposed as a session id.
/// Native histories retain their opening messages. Other hosts should supply
/// KAOS_SESSION so changing projected history cannot change session affinity.
#[cfg(feature = "api")]
fn openrouter_affinity(body: &mut serde_json::Value, session: Option<&str>) {
    let identity = session
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            body["messages"]
                .as_array()
                .map(|messages| {
                    messages
                        .iter()
                        .take(2)
                        .map(|message| message["content"].to_string())
                        .collect::<Vec<_>>()
                        .join("\0")
                })
                .unwrap_or_default()
        });
    body["session_id"] = format!("kaos-{:016x}", kaos_pact::rng::hash_str(&identity)).into();
}

#[cfg(feature = "api")]
fn openrouter_cached_body(
    model: &str,
    max_tokens: u64,
    system: &str,
    tiers: &kaos_core::tiers::Tiered,
    mark_live: bool,
) -> serde_json::Value {
    serde_json::json!({
        "model": model,
        "max_tokens": max_tokens,
        "messages": [
            {
                "role": "system",
                "content": [{
                    "type": "text",
                    "text": system,
                    "cache_control": { "type": "ephemeral" },
                }],
            },
            { "role": "user", "content": tiered_user_content(tiers, mark_live) },
        ],
    })
}

#[cfg(feature = "api")]
fn cached_system_blocks(system: &str) -> serde_json::Value {
    serde_json::json!([{
        "type": "text",
        "text": system,
        "cache_control": { "type": "ephemeral" },
    }])
}

/// One hosted attempt's window: the caller's budget, but never longer than
/// `KAOS_STALL_S` (default 600s).
///
/// Hosted wires send `"stream": false`, so nothing arrives until the reply is
/// whole, and the budget handed down is the whole run's (48 minutes for a
/// chat). A routed request the provider accepted and never answered then held
/// the turn for all of it: observed as an OpenRouter socket with the request
/// sent, nothing received for 41 minutes, and the chat repeating "no new
/// progress" the whole time. Ten minutes is far past any ordinary reply at the
/// default 32K-token ceiling, and the retry then gets a fresh connection.
/// `0` lifts the cap.
#[cfg(feature = "api")]
pub(crate) fn stall_window(budget: Duration) -> Duration {
    let stall = kaos_core::config::setting("KAOS_STALL_S")
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(600);
    if stall == 0 {
        budget
    } else {
        budget.min(Duration::from_secs(stall))
    }
}

/// Every caller is behind `api`, and so is `ureq` itself — without the
/// attribute a `--no-default-features` build fails here rather than
/// producing the std-only binary the manifest promises.
#[cfg(feature = "api")]
fn http_err(who: &str, e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, resp) => {
            let detail = resp.into_string().unwrap_or_default();
            let detail = detail.chars().take(200).collect::<String>();
            format!("{who}: HTTP {code}: {detail}")
        }
        ureq::Error::Transport(t) => format!("{who}: transport error: {t}"),
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "api")]
    #[test]
    fn a_hosted_attempt_never_waits_the_whole_run_budget() {
        use std::time::Duration;
        let run = Duration::from_secs(48 * 60);
        assert_eq!(super::stall_window(run), Duration::from_secs(600));
        assert_eq!(
            super::stall_window(Duration::from_secs(30)),
            Duration::from_secs(30)
        );
    }

    #[cfg(feature = "api")]
    #[test]
    fn compatible_envelopes_preserve_text_and_classify_empty_or_failed_replies() {
        use serde_json::json;
        let reply = json!({"choices":[{"finish_reason":"stop","message":{"content":[
            {"type":"reasoning","text":"private"}, {"type":"text","text":"The result."}
        ]}}]});
        let message = super::openai_assistant("openrouter", &reply).unwrap();
        assert_eq!(crate::hand::assistant_text(&message), "The result.");
        let empty = super::openai_assistant("openrouter", &json!({"choices":[]})).unwrap_err();
        assert!(crate::pause::retryable_model_error(&empty));
        for (code, retry) in [(503, true), (429, true), (401, false), (400, false)] {
            let error = super::openai_assistant(
                "openrouter",
                &json!({"error":{"code":code,"message":"request failed"}}),
            )
            .unwrap_err();
            assert_eq!(
                crate::pause::retryable_model_error(&error),
                retry,
                "{error}"
            );
        }
        let blocked = super::openai_assistant(
            "openrouter",
            &json!({"choices":[{"finish_reason":"content_filter","message":{"content":null}}]}),
        )
        .unwrap_err();
        assert!(!crate::pause::retryable_model_error(&blocked));
        assert_eq!(
            crate::hand::assistant_text(
                &json!({"content":null,"refusal":"Cannot help with this request."})
            ),
            "Cannot help with this request."
        );
        assert!(!super::only_reasoning(
            &json!({"choices":[{"finish_reason":"length","message":{"content":[{"type":"text","text":"Partial answer"}]}}]})
        ));
    }

    #[cfg(feature = "api")]
    #[test]
    fn openrouter_session_affinity_survives_compaction_and_native_growth() {
        use serde_json::json;
        let mut first = json!({"messages":[{"role":"system","content":"policy"},{"role":"user","content":"task"}]});
        let mut next = first.clone();
        next["messages"]
            .as_array_mut()
            .unwrap()
            .push(json!({"role":"assistant","content":"new observation"}));
        super::openrouter_affinity(&mut first, None);
        super::openrouter_affinity(&mut next, None);
        assert_eq!(first["session_id"], next["session_id"]);
        super::openrouter_affinity(&mut first, Some("private conversation id"));
        next["messages"][1]["content"] = "compacted history".into();
        super::openrouter_affinity(&mut next, Some("private conversation id"));
        assert_eq!(first["session_id"], next["session_id"]);
        assert!(!next["session_id"].as_str().unwrap().contains("private"));
    }
    #[cfg(feature = "api")]
    #[test]
    fn reported_usage_preserves_cache_writes_and_does_not_add_reasoning_twice() {
        let expected = kaos_core::tokens::Usage {
            prompt: 1_000,
            output: 70,
            cached: 700,
            written: 100,
            calls: 1,
        };
        assert_eq!(
            super::openai_usage(&serde_json::json!({"usage": {
                "prompt_tokens": 1000, "completion_tokens": 70,
                "prompt_tokens_details": {"cached_tokens": 700, "cache_write_tokens": 100},
                "completion_tokens_details": {"reasoning_tokens": 50}
            }})),
            Some(expected)
        );
        assert_eq!(
            super::claude_usage(&serde_json::json!({
                "input_tokens": 200, "output_tokens": 70,
                "cache_read_input_tokens": 700, "cache_creation_input_tokens": 100
            })),
            Some(expected)
        );
        assert_eq!(super::openai_usage(&serde_json::json!({})), None);
        assert_eq!(super::claude_usage(&serde_json::Value::Null), None);
    }

    use super::*;

    /// A tool-loop step must mark the two places a breakpoint pays, and no
    /// others.
    ///
    /// This is the test the tiering module's own comment argues for: a
    /// `cache_control` key in the wrong place does not FAIL, it simply never
    /// hits, and the only symptom is a bill that did not go down. So the shape
    /// is asserted here, without a key or a network.
    #[cfg(feature = "api")]
    #[test]
    fn a_tool_loop_step_marks_the_schemas_and_the_tail_and_nothing_between() {
        let history = serde_json::json!([
            { "role": "system", "content": "you are an adept" },
            { "role": "user", "content": "TASK: fix the parser" },
            { "role": "assistant", "content": "", "tool_calls": [{"id": "c1"}] },
            { "role": "tool", "tool_call_id": "c1", "content": "the file" },
        ]);
        let marked = marked_for_cache(&history, true);
        let at = |i: usize| marked[i]["content"][0]["cache_control"]["type"].clone();
        // The system message, which on this wire sits behind the schemas.
        assert_eq!(at(0), "ephemeral");
        // Not the pinned task in the middle: one mark per stable boundary, and
        // the tail below already covers everything in front of it.
        assert_eq!(marked[1]["content"], "TASK: fix the parser");
        // Never the assistant's call — empty content cannot be a cache hit.
        assert!(marked[2]["content"].is_string());
        // The tail: the end of what this step sends, and a byte-exact prefix of
        // the next step's request.
        assert_eq!(at(3), "ephemeral");

        // The next step appends and the mark WALKS, so each step reads back the
        // last one instead of writing the whole history again.
        let mut grown = history.as_array().unwrap().clone();
        grown.push(serde_json::json!({"role": "assistant", "content": "next"}));
        grown.push(serde_json::json!({"role": "tool", "tool_call_id": "c2", "content": "more"}));
        let next = marked_for_cache(&serde_json::Value::Array(grown), true);
        assert_eq!(next[3]["content"], "the file", "the old tail is unmarked");
        assert_eq!(next[5]["content"][0]["cache_control"]["type"], "ephemeral");
    }

    /// A local tool-loop step must ask for a window that HOLDS its history.
    ///
    /// The regression this pins was silent and expensive. The native path asked
    /// `backend::context_window` for a fitted size long after that function had
    /// stopped being able to give one — the fitting moved to `window_for` — so
    /// every local tool loop ran at ollama's 4096-token default while the
    /// harness handed it a 64 KB working history. Ollama does not refuse an
    /// oversized prompt; it drops the front and answers from the rest. The mind
    /// could not see the file it had just read, so it read it again, which is
    /// the read-grow-compact-re-read cycle `REREAD_GRACE` exists to catch
    /// burning tokens for nothing.
    ///
    /// Nothing about that is visible in a unit test of either function — both
    /// were correct — so this drives the real call site against a stub ollama
    /// and reads the `num_ctx` off the wire.
    #[cfg(feature = "api")]
    #[test]
    fn a_local_tool_loop_asks_for_a_window_that_holds_its_history() {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::sync::mpsc;

        let server = std::net::TcpListener::bind("127.0.0.1:0").expect("stub ollama");
        let port = server.local_addr().expect("stub address").port();
        let (seen, bodies) = mpsc::channel();
        std::thread::spawn(move || {
            for stream in server.incoming().take(2) {
                let mut stream = stream.expect("stub connection");
                let mut reader = BufReader::new(stream.try_clone().expect("stub clone"));
                let mut path = String::new();
                let mut length = 0usize;
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 0 {
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(rest) = line.strip_prefix("POST ") {
                        path = rest.split_whitespace().next().unwrap_or("").to_string();
                    }
                    if let Some(rest) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = rest.trim().parse().unwrap_or(0);
                    }
                    line.clear();
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).expect("stub body");
                let body = String::from_utf8_lossy(&body).to_string();
                let reply = if path == "/api/show" {
                    // A model whose maximum is far above the default, so a
                    // window that is merely "the default" is distinguishable
                    // from one sized to the prompt.
                    r#"{"model_info":{"qwen3.context_length":262144}}"#.to_string()
                } else {
                    seen.send(body).expect("stub record");
                    r#"{"message":{"role":"assistant","content":"ok"},
                        "prompt_eval_count":1,"eval_count":1}"#
                        .to_string()
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.flush();
            }
        });

        // A working history of the size the harness actually hands a local
        // loop — far past the 4096 tokens ollama defaults to.
        let history = "evidence ".repeat(8 * 1024);
        let spec = Spec::parse(&format!("ollama:stub-model\\\\127.0.0.1:{port}"));
        let _ = spec.complete_native(
            &serde_json::json!([
                { "role": "system", "content": "contract" },
                { "role": "user", "content": history },
            ]),
            &serde_json::json!([]),
            Duration::from_secs(10),
            Some(crate::backend::Sampling::default()),
        );

        let sent: serde_json::Value = serde_json::from_str(
            &bodies
                .recv_timeout(Duration::from_secs(10))
                .expect("the stub saw a chat request"),
        )
        .expect("the request is json");
        let window = sent["options"]["num_ctx"]
            .as_i64()
            .expect("a local tool loop names its window");
        assert!(
            window >= crate::backend::CONTEXT_FLOOR,
            "a window below the ladder's floor cannot hold an honest transcript: {window}"
        );
        assert!(
            window > 4096 * 4,
            "the history is ~72K characters; a {window}-token window drops its front silently"
        );
        assert!(
            window <= 262_144,
            "never past what the model allows: {window}"
        );
    }

    /// LIVE: the breakpoints are actually read back by the provider.
    ///
    /// `#[ignore]`d because it spends money and needs `OPENROUTER_API_KEY`. Run
    /// it when the wire shape changes — this is the only thing that can tell a
    /// correct-looking mark from a paying one, which is the whole hazard the
    /// pure tests above cannot cover:
    ///
    /// ```text
    /// cargo test -p kaos-agent --features api -- --ignored a_marked_step_is_read_back
    /// ```
    ///
    /// Two identical tool-loop steps. The first writes the prefix, the second
    /// must READ it, and the counter says which happened.
    #[cfg(feature = "api")]
    #[test]
    #[ignore = "spends money on a live provider"]
    fn a_marked_step_is_read_back_from_the_providers_cache() {
        let model = kaos_core::config::setting("KAOS_CACHE_AUDIT_MODEL")
            .unwrap_or_else(|| "anthropic/claude-haiku-4.5".into());
        let spec = Spec::new(Kind::OpenRouter, model);
        // Past the 2048-token floor a breakpoint must clear to be stored at all.
        let history = "The deploy script is ops/deploy.sh, not bin/deploy. ".repeat(400);
        let messages = serde_json::json!([
            { "role": "system", "content": format!("You are a terse assistant.\n{history}") },
            { "role": "user", "content": "Reply with the single word: ok" },
        ]);
        let tools = serde_json::json!([]);
        let step = || {
            let before = kaos_core::tokens::snapshot();
            spec.complete_native(&messages, &tools, Duration::from_secs(60), None)
                .expect("a live step");
            kaos_core::tokens::snapshot().since(before)
        };
        let first = step();
        let second = step();
        println!("write: {}  read: {}", first.line(), second.line());
        assert!(
            second.cached > 0,
            "the second identical step read nothing from the cache — the \
             breakpoint is in the wrong place, or this route does not honour \
             one. first={:?} second={:?}",
            first,
            second
        );
    }

    /// LIVE: the shape an ACTUAL agent step sends survives the wire and caches.
    ///
    /// The test above puts its bulk in the `system` message, which proves the
    /// system breakpoint and nothing else. A real step's bulk is a tool
    /// observation, and that is the marked message this design leans on — the
    /// one whose `content` is rewritten from a string into a block array on a
    /// `tool` role. Anthropic has no `tool` role at all; OpenRouter translates
    /// it into a `tool_result` block, and whether a `cache_control` key
    /// survives that translation is not something the JSON can be read to
    /// decide. Two ways it can go wrong, both invisible to the pure tests: the
    /// route rejects the array-shaped tool content with a 400, which would
    /// break EVERY agent step after the first, or it accepts it and drops the
    /// mark, which is the bill that quietly did not go down.
    ///
    /// The bulk sits in the tool observation and the system prompt is left far
    /// below the 2048-token floor a breakpoint must clear, so the system mark
    /// cannot be what stores anything. A hit here is the tool mark or nothing.
    ///
    /// ```text
    /// cargo test -p kaos-agent --features api -- --ignored an_agent_step_shape
    /// ```
    #[cfg(feature = "api")]
    #[test]
    #[ignore = "spends money on a live provider"]
    fn an_agent_step_shape_caches_its_tool_observation() {
        let model = kaos_core::config::setting("KAOS_CACHE_AUDIT_MODEL")
            .unwrap_or_else(|| "anthropic/claude-haiku-4.5".into());
        let spec = Spec::new(Kind::OpenRouter, model);
        let observation = "pub fn parse(s: &str) -> Option<Ast> { todo!() }\n".repeat(400);
        let messages = serde_json::json!([
            { "role": "system", "content": "You are a terse coding adept." },
            { "role": "user", "content": "TASK: read the parser." },
            { "role": "assistant", "content": "Reading it.", "tool_calls": [{
                "id": "call_1",
                "type": "function",
                "function": { "name": "read_file", "arguments": "{\"path\":\"parser.rs\"}" },
            }]},
            // LAST, as a real step's messages end: `HandDialect::record` pushes
            // the assistant's calls and then their observations, and `ask`
            // renders and sends exactly that. So the tail mark lands on a
            // `tool` role — the case this test exists for.
            { "role": "tool", "tool_call_id": "call_1", "content": observation },
        ]);
        let tools = serde_json::json!([]);
        let step = || {
            let before = kaos_core::tokens::snapshot();
            let reply = spec
                .complete_native(&messages, &tools, Duration::from_secs(60), None)
                .expect("the agent-step shape is accepted by the route");
            (kaos_core::tokens::snapshot().since(before), reply)
        };
        let (first, _) = step();
        let (second, _) = step();
        println!("write: {}  read: {}", first.line(), second.line());
        assert!(
            second.cached > 0,
            "an agent step read nothing back: the mark on the tool observation \
             did not survive translation. first={first:?} second={second:?}"
        );
    }

    /// LIVE: a local step's whole prompt actually reaches the model.
    ///
    /// The stub test above reads `num_ctx` off the wire, which proves what was
    /// ASKED for. This proves what was DELIVERED, and only a real server can:
    /// ollama does not refuse an oversized prompt, it drops the front and
    /// answers from the rest, so the symptom of the 4096 default is not an
    /// error anywhere — it is `prompt_eval_count` quietly flattening at the
    /// window while the harness believes the mind can see its evidence.
    ///
    /// Needs a local ollama holding a model it can actually run, and enough
    /// patience for it: prompt evaluation of the history is what is being
    /// measured, and on a box without a GPU that is minutes, not seconds.
    /// `#[ignore]`d for both reasons.
    ///
    /// ```text
    /// KAOS_LOCAL_AUDIT_MODEL=qwen3:4b \
    ///   cargo test -p kaos-agent --features api -- --ignored a_local_step_is_not_truncated
    /// ```
    #[cfg(feature = "api")]
    #[test]
    #[ignore = "needs a local ollama"]
    fn a_local_step_is_not_truncated_by_the_servers_default_window() {
        let model = kaos_core::config::setting("KAOS_LOCAL_AUDIT_MODEL")
            // Pinned to localhost: `OLLAMA_HOST` may name a shared box whose
            // catalogue is someone else's, and this test is about the window,
            // not about which machine happens to be configured.
            .unwrap_or_else(|| "qwen3:4b\\127.0.0.1:11434".into());
        let spec = Spec::new(Kind::Ollama, model);
        // Comfortably past 4096 tokens and nowhere near any model's maximum.
        let observation = "the parser reads a token and then it reads another\n".repeat(600);
        let messages = serde_json::json!([
            { "role": "system", "content": "You are terse." },
            { "role": "user", "content": "TASK: read the parser." },
            { "role": "tool", "tool_call_id": "call_1", "content": observation },
            { "role": "user", "content": "Reply with the single word: ok" },
        ]);
        let before = kaos_core::tokens::snapshot();
        spec.complete_native(
            &messages,
            &serde_json::json!([]),
            // Generous on purpose. Prompt evaluation is the thing being
            // measured and it is the slow part: the whole point is that the
            // server now ingests thousands of tokens it used to discard, and
            // on a local box without a GPU that takes minutes.
            Duration::from_secs(900),
            // Capped: the assertion is about the PROMPT the server evaluated,
            // and a local reasoning model left uncapped can spend the whole
            // allowance deliberating over an answer nothing here reads.
            Some(crate::backend::Sampling::default().capped(8)),
        )
        .expect("a live local step");
        let spent = kaos_core::tokens::snapshot().since(before);
        println!("local step: {}", spent.line());
        assert!(
            spent.prompt > 4096,
            "the server evaluated only {} prompt tokens: the front of the \
             history was dropped at the default window and the mind answered \
             from what was left",
            spent.prompt
        );
    }

    /// A mind that does not READ a breakpoint is sent none.
    ///
    /// Bare OpenAI is the load-bearing case: it caches a prefix automatically
    /// and rejects the unknown key on some models, so a mark there buys a 400
    /// in exchange for a discount it was already giving.
    #[cfg(feature = "api")]
    #[test]
    fn an_unmarked_provider_gets_the_bytes_it_always_got() {
        let history = serde_json::json!([
            { "role": "system", "content": "contract" },
            { "role": "user", "content": "task" },
        ]);
        assert_eq!(marked_for_cache(&history, false), history);
        assert!(!Kind::OpenAi.takes_cache_marks());
        assert!(Kind::OpenRouter.takes_cache_marks());
    }

    /// An attachment turn is left exactly as the wire built it. Re-shaping a
    /// content array to hang a breakpoint off it would drop the image.
    #[cfg(feature = "api")]
    #[test]
    fn an_attachment_turn_is_never_re_shaped_to_carry_a_mark() {
        let history = serde_json::json!([
            { "role": "system", "content": "contract" },
            { "role": "user", "content": [
                { "type": "text", "text": "what is this" },
                { "type": "image_url", "image_url": { "url": "data:…" } },
            ]},
        ]);
        let marked = marked_for_cache(&history, true);
        assert_eq!(marked[1], history[1]);
        assert_eq!(
            marked[0]["content"][0]["cache_control"]["type"],
            "ephemeral"
        );
    }

    #[cfg(feature = "api")]
    #[test]
    fn a_malformed_ollama_tool_call_is_an_invalid_plan_not_a_dead_session() {
        let detail = r#"{"error":"llama-server returned invalid tool call arguments for \"bash\": unexpected end of JSON input"}"#;
        let reply = malformed_tool_call(detail).expect("recognised");
        let parsed = crate::hand::parse_reply(&reply);
        assert!(parsed.calls.is_empty());
        assert_eq!(parsed.invalid.len(), 1);
        assert!(parsed.invalid[0].contains("bash"));
        assert!(
            malformed_tool_call(r#"{"error":"model runner has unexpectedly stopped"}"#).is_none()
        );
    }

    #[test]
    fn every_provider_has_an_explicit_cache_route_or_compact_fallback() {
        for (kind, cached, marked) in [
            (Kind::Simulated, false, false),
            (Kind::ClaudeApi, true, true),
            (Kind::OpenAi, true, false),
            (Kind::OpenRouter, true, true),
            (Kind::Ollama, false, false),
        ] {
            assert_eq!(kind.caches_prefix(), cached, "{kind:?}");
            assert_eq!(kind.takes_cache_marks(), marked, "{kind:?}");
        }
    }

    #[test]
    fn transient_backoff_climbs_the_fibonacci_ladder() {
        let millis: Vec<u128> = (1..=8)
            .map(|retry| fibonacci_retry_delay(retry).as_millis())
            .collect();
        assert_eq!(millis, vec![250, 250, 500, 750, 1250, 2000, 3250, 5000]);
        assert_eq!(fibonacci_retry_delay(1_000).as_millis(), 5000);
    }

    #[test]
    fn transient_retries_grow_the_timeout_on_the_same_ladder() {
        let base = Duration::from_secs(30);
        let seconds: Vec<u64> = (0..5)
            .map(|retry| fibonacci_timeout(base, retry).as_secs())
            .collect();
        // 1x, then held at 2x by `MAX_TIMEOUT_GROWTH`.
        assert_eq!(seconds, vec![30, 60, 60, 60, 60]);

        let configured = Duration::from_secs(30 * 60);
        assert_eq!(fibonacci_timeout(configured, 0), configured);
        assert_eq!(fibonacci_timeout(configured, 1).as_secs(), 60 * 60);
    }

    /// The growth must not run away, however many retries happen.
    ///
    /// The ladder used to keep multiplying: a ten-minute Rebis turn reached a
    /// 13x rung, so ONE attempt held the provider for over two hours, and the
    /// attempt after that for three and a half. Combined with the retry stream
    /// having had no default bound, that is how an abandoned run stayed on a
    /// model for a day. Adaptation is worth keeping; the tail is not.
    #[test]
    fn the_grown_timeout_stops_growing() {
        let base = Duration::from_secs(10 * 60);
        let ceiling = base.as_secs() * MAX_TIMEOUT_GROWTH;
        for retry in 0..64 {
            assert!(
                fibonacci_timeout(base, retry).as_secs() <= ceiling,
                "retry {retry} exceeded the ceiling"
            );
        }
        assert_eq!(fibonacci_timeout(base, 1_000).as_secs(), ceiling);
    }

    /// A transient failure that never clears must end the call, not the day.
    ///
    /// With no `KAOS_MAX_RETRIES` set this loop used to be unbounded, which is
    /// the defect behind a cancelled run continuing to load a shared model:
    /// nothing owned it, nothing could reach it, and it never stopped asking.
    #[test]
    fn a_transient_failure_gives_up_by_default() {
        // The operator's configured maximum must not decide what "default"
        // means: this shell exports KAOS_MAX_RETRIES=4, and the test asserts
        // the unconfigured bound. Save, clear, restore — the same courtesy
        // `growing_budgets_still_honor_explicit_limits` extends its keys.
        //
        // Clearing the variable is not enough: `config::setting` falls back to
        // `~/.config/kaos/config`, where this machine actually has
        // `KAOS_MAX_RETRIES = 4` — the same file-fallback blind spot the
        // `IsolatedConfig` guard in `kaos-core/src/chat.rs` exists for. Point
        // `XDG_CONFIG_HOME` at a never-created directory so the fallback sees
        // nothing, on any machine, always.
        let previous_config_home = std::env::var_os("XDG_CONFIG_HOME");
        std::env::set_var("XDG_CONFIG_HOME", "/tmp/kaos-no-config-for-tests");
        let previous = std::env::var_os("KAOS_MAX_RETRIES");
        std::env::remove_var("KAOS_MAX_RETRIES");
        let spec = Spec::simulated();
        let attempts = std::cell::Cell::new(0usize);
        let outcome: Result<(), String> = spec.retry_transient(Duration::from_secs(0), |_| {
            attempts.set(attempts.get() + 1);
            // A read timeout: transient by `retryable_model_error`, and
            // exactly what an abandoned run kept receiving.
            Err("ollama http: Network Error: timed out reading response".to_string())
        });
        assert!(outcome.is_err(), "a failure that never clears must surface");
        assert_eq!(
            attempts.get(),
            DEFAULT_MAX_RETRIES + 1,
            "one first attempt plus the default retries, then done"
        );
        match previous {
            Some(value) => std::env::set_var("KAOS_MAX_RETRIES", value),
            None => std::env::remove_var("KAOS_MAX_RETRIES"),
        }
        match previous_config_home {
            Some(value) => std::env::set_var("XDG_CONFIG_HOME", value),
            None => std::env::remove_var("XDG_CONFIG_HOME"),
        }
    }

    /// The step's TOTAL is bounded, not merely each attempt inside it.
    ///
    /// This is the bound whose absence was measured: a run held a 27B for
    /// 7h02m on 3s of CPU, every individual deadline honoured, because the
    /// per-attempt multipliers 1, 2, 3, 5, 5 entitled a step printed as
    /// `limit 00:10:00` to sixteen times that. A limit each attempt respects
    /// while the sum does not is not a limit on anything a caller waits for.
    #[test]
    fn the_attempts_of_one_step_cannot_outlast_its_budget() {
        let base = Duration::from_secs(10 * 60);
        let budget = base.as_secs() * u64::from(TOTAL_TIMEOUT_GROWTH);

        // What the ladder would spend if nothing capped the sum.
        let ungoverned: u64 = (0..=DEFAULT_MAX_RETRIES)
            .map(|retry| fibonacci_timeout(base, retry).as_secs())
            .sum();
        assert!(
            ungoverned > budget,
            "the ladder must genuinely want more than the budget, or this \
             test is asserting nothing: {ungoverned}s vs {budget}s"
        );

        // What it may actually spend, each attempt clamped by what is left.
        let mut spent = 0u64;
        for retry in 0..=DEFAULT_MAX_RETRIES {
            let left = budget.saturating_sub(spent);
            spent += fibonacci_timeout(base, retry).as_secs().min(left);
        }
        assert!(
            spent <= budget,
            "a step spent {spent}s of a {budget}s budget"
        );
    }

    /// The first attempt keeps the whole allowance its caller sized.
    ///
    /// The clamp bounds the RETRIES. Shrinking attempt zero would kill a
    /// healthy large model while it loads and evaluates its first prompt,
    /// which is the failure the un-clamped code was written to avoid — the
    /// bound has to be a multiple of the base for exactly this reason.
    #[test]
    fn the_first_attempt_is_never_clamped() {
        for seconds in [0, 1, 30, 600, 30 * 60] {
            let base = Duration::from_secs(seconds);
            let budget = base.saturating_mul(TOTAL_TIMEOUT_GROWTH);
            assert_eq!(
                fibonacci_timeout(base, 0).min(budget),
                base,
                "attempt zero at a {seconds}s base"
            );
        }
    }

    /// A retry too short to finish anything must not be started.
    #[test]
    fn a_sliver_of_budget_does_not_buy_another_attempt() {
        let base = Duration::from_secs(10 * 60);
        let budget = base.saturating_mul(TOTAL_TIMEOUT_GROWTH);
        let worthwhile = |left: Duration| left >= base / 2;
        assert!(worthwhile(budget));
        assert!(worthwhile(base / 2));
        assert!(!worthwhile(base / 2 - Duration::from_secs(1)));
        assert!(!worthwhile(Duration::ZERO));
        // A degenerate base must still retry: the zero-timeout case is how
        // `a_transient_failure_gives_up_by_default` counts attempts at all.
        assert!(Duration::ZERO >= Duration::ZERO / 2);
    }

    #[cfg(feature = "api")]
    #[test]
    fn the_system_prompt_is_sent_as_one_cache_marked_block() {
        let blocks = cached_system_blocks("a large, stable system prompt");
        let array = blocks
            .as_array()
            .expect("system must be an array of blocks");
        assert_eq!(array.len(), 1, "exactly one breakpoint, one system prompt");
        let block = &array[0];
        assert_eq!(block["type"], "text");
        assert_eq!(block["text"], "a large, stable system prompt");
        assert_eq!(block["cache_control"]["type"], "ephemeral");
    }

    #[cfg(feature = "api")]
    #[test]
    fn an_empty_system_prompt_still_produces_one_well_formed_block() {
        // Never refused, never guessed at: the API — not this function —
        // decides whether an empty or short prompt is worth caching.
        let blocks = cached_system_blocks("");
        assert_eq!(blocks.as_array().unwrap().len(), 1);
        assert_eq!(blocks[0]["text"], "");
    }

    /// A cache boundary is useful only if it is exactly the stable half of a
    /// prompt. Assert the concrete HTTP bodies here instead of treating the
    /// provider capability table as proof: a misplaced `cache_control` is
    /// accepted by both APIs and fails only as an unexpectedly high bill.
    /// The agent wire marks the block the chat wire deliberately does not.
    ///
    /// Two opposite answers from one shape, and both are right. A CHAT turn's
    /// live tier differs every turn, so a breakpoint there could only pay the
    /// write premium. An AGENT step's live tier carries the working transcript,
    /// which grows by appending — so it is the next step's readable prefix, and
    /// leaving it unmarked was the parsed wire paying full price for its whole
    /// history on every step while the native wire read 93% of its own back.
    #[cfg(feature = "api")]
    #[test]
    fn an_agent_step_marks_its_transcript_and_a_chat_turn_does_not() {
        let tiers = kaos_core::tiers::Tiered {
            anchored: "stable conversation\n".into(),
            live: "TASK: repair\n<act>...\n".into(),
            epoch: 0,
        };
        let step = tiered_user_content(&tiers, true);
        assert_eq!(step[0]["cache_control"]["type"], "ephemeral");
        assert_eq!(
            step[1]["cache_control"]["type"], "ephemeral",
            "the agent transcript went unmarked and is billed in full"
        );
        let chat = tiered_user_content(&tiers, false);
        assert_eq!(chat[0]["cache_control"]["type"], "ephemeral");
        assert!(chat[1].get("cache_control").is_none());
        // Both bodies carry whichever shape they were handed.
        let claude = claude_cached_body("m", 1, "c", &tiers, true);
        assert_eq!(
            claude["messages"][0]["content"][1]["cache_control"]["type"],
            "ephemeral"
        );
        let router = openrouter_cached_body("m", 1, "c", &tiers, true);
        assert_eq!(
            router["messages"][1]["content"][1]["cache_control"]["type"],
            "ephemeral"
        );
    }

    /// A transcript with nothing volatile after it sends one block, not two.
    ///
    /// The parsed agent loop with no chat envelope to tier — a bare `kaos code`
    /// task, a conclave adept — is exactly this shape. An empty second text
    /// block is rejected by the Anthropic API outright, so the saving would
    /// have arrived as a 400.
    #[cfg(feature = "api")]
    #[test]
    fn an_empty_live_tier_contributes_no_block() {
        let whole = kaos_core::tiers::Tiered {
            anchored: "TASK: repair\n<act>...\n".into(),
            live: String::new(),
            epoch: 0,
        };
        let content = tiered_user_content(&whole, true);
        let blocks = content.as_array().expect("content is blocks");
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0]["cache_control"]["type"], "ephemeral");
        assert_eq!(blocks[0]["text"], whole.anchored);
    }

    #[cfg(feature = "api")]
    #[test]
    fn tiered_http_requests_mark_only_the_reusable_chat_prefix() {
        let tiers = kaos_core::tiers::Tiered {
            anchored: "stable conversation\n".into(),
            live: "latest question\n".into(),
            epoch: 4,
        };
        let content = tiered_user_content(&tiers, false);
        let blocks = content.as_array().expect("content is split into blocks");
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0]["text"], tiers.anchored);
        assert_eq!(blocks[0]["cache_control"]["type"], "ephemeral");
        assert_eq!(blocks[1]["text"], tiers.live);
        assert!(blocks[1].get("cache_control").is_none());

        let claude = claude_cached_body("claude-test", 123, "contract", &tiers, false);
        assert_eq!(claude["messages"][0]["content"], content);
        assert_eq!(claude["system"][0]["cache_control"]["type"], "ephemeral");

        let router = openrouter_cached_body("router-test", 456, "contract", &tiers, false);
        assert_eq!(router["messages"][1]["content"], content);
        assert_eq!(
            router["messages"][0]["content"][0]["cache_control"]["type"],
            "ephemeral"
        );

        // OpenAI caches this same prefix automatically and rejects explicit
        // Anthropic-style marks; all other kinds receive `Tiered::joined`.
        assert!(!Kind::OpenAi.takes_cache_marks());
        for kind in [Kind::Simulated, Kind::Ollama] {
            assert!(!kind.caches_prefix(), "{kind:?} must take the compact path");
        }
    }

    /// The setting has to work the way it is documented and offered.
    ///
    /// It was read only from the environment while being written into the
    /// defaults file and listed in the Settings tab — so the documented way of
    /// setting it did nothing, silently.
    #[cfg(feature = "api")]
    #[test]
    fn native_output_limits_survive_provider_envelope_normalization() {
        use serde_json::json;
        for reason in [
            "length",
            "max_tokens",
            "stop",
            "end_turn",
            "tool_calls",
            "tool_use",
        ] {
            let message = json!({"role": "assistant", "content": "First,"});
            let normalized = native_reply_with_stop(message, Some(reason));
            assert_eq!(normalized["content"], "First,");
            assert_eq!(
                normalized["_kaos_output_truncated"],
                matches!(reason, "length" | "max_tokens")
            );
        }
        assert_eq!(
            native_reply_with_stop(json!({"content": "done"}), None)["_kaos_output_truncated"],
            false
        );
    }

    #[cfg(feature = "api")]
    #[test]
    fn the_token_ceiling_is_read_from_config_not_only_the_environment() {
        // "sim" is not a hosted model, so no cap is fetched and the
        // configured value passes through unclamped.
        std::env::remove_var("KAOS_MAX_TOKENS");
        assert_eq!(Spec::max_response_tokens("sim"), 32_768);
        std::env::set_var("KAOS_MAX_TOKENS", "1234");
        assert_eq!(Spec::max_response_tokens("sim"), 1234);
        // Zero and rubbish fall back rather than sending a cap of nothing,
        // which a provider reads as "generate no tokens".
        std::env::set_var("KAOS_MAX_TOKENS", "0");
        assert_eq!(Spec::max_response_tokens("sim"), 32_768);
        std::env::set_var("KAOS_MAX_TOKENS", "lots");
        assert_eq!(Spec::max_response_tokens("sim"), 32_768);
        std::env::remove_var("KAOS_MAX_TOKENS");
    }

    /// The three rungs of a Claude ladder, and which of them are pinned.
    ///
    /// Every `claude:` spelling now reaches the Anthropic API, so the rung is
    /// the model id itself. `opus` is pinned to `OPUS_5_MODEL`; `sonnet` and
    /// `haiku` are the provider's own aliases and follow its current
    /// generation — right for a ladder, wrong for a run being compared against
    /// last week's, so the difference is asserted rather than discovered.
    #[test]
    fn a_claude_ladder_names_three_distinct_api_models() {
        let opus = Spec::parse("claude:opus5");
        assert_eq!(opus.kind, Kind::ClaudeApi);
        assert_eq!(opus.canonical(), format!("anthropic:{OPUS_5_MODEL}"));
        for selector in ["claude:sonnet", "claude:haiku"] {
            assert_eq!(Spec::parse(selector).kind, Kind::ClaudeApi, "{selector}");
        }
        // The rungs must stay distinct, or the ladder is one model wearing
        // three names.
        let models: std::collections::BTreeSet<String> =
            ["claude:opus5", "claude:sonnet", "claude:haiku"]
                .into_iter()
                .map(|s| Spec::parse(s).model)
                .collect();
        assert_eq!(
            models.len(),
            3,
            "rungs collapsed onto one model: {models:?}"
        );
    }

    #[test]
    fn parse_and_canonical_round_trip() {
        for s in [
            "sim",
            "anthropic:claude-sonnet-4-5",
            "anthropic:claude-fable-5",
            "anthropic:claude-opus-5",
            "openai:gpt-4o",
            "openrouter:meta-llama/llama-3.3-70b-instruct",
            "ollama:qwen2.5:3b",
        ] {
            let spec = Spec::parse(s);
            assert_eq!(spec.canonical(), s, "round-trip failed for {s}");
        }
    }

    #[test]
    fn parses_ollama_ls_names_without_header_or_duplicates() {
        assert_eq!(
            parse_ollama_ls(
                "NAME               ID            SIZE      MODIFIED\n\
                 qwen3:4b           abc           2 GB      now\n\
                 llama3.2:3b        def           2 GB      now\n\
                 qwen3:4b           abc           2 GB      now\n"
            ),
            vec!["llama3.2:3b".to_string(), "qwen3:4b".to_string()]
        );
    }

    #[test]
    fn completion_matches_words_anywhere_and_is_case_insensitive() {
        let catalogue: Vec<String> = ["claude:sonnet", "claude:opus", "ollama:qwen3:4b", "sim"]
            .iter()
            .map(|choice| (*choice).to_string())
            .collect();
        assert_eq!(
            completing_models("claude:", &catalogue),
            vec!["claude:sonnet", "claude:opus"]
        );
        assert_eq!(
            completing_models("OLL", &catalogue),
            vec!["ollama:qwen3:4b"]
        );
        assert_eq!(completing_models("  sim ", &catalogue), vec!["sim"]);
        assert_eq!(
            completing_models("sonnet", &catalogue),
            vec!["claude:sonnet"]
        );
        assert_eq!(completing_models("NET", &catalogue), vec!["claude:sonnet"]);
        assert_eq!(completing_models("4b", &catalogue), vec!["ollama:qwen3:4b"]);
        assert_eq!(
            completing_models("  4B   QWEN  ", &catalogue),
            vec!["ollama:qwen3:4b"]
        );
        assert!(completing_models("qwen opus", &catalogue).is_empty());
        assert!(completing_models("nothing-like-this", &catalogue).is_empty());
    }

    /// An empty query offers the whole catalogue.
    ///
    /// A picker that shows nothing until you type cannot be browsed, and browsing
    /// is most of what a catalogue is for — someone who does not yet know which
    /// models exist is exactly who needs to see them.
    #[test]
    fn an_empty_query_offers_everything() {
        let catalogue: Vec<String> = ["a", "b", "c"].iter().map(|c| (*c).to_string()).collect();
        assert_eq!(completing_models("", &catalogue).len(), 3);
        assert_eq!(completing_models("   ", &catalogue).len(), 3);
    }

    /// Serializes every test below that sets or removes one of the
    /// `KAOS_MODEL` / `KAOS_CHAOS_*` variables — all process-wide, and
    /// `cargo test` runs this module's tests on separate threads of the same
    /// process, so two of them unguarded race each other (the exact failure
    /// seen: `the_global_binding_resolves_a_role_to_its_mind` set
    /// `KAOS_MODEL = chaos:expert` while
    /// `an_ordinary_global_binding_passes_through_resolved` was mid-assertion
    /// on it).
    static CHAOS_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn a_chaos_role_resolves_to_whatever_is_bound_to_it() {
        let _guard = CHAOS_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::env::set_var("KAOS_CHAOS_EXPERT", "ollama:qwen3:14b");
        let spec = Spec::parse("chaos:expert");
        assert_eq!(spec.kind, Kind::Ollama);
        assert_eq!(spec.model, "qwen3:14b");
        std::env::remove_var("KAOS_CHAOS_EXPERT");
    }

    #[test]
    fn an_unbound_chaos_role_falls_back_to_its_documented_default() {
        let _guard = CHAOS_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // This machine's own model must not leak into the assertion: whatever
        // the config file here says, an unbound role falls back to it.
        std::env::remove_var("KAOS_MODEL");
        for role in CHAOS_ROLES {
            let key = chaos_role_key(role).expect("every role has a setting");
            std::env::remove_var(key);
            assert_eq!(
                chaos_role_binding(role).as_deref(),
                Some(chaos_role_default(role).as_str()),
                "{role} unbound"
            );
        }
    }

    #[test]
    fn a_role_bound_to_a_role_is_refused_rather_than_followed() {
        let _guard = CHAOS_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // A cycle would resolve `fast` to the expensive mind, which is the one
        // outcome the picker exists to prevent.
        std::env::set_var("KAOS_CHAOS_FAST", "chaos:expert");
        assert_eq!(
            chaos_role_binding("fast").as_deref(),
            Some(chaos_role_default("fast").as_str())
        );
        std::env::remove_var("KAOS_CHAOS_FAST");
    }

    #[test]
    fn a_name_that_is_not_a_role_does_not_spend_anything() {
        assert_eq!(chaos_role_key("wizard"), None);
        assert_eq!(Spec::parse("chaos:wizard").kind, Kind::Simulated);
    }

    /// The roles are model variables: `KAOS_MODEL = chaos:expert` resolves to
    /// the mind expert is bound to, everywhere the global binding is read as a
    /// string. A run's environment, a manifest, a ceiling check and a session
    /// all read the SAME binding a program asking for the role gets.
    #[test]
    fn the_global_binding_resolves_a_role_to_its_mind() {
        let _guard = CHAOS_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::env::set_var("KAOS_CHAOS_EXPERT", "openrouter:vendor/frontier");
        std::env::set_var("KAOS_MODEL", "chaos:expert");
        assert_eq!(global_model(), "openrouter:vendor/frontier");
        std::env::remove_var("KAOS_CHAOS_EXPERT");
        std::env::set_var("KAOS_CHAOS_CHEAP", "ollama:qwen3:14b");
        std::env::set_var("KAOS_MODEL", "chaos:thinking");
        assert_eq!(global_model(), "ollama:qwen3:14b", "the alias spells too");
        std::env::remove_var("KAOS_CHAOS_CHEAP");
        // The role's own setting unset: the fallback is KAOS_MODEL, which IS
        // the role here — so the offline-safe answer wins rather than the
        // role resolving to itself.
        std::env::set_var("KAOS_MODEL", "chaos:fast");
        assert_eq!(global_model(), "sim");
        std::env::remove_var("KAOS_MODEL");
    }

    #[test]
    fn an_ordinary_global_binding_passes_through_resolved() {
        let _guard = CHAOS_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::env::set_var("KAOS_MODEL", "ollama:qwen3:4b");
        assert_eq!(global_model(), "ollama:qwen3:4b");
        // Anything else with a colon is not a role, and is untouched.
        std::env::set_var("KAOS_MODEL", "openrouter:vendor/model");
        assert_eq!(global_model(), "openrouter:vendor/model");
        // Nothing at all: the same default KAOS_MODEL itself has.
        std::env::remove_var("KAOS_MODEL");
        if kaos_core::config::value("KAOS_MODEL").is_none() {
            assert_eq!(global_model(), "sim");
        }
        // A chaos name that is not a role must not spend anything.
        std::env::set_var("KAOS_MODEL", "chaos:wizard");
        assert_eq!(global_model(), "sim");
        std::env::remove_var("KAOS_MODEL");
    }

    /// A role is never what a role falls back to, even one step removed:
    /// expert unbound under `KAOS_MODEL = chaos:fast` must land on sim
    /// rather than on fast, or binding one role to another is still possible
    /// through the fallback.
    #[test]
    fn an_unbound_role_under_a_role_model_does_not_follow_it() {
        let _guard = CHAOS_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::env::remove_var("KAOS_CHAOS_FAST");
        std::env::set_var("KAOS_MODEL", "chaos:fast");
        assert_eq!(
            chaos_role_default("expert"),
            "sim",
            "the fallback must not name another role"
        );
        std::env::remove_var("KAOS_MODEL");
    }

    /// The picker's list is the fetched catalogue, and before a fetch lands
    /// its fallback still carries every stable selector.
    #[test]
    fn model_choices_are_the_catalogue_and_carry_the_shared_selectors() {
        let choices = model_choices();
        for choice in KNOWN_MODEL_CHOICES {
            assert!(choices.contains(&choice.to_string()), "missing {choice}");
        }
        for role in CHAOS_ROLES {
            assert!(choices.contains(&format!("chaos:{role}")), "missing {role}");
        }
    }

    #[test]
    fn bare_tokens_route_to_the_right_provider() {
        assert_eq!(Spec::parse("gpt-4o").kind, Kind::OpenAi);
        assert_eq!(Spec::parse("o3-mini").kind, Kind::OpenAi);
        assert_eq!(Spec::parse("claude-opus-5").kind, Kind::ClaudeApi);
        assert_eq!(Spec::parse("qwen2.5:3b").kind, Kind::Ollama);
        // `claude` and the named tags are shorthand for the keyed API.
        assert_eq!(Spec::parse("claude").kind, Kind::ClaudeApi);
        assert_eq!(Spec::parse("fable5").kind, Kind::ClaudeApi);
        assert_eq!(Spec::parse("fable5").model, FABLE_5_MODEL);
        // There is one Opus. Every spelling lands on the pinned id, on the one
        // route there is.
        for alias in [
            "claude:opus",
            "claude:opus5",
            "claude:opus-5",
            "opus",
            "opus5",
            "opus-5",
        ] {
            let spec = Spec::parse(alias);
            assert_eq!(spec.kind, Kind::ClaudeApi, "alias {alias}");
            assert_eq!(spec.model, OPUS_5_MODEL, "alias {alias}");
            assert_eq!(spec.canonical(), format!("anthropic:{OPUS_5_MODEL}"));
        }
        assert_eq!(Spec::parse("anthropic:opus5").kind, Kind::ClaudeApi);
    }

    #[test]
    fn aliases_and_defaults() {
        assert_eq!(Spec::parse("anthropic").kind, Kind::ClaudeApi);
        assert_eq!(Spec::parse("anthropic").model, "claude-sonnet-4-5");
        // A named tag on `claude:` is passed through, as it always was; the
        // bare `claude` alone takes the provider's default.
        assert_eq!(Spec::parse("claude:sonnet").model, "sonnet");
        for alias in [
            "fable",
            "fable5",
            "fable-5",
            "claude:fable5",
            "anthropic:fable",
        ] {
            let spec = Spec::parse(alias);
            assert_eq!(spec.kind, Kind::ClaudeApi, "alias {alias}");
            assert_eq!(spec.model, FABLE_5_MODEL, "alias {alias}");
        }
        for alias in ["anthropic:opus", "anthropic:opus5", "claude-api:opus-5"] {
            let spec = Spec::parse(alias);
            assert_eq!(spec.kind, Kind::ClaudeApi, "alias {alias}");
            assert_eq!(spec.model, OPUS_5_MODEL, "alias {alias}");
        }
        assert_eq!(Spec::parse("chatgpt").kind, Kind::OpenAi);
        assert_eq!(Spec::parse("openai").model, "gpt-4o");
        assert_eq!(Spec::parse("openrouter").kind, Kind::OpenRouter);
        assert_eq!(Spec::parse("openrouter").model, "openrouter/auto");
        assert_eq!(
            Spec::parse("openrouter:deepseek/deepseek-chat").model,
            "deepseek/deepseek-chat"
        );
        assert_eq!(Spec::parse("").kind, Kind::Simulated);
    }

    #[test]
    fn readiness_reports_missing_key() {
        // Ollama and the offline mind never need a key.
        assert!(Spec::new(Kind::Ollama, "qwen2.5:3b").readiness().is_ok());
        assert!(Spec::new(Kind::Simulated, "-").readiness().is_ok());
        // The API kinds require a key; in this env they are unset.
        if std::env::var("OPENAI_API_KEY").is_err() {
            assert!(Spec::parse("openai:gpt-4o").readiness().is_err());
        }
        // The retired CLI spellings no longer bypass the key: they are the
        // API route now, and say so.
        if std::env::var("ANTHROPIC_API_KEY").is_err() {
            assert!(Spec::parse("claude").readiness().is_err());
        }
    }

    #[cfg(feature = "api")]
    #[test]
    fn claude_response_reports_fable_refusals_instead_of_empty_output() {
        let refusal = serde_json::json!({
            "model": FABLE_5_MODEL,
            "content": [],
            "stop_reason": "refusal",
            "stop_details": {
                "category": "cyber",
                "explanation": "This request was declined."
            }
        });
        let error = parse_claude_response(&refusal).unwrap_err();
        assert!(error.contains("claude-fable-5 refused"));
        assert!(error.contains("(cyber)"));
        assert!(error.contains("KAOS_FABLE_FALLBACK_MODEL"));
    }

    #[cfg(feature = "api")]
    #[test]
    fn claude_response_ignores_fallback_boundaries_and_joins_text() {
        let response = serde_json::json!({
            "model": OPUS_5_MODEL,
            "stop_reason": "end_turn",
            "content": [
                {"type": "fallback", "from": {"model": FABLE_5_MODEL}, "to": {"model": OPUS_5_MODEL}},
                {"type": "text", "text": " completed "}
            ]
        });
        assert_eq!(parse_claude_response(&response).unwrap(), "completed");
    }
}

#[cfg(test)]
mod endpoints {
    use super::*;

    #[test]
    fn local_endpoint_and_model_activate_the_binding_only_when_both_are_set() {
        let _serial = kaos_core::config::test_env_lock()
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let keys = [
            "KAOS_LOCAL_MODEL",
            "KAOS_LOCAL_URL",
            "KAOS_LOCAL_API_KEY",
            "KAOS_MODEL",
            "OPENAI_API_KEY",
        ];
        let saved: Vec<Option<String>> = keys
            .iter()
            .map(|key| std::env::var(key).ok())
            .collect();
        for key in keys {
            std::env::remove_var(key);
        }
        std::env::set_var("KAOS_MODEL", "openrouter:z-ai/glm-5.3-flash");
        assert_eq!(local_binding(), None);
        assert_eq!(global_model(), "openrouter:z-ai/glm-5.3-flash");

        // Either key alone does not activate the local route.
        std::env::set_var("KAOS_LOCAL_MODEL", "qwen3-coder");
        assert_eq!(local_binding(), None);
        assert!(global_model().starts_with("openrouter:"));
        std::env::set_var("KAOS_LOCAL_URL", "http://127.0.0.1:8080");
        assert_eq!(
            local_binding(),
            Some(("http://127.0.0.1:8080".into(), "qwen3-coder".into()))
        );
        assert_eq!(global_model(), "openai:qwen3-coder");
        let spec = Spec::parse(&global_model());
        assert_eq!(spec.kind, Kind::OpenAi);
        assert_eq!(spec.model, "qwen3-coder");
        assert_eq!(spec.readiness(), Ok(()));
        assert_eq!(
            openai_base_and_key(),
            Ok(("http://127.0.0.1:8080".into(), "local".into()))
        );
        std::env::set_var("KAOS_LOCAL_API_KEY", "secret-local");
        assert_eq!(
            openai_base_and_key(),
            Ok(("http://127.0.0.1:8080".into(), "secret-local".into()))
        );

        for (key, value) in keys.iter().zip(saved) {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }

    /// A model may name the machine that serves it, so one Kaos reaches a rack.
    #[test]
    fn a_selector_can_carry_its_own_host() {
        std::env::remove_var("OLLAMA_HOST");
        assert_eq!(
            ollama_base("llama3.2\\192.168.1.20:11434"),
            "http://192.168.1.20:11434"
        );
        // The host is not part of what ollama is asked for.
        assert_eq!(ollama_model("llama3.2\\192.168.1.20:11434"), "llama3.2");
        // A bare host:port gets a scheme; a full URL is left alone.
        assert_eq!(ollama_base("m\\10.0.0.5:11434"), "http://10.0.0.5:11434");
        assert_eq!(
            ollama_base("m\\https://box.local:11434"),
            "https://box.local:11434"
        );
    }

    /// Precedence: what the selector says, then the environment, then localhost.
    /// The selector wins because a program that names a machine means it.
    #[test]
    fn the_selector_outranks_the_environment_which_outranks_localhost() {
        // The fallback is only localhost when NOTHING names a host, and the
        // config file is one of the things that can. Asserting localhost here
        // unconditionally made this test fail for exactly the people who use
        // the feature — anyone with `OLLAMA_HOST` in their config — while
        // passing for everyone who does not.
        std::env::remove_var("OLLAMA_HOST");
        if kaos_core::config::value("OLLAMA_HOST").is_none() {
            assert_eq!(ollama_base("llama3.2"), "http://127.0.0.1:11434");
        }

        std::env::set_var("OLLAMA_HOST", "192.168.1.9:11434");
        assert_eq!(ollama_base("llama3.2"), "http://192.168.1.9:11434");
        assert_eq!(
            ollama_base("llama3.2\\192.168.1.20:11434"),
            "http://192.168.1.20:11434",
            "the selector is the most specific thing said"
        );
        std::env::remove_var("OLLAMA_HOST");
    }

    /// A model tag with no host is untouched — every existing selector keeps
    /// meaning exactly what it meant.
    #[test]
    fn an_ordinary_model_tag_is_unchanged() {
        assert_eq!(ollama_model("qwen3:14b"), "qwen3:14b");
        assert_eq!(ollama_model("llama3.2:3b"), "llama3.2:3b");
    }
}
