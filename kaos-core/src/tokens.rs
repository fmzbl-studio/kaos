//! What each model call actually cost, in tokens.
//!
//! Kaos timed its work but never counted it: a trace said a step took four
//! minutes and left "on how much text?" unanswerable. Ollama reports
//! `prompt_eval_count` and `eval_count` on every response and hosted providers
//! report `usage`; both were parsed past and dropped.
//!
//! A process-global tally rather than a value threaded through every call
//! signature. The alternative is changing the return type of every completion
//! function in the workspace, and a counter that any backend can feed and any
//! renderer can read is what lets a step, a turn, and a whole run be priced
//! from the same source.
//!
//! Deltas, not absolutes: a caller samples [`snapshot`] before and after the
//! work it wants to price and subtracts. That composes — a step, a turn, and a
//! run are the same measurement over different spans.

use std::sync::{Mutex, OnceLock};

// A snapshot must contain all five fields from the same set of calls, even
// while parallel Rebis nodes are recording responses.
static USAGE: Mutex<Usage> = Mutex::new(Usage {
    prompt: 0,
    output: 0,
    calls: 0,
    cached: 0,
    written: 0,
});

/// What one model call consumed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Usage {
    /// Tokens in the prompt — context, history, tool output, the question.
    pub prompt: u64,
    /// Tokens generated, including any thinking that never reached the answer.
    pub output: u64,
    /// How many model calls this covers.
    pub calls: u64,
    /// Prompt tokens the provider served from its cache, included in `prompt`.
    ///
    /// A subset rather than a separate quantity, deliberately: they were in the
    /// prompt, the model read them, and a total that omitted them would
    /// under-report the context the answer was given. What they are NOT is
    /// full price — a cache read is on the order of a tenth of an input token —
    /// so they are counted twice on purpose, once as context and once as the
    /// discount, and [`Usage::summary`] renders both.
    ///
    /// Zero from a provider with no cache, and zero from one that has a cache
    /// and missed. The two are the same number and a different problem, which
    /// is why `written` is here as well.
    pub cached: u64,
    /// Prompt tokens the provider wrote INTO its cache on this call.
    ///
    /// The other half of the measurement, and the one that says whether the
    /// tiering is working. A cached prefix that is being rewritten every turn
    /// reports a large `written` and a `cached` near zero — the same total
    /// tokens as having no cache at all, and slightly worse, since a write
    /// costs a premium over an ordinary input token. Without this number that
    /// failure is invisible: the bill goes up and the `prompt` count that would
    /// explain it looks exactly as it always did.
    pub written: u64,
}

impl Usage {
    /// Prompt plus output. What the call cost in total.
    #[must_use]
    pub const fn total(self) -> u64 {
        self.prompt + self.output
    }

    /// The legacy work-allowance metric: uncached input plus output.
    ///
    /// This is not a bill or a dollar estimate. Cache reads still cost money;
    /// cache writes can carry a premium; input and output have different prices.
    /// Keep it separate from displayed usage, which always includes all input.
    #[must_use]
    pub const fn billed(self) -> u64 {
        self.prompt.saturating_sub(self.cached) + self.output
    }

    /// Nothing measured — a span with no model calls, or a backend that
    /// reports no usage. Rendered as nothing rather than as `0 tokens`, which
    /// would claim a measurement that was never made.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.calls == 0 && self.prompt == 0 && self.output == 0
    }

    /// What fraction of the prompt the provider served from its cache, `None`
    /// when there was no prompt to serve.
    ///
    /// The one number that says whether [`crate::tiers`] is earning its larger
    /// block. A long conversation on a caching provider should sit high; a
    /// figure near zero over many turns means the prefix is being broken —
    /// something volatile has got above the breakpoint, or the turns are
    /// further apart than the provider's cache TTL.
    #[must_use]
    pub fn cache_hit_rate(self) -> Option<f64> {
        (self.prompt > 0).then(|| self.cached as f64 / self.prompt as f64)
    }

    /// The span between two snapshots.
    #[must_use]
    pub fn since(self, before: Self) -> Self {
        Self {
            prompt: self.prompt.saturating_sub(before.prompt),
            output: self.output.saturating_sub(before.output),
            calls: self.calls.saturating_sub(before.calls),
            cached: self.cached.saturating_sub(before.cached),
            written: self.written.saturating_sub(before.written),
        }
    }

    /// `1,234 in · 567 out` — the split, because the two are bought
    /// differently: prompt tokens are what you carried in, output tokens are
    /// what the model chose to write.
    #[must_use]
    pub fn summary(self) -> String {
        // The cache clause is omitted rather than printed as zero. A local
        // model has no cache, and `0 cached` on every line of an ollama run
        // would be a column of noise reporting the absence of a feature that
        // provider does not have.
        let cache = if self.cached > 0 {
            format!(" \u{00b7} {} cached", thousands(self.cached))
        } else {
            String::new()
        };
        let writes = if self.written > 0 {
            format!(" \u{00b7} {} cache-written", thousands(self.written))
        } else {
            String::new()
        };
        format!(
            "{} in \u{00b7} {} out{cache}{writes}",
            thousands(self.prompt),
            thousands(self.output)
        )
    }

    /// The whole record, for the line a child process prints so its host can
    /// price the turn: the split, the cache, and how many calls it took.
    ///
    /// [`Usage::summary`] is what a person reads in a status bar; this is what
    /// another process reads back with [`parse_summary`]. They share a shape on
    /// purpose — one line, parseable, legible — so a transcript never carries
    /// two different accounts of the same turn.
    #[must_use]
    pub fn line(self) -> String {
        let calls = if self.calls != 1 {
            format!(" \u{00b7} {} calls", thousands(self.calls))
        } else {
            String::new()
        };
        format!("{}{calls}", self.summary())
    }

    /// `3.4K in · 1.5K out` — the same split, for a row that has no width for
    /// six-figure numbers.
    ///
    /// A run list and a title bar are competing with a task name for the same
    /// line, and `1,284,905 in · 96,412 out` is the kind of exactness that
    /// pushes the thing being measured off the screen. The split survives,
    /// which is the part that carries meaning; the last two digits do not.
    #[must_use]
    pub fn compact_summary(self) -> String {
        format!(
            "{} in \u{00b7} {} out",
            compact(self.prompt),
            compact(self.output)
        )
    }

    /// A complete, human-readable spend breakdown for chat details and run rows.
    #[must_use]
    pub fn detailed_summary(self) -> String {
        let fresh = self.prompt.saturating_sub(self.cached);
        let cache_write = if self.written > 0 {
            format!(" · {} cache-written", thousands(self.written))
        } else {
            String::new()
        };
        format!(
            "{} in ({} fresh + {} cached) · {} out · {} call{}{}",
            thousands(self.prompt),
            thousands(fresh),
            thousands(self.cached),
            thousands(self.output),
            thousands(self.calls),
            if self.calls == 1 { "" } else { "s" },
            cache_write
        )
    }
}

impl std::ops::Add for Usage {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            prompt: self.prompt + other.prompt,
            output: self.output + other.output,
            calls: self.calls + other.calls,
            cached: self.cached + other.cached,
            written: self.written + other.written,
        }
    }
}

/// Characters per token, for estimating a step still in flight. The same
/// rough conversion every other estimate in this codebase already uses —
/// never billed from, only used to move a counter before a call's exact
/// usage is known.
pub const CHARS_PER_TOKEN: u64 = 4;

/// A live estimate for `characters` of streamed output, ahead of the exact
/// count a finished call reports.
#[must_use]
pub fn estimate(characters: usize) -> u64 {
    characters as u64 / CHARS_PER_TOKEN
}

/// Recover the numbers behind a rendered [`Usage::summary`] or [`Usage::line`]
/// — `"1,234 in · 567 out · 900 cached · 3 calls"` back to the struct — for a
/// reader that only has the printed line, not the value that produced it.
///
/// The clauses a line omits are read as what their absence means: a line with
/// no cache clause is a call on a provider that has no cache, and one with no
/// call count stands for a single measured span.
#[must_use]
pub fn parse_summary(text: &str) -> Option<Usage> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut prompt = None;
    let mut output = None;
    let mut cached = None;
    let mut written = None;
    let mut calls = None;
    for (i, word) in words.iter().enumerate() {
        if i == 0 {
            continue;
        }
        match *word {
            "in" => prompt = prompt.or_else(|| parse_thousands(words[i - 1])),
            "out" => output = output.or_else(|| parse_thousands(words[i - 1])),
            "cached" => cached = cached.or_else(|| parse_thousands(words[i - 1])),
            "cache-written" => written = written.or_else(|| parse_thousands(words[i - 1])),
            "call" | "calls" => calls = calls.or_else(|| parse_thousands(words[i - 1])),
            _ => {}
        }
    }
    match (prompt, output) {
        (Some(prompt), Some(output)) => Some(Usage {
            prompt,
            output,
            calls: calls.unwrap_or(1),
            cached: cached.unwrap_or(0),
            written: written.unwrap_or(0),
        }),
        _ => None,
    }
}

/// Is this line a printed usage record and nothing else?
///
/// The question a transcript reader asks: accounting written for the host is
/// not part of what the model said, and a surface that folded it into an answer
/// would put `tokens   1,234 in · 567 out` in the conversation.
#[must_use]
pub fn is_record_line(text: &str) -> bool {
    text.trim_start().starts_with(RECORD_PREFIX) && parse_summary(text).is_some()
}

/// How a printed usage record introduces itself, in every process that writes
/// one and every host that reads one back.
pub const RECORD_PREFIX: &str = "tokens   ";

/// The line a child process prints so its host can price the turn.
#[must_use]
pub fn record_line(usage: Usage) -> String {
    format!("{RECORD_PREFIX}{}", usage.line())
}

/// Authoritative process total. Hosts replace the previous checkpoint from
/// this source instead of adding overlapping step, node and turn totals.
/// The start nonce prevents PID reuse across successive chat children.
#[must_use]
pub fn checkpoint_line() -> String {
    static SOURCE: OnceLock<String> = OnceLock::new();
    let source = SOURCE.get_or_init(|| {
        format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        )
    });
    format!("{} \u{b7} cumulative {source}", record_line(snapshot()))
}

/// Identity attached to a cumulative usage record; absent on legacy deltas.
#[must_use]
pub fn checkpoint_source(line: &str) -> Option<&str> {
    let (_, source) = line.rsplit_once(" \u{b7} cumulative ")?;
    (!source.is_empty() && !source.chars().any(char::is_whitespace)).then_some(source)
}

/// `3.4K`, `1.2M`, `987` — a count narrow enough for a status row.
///
/// One decimal above a thousand, none below it: `3.4K` is the difference
/// between a short turn and a long one, and `3.42K` is the difference between
/// nothing and nothing.
#[must_use]
pub fn compact(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}K", n as f64 / 1_000.0),
        _ => format!("{:.1}M", n as f64 / 1_000_000.0),
    }
}

fn parse_thousands(word: &str) -> Option<u64> {
    word.chars()
        .filter(|c| *c != ',')
        .collect::<String>()
        .parse()
        .ok()
}

/// Group digits so a six-figure count is readable at a glance.
#[must_use]
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Record one model call. Called by every backend that learns its usage.
///
/// A backend with no cache to report calls this; one that has a cache calls
/// [`record_cached`] instead. Kept as the simple entry point so that adding the
/// cache columns did not touch every call site in the workspace, and so that a
/// backend which cannot report them says nothing rather than reporting zero.
pub fn record(prompt: u64, output: u64) {
    record_cached(prompt, output, 0, 0);
}

/// Record one model call from a provider that also reports its cache.
///
/// `cached` and `written` are both expected to be INCLUDED in `prompt` — that
/// is how OpenAI reports it (`prompt_tokens_details.cached_tokens` is a subset
/// of `prompt_tokens`) and it is not how Anthropic reports it, where
/// `input_tokens` counts only the uncached remainder and the two cache figures
/// sit beside it. The caller reconciles; this records. Getting that backwards
/// is silent and expensive — the bill is real either way and the counter would
/// under-report a long conversation by most of its context — so each provider's
/// arithmetic is done at its own parse site, next to the field names it is
/// reading, rather than here where the shape of the response is invisible.
pub fn record_cached(prompt: u64, output: u64, cached: u64, written: u64) {
    let mut usage = USAGE.lock().unwrap_or_else(|poison| poison.into_inner());
    *usage = *usage
        + Usage {
            prompt,
            output,
            cached,
            written,
            calls: 1,
        };
}

/// The tally so far in this process.
#[must_use]
pub fn snapshot() -> Usage {
    *USAGE.lock().unwrap_or_else(|poison| poison.into_inner())
}

// ---------------------------------------------------------------------------
// The per-attempt ledger (MULTIVERSE §11).
//
// [`Usage`] answers "how much did this span cost" but not "which call cost
// it". Section 11 asks for one record per provider attempt — model, provider,
// parent scope, input, cached input, cache writes, output, latency, status and
// a provider request ID — deduplicated by attempt, rollable up to a parent
// without counting a child twice, and priced only when a tariff, a date, the
// units and the cache semantics are all actually present. Unknown stays
// unknown: an `Option` that is `None` renders as unknown and never as zero.
//
// Every reader below is a pure function over recorded rows. Reading the
// ledger, rolling it up or rendering a view touches no provider and does not
// move [`snapshot`] — the zero-calls-on-read guarantee is structural here,
// because these functions cannot make a call.

/// Where an attempt sits in the run's shape: the turn it served, the cell that
/// dispatched it, and the branch or nested Rebis step inside that cell.
///
/// A field left `None` means "not known / not applicable", not zero: a call
/// made outside any turn is recorded with `turn: None` and stays findable.
#[derive(Clone, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Scope {
    /// The conversation turn this attempt belongs to, when it has one.
    pub turn: Option<u64>,
    /// The cell (worker) that dispatched it, when dispatch came from a cell.
    pub cell: Option<String>,
    /// The parallel branch inside the cell, when the dispatch forked.
    pub branch: Option<String>,
    /// The nested Rebis evaluation step, when the call came from a program.
    pub step: Option<u64>,
}

impl Scope {
    /// Is this scope inside — or exactly — `ancestor`?
    ///
    /// Every field the ancestor names must match; a child may name more. This
    /// is what makes a parent roll-up reach its parallel branches and nested
    /// steps without also reaching its siblings'.
    #[must_use]
    pub fn within(&self, ancestor: &Scope) -> bool {
        (ancestor.turn.is_none() || self.turn == ancestor.turn)
            && (ancestor
                .cell
                .as_ref()
                .is_none_or(|c| self.cell.as_ref() == Some(c)))
            && (ancestor
                .branch
                .as_ref()
                .is_none_or(|b| self.branch.as_ref() == Some(b)))
            && (ancestor.step.is_none() || self.step == ancestor.step)
    }
}

/// How one provider attempt ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttemptStatus {
    /// The provider answered and the answer was used.
    Ok,
    /// The attempt failed; a retry, if any, is its own attempt.
    Failed,
    /// This attempt is itself a retry of an earlier failed one.
    Retried,
    /// Stopped before the provider answered — including a capacity stop.
    Cancelled,
}

impl AttemptStatus {
    /// The word a timeline row and an export print.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            AttemptStatus::Ok => "ok",
            AttemptStatus::Failed => "failed",
            AttemptStatus::Retried => "retried",
            AttemptStatus::Cancelled => "cancelled",
        }
    }
}

/// One provider attempt, recorded once.
///
/// Token fields are `Option<u64>` on purpose: `None` is a count the provider
/// never reported, and printing it as `0` would claim a measurement that was
/// never made. `aggregate` marks a row a PARENT reported that already contains
/// its children — roll-up uses it in place of the children instead of in
/// addition to them, which is the whole anti-double-count rule.
#[derive(Clone, Debug, PartialEq)]
pub struct Attempt {
    /// The attempt key dedup runs on: unique per attempt, stable across
    /// retries of the same dispatch (a retry is a NEW attempt with a new key).
    pub id: String,
    /// The model served, when known.
    pub model: Option<String>,
    /// The provider reached, when known.
    pub provider: Option<String>,
    /// Where in the run's shape this attempt sits.
    pub scope: Scope,
    /// Prompt tokens reported, inclusive of cache reads when known.
    pub input: Option<u64>,
    /// Prompt tokens the provider served from its cache — a subset of `input`
    /// when both are known.
    pub cached_input: Option<u64>,
    /// Prompt tokens written INTO the provider's cache on this attempt.
    pub cache_writes: Option<u64>,
    /// Tokens generated, including thinking that never reached the answer.
    pub output: Option<u64>,
    /// Wall time of the attempt, when measured.
    pub latency_ms: Option<u64>,
    /// How the attempt ended.
    pub status: AttemptStatus,
    /// The provider's own request ID, when it supplied one.
    pub request_id: Option<String>,
    /// The tariff date this attempt was billed under, when known — the date
    /// half of the cost gate.
    pub date: Option<String>,
    /// True when some count here is an estimate rather than a report.
    pub estimated: bool,
    /// True when this row is a parent's roll-up that already contains its
    /// children's attempts.
    pub aggregate: bool,
}

impl Default for Attempt {
    fn default() -> Self {
        Self {
            id: String::new(),
            model: None,
            provider: None,
            scope: Scope::default(),
            input: None,
            cached_input: None,
            cache_writes: None,
            output: None,
            latency_ms: None,
            status: AttemptStatus::Ok,
            request_id: None,
            date: None,
            estimated: false,
            aggregate: false,
        }
    }
}

impl Attempt {
    /// The attempt as a [`Usage`] delta, for callers that roll it into a span.
    /// Unknown counts contribute nothing here — check [`Attempt::problems`]
    /// before trusting the sum.
    #[must_use]
    pub fn usage(&self) -> Usage {
        Usage {
            prompt: self.input.unwrap_or(0),
            output: self.output.unwrap_or(0),
            calls: 1,
            cached: self.cached_input.unwrap_or(0),
            written: self.cache_writes.unwrap_or(0),
        }
    }

    /// Fresh (uncached) input: input minus cached input, per §11. `None` when
    /// either side is unknown — 300 fresh is a measurement, a guess is not.
    #[must_use]
    pub fn fresh_input(&self) -> Option<u64> {
        Some(self.input?.saturating_sub(self.cached_input?))
    }

    /// Total token volume: input plus output, `None` while either is unknown.
    #[must_use]
    pub fn total_tokens(&self) -> Option<u64> {
        Some(self.input? + self.output?)
    }

    /// The cache-hit ratio: cached over input. `None` with no input count —
    /// a zero prompt has no ratio to report, and an unknown one has even
    /// less. Unknown cached input is not zero cached input: without the
    /// numerator the ratio is not measurable, so it is `None`, never a
    /// guess dressed as 0.0.
    #[must_use]
    pub fn cache_hit_rate(&self) -> Option<f64> {
        let input = self.input?;
        let cached = self.cached_input?;
        (input > 0).then(|| cached as f64 / input as f64)
    }

    /// What §11 asks flagged BEFORE aggregation: reports that contradict
    /// themselves. Empty means nothing known is wrong; unknown fields are not
    /// contradictions, they are unknowns.
    #[must_use]
    pub fn problems(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if let (Some(input), Some(cached)) = (self.input, self.cached_input) {
            if cached > input {
                out.push("cached input exceeds input");
            }
        }
        if let (Some(input), Some(writes)) = (self.input, self.cache_writes) {
            if writes > input {
                out.push("cache writes exceed input");
            }
        }
        if self.aggregate && (self.input.is_some() || self.output.is_some()) {
            // An aggregate row carries the sums, so child rows under it must
            // not also be summed into the same scope — that is roll-up's job
            // to enforce; nothing to check on the row itself.
        }
        out
    }
}

/// Price of one model, for one effective date, in cents per million tokens.
///
/// Cache semantics ride along: a tariff that has no cache column is a tariff
/// for a provider without a cache, and an attempt whose cache fields are
/// unknown cannot be priced against one that has them.
#[derive(Clone, Debug, PartialEq)]
pub struct Tariff {
    /// The model this price list names.
    pub model: String,
    /// The date it took effect, `YYYY-MM-DD` — matched against
    /// [`Attempt::date`], because last year's price is not this month's bill.
    pub effective_date: String,
    /// Cents per million fresh input tokens.
    pub input_per_mtok_cents: u64,
    /// Cents per million cached-read input tokens, when the provider has a
    /// cache; equal to `input` when it does not.
    pub cached_input_per_mtok_cents: u64,
    /// Cents per million cache-write tokens, when the provider charges for
    /// writes; equal to `input` when it does not.
    pub cache_write_per_mtok_cents: u64,
    /// Cents per million output tokens.
    pub output_per_mtok_cents: u64,
}

/// What an attempt cost, in hundredths of a cent — or `None` when the gate
/// fails. The gate is §11's rule verbatim: tariff, date, units and cache
/// semantics ALL present. Anything less returns nothing rather than a number
/// built on a guess.
#[must_use]
pub fn cost(attempt: &Attempt, tariff: &Tariff) -> Option<u128> {
    if attempt.model.as_deref() != Some(tariff.model.as_str()) {
        return None;
    }
    if attempt.date.as_deref() != Some(tariff.effective_date.as_str()) {
        return None;
    }
    let input = attempt.input?;
    let output = attempt.output?;
    let cached = attempt.cached_input?;
    let writes = attempt.cache_writes?;
    let fresh = input.saturating_sub(cached);
    let mtok = |tokens: u64, cents: u64| -> u128 {
        // cents-per-Mtok × tokens → hundredths of a cent.
        u128::from(tokens) * u128::from(cents) / 10_000
    };
    Some(
        mtok(fresh, tariff.input_per_mtok_cents)
            + mtok(cached, tariff.cached_input_per_mtok_cents)
            + mtok(writes, tariff.cache_write_per_mtok_cents)
            + mtok(output, tariff.output_per_mtok_cents),
    )
}

static LEDGER: Mutex<Vec<Attempt>> = Mutex::new(Vec::new());

/// Record one attempt. Returns `false` when the attempt key was already in
/// the ledger — the row is NOT added again, so the same attempt can never be
/// counted twice no matter how many reporters hand it over.
pub fn record_attempt(attempt: Attempt) -> bool {
    let mut ledger = LEDGER.lock().unwrap_or_else(|poison| poison.into_inner());
    if ledger.iter().any(|row| row.id == attempt.id) {
        return false;
    }
    ledger.push(attempt);
    true
}

/// The attempts recorded so far, oldest first. A pure read: no provider is
/// touched and [`snapshot`] does not move.
#[must_use]
pub fn ledger_snapshot() -> Vec<Attempt> {
    LEDGER
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
}

/// Forget the ledger. Hosts call this when a run's accounting restarts;
/// tests call it to keep rows from one test out of another's sums.
pub fn clear_ledger() {
    LEDGER
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clear();
}

/// The usage of every attempt under `scope`, each counted exactly once.
///
/// An aggregate row stands in for the rows it covers: queried at the
/// aggregate's own scope the leaf rows beneath it are replaced by its sums,
/// and queried from higher up they stay replaced, so a parent roll-up never
/// adds its child's total to the same underlying calls a second time. A
/// range with no aggregate inside it still sums its own leaf rows. Dedup at
/// [`record_attempt`] guarantees there is only one row per attempt to sum.
#[must_use]
pub fn roll_up(scope: &Scope) -> Usage {
    let ledger = ledger_snapshot();
    roll_up_in(&ledger, scope)
}

fn roll_up_in(ledger: &[Attempt], scope: &Scope) -> Usage {
    // Aggregates recorded inside the queried range answer for the rows they
    // cover. A row vanishes beneath a covering aggregate wherever the query
    // reaches it — a leaf under turn 7 counts once at the turn, through its
    // cell's aggregate, not again beside it — while a leaf under a range
    // with no aggregate of its own keeps counting there.
    let covering: Vec<&Scope> = ledger
        .iter()
        .filter(|row| row.aggregate && row.scope.within(scope))
        .map(|row| &row.scope)
        .collect();
    let mut total = Usage::default();
    for row in ledger.iter().filter(|row| row.scope.within(scope)) {
        let covered = covering
            .iter()
            .any(|c| *c != &row.scope && row.scope.within(c));
        if covered {
            continue;
        }
        total = total + row.usage();
    }
    total
}

/// Do any attempts under `scope` carry counts the ledger never learned?
/// A roll-up over such a scope is partial and must say so rather than pass.
#[must_use]
pub fn has_unknown_in(ledger: &[Attempt], scope: &Scope) -> bool {
    ledger
        .iter()
        .filter(|row| row.scope.within(scope))
        .any(|row| row.input.is_none() || row.output.is_none())
}

/// The compact total for chat: one line, the split, the calls, and an honest
/// marker when some usage under the scope is unknown or estimated.
#[must_use]
pub fn compact_total(ledger: &[Attempt], scope: &Scope) -> String {
    let mut line = roll_up_in(ledger, scope).line();
    if has_unknown_in(ledger, scope) {
        line.push_str(" \u{00b7} some usage unknown");
    }
    if ledger
        .iter()
        .any(|row| row.scope.within(scope) && row.estimated)
    {
        line = format!("~{line}");
    }
    line
}

/// Usage per turn, keyed by the turn number, in turn order. Attempts outside
/// any turn are absent, not attributed to a turn they never had.
#[must_use]
pub fn per_turn(ledger: &[Attempt]) -> Vec<(u64, Usage)> {
    let mut turns: Vec<(u64, Usage)> = Vec::new();
    for row in ledger.iter().filter(|row| !row.aggregate) {
        let Some(turn) = row.scope.turn else {
            continue;
        };
        if let Some(slot) = turns.iter_mut().find(|(t, _)| *t == turn) {
            slot.1 = slot.1 + row.usage();
        } else {
            turns.push((turn, row.usage()));
        }
    }
    turns.sort_by_key(|(turn, _)| *turn);
    turns
}

/// Usage per cell, keyed by the cell name, in first-seen order. Aggregate
/// rows are excluded — a cell's ledger is its own attempts.
#[must_use]
pub fn per_cell(ledger: &[Attempt]) -> Vec<(String, Usage)> {
    let mut cells: Vec<(String, Usage)> = Vec::new();
    for row in ledger.iter().filter(|row| !row.aggregate) {
        let Some(cell) = row.scope.cell.clone() else {
            continue;
        };
        if let Some(slot) = cells.iter_mut().find(|(c, _)| *c == cell) {
            slot.1 = slot.1 + row.usage();
        } else {
            cells.push((cell, row.usage()));
        }
    }
    cells
}

/// One row of the run timeline: what happened, where, how it ended, and the
/// flags a reader scans for — a retry, a cache write, an estimate.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineRow {
    /// The attempt key.
    pub id: String,
    /// Where the attempt sits.
    pub scope: Scope,
    /// How it ended.
    pub status: AttemptStatus,
    /// The model, when known.
    pub model: Option<String>,
    /// Input / cached / written / output, unknown where unknown.
    pub input: Option<u64>,
    pub cached_input: Option<u64>,
    pub cache_writes: Option<u64>,
    pub output: Option<u64>,
    /// Wall time, when measured.
    pub latency_ms: Option<u64>,
    /// This attempt is a retry of an earlier failed one.
    pub retried: bool,
    /// Some count here is an estimate, not a report.
    pub estimated: bool,
}

/// The whole run timeline in recording order, retries and cache writes
/// included — the view §11 asks for when someone asks why a turn got
/// expensive.
#[must_use]
pub fn timeline(ledger: &[Attempt]) -> Vec<TimelineRow> {
    ledger
        .iter()
        .map(|row| TimelineRow {
            id: row.id.clone(),
            scope: row.scope.clone(),
            status: row.status,
            model: row.model.clone(),
            input: row.input,
            cached_input: row.cached_input,
            cache_writes: row.cache_writes,
            output: row.output,
            latency_ms: row.latency_ms,
            retried: row.status == AttemptStatus::Retried,
            estimated: row.estimated,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_is_the_difference_between_two_snapshots() {
        let before = snapshot();
        record(100, 40);
        record(50, 10);
        let span = snapshot().since(before);
        assert_eq!(span.prompt, 150);
        assert_eq!(span.output, 50);
        assert_eq!(span.calls, 2);
        assert_eq!(span.total(), 200);
        assert_eq!(span.summary(), "150 in \u{00b7} 50 out");
    }

    #[test]
    fn an_unmeasured_span_renders_as_nothing_not_as_zero() {
        // A backend that reports no usage must not be shown as having used
        // nothing — those are different claims.
        assert!(Usage::default().is_empty());
        assert!(!Usage {
            prompt: 0,
            output: 0,
            calls: 1,
            ..Usage::default()
        }
        .is_empty());
    }

    /// The cache columns are what say whether a prefix is holding. A summary
    /// that hid them would leave "the bill went up" with the same
    /// unanswerable follow-up the prompt counts were added to close.
    #[test]
    fn a_cached_span_says_so_and_an_uncached_one_stays_quiet() {
        let cold = Usage {
            prompt: 1_000,
            output: 100,
            calls: 1,
            cached: 0,
            written: 1_000,
        };
        assert_eq!(
            cold.summary(),
            "1,000 in \u{00b7} 100 out \u{00b7} 1,000 cache-written"
        );
        assert_eq!(cold.cache_hit_rate(), Some(0.0));

        let warm = Usage {
            prompt: 1_000,
            output: 100,
            calls: 1,
            cached: 900,
            written: 0,
        };
        assert_eq!(
            warm.summary(),
            "1,000 in \u{00b7} 100 out \u{00b7} 900 cached"
        );
        assert_eq!(warm.cache_hit_rate(), Some(0.9));

        // No prompt is not a zero hit rate: nothing was asked for, so nothing
        // was missed, and reporting 0% would read as a broken cache.
        assert_eq!(Usage::default().cache_hit_rate(), None);
    }

    /// The record line is the wire between a child process and the host that
    /// prices it, so what it writes is exactly what the host reads back —
    /// including the two clauses a plain summary leaves out.
    #[test]
    fn a_record_line_round_trips_through_its_own_parser() {
        let usage = Usage {
            prompt: 12_345,
            output: 6_789,
            calls: 4,
            cached: 9_000,
            written: 300,
        };
        let line = record_line(usage);
        assert_eq!(
            line,
            "tokens   12,345 in \u{00b7} 6,789 out \u{00b7} 9,000 cached \u{00b7} 300 cache-written \u{00b7} 4 calls"
        );
        assert!(is_record_line(&line));
        let read = parse_summary(&line).expect("a record parses");
        assert_eq!(read, usage);
        assert_eq!(
            (read.prompt, read.output, read.calls, read.cached),
            (12_345, 6_789, 4, 9_000)
        );

        // One call on a provider with no cache writes neither clause, and
        // reads back as the single uncached call it was.
        let plain = record_line(Usage {
            prompt: 10,
            output: 2,
            calls: 1,
            ..Usage::default()
        });
        assert_eq!(plain, "tokens   10 in \u{00b7} 2 out");
        let read = parse_summary(&plain).expect("a record parses");
        assert_eq!((read.calls, read.cached), (1, 0));
    }

    /// Accounting is written for the host, so a host has to be able to tell it
    /// apart from anything else on the stream.
    #[test]
    fn only_a_real_record_reads_as_one() {
        assert!(!is_record_line("tokens   are cheap this week"));
        assert!(!is_record_line("12,345 in \u{00b7} 6,789 out"));
        assert!(is_record_line("  tokens   1 in \u{00b7} 2 out"));
    }

    #[test]
    fn a_compact_count_keeps_the_magnitude_and_drops_the_digits() {
        assert_eq!(compact(0), "0");
        assert_eq!(compact(999), "999");
        assert_eq!(compact(3_400), "3.4K");
        assert_eq!(compact(1_284_905), "1.3M");
        assert_eq!(
            Usage {
                prompt: 3_400,
                output: 1_500,
                ..Usage::default()
            }
            .compact_summary(),
            "3.4K in \u{00b7} 1.5K out"
        );
    }

    #[test]
    fn counts_are_grouped_for_reading() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000), "1,000");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn usages_add() {
        let a = Usage {
            prompt: 10,
            output: 5,
            calls: 1,
            cached: 4,
            written: 6,
        };
        let b = Usage {
            prompt: 20,
            output: 7,
            calls: 2,
            cached: 8,
            written: 0,
        };
        assert_eq!(
            a + b,
            Usage {
                prompt: 30,
                output: 12,
                calls: 3,
                cached: 12,
                written: 6,
            }
        );
    }

    #[test]
    fn detailed_spend_splits_fresh_cached_output_calls_and_writes() {
        let usage = Usage { prompt: 1_000, output: 80, calls: 2, cached: 700, written: 120 };
        assert_eq!(usage.detailed_summary(), "1,000 in (300 fresh + 700 cached) · 80 out · 2 calls · 120 cache-written");
        let no_cache = Usage { prompt: 45, output: 9, calls: 1, ..Usage::default() };
        assert_eq!(no_cache.detailed_summary(), "45 in (45 fresh + 0 cached) · 9 out · 1 call");
    }

    #[test]
    fn a_summary_parses_back_to_its_numbers() {
        let usage = Usage {
            prompt: 1_234,
            output: 567,
            calls: 3,
            ..Usage::default()
        };
        let parsed = parse_summary(&usage.summary()).expect("a summary parses");
        assert_eq!(parsed.prompt, 1_234);
        assert_eq!(parsed.output, 567);

        // Whatever surrounds it — a clock, a prefix — is ignored; only the
        // "N in · M out" shape is read.
        let embedded = parse_summary(&format!(
            "step     complete \u{00b7} 00:00:02 \u{00b7} {}",
            usage.summary()
        ))
        .expect("a summary embedded in a line parses");
        assert_eq!(embedded.prompt, 1_234);
        assert_eq!(embedded.output, 567);

        assert!(parse_summary("step     complete \u{00b7} 00:00:02").is_none());
    }

    #[test]
    fn output_is_estimated_at_four_characters_per_token() {
        assert_eq!(estimate(0), 0);
        assert_eq!(estimate(4), 1);
        assert_eq!(estimate(2_000), 500);
    }

    // ---- per-attempt ledger (MULTIVERSE §11) ----

    fn attempt(id: &str, turn: u64, input: Option<u64>, output: Option<u64>) -> Attempt {
        Attempt {
            id: id.to_string(),
            provider: Some("openrouter".into()),
            model: Some("test/model".into()),
            scope: Scope {
                turn: Some(turn),
                ..Scope::default()
            },
            input,
            output,
            status: AttemptStatus::Ok,
            ..Attempt::default()
        }
    }

    /// Every test here shares one process-wide ledger, so each clears it on
    /// entry — a row from one test must never sit in another's sum.
    fn fresh() {
        clear_ledger();
    }

    #[test]
    fn one_row_per_attempt_and_the_second_report_is_refused() {
        fresh();
        assert!(record_attempt(attempt("a1", 1, Some(100), Some(10))));
        assert!(!record_attempt(attempt("a1", 1, Some(100), Some(10))));
        assert_eq!(ledger_snapshot().len(), 1);
        let scope = Scope::default();
        assert_eq!(roll_up_in(&ledger_snapshot(), &scope).calls, 1);
    }

    #[test]
    fn a_parent_rollup_does_not_add_its_children_again() {
        fresh();
        // A cell dispatched one branch and one nested step under turn 7.
        let mut parent = attempt("p", 7, Some(2_000), Some(200));
        parent.scope = Scope {
            turn: Some(7),
            cell: Some("manager".into()),
            ..Scope::default()
        };
        parent.aggregate = true;
        let mut child = attempt("c", 7, Some(900), Some(90));
        child.scope = Scope {
            turn: Some(7),
            cell: Some("manager".into()),
            branch: Some("left".into()),
            ..Scope::default()
        };
        let mut grandchild = attempt("g", 7, Some(400), Some(40));
        grandchild.scope = Scope {
            turn: Some(7),
            cell: Some("manager".into()),
            branch: Some("left".into()),
            step: Some(2),
            ..Scope::default()
        };
        assert!(record_attempt(parent));
        assert!(record_attempt(child));
        assert!(record_attempt(grandchild));

        // The cell's roll-up uses the parent's aggregate row INSTEAD of the
        // child rows beneath it: 2,000/200, not 3,300/330.
        let cell = Scope {
            turn: Some(7),
            cell: Some("manager".into()),
            ..Scope::default()
        };
        let rolled = roll_up_in(&ledger_snapshot(), &cell);
        assert_eq!((rolled.prompt, rolled.output, rolled.calls), (2_000, 200, 1));

        // The turn has no aggregate row of its own, but the cell's aggregate
        // already contains everything beneath it: §11 forbids adding the
        // child rows to the same underlying calls a second time, so the turn
        // total is the parent's sums, not 3,300.
        let turn = Scope {
            turn: Some(7),
            ..Scope::default()
        };
        let whole = roll_up_in(&ledger_snapshot(), &turn);
        assert_eq!((whole.prompt, whole.output, whole.calls), (2_000, 200, 1));

        // The nested step alone is still findable inside the covered range.
        let step = Scope {
            turn: Some(7),
            cell: Some("manager".into()),
            branch: Some("left".into()),
            step: Some(2),
            ..Scope::default()
        };
        assert_eq!(roll_up_in(&ledger_snapshot(), &step).calls, 1);
    }

    #[test]
    fn cost_is_computed_only_with_tariff_date_and_all_units_present() {
        fresh();
        let full = Attempt {
            id: "full".into(),
            model: Some("m".into()),
            date: Some("2026-01-01".into()),
            input: Some(1_000_000),
            cached_input: Some(700_000),
            cache_writes: Some(300_000),
            output: Some(100_000),
            ..Attempt::default()
        };
        let tariff = Tariff {
            model: "m".into(),
            effective_date: "2026-01-01".into(),
            input_per_mtok_cents: 100,
            cached_input_per_mtok_cents: 10,
            cache_write_per_mtok_cents: 125,
            output_per_mtok_cents: 200,
        };
        // 300k fresh at 100c + 700k cached at 10c + 300k writes at 125c +
        // 100k out at 200c, per million tokens, in hundredths of a cent:
        // 3_000 + 700 + 3_750 + 2_000.
        assert_eq!(cost(&full, &tariff), Some(9_450));
        // Any missing piece — date, a unit, the tariff's own date — is
        // unknown, not zero, and the cost is refused.
        let no_date = Attempt {
            date: None,
            ..full.clone()
        };
        assert_eq!(cost(&no_date, &tariff), None);
        let no_cached = Attempt {
            cached_input: None,
            ..full.clone()
        };
        assert_eq!(cost(&no_cached, &tariff), None);
        let stale = Tariff {
            effective_date: "2025-01-01".into(),
            ..tariff.clone()
        };
        assert_eq!(cost(&full, &stale), None);
        let other_model = Tariff {
            model: "other".into(),
            ..tariff
        };
        assert_eq!(cost(&full, &other_model), None);

        // The §11 arithmetic itself: 1,000 in with 700 cached and 80 out is
        // 300 fresh and 1,080 total.
        let doc = Attempt {
            input: Some(1_000),
            cached_input: Some(700),
            output: Some(80),
            ..Attempt::default()
        };
        assert_eq!(doc.fresh_input(), Some(300));
        assert_eq!(doc.total_tokens(), Some(1_080));
        // A zero prompt has no ratio, and an unknown one has even less.
        assert_eq!(Attempt::default().cache_hit_rate(), None);
        assert_eq!(
            Attempt {
                input: Some(0),
                ..Attempt::default()
            }
            .cache_hit_rate(),
            None
        );
        // Unknown cached input is not zero cached input: the ratio is not
        // measurable without the numerator, so it is None — the defect the
        // run-log test wave flagged (directive #946) stays fixed.
        assert_eq!(
            Attempt {
                input: Some(500),
                cached_input: None,
                ..Attempt::default()
            }
            .cache_hit_rate(),
            None
        );
    }

    #[test]
    fn unknown_fields_stay_unknown_and_contradictions_are_flagged() {
        fresh();
        let sparse = attempt("s", 1, None, None);
        assert_eq!(sparse.fresh_input(), None);
        assert_eq!(sparse.total_tokens(), None);
        let mut counted = sparse.usage();
        counted.calls = 0; // not a counted call until a count exists
        assert_eq!(counted, Usage::default());
        let lied = attempt("lied", 1, Some(10), Some(5));
        let lied = Attempt {
            cached_input: Some(50),
            ..lied
        };
        assert_eq!(lied.problems(), vec!["cached input exceeds input"]);
        // An unknown is not a contradiction: no problems on a sparse row.
        assert!(attempt("ok", 1, None, None).problems().is_empty());
    }

    #[test]
    fn views_cover_turns_cells_timeline_and_the_compact_total() {
        fresh();
        let mut retry = attempt("r0", 1, Some(100), Some(10));
        retry.status = AttemptStatus::Failed;
        assert!(record_attempt(retry));
        let mut again = attempt("r1", 1, Some(120), Some(12));
        again.status = AttemptStatus::Retried;
        assert!(record_attempt(again));
        let mut other = attempt("o1", 2, Some(50), None);
        other.scope.cell = Some("worker".into());
        assert!(record_attempt(other));

        let all = Scope::default();
        let ledger = ledger_snapshot();
        // Retries both appear in the timeline; the compact total says what is
        // unknown instead of guessing it.
        assert_eq!(timeline(&ledger).len(), 3);
        assert!(timeline(&ledger)[1].retried);
        assert!(timeline(&ledger)[0].status == AttemptStatus::Failed);
        assert!(compact_total(&ledger, &all).ends_with("some usage unknown"));
        // Per-turn and per-cell exclude attempts outside them.
        assert_eq!(per_turn(&ledger).len(), 2);
        assert_eq!(per_turn(&ledger)[0].1.calls, 2);
        assert_eq!(per_cell(&ledger).len(), 1);
        assert_eq!(per_cell(&ledger)[0].0, "worker");
        // Replaying the same reads adds nothing anywhere.
        let before = snapshot();
        let _ = (timeline(&ledger), per_turn(&ledger), per_cell(&ledger), compact_total(&ledger, &all));
        assert_eq!(snapshot(), before);
    }
}
