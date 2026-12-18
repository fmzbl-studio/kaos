//! Every mind a person could pick, known in one place.
//!
//! A [`Selector`] is what a person types or picks (`openrouter:…`, `ollama:qwen3:4b`,
//! `anthropic:…`, a chaos role). [`provider::Spec`] is where it runs. This module
//! sits between them: it knows the selectors that exist ON THIS MACHINE right
//! now, and what each one costs to run.
//!
//! # Why it is not [`provider::model_choices`]
//!
//! `model_choices` is a static list plus whatever `ollama ls` answered once at
//! startup. It cannot know about an OpenRouter model released last week without
//! a code change, and it hides the things that actually decide between two
//! models: whether the provider is reachable at all, what a token costs, and
//! how large a window a model holds. Every surface in this workspace (header,
//! Settings, chat, runs, the Loom) used to call it and got the same
//! blind list.
//!
//! So this module is the single authority, and everything reads it:
//!
//! * [`refresh`] fetches every reachable source off the caller's thread and
//!   returns one snapshot.
//! * [`begin_refresh`] starts that in the background, at most one fetch at a
//!   time, and never blocks a frame.
//! * [`snapshot`] is the last fetched list, read synchronously and cheaply: what
//!   every picker draws.
//! * [`ranked`] orders it for a query — reachable before unreachable, roles
//!   first, exact/closest matches upward, and a deterministic tie-break so the
//!   list does not shuffle between frames.
//! * [`picker_choices`] guarantees the bound model appears even when it is not
//!   offered, so a picker never shows a value it cannot list.
//!
//! # Sources
//!
//! | source   | found by | notes |
//! |----------|----------|-------|
//! | OpenRouter | `GET /v1/models` | ids, window, prompt price |
//! | OpenAI    | `GET /v1/models` (key) | ids, window when reported |
//! | Anthropic | `GET /v1/models` (key) | ids, window |
//! | Ollama    | `ollama ls` | local tags |
//! | Simulated  | always | the offline mind |
//! | chaos roles | always | resolved in [`provider`] |
//!
//! A provider whose key is unset or whose endpoint does not answer contributes
//! nothing, and the snapshot says so in [`Snapshot::sources`] rather than lying
//! with an empty list. Nothing here fires a paid completion: only model lists.
//!
//! Fetches are bounded and concurrent. The first caller after startup fetches;
//! later frames reuse the snapshot until it is stale (see [`STALE_AFTER`]) so a
//! temporary outage does not erase a list that is still good.
//!
//! The list is cached at `~/.cache/kaos/models.json` (honours
//! `XDG_CACHE_HOME`), so a cold start and an offline machine still show
//! yesterday's catalogue.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::provider::{self, Kind, Spec};

/// How long a successful snapshot is trusted before a background refresh
/// replaces it. Short enough that a new model appears without a restart, long
/// enough that a picker opened repeatedly is not a poll.
pub const STALE_AFTER: Duration = Duration::from_secs(6 * 60 * 60);

/// How long a failed refresh is trusted before another is attempted, so a host
/// with no route to the network is not asked on every frame.
pub const RETRY_AFTER: Duration = Duration::from_secs(10 * 60);

/// The longest any one source is waited on.
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);

/// One model a person can choose.
#[derive(Clone, Debug, PartialEq)]
pub struct Selector {
    /// The canonical selector: what `KAOS_MODEL` holds and `Spec::parse` reads.
    pub selector: String,
    /// The provider family this came from, in words a picker can show.
    pub source: Source,
    /// Context window in tokens, when the source reports one.
    pub context: Option<u64>,
    /// Prompt price in USD per million tokens. `Some(0.0)` is a local or free
    /// model; `None` means the source did not say, which is not the same claim.
    pub prompt_per_m: Option<f64>,
    /// Whether the provider can be reached right now: the key is set or the
    /// local server is installed. Unreachable models are still offered — a
    /// person may be about to add a key — but never ranked above a reachable
    /// one.
    pub available: bool,
}

impl Selector {
    /// Whether this selector is a chaos role rather than a single model.
    #[must_use]
    pub fn is_role(&self) -> bool {
        self.selector.starts_with("chaos:")
    }

    /// The kind this selector runs on, without resolving a role.
    #[must_use]
    pub fn kind(&self) -> Kind {
        Spec::parse(&self.selector).kind
    }

    /// What it costs to run one million prompt tokens, in words.
    #[must_use]
    pub fn price_label(&self) -> String {
        match self.prompt_per_m {
            Some(price) if price == 0.0 => "free".to_string(),
            Some(price) if price < 1.0 => format!("${price:.2}/M"),
            Some(price) => format!("${price:.1}/M"),
            None => String::new(),
        }
    }

    /// The window in words, `128k` and the like.
    #[must_use]
    pub fn context_label(&self) -> String {
        match self.context {
            Some(tokens) if tokens >= 1_000_000 => format!("{:.1}M ctx", tokens as f64 / 1e6),
            Some(tokens) if tokens >= 1000 => format!("{}k ctx", tokens / 1000),
            Some(tokens) => format!("{tokens} ctx"),
            None => String::new(),
        }
    }
}

/// Where a selector was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Role,
    Simulated,
    Anthropic,
    OpenAi,
    OpenRouter,
    Ollama,
}

impl Source {
    /// The order a picker lists sources in: roles and the offline mind first,
    /// then hosted models, then the local server.
    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Source::Role => 0,
            Source::Simulated => 1,
            Source::Anthropic | Source::OpenAi => 2,
            Source::OpenRouter => 3,
            Source::Ollama => 4,
        }
    }

    /// A heading for the picker.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Source::Role => "roles",
            Source::Simulated => "offline",
            Source::Anthropic => "Anthropic API",
            Source::OpenAi => "OpenAI API",
            Source::OpenRouter => "OpenRouter",
            Source::Ollama => "Ollama (local)",
        }
    }

    /// Every source worth fetching, in rank order.
    #[must_use]
    pub const fn fetched() -> [Source; 4] {
        [
            Source::Anthropic,
            Source::OpenAi,
            Source::OpenRouter,
            Source::Ollama,
        ]
    }
}

/// What one source answered.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceStatus {
    pub source: Source,
    /// Models this source contributed.
    pub found: usize,
    /// Why it contributed nothing, or anything worth saying beside a number.
    pub note: Option<String>,
}

/// The last catalogue, and how it was got.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub selectors: Vec<Selector>,
    pub sources: Vec<SourceStatus>,
    /// When this was fetched, in seconds since the Unix epoch. `None` means no
    /// fetch has succeeded yet and the list is the built-in fallback.
    pub fetched_at: Option<u64>,
    /// Why the last fetch failed, when it did. The previous list is kept.
    pub error: Option<String>,
}

impl Snapshot {
    /// Every selector, sorted for display.
    #[must_use]
    pub fn selectors(&self) -> Vec<String> {
        self.selectors.iter().map(|s| s.selector.clone()).collect()
    }

    /// One selector, by its canonical string.
    #[must_use]
    pub fn get(&self, selector: &str) -> Option<&Selector> {
        self.selectors.iter().find(|s| s.selector == selector)
    }

    /// Age of the fetch, if there is one.
    #[must_use]
    pub fn age(&self) -> Option<Duration> {
        let fetched = self.fetched_at?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        Some(Duration::from_secs(now.saturating_sub(fetched)))
    }

    /// How many selectors can run without adding a key or a program.
    #[must_use]
    pub fn available_count(&self) -> usize {
        self.selectors.iter().filter(|s| s.available).count()
    }
}

// ---------------------------------------------------------------------------
// The process-wide catalogue
// ---------------------------------------------------------------------------

fn cell() -> &'static Mutex<Snapshot> {
    static SNAPSHOT: OnceLock<Mutex<Snapshot>> = OnceLock::new();
    SNAPSHOT.get_or_init(|| Mutex::new(load_from_disk().unwrap_or_else(builtin)))
}

/// The catalogue every surface reads. Cheaper than it looks: it is a clone of a
/// list that changes every few hours, and the lock is never held across a
/// fetch.
#[must_use]
pub fn snapshot() -> Snapshot {
    cell()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// The selectors a picker offers, in source order.
#[must_use]
pub fn choices() -> Vec<String> {
    snapshot().selectors()
}

/// Replace the process-wide catalogue. Public so the `kaos models` command and
/// tests do not fetch twice.
pub fn install(snapshot: Snapshot) {
    *cell()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = snapshot;
}

/// Forget the in-memory catalogue and start over.
pub fn reset() {
    install(builtin());
}

fn refreshing() -> &'static AtomicBool {
    static REFRESHING: AtomicBool = AtomicBool::new(false);
    &REFRESHING
}

/// The receiver of the fetch started by [`begin_refresh`], drained by every
/// later call.
struct InFlight {
    started: Instant,
    receiver: Receiver<Snapshot>,
    /// The catalogue as it was when the fetch started, so a picker opened for
    /// the first time sees something while the fetch is out — and the loader
    /// can show it as waiting rather than as empty.
    before: Snapshot,
}

fn in_flight() -> &'static Mutex<Option<InFlight>> {
    static IN_FLIGHT: OnceLock<Mutex<Option<InFlight>>> = OnceLock::new();
    IN_FLIGHT.get_or_init(|| Mutex::new(None))
}

fn lock_in_flight() -> std::sync::MutexGuard<'static, Option<InFlight>> {
    in_flight()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether a fetch is out and its answer not yet taken.
#[must_use]
pub fn is_refreshing() -> bool {
    in_flight().lock().is_ok_and(|guard| guard.is_some())
}

/// The catalogue as it was when the current fetch started. `None` when nothing
/// is in flight.
#[must_use]
pub fn pending() -> Option<Snapshot> {
    in_flight()
        .lock()
        .ok()?
        .as_ref()
        .map(|flight| flight.before.clone())
}

/// Start a fetch off the caller's thread, unless one is out, unless the
/// catalogue is younger than [`STALE_AFTER`], or unless the last failure was
/// less than [`RETRY_AFTER`] ago.
///
/// Called from a frame: it never waits. Every caller gets the same one fetch.
pub fn begin_refresh() {
    let current = snapshot();
    let due = match current.fetched_at {
        None => true,
        Some(_) => {
            let age = current.age().unwrap_or_default();
            if current.error.is_some() {
                age >= RETRY_AFTER
            } else {
                age >= STALE_AFTER
            }
        }
    };
    if due {
        spawn_fetch(current);
    }
}

/// Spawn the one fetch, unless one is already out.
fn spawn_fetch(current: Snapshot) {
    if refreshing().swap(true, Ordering::SeqCst) {
        return;
    }
    let (send, receive) = std::sync::mpsc::channel();
    let before = current.clone();
    let spawned = std::thread::Builder::new()
        .name("model-catalogue".into())
        .spawn(move || {
            let fetched = refresh();
            if fetched.error.is_none() {
                let _ = write_to_disk(&fetched);
            }
            // The receiver may be gone if the process is going down.
            let _ = send.send(fetched);
        });
    match spawned {
        Ok(_) => {
            *lock_in_flight() = Some(InFlight {
                started: Instant::now(),
                receiver: receive,
                before,
            });
        }
        // A host refusing threads will refuse them every frame; give up and
        // say so rather than retrying forever.
        Err(error) => {
            refreshing().store(false, Ordering::SeqCst);
            let mut current = current;
            current.error = Some(format!("could not start a catalogue fetch: {error}"));
            install(current);
        }
    }
}

/// Fetch now, even if the catalogue is fresh: what a "refresh" button means.
///
/// Off the caller's thread like [`begin_refresh`], and it does not wait for a
/// fetch already out — that one is asking the same question.
pub fn refresh_now() {
    // Drop the freshness stamp so this is a request, not a poll, then start.
    let mut current = snapshot();
    current.fetched_at = None;
    current.error = None;
    install(current.clone());
    spawn_fetch(current);
}

/// Take a finished fetch, when there is one, and install it. Cheap enough for
/// every frame: a `try_recv` on a channel that usually has nothing.
///
/// Returns whether the catalogue changed, so a frame that drew the old list can
/// repaint.
pub fn poll() -> bool {
    let finished = {
        let Ok(mut guard) = in_flight().lock() else {
            return false;
        };
        let Some(flight) = guard.as_ref() else {
            return false;
        };
        match flight.receiver.try_recv() {
            Ok(snapshot) => {
                guard.take();
                Some(snapshot)
            }
            Err(TryRecvError::Empty) => None,
            // The thread died without sending; release the flag so a later
            // frame can try again rather than believing a fetch is out forever.
            Err(TryRecvError::Disconnected) => {
                guard.take();
                refreshing().store(false, Ordering::SeqCst);
                None
            }
        }
    };
    if let Some(snapshot) = finished {
        refreshing().store(false, Ordering::SeqCst);
        install(snapshot);
        return true;
    }
    false
}

/// Give up a fetch that has outlived any reasonable wait.
///
/// A source that hangs is bounded by [`FETCH_TIMEOUT`] itself, so this only
/// fires on a wedged thread; without it the picker would say "refreshing" until
/// the process ended.
#[must_use]
pub fn poll_timed_out() -> bool {
    let Ok(mut guard) = in_flight().lock() else {
        return false;
    };
    let Some(flight) = guard.as_ref() else {
        return false;
    };
    if flight.started.elapsed() < FETCH_TIMEOUT * 2 {
        return false;
    }
    // Try once more before declaring it lost: the answer may have landed since
    // the last frame.
    if let Ok(snapshot) = flight.receiver.try_recv() {
        guard.take();
        refreshing().store(false, Ordering::SeqCst);
        install(snapshot);
        return true;
    }
    guard.take();
    refreshing().store(false, Ordering::SeqCst);
    let mut current = snapshot();
    current.error = Some("the catalogue fetch did not finish in time".into());
    install(current);
    true
}

// ---------------------------------------------------------------------------
// Fetching
// ---------------------------------------------------------------------------

/// Fetch every source this machine can reach, concurrently, and return the
/// combined catalogue. Never panics on a source's failure: that source reports
/// itself unreachable and the rest are kept.
///
/// This blocks for at most about [`FETCH_TIMEOUT`], which is why callers put it
/// on a thread ([`begin_refresh`]).
pub fn refresh() -> Snapshot {
    let sources_to_fetch = Source::fetched();

    // Sources run in parallel: one slow host must not serialize the others.
    let mut threads = Vec::new();
    for source in sources_to_fetch {
        threads.push(std::thread::spawn(move || {
            let (selectors, status) = fetch_source(source);
            (selectors, status)
        }));
    }

    let mut selectors = role_selectors();
    selectors.push(Selector {
        selector: "sim".to_string(),
        source: Source::Simulated,
        context: None,
        prompt_per_m: None,
        available: true,
    });
    let mut statuses = Vec::new();
    // In source order, not completion order, so two fetches that find the same
    // models produce the same list.
    for (source, thread) in sources_to_fetch.into_iter().zip(threads) {
        let (models, status) = thread.join().unwrap_or_else(|_| {
            (
                Vec::new(),
                SourceStatus {
                    source,
                    found: 0,
                    note: Some("the fetch thread panicked".into()),
                },
            )
        });
        selectors.extend(models);
        statuses.push(status);
    }
    dedupe(&mut selectors);
    sort_for_display(&mut selectors);

    // A snapshot is an ERROR only when every source that was asked failed. One
    // working provider is a working catalogue, even if three keys are missing —
    // and three missing keys is the ordinary state of a machine, not a fault.
    let answered = statuses.iter().any(|status| {
        status.source != Source::Ollama
            || status.note.as_deref() != Some("`ollama` is not installed")
    });
    let error = (!answered).then(|| {
        statuses
            .iter()
            .filter_map(|s| s.note.as_deref())
            .collect::<Vec<_>>()
            .join("; ")
    });
    Snapshot {
        selectors,
        sources: statuses,
        fetched_at: Some(now_secs()),
        error: error.filter(|e| !e.is_empty()),
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// The three roles, always offered.
fn role_selectors() -> Vec<Selector> {
    provider::CHAOS_ROLES
        .iter()
        .map(|role| Selector {
            selector: format!("chaos:{role}"),
            source: Source::Role,
            context: None,
            prompt_per_m: None,
            available: true,
        })
        .collect()
}

fn dedupe(selectors: &mut Vec<Selector>) {
    let mut seen = BTreeSet::new();
    selectors.retain(|s| seen.insert(s.selector.clone()));
}

fn sort_for_display(selectors: &mut [Selector]) {
    selectors.sort_by(|a, b| {
        a.source
            .rank()
            .cmp(&b.source.rank())
            .then_with(|| a.selector.cmp(&b.selector))
    });
}

/// Whether a program named `name` can be run on this machine.
fn program_exists(name: &str) -> bool {
    #[cfg(windows)]
    let found = std::process::Command::new("where")
        .arg(name)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    #[cfg(not(windows))]
    let found = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!("command -v {name}"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    found
}

/// Whether the credential for `var` is present. `auth::load` seeds the
/// credentials file into the environment at startup, so this covers both the
/// file and an explicit export.
fn has_key(var: &str) -> bool {
    std::env::var(var).is_ok_and(|key| !key.trim().is_empty())
}

fn fetch_source(source: Source) -> (Vec<Selector>, SourceStatus) {
    let unavailable = |note: String| {
        (
            Vec::new(),
            SourceStatus {
                source,
                found: 0,
                note: Some(note),
            },
        )
    };
    match source {
        Source::Role | Source::Simulated => unreachable!("roles are not fetched"),
        Source::Ollama => {
            if !program_exists("ollama") {
                return unavailable("`ollama` is not installed".into());
            }
            match provider::ollama_models() {
                Ok(models) => {
                    let selectors = models
                        .iter()
                        .map(|model| Selector {
                            selector: format!("ollama:{model}"),
                            source,
                            context: None,
                            prompt_per_m: Some(0.0),
                            available: true,
                        })
                        .collect::<Vec<_>>();
                    let found = selectors.len();
                    (
                        selectors,
                        SourceStatus {
                            source,
                            found,
                            note: (found == 0).then(|| "no local models pulled".to_string()),
                        },
                    )
                }
                Err(error) => unavailable(error),
            }
        }
        Source::OpenRouter => match openrouter_selectors() {
            Ok(selectors) => {
                let found = selectors.len();
                (
                    selectors,
                    SourceStatus {
                        source,
                        found,
                        note: None,
                    },
                )
            }
            Err(error) => unavailable(error),
        },
        Source::OpenAi => match http_models("openai", &openai_base(), "OPENAI_API_KEY") {
            Ok(models) => {
                let selectors = models
                    .into_iter()
                    .map(|(id, context)| Selector {
                        selector: format!("openai:{id}"),
                        source,
                        context,
                        prompt_per_m: None,
                        available: true,
                    })
                    .collect::<Vec<_>>();
                let found = selectors.len();
                (
                    selectors,
                    SourceStatus {
                        source,
                        found,
                        note: None,
                    },
                )
            }
            Err(error) => unavailable(error),
        },
        Source::Anthropic => match anthropic_models() {
            Ok(models) => {
                let selectors = models
                    .into_iter()
                    .map(|(id, context)| Selector {
                        selector: format!("anthropic:{id}"),
                        source,
                        context,
                        prompt_per_m: None,
                        available: true,
                    })
                    .collect::<Vec<_>>();
                let found = selectors.len();
                (
                    selectors,
                    SourceStatus {
                        source,
                        found,
                        note: None,
                    },
                )
            }
            Err(error) => unavailable(error),
        },
    }
}

/// The OpenAI host root, `OPENAI_BASE_URL` to override.
fn openai_base() -> String {
    provider::base_url("OPENAI_BASE_URL").unwrap_or_else(|| "https://api.openai.com".into())
}

/// The Anthropic host root, `ANTHROPIC_BASE_URL` to override.
fn anthropic_base() -> String {
    provider::base_url("ANTHROPIC_BASE_URL").unwrap_or_else(|| "https://api.anthropic.com".into())
}

/// `GET {base}/v1/models` with a bearer key: `{"data":[{"id":…}]}`.
fn http_models(who: &str, base: &str, key_var: &str) -> Result<Vec<(String, Option<u64>)>, String> {
    let Some(key) = std::env::var(key_var)
        .ok()
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
    else {
        return Err(format!("{key_var} is not set"));
    };
    let response = ureq::agent()
        .get(&format!("{}/v1/models", base.trim_end_matches('/')))
        .set("Authorization", &format!("Bearer {key}"))
        .timeout(FETCH_TIMEOUT)
        .call()
        .map_err(|error| match error {
            ureq::Error::Status(code, _) => format!("{who}: HTTP {code}"),
            ureq::Error::Transport(error) => format!("{who}: {error}"),
        })?;
    let value: serde_json::Value = response
        .into_json()
        .map_err(|error| format!("{who}: bad json: {error}"))?;
    Ok(parse_model_list(&value))
}

/// `GET {anthropic}/v1/models` — the same `data[]` shape, keyed and versioned.
fn anthropic_models() -> Result<Vec<(String, Option<u64>)>, String> {
    let Some(key) = std::env::var("ANTHROPIC_API_KEY")
        .ok()
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
    else {
        return Err("ANTHROPIC_API_KEY is not set".into());
    };
    let response = ureq::agent()
        .get(&format!(
            "{}/v1/models?limit=1000",
            anthropic_base().trim_end_matches('/')
        ))
        .set("x-api-key", &key)
        .set("anthropic-version", "2023-06-01")
        .timeout(FETCH_TIMEOUT)
        .call()
        .map_err(|error| match error {
            ureq::Error::Status(code, _) => format!("anthropic: HTTP {code}"),
            ureq::Error::Transport(error) => format!("anthropic: {error}"),
        })?;
    let value: serde_json::Value = response
        .into_json()
        .map_err(|error| format!("anthropic: bad json: {error}"))?;
    Ok(parse_model_list(&value))
}

/// Read `data[]` entries as (id, window). A window is taken from whichever of
/// the field names providers use here is present; `None` when none is.
fn parse_model_list(value: &serde_json::Value) -> Vec<(String, Option<u64>)> {
    let Some(items) = value.get("data").and_then(|data| data.as_array()) else {
        return Vec::new();
    };
    let mut models: Vec<(String, Option<u64>)> = items
        .iter()
        .filter_map(|item| {
            let id = item
                .get("id")
                .and_then(|id| id.as_str())?
                .trim()
                .to_string();
            if id.is_empty() {
                return None;
            }
            let context = item
                .get("context_window")
                .or_else(|| item.get("context_length"))
                .or_else(|| item.get("max_context_tokens"))
                .and_then(|v| v.as_u64())
                .filter(|w| *w > 0);
            Some((id, context))
        })
        .collect();
    models.sort_by(|a, b| a.0.cmp(&b.0));
    models
}

fn openrouter_selectors() -> Result<Vec<Selector>, String> {
    let models = provider::openrouter_models(FETCH_TIMEOUT)?;
    Ok(models
        .into_iter()
        .map(|model| Selector {
            selector: format!("openrouter:{}", model.id),
            source: Source::OpenRouter,
            context: (model.context > 0).then_some(model.context),
            prompt_per_m: model.prompt_per_m,
            available: true,
        })
        .collect())
}

// ---------------------------------------------------------------------------
// Ranking
// ---------------------------------------------------------------------------

/// The catalogue ordered for a query, best first.
///
/// Order, in the words a person would use:
///
/// 1. **Match quality**: exact, then prefix, then a word inside.
/// 2. **Reachable before unreachable.** A key-less Anthropic model below a
///    working Ollama tag.
/// 3. **Tier**: roles, then the offline mind, then the API key you hold, then
///    OpenRouter, then the local server.
/// 4. **Price**: cheaper first when both said, "unknown" last.
/// 5. **Selector**, so the order never depends on fetch timing.
pub fn ranked(query: &str) -> Vec<Selector> {
    let all = snapshot();
    ranked_in(&all.selectors, query)
}

/// [`ranked`] against a given list, for a picker that holds a snapshot.
#[must_use]
pub fn ranked_in(selectors: &[Selector], query: &str) -> Vec<Selector> {
    let query = query.trim().to_ascii_lowercase();
    let mut matched: Vec<&Selector> = selectors
        .iter()
        .filter(|s| {
            query
                .split_whitespace()
                .all(|word| s.selector.to_ascii_lowercase().contains(word))
        })
        .collect();
    matched.sort_by(|a, b| {
        quality(b, &query)
            .cmp(&quality(a, &query))
            .then_with(|| b.available.cmp(&a.available))
            .then_with(|| a.source.rank().cmp(&b.source.rank()))
            .then_with(|| price_cents(a).cmp(&price_cents(b)))
            .then_with(|| a.selector.cmp(&b.selector))
    });
    matched.into_iter().cloned().collect()
}

/// Higher is a better match: exact, then prefix, then a word inside.
fn quality(selector: &Selector, query: &str) -> u8 {
    if query.is_empty() {
        return 0;
    }
    let selector = selector.selector.to_ascii_lowercase();
    if selector == query {
        3
    } else if selector.starts_with(query) {
        2
    } else if selector.contains(query) {
        1
    } else {
        0
    }
}

/// A price comparable across `Option<f64>`: unknown sorts after any price.
fn price_cents(selector: &Selector) -> u64 {
    match selector.prompt_per_m {
        Some(price) => (price * 100.0).round().max(0.0) as u64,
        None => u64::MAX,
    }
}

/// The selectors a picker should show for `query`, with the currently bound one
/// guaranteed present.
///
/// `current` is added when nothing fetched already covers it. That is what
/// keeps a picker from opening on a value it cannot list — a pinned model from
/// another machine, a model an endpoint stopped advertising, or a chaos role
/// bound to something outside the catalogue.
#[must_use]
pub fn picker_choices(query: &str, current: Option<&str>) -> Vec<String> {
    let snapshot = snapshot();
    let mut selectors = snapshot.selectors.clone();
    if let Some(current) = current.map(str::trim).filter(|c| !c.is_empty()) {
        if !selectors.iter().any(|s| s.selector == current) {
            selectors.push(Selector {
                selector: current.to_string(),
                source: source_for(current),
                context: None,
                prompt_per_m: None,
                available: true,
            });
        }
    }
    ranked_in(&selectors, query)
        .into_iter()
        .map(|s| s.selector)
        .collect()
}

/// Which source a selector outside the catalogue plausibly belongs to.
#[must_use]
pub fn source_of(selector: &str) -> Source {
    source_for(selector)
}

fn source_for(selector: &str) -> Source {
    if selector.starts_with("chaos:") {
        return Source::Role;
    }
    match Spec::parse(selector).kind {
        Kind::Simulated => Source::Simulated,
        Kind::ClaudeApi => Source::Anthropic,
        Kind::OpenAi => Source::OpenAi,
        Kind::OpenRouter => Source::OpenRouter,
        Kind::Ollama => Source::Ollama,
    }
}

// ---------------------------------------------------------------------------
// The built-in fallback and the disk cache
// ---------------------------------------------------------------------------

/// What a picker shows before the first fetch succeeds, or on a machine with no
/// cache: the roles, the offline mind, and the stable selectors `Spec::parse`
/// documents. Never empty.
#[must_use]
pub fn builtin() -> Snapshot {
    let mut selectors = role_selectors();
    for selector in provider::KNOWN_MODEL_CHOICES {
        if selector.starts_with("chaos:") {
            continue;
        }
        let available = match Spec::parse(selector).kind {
            Kind::ClaudeApi => has_key("ANTHROPIC_API_KEY"),
            Kind::OpenAi => has_key("OPENAI_API_KEY"),
            Kind::OpenRouter => has_key("OPENROUTER_API_KEY"),
            Kind::Simulated | Kind::Ollama => true,
        };
        selectors.push(Selector {
            selector: (*selector).to_string(),
            source: source_for(selector),
            context: None,
            prompt_per_m: None,
            available,
        });
    }
    dedupe(&mut selectors);
    sort_for_display(&mut selectors);
    Snapshot {
        selectors,
        sources: Vec::new(),
        fetched_at: None,
        error: None,
    }
}

fn cache_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(base.join("kaos").join("models.json"))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CachedSelector {
    selector: String,
    source: String,
    context: Option<u64>,
    prompt_per_m: Option<f64>,
    available: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Cached {
    version: u32,
    fetched_at: Option<u64>,
    selectors: Vec<CachedSelector>,
}

const CACHE_VERSION: u32 = 1;

fn source_name(source: Source) -> &'static str {
    match source {
        Source::Role => "role",
        Source::Simulated => "simulated",
        Source::Anthropic => "anthropic",
        Source::OpenAi => "openai",
        Source::OpenRouter => "openrouter",
        Source::Ollama => "ollama",
    }
}

fn source_from_name(name: &str) -> Option<Source> {
    Some(match name {
        "role" => Source::Role,
        "simulated" => Source::Simulated,
        "anthropic" => Source::Anthropic,
        "openai" => Source::OpenAi,
        "openrouter" => Source::OpenRouter,
        "ollama" => Source::Ollama,
        _ => return None,
    })
}

fn write_to_disk(snapshot: &Snapshot) -> Result<(), String> {
    let path = cache_path().ok_or("no cache directory")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    }
    let cached = Cached {
        version: CACHE_VERSION,
        fetched_at: snapshot.fetched_at,
        selectors: snapshot
            .selectors
            .iter()
            .map(|s| CachedSelector {
                selector: s.selector.clone(),
                source: source_name(s.source).to_string(),
                context: s.context,
                prompt_per_m: s.prompt_per_m,
                available: s.available,
            })
            .collect(),
    };
    let text = serde_json::to_string_pretty(&cached).map_err(|error| error.to_string())?;
    // Write beside, then rename: an interrupted save leaves the old list.
    let pending = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&pending, text).map_err(|error| error.to_string())?;
    std::fs::rename(&pending, &path).map_err(|error| error.to_string())
}

fn load_from_disk() -> Option<Snapshot> {
    let path = cache_path()?;
    let text = std::fs::read_to_string(path).ok()?;
    let cached: Cached = serde_json::from_str(&text).ok()?;
    if cached.version != CACHE_VERSION || cached.selectors.is_empty() {
        return None;
    }
    let selectors = cached
        .selectors
        .into_iter()
        .filter_map(|s| {
            Some(Selector {
                selector: s.selector,
                source: source_from_name(&s.source)?,
                context: s.context,
                prompt_per_m: s.prompt_per_m,
                available: s.available,
            })
        })
        .collect::<Vec<_>>();
    Some(Snapshot {
        selectors,
        sources: Vec::new(),
        fetched_at: cached.fetched_at,
        error: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selector(name: &str, source: Source, available: bool, price: Option<f64>) -> Selector {
        Selector {
            selector: name.to_string(),
            source,
            context: None,
            prompt_per_m: price,
            available,
        }
    }

    #[test]
    fn the_fallback_is_never_empty_and_offers_the_roles() {
        let list = builtin();
        assert!(list.get("sim").is_some());
        for role in provider::CHAOS_ROLES {
            assert!(list.get(&format!("chaos:{role}")).is_some(), "{role}");
        }
        assert!(list.selectors.len() > provider::CHAOS_ROLES.len());
    }

    /// Every fallback selector names a provider that runs, and none but `sim`
    /// lands on the offline mind. (An alias like `anthropic:fable` is a real
    /// model spelled short, so this asks where it routes, not what it prints.)
    #[test]
    fn every_builtin_selector_routes_to_a_real_provider() {
        for selector in self::builtin().selectors {
            let spec = Spec::parse(&selector.selector);
            if selector.selector == "sim" {
                assert_eq!(spec.kind, Kind::Simulated);
                continue;
            }
            if selector.selector.starts_with("chaos:") {
                // A role resolves to its binding; assert it is not a dead end.
                assert_ne!(spec.canonical(), "", "{}", selector.selector);
                continue;
            }
            assert_ne!(
                spec.kind,
                Kind::Simulated,
                "{} parses to the offline mind",
                selector.selector
            );
            assert!(
                !spec.model.trim().is_empty(),
                "{} names no model",
                selector.selector
            );
        }
    }

    #[test]
    fn reachable_beats_unreachable_before_anything_else() {
        let list = vec![
            selector("anthropic:claude-x", Source::Anthropic, false, None),
            selector("ollama:tiny", Source::Ollama, true, Some(0.0)),
        ];
        let ranked = ranked_in(&list, "");
        assert_eq!(ranked[0].selector, "ollama:tiny");
    }

    #[test]
    fn exact_then_prefix_then_contains() {
        let list = vec![
            selector("openrouter:x/qwen-max", Source::OpenRouter, true, None),
            // A prefix: starts with the query.
            selector("qwen:exact-later", Source::OpenRouter, true, None),
            // Neither: the query sits in the middle.
            selector("ollama:x/qwen:exact", Source::Ollama, true, None),
            // Exact.
            selector("qwen:exact", Source::Ollama, true, None),
        ];
        let ranked = ranked_in(&list, "qwen:exact");
        assert_eq!(ranked[0].selector, "qwen:exact", "the exact match leads");
        assert_eq!(
            ranked[1].selector, "qwen:exact-later",
            "a prefix beats a word inside, even on a lower tier"
        );
        assert_eq!(ranked.len(), 3, "which is not to say the others are gone");
    }

    #[test]
    fn cheaper_wins_and_unknown_price_sorts_last() {
        let list = vec![
            selector("openrouter:a", Source::OpenRouter, true, None),
            selector("openrouter:b", Source::OpenRouter, true, Some(12.0)),
            selector("openrouter:c", Source::OpenRouter, true, Some(1.5)),
        ];
        let ranked = ranked_in(&list, "");
        let order: Vec<_> = ranked.iter().map(|s| s.selector.as_str()).collect();
        assert_eq!(order, vec!["openrouter:c", "openrouter:b", "openrouter:a"]);
    }

    #[test]
    fn every_query_word_matches_case_insensitively() {
        let list = vec![
            selector(
                "openrouter:anthropic/claude-sonnet-4.5",
                Source::OpenRouter,
                true,
                None,
            ),
            selector("ollama:llama3.2:3b", Source::Ollama, true, None),
        ];
        assert_eq!(ranked_in(&list, "  SONNET  4.5 ").len(), 1);
        assert!(ranked_in(&list, "nothing-like-this").is_empty());
    }

    #[test]
    fn roles_lead_an_empty_query() {
        let list = vec![
            selector("ollama:tiny", Source::Ollama, true, Some(0.0)),
            selector("chaos:fast", Source::Role, true, None),
        ];
        assert_eq!(ranked_in(&list, "")[0].selector, "chaos:fast");
    }

    #[test]
    fn the_order_is_stable_for_equal_ranks() {
        let list = vec![
            selector("ollama:b", Source::Ollama, true, Some(0.0)),
            selector("ollama:a", Source::Ollama, true, Some(0.0)),
        ];
        let first: Vec<_> = ranked_in(&list, "")
            .iter()
            .map(|s| s.selector.clone())
            .collect();
        let again: Vec<_> = ranked_in(&list, "")
            .iter()
            .map(|s| s.selector.clone())
            .collect();
        assert_eq!(first, again);
        assert_eq!(first, vec!["ollama:a", "ollama:b"]);
    }

    #[test]
    fn a_bound_model_that_is_not_listed_still_appears_in_the_picker() {
        // `picker_choices` reads the process catalogue, so install a known one.
        install(Snapshot {
            selectors: vec![selector("sim", Source::Simulated, true, None)],
            ..builtin()
        });
        let choices = picker_choices("", Some("ollama:somewhere-else:7b"));
        assert!(choices.contains(&"ollama:somewhere-else:7b".to_string()));
        // And it does not duplicate a model that is already listed.
        let twice = picker_choices("", Some("sim"));
        assert_eq!(twice.iter().filter(|c| *c == "sim").count(), 1);
        reset();
    }

    #[test]
    fn labels_say_what_they_mean() {
        let mut free = selector("ollama:x", Source::Ollama, true, Some(0.0));
        free.context = Some(131_072);
        assert_eq!(free.price_label(), "free");
        assert_eq!(free.context_label(), "131k ctx");
        let unknown = selector("anthropic:x", Source::Anthropic, true, None);
        assert_eq!(unknown.price_label(), "");
    }

    #[test]
    fn a_cache_round_trips() {
        let snapshot = Snapshot {
            selectors: vec![
                selector("sim", Source::Simulated, true, None),
                selector("openrouter:a/b", Source::OpenRouter, true, Some(0.5)),
                selector("ollama:c", Source::Ollama, false, Some(0.0)),
            ],
            sources: Vec::new(),
            fetched_at: Some(1_700_000_000),
            error: None,
        };
        let dir = std::env::temp_dir().join(format!("kaos-catalogue-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Safety: this test owns the variable for its duration and restores it.
        let key = "XDG_CACHE_HOME";
        let prior = std::env::var_os(key);
        unsafe { std::env::set_var(key, &dir) };
        write_to_disk(&snapshot).unwrap();
        let read = load_from_disk().expect("the cache reads back");
        match prior {
            Some(value) => unsafe { std::env::set_var(key, value) },
            None => unsafe { std::env::remove_var(key) },
        }
        assert_eq!(read.selectors, snapshot.selectors);
        assert_eq!(read.fetched_at, snapshot.fetched_at);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_openai_model_list_reads_ids_and_ignores_names() {
        let value = serde_json::json!({
            "data": [
                {"id": "gpt-b", "object": "model"},
                {"id": "gpt-a", "context_window": 8192},
                {"object": "model"},
                {"id": ""}
            ]
        });
        let models = parse_model_list(&value);
        assert_eq!(
            models,
            vec![
                ("gpt-a".to_string(), Some(8192)),
                ("gpt-b".to_string(), None)
            ]
        );
    }
}
