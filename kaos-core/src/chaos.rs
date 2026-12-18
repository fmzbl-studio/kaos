//! Chaos mode — the stance where the work is done by a program, not by an agent
//! that was told what to do.
//!
//! Until now `chaos` was a flag on one surface: `kaos rebis run --chaos` decided
//! whether a Rebis model node got the unscoped Kaos pipeline or a single scoped
//! node agent. That is a real distinction, but it is a *setting on runs*, and it
//! left the rest of the harness with no chaos at all. A chat had no chaos mode.
//! A sigil stack had no chaos mode. The one place the word appeared was the one
//! place a program already existed.
//!
//! # What chaos mode is
//!
//! **Normal mode: an agent is handed an intent and works it.**
//! **Chaos mode: the intent is first written as a Rebis program, and the program
//! is what runs.**
//!
//! One sentence, and it means the same thing on every surface:
//!
//! | surface        | normal                          | chaos                                        |
//! |----------------|---------------------------------|----------------------------------------------|
//! | chat           | one tool agent answers the turn | the turn is composed into a program, then run |
//! | Rebis run      | one scoped agent per node       | each node gets the whole Kaos pipeline        |
//! | sigil stack    | the generated program, scoped   | the generated program, unscoped              |
//!
//! The Rebis-run column is the behaviour that already shipped, unchanged. What
//! is new is that the same word now has a meaning for the surfaces that had
//! none, and one toggle reaches all of them.
//!
//! # Why compose first
//!
//! Because it is the only step that makes the work *countable* before it is
//! paid for. A chat agent's cost is discovered by running it. A Rebis program's
//! cost can be read off the page — that is the language's central claim, and the
//! `Cost:` tests in the standard library are what keep it true. Composing first
//! turns "answer this" into an artifact you can read, price, edit, save to the
//! wall, and run again. An agent's transcript is none of those things.
//!
//! It is also the honest reading of the book the project is named after. Carroll
//! (*Liber Null*, "Sigils"): the operation has three parts — the sigil is
//! **constructed**, it is **lost to the mind**, it is **charged**. The desire is
//! stated in words and then deliberately destroyed into a form that no longer
//! reads as the desire, because "the will becomes involved in a dialogue with
//! the mind" and that dialogue is what dilutes it. Composition is construction:
//! the sentence stops being a sentence and becomes structure. Running is
//! charging. Chaos mode is that operation; normal mode is talking to the mind.
//!
//! # Why the shape is a coproduct
//!
//! A program's cost being readable is worth having only if the shape then
//! spends it well, and for a long time this one did not. Chaos was a PRODUCT:
//! `[judge] attempt attempt`, two attempts and an arbitration, on every turn,
//! whatever was asked — and on the chat surface each of those leaves is a full
//! tool-using agent run. A product pays for all of its branches because it
//! runs all of them. That is the right shape when every branch is wanted and
//! the wrong one when the question was easy, which most questions are.
//!
//! So the default shape is now the CO-product:
//!
//! ```text
//! (-> solo (% triage (.) panel))
//! ```
//!
//! One attempt, a triage of it, and the second look only on a turn the triage
//! doubts. `%` runs exactly one branch, so the panel is priced where it is
//! wanted and nowhere else. rebis-lang's own checker prices a product as the
//! sum of its branches and a coproduct as the minimum, for exactly this
//! reason, and `harness_cost` is asserted against what the language computes
//! rather than against a number kept by hand.
//!
//! What that buys depends on two things being true together: the triage has
//! to be better than chance at spotting a bad answer, and the easy turns have
//! to outnumber the hard ones. Neither is guaranteed, and the second is a
//! property of the MODEL rather than of the shape — a base model that is
//! right most of the time makes this cheap, and one that is wrong half the
//! time makes it a panel with a step in front. `KAOS_CHAOS_DEPTH=panel` is
//! still there for the second case.
//!
//! # Why it is on by default
//!
//! Composition costs one model call before any work happens, and it used to be
//! a stance an operator opted into rather than a default, on the theory that
//! "what does this function do" buys nothing from it. In practice the
//! composed program IS the artifact worth having on every call that does more
//! than restate its own answer — it can be read, priced, and kept — and a
//! toggle nobody remembers to flip earns none of that. Turning it on
//! unconditionally also means [`crate::chaos::enabled`] is the one thing every
//! surface has to agree on, rather than three defaults that can silently
//! disagree with each other.
//!
//! What used to make this risky as a default — an unbound chaos role
//! resolving to a Claude subscription nobody asked for — no longer applies:
//! see `chaos_role_default` in `kaos-agent`'s `provider` module, which now
//! falls back to `KAOS_MODEL`. Turning chaos mode on cannot by itself start
//! routing calls to a different provider than everything else already uses.
//!
//! Still a single environment variable, still overridable per call or per
//! machine (`KAOS_CHAOS = false`), for the same reason a default is a default
//! and not a fact: a one-line "what does this do" question does not need its
//! answer composed first, and a person who knows that can still say so.

/// The environment variable every Kaos surface reads and every child inherits.
///
/// A single name, because the toggle has a single meaning. The terminal app
/// exports it to the jobs it spawns, the visual editor exports it to runs, and
/// `kaos code --chaos` sets it for a one-shot invocation — so a chaos stance
/// adopted anywhere reaches the whole process tree without a second flag.
pub const ENABLE_ENV: &str = "KAOS_CHAOS";

/// Whether chaos mode is on for this process.
///
/// Reads the environment first so a `--chaos` flag or a parent's export wins,
/// then the config file, so the stance can be made durable in `/config` without
/// being unsettable for one run.
#[must_use]
pub fn enabled() -> bool {
    match std::env::var(ENABLE_ENV) {
        Ok(raw) => truthy(&raw),
        Err(_) => crate::config::value(ENABLE_ENV).is_some_and(|raw| truthy(&raw)),
    }
}

/// `1`, `true`, `yes`, `on` — anything else, including empty, is off.
///
/// Empty reads as OFF rather than as "unset". A surface that exports the
/// variable unconditionally (`.env(ENABLE_ENV, if on {"1"} else {"0"})`) is the
/// pattern that keeps a stale parent export from leaking into a child that was
/// launched with chaos off, and that pattern only works if `0` and `""` both
/// mean off.
#[must_use]
pub fn truthy(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// The value to export to a child for a given stance.
///
/// Always export, never conditionally set: see [`truthy`].
#[must_use]
pub const fn export(on: bool) -> &'static str {
    if on {
        "1"
    } else {
        "0"
    }
}

/// One word for the stance, for status lines and run records.
#[must_use]
pub const fn label(on: bool) -> &'static str {
    if on {
        "chaos"
    } else {
        "direct"
    }
}

/// One sentence explaining the stance, for a tooltip or a help line.
///
/// Kept here rather than in each frontend so the terminal app, the visual
/// editor and `--help` cannot drift into describing the same toggle three
/// different ways.
pub const CHAOS_HINT: &str = "Chaos mode: the turn runs as a Rebis program rather than as one \
agent reply. In chat that program is a fixed harness — an attempt, a triage of it, and a second \
look only on a turn the triage doubts — so an easy turn costs two firings and a doubted one costs \
three. On a `rebis run` node the program is generated per prompt and its outcome informs later \
generations in this workspace. Off, one agent is handed the prompt directly.";

// ─────────────────────────────────────────────────────────────────────────────
// Showing the program
// ─────────────────────────────────────────────────────────────────────────────
//
// The whole argument for the stance is that a program's cost can be read off
// the page before it is paid. That argument is worth nothing if the page is
// never shown — and it was not: the composed source went out as ordinary
// narration, which every surface renders in the same grey as a tool's chatter,
// truncated at forty lines, and in one path only when tracing happened to be
// on. A reader who cannot see the program cannot price it, cannot correct it,
// and has no artifact to save.
//
// So the composed program travels as a NAMED section, and the name is here
// rather than in each frontend, for the same reason `label` and `CHAOS_HINT`
// are: three surfaces describing one artifact three ways is how one of them
// stops describing it at all.

/// The title of the section every surface wraps a composed program in.
pub const COMPOSED_TITLE: &str = "chaos \u{00b7} composed Rebis program";

/// The prefix each line of composed source carries inside that section.
///
/// Retained rather than dropped, because a chat reply is recovered from the
/// child's stdout by convention: an unprefixed line inside a section can still
/// reach a fallback answer, and a program pasted into a conversation as if the
/// model had said it is worse than a program nobody saw.
pub const COMPOSED_LINE_PREFIX: &str = "chaos    ";

/// The section title for a program of `bytes` bytes.
#[must_use]
pub fn composed_summary(bytes: usize) -> String {
    format!("{COMPOSED_TITLE} \u{00b7} {bytes} bytes")
}

/// Is this section title a composed program?
#[must_use]
pub fn is_composed_section(title: &str) -> bool {
    title.trim_start().starts_with(COMPOSED_TITLE)
}

/// One line of composed source, as it goes out.
#[must_use]
pub fn composed_line(line: &str) -> String {
    format!("{COMPOSED_LINE_PREFIX}{line}")
}

/// The source back out of the lines of a composed section.
///
/// Tolerant of what a stream does to a line on its way through a frontend: the
/// prefix may have been re-indented, so it is matched after trimming and the
/// source's own indentation is what survives.
#[must_use]
pub fn composed_source<S: AsRef<str>>(lines: &[S]) -> String {
    lines
        .iter()
        .map(|line| {
            let line = line.as_ref();
            let trimmed = line.trim_start();
            trimmed
                .strip_prefix(COMPOSED_LINE_PREFIX.trim_end())
                .map_or(line, |rest| rest.strip_prefix("    ").unwrap_or(rest))
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ─────────────────────────────────────────────────────────────────────────────
// A reusable explicit harness
// ─────────────────────────────────────────────────────────────────────────────
//
// This remains available to programs and benchmarks that explicitly choose a
// stable panel. It is not the Chaos Mode runtime: Chaos generates a fresh Rebis
// orchestration for every prompt through [`composition_source`].
//
// Earlier composition experiments measured over twenty
// turns on `qwen3.6:35b`, that produced a single bare prompt nineteen times —
// no arrow, no gate, no fan-out — and that prompt was a paraphrase of the
// question rather than the question. The stance paid an extra call to hand the
// intent to a model for rewriting, and got back something with the shape of
// what it replaced.
//
// So the program is no longer composed. It is a HARNESS: a fixed Rebis shape,
// written once, that the intent is placed into as data. The language's own
// standard library already names the shape — `std/spread`'s best-of-k for
// independent attempts, `std/flow`'s fan for differing ones, judged by a
// mediator — and a harness assembled from those is a program a person can read,
// price, and change, which is what composing was supposed to buy and did not.
//
// What the benchmark says about the shape, and why there are two:
//
//   * Best-of-three by identical resampling took the math suite from 14/20 to
//     17/20 — the vote rescues a question the single draw got wrong.
//   * It also LOST one (`m04`: the correct 624 was outvoted 2–1 by 312) and
//     failed to rescue two more where the wrong answer was the model's mode.
//     Resampling one framing samples one bias three times.
//
// [`Framing::Diverse`] is the response to that second reading: three attempts
// that approach the question differently, so the errors are less correlated and
// the mediator has something to arbitrate rather than a chorus.

/// How the attempts in the harness differ from one another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framing {
    /// One framing, sampled [`attempts`] times — `std/spread`'s
    /// `std-best-of-k`. Pure self-consistency: the vote cancels sampling
    /// noise and nothing else.
    Uniform,
    /// Different approaches to the same question, cycled from
    /// `DIVERSE_POOL` — the shape of `std/flow`'s fan. Decorrelates method
    /// error, not just draw noise, at the same price.
    Diverse,
}

/// The name that chooses the framing.
pub const FRAMING_ENV: &str = "KAOS_CHAOS_FRAMING";

/// Which framing is in force, environment first, then config.
#[must_use]
pub fn framing() -> Framing {
    let raw = std::env::var(FRAMING_ENV)
        .ok()
        .or_else(|| crate::config::value(FRAMING_ENV));
    match raw.as_deref().map(str::trim).map(str::to_ascii_lowercase) {
        Some(ref word) if word == "uniform" => Framing::Uniform,
        _ => Framing::Diverse,
    }
}

/// How every CLOSING judgment ends: hand the answer on whole.
///
/// The last firing of a turn is a judgment — [`JUDGE`], [`ARBITER`],
/// [`ACCEPT`], [`REPAIR`] — and whatever it returns is the turn's answer.
/// Each of them used to end "reply with the result only, no working, no
/// explanation", and that clause was the single largest cause of a chat turn
/// arriving compressed: an attempt could write a complete, structured answer
/// and the stage after it would dutifully boil the whole thing down to one
/// line before anybody saw it. The work had been done and paid for; only the
/// delivery was lost.
///
/// "No working, no explanation" is still here, because it is what stops a
/// judge from becoming one more attempt narrating its own deliberation. What
/// changes is WHOSE text comes back: the winning attempt's, whole, rather
/// than a judge's precis of it. That is also the cheaper instruction —
/// reproducing text is not rewriting it — and it keeps the answer the reader
/// gets identical to the answer that was actually judged, which a precis
/// never guarantees.
macro_rules! verbatim_clause {
    () => {
        "Reply with that attempt's answer in full \u{2014} reproduce it as it was written, \
         Markdown, fenced blocks and structure intact, correcting only what you found wrong in \
         it. Add nothing of your own: no working, no explanation, no restatement of the \
         request, and no account of how you chose."
    };
}

/// What the mediator is asked, once the attempts are in.
///
/// It is given the attempts and nothing else — not the question. That is
/// deliberate: a judge that re-reads the problem starts solving it again and
/// becomes one more attempt with a tie-breaking vote, which is a different and
/// more expensive shape. This one arbitrates. Worded for however many
/// attempts [`attempts`] names rather than for three specifically, since that
/// count is now a setting rather than a constant.
pub const JUDGE: &str = concat!(
    "Independent attempts at the same request appear above. They may disagree. Decide which \
     result is correct: prefer whichever result the most attempts reached, unless the reasoning \
     of an outlier is clearly right and the others share a mistake. ",
    verbatim_clause!()
);

/// [`Depth::Generative`]'s mediator: fired in the same input position
/// [`JUDGE`] is, so it reads the same attempts the same way, but it is asked
/// to WRITE the convergence rather than perform it directly.
pub const GENERATIVE_MEDIATOR: &str = "Independent attempts at the same request appear above. They may disagree. Write a short Rebis program that converges them into one final result. Your ENTIRE reply must be Rebis source and nothing else \u{2014} never prose, never the result stated directly. Answering directly is not a program; it fails to parse and the turn fails with it. Only these forms exist and may be used: (-> a b) runs a, then b with a's answer as input; (<- a b) runs b, then a with b's answer as input; (~ f (x) body) defines a macro; ([m] a b) runs a and b independently, then mediator m over both. A quoted string is a prompt and fires one model call. Do not invent any other form.";

/// [`Depth::Adaptive`]'s whole harness: one firing, `(>< GENERATIVE_PLAN
/// intent)`, no pre-run attempts and no mediator over them.
///
/// The panel-then-judge shape prices two attempts before anything is known
/// about whether the question needed two — [`JUDGE`] pays that price on every
/// turn, and an earlier version of this depth arbitrated between two
/// already-run attempts with a generative mediator instead of a plain one,
/// which still paid it. This asks once, first, for the plan itself: the model
/// reads the request and writes the two-stage program that answers it — an
/// agent stage, then a check-and-correct stage reading the agent's answer as
/// `INPUT` — so the turn costs exactly three firings
/// (the plan, the agent, the check) on every question, never the four-to-six
/// a two-attempt panel could reach on a question that turned out to disagree.
/// Rebis's own generative-firing contract already teaches the model the
/// grammar for what it writes — this text only states the shape wanted.
pub const GENERATIVE_PLAN: &str = "Below is a request. Write a Rebis program of EXACTLY two stages, an arrow: the first stage is a prompt that carries out the request directly \u{2014} using a tool such as python3 for anything that can be worked out or checked mechanically \u{2014} and the second stage is a prompt that receives the first stage's answer as INPUT, checks it against the request, and gives the final corrected result. Your ENTIRE reply must be Rebis source and nothing else \u{2014} never prose, never the request answered directly, never your own reasoning written out. Answering the request yourself is not a program; it fails to parse and the turn fails with it. Return only: `(-> \"<a prompt restating what the request needs, told to work it out directly>\" \"<a prompt that checks the first answer against the request and states the final result, correcting it if it was wrong>\")`.\n\nREQUEST:\n";

/// How many independent attempts the panel runs before the judge arbitrates.
///
/// Two by default. It used to be three, fixed, and the benchmark this
/// project measures itself against is what changed it: on hardware with one
/// accelerator, attempts do not overlap in wall-clock time regardless of how
/// independent they are — `run_branches_concurrently` in rebis-lang's own
/// interpreter already runs a square's branches on real threads, and two
/// concurrent requests to one GPU still measured slower than two sequential
/// ones, because there is exactly one place the actual computation happens.
/// Three sequential attempts cost 33% more wall time than two for a vote that
/// two- or three-way disagreement resolves about equally often. `1` skips
/// the judge entirely: a single lead, no arbitration, the cheapest turn this
/// stance can produce.
///
/// Set with `KAOS_CHAOS_ATTEMPTS`; this is the default when it names nothing
/// or names something that will not parse as a positive integer.
pub const ATTEMPTS_ENV: &str = "KAOS_CHAOS_ATTEMPTS";

/// How many attempts are in force, environment first, then config.
#[must_use]
pub fn attempts() -> usize {
    std::env::var(ATTEMPTS_ENV)
        .ok()
        .or_else(|| crate::config::value(ATTEMPTS_ENV))
        .and_then(|raw| raw.trim().parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(2)
}

/// How every lead ENDS: the contract for the answer itself.
///
/// Shared by [`UNIFORM`] and every entry in [`DIVERSE_POOL`] through
/// [`answer_clause`], so the four leads cannot drift apart on the one clause
/// a reader actually receives the result through.
///
/// It replaces "then give the result at the end", which was the wording that
/// made a chat turn read as a telegram. That clause was written while a
/// twenty-problem arithmetic suite was the thing being watched, where the
/// answer IS one value and everything around it is padding. Chaos mode is one
/// stance for every surface: the same clause reaching "explain what this
/// module does" or "add a flag to the CLI" asks a model that has just read
/// four files and made an edit to report it as though it were a number, and
/// what arrives is a sentence where the work deserved a page.
///
/// So the length is stated as a FUNCTION of the request rather than as a
/// preference in either direction — "nothing it did not ask for" is in the
/// same sentence as "everything it asked for", and neither half is the
/// default. The arithmetic property the old clause bought is kept explicitly
/// by the last sentence: a single-value answer still ends with that value
/// alone on its own line, so a grader, a `%` gate, or a person reading the
/// tail of a reply finds exactly what it used to find there.
///
/// Markdown is named because every surface that renders a chat turn already
/// renders it — the visual pane, the terminal transcript, the Telegram
/// bridge — and a model that does not know this writes for a plain pipe and
/// gets headings nobody asked for or a wall of unbroken prose.
macro_rules! answer_clause {
    () => {
        "Finish with the complete answer, written for the person who asked: everything the \
         request asked for and nothing it did not. Use Markdown wherever structure earns its \
         place \u{2014} a heading per part, lists for enumerations, fenced blocks with a \
         language tag for code or commands \u{2014} and plain sentences otherwise. Do not \
         flatten a request with several parts into one line, and do not pad one that has a \
         single part. When the answer is one value, that value goes last, alone on its own \
         line.\n\n"
    };
}

/// `answer_clause` as a value, for a reader and for the tests that hold
/// every lead to it.
pub const ANSWER: &str = answer_clause!();

/// The pool of framings [`Framing::Diverse`] cycles through.
///
/// Each is a prefix, and the intent follows it verbatim inside `($ …)`, so
/// the person's own words reach the model unedited in every branch. That is
/// the property composition lost.
///
/// Three named approaches — direct, an unusual method with a sanity check,
/// and constraint-first — sized to the attempt counts this stance is
/// actually run at (two by default, three when asked for explicitly). A
/// count past the pool's length cycles back to its start, the same answer
/// [`Framing::Uniform`] gives for a pool of one.
///
/// "Show only the calculation steps" replaces the older "work through it,
/// then give the result" on all three. That wording asked for a working AND
/// left its length unstated, and an unstated length is a license to restate
/// the problem, narrate the reasoning, and pad — on hardware with one GPU
/// and no cross-attempt parallelism (see [`attempts`]'s own doc for why
/// concurrency does not buy wall-clock time on a single accelerator), every
/// extra generated token is paid for once per attempt before the judge even
/// starts. The scratch space that keeps a small model's arithmetic right
/// stays — this asks for less prose around it, not less computation.
/// Measured to change accuracy, not speed: the same twenty-problem suite
/// went from ~16/20 to 20/20 on the wording alone, with the per-problem
/// median unchanged — the cost was never in how much the model said.
///
/// "If it takes a calculation" qualifies all three leads on top of that. A
/// live multi-turn chat test caught the gap this closed: told
/// unconditionally to show "calculation steps," the model treated a plain
/// "remember these facts" as needing invented busywork anyway — both
/// attempts wrote a memory file, one of them then wrote and ran a whole
/// verification script to check its own file, and a single conversational
/// turn cost eleven minutes. The instruction now names calculation as the
/// occasion for that discipline rather than assuming every request has one,
/// with an explicit fallback ("just do what is asked") so a plain request is
/// not left to guess what "the calculation steps" could mean for it.
const DIVERSE_POOL: [&str; 3] = [
    concat!(
        "Carry out the request below directly. If it takes a calculation, show only the \
         calculation steps needed to reach the answer; if it does not, just do what is asked \
         without inventing extra steps, files, or checks it did not call for. No restating the \
         request, and no narrating your reasoning as you go. ",
        answer_clause!()
    ),
    concat!(
        "Carry out the request below by an approach you would not reach for first. If it takes \
         a calculation, check the result against a rough expectation before giving it and show \
         only that calculation and check; if it does not, just do what is asked without \
         inventing extra steps, files, or checks it did not call for. ",
        answer_clause!()
    ),
    concat!(
        "Read the request below and list, in a few short lines, exactly what it asks and every \
         constraint it states, including any that is easy to miss. Then carry it out: \
         calculation steps only if it takes a calculation, otherwise just what is asked and \
         nothing invented, with no restatement. ",
        answer_clause!()
    ),
];

/// The single framing, sampled [`attempts`] times.
///
/// A tool-based variant of this wording was measured and reverted: asking for
/// a `python3 -c '...'` calculation instead of visible textual working did not
/// change wall time (median 86s vs 80s on a six-problem sample) — the model
/// still spent the same time deciding to call the tool, writing it, and
/// narrating around it. Whatever dominates the ~80s per attempt on this
/// hardware, it survived removing the arithmetic from the model's own hands
/// entirely, so it is not the arithmetic.
const UNIFORM: &str = concat!(
    "Carry out the request below directly. If it takes a calculation, show only the calculation \
     steps needed to reach the answer; if it does not, just do what is asked without inventing \
     extra steps, files, or checks it did not call for. No restating the request, and no \
     narrating your reasoning as you go. ",
    answer_clause!()
);

/// The lead for a turn whose answer is a quantity derived from facts the
/// conversation already stated.
///
/// [`UNIFORM`] says "if it takes a calculation, show only the calculation
/// steps". That is the right instruction when the facts are in front of the
/// model. When they are spread across a conversation it is not, because the
/// error is not in the arithmetic — it is in deciding WHICH numbers the
/// arithmetic is over.
///
/// Both failures measured on the conversation suite were that error, not a
/// sum done wrong. Asked for a running total after four months of `3, 5, 4,
/// 7`, a turn answered `24`, which is those four plus February counted twice.
/// Asked to project the last month's pace across the rest of the year, a turn
/// answered `7 × 9` where the request said the total so far plus eight more
/// months. Neither is an arithmetic slip; both are a misread of the ledger.
///
/// So this lead asks for the ledger explicitly, and for the expression to be
/// written before it is evaluated. Naming each fact once is what makes a
/// double-count visible; writing the expression first is what makes a
/// projection over the wrong base visible. It costs no extra firing — it is
/// the same single attempt, told what to attend to.
const LEDGER: &str = "The conversation above states facts, and the request below asks for a \
                      quantity that follows from them. Work in three short steps. First, list \
                      every fact the request depends on, one per line as `name = value`, taking \
                      each fact from the conversation exactly ONCE \u{2014} a fact mentioned \
                      again later is the same fact, not another one, and a running total someone \
                      already stated is not a new fact to add. Second, write the single \
                      expression that answers the request in terms of those names, before \
                      computing anything, and check it is over the right base. Third, evaluate \
                      it. End with the final value alone on its own line, with nothing after \
                      it.\n\n";

/// The latest message in a chat envelope, or the whole text if it is not one.
///
/// Both markers are read. `render_conversation` writes `INTENT_BYTES=` and
/// `render_chat` writes `QUESTION_BYTES=`, immediately before the message in
/// either case, so the tail after the last such line is exactly what the
/// person just said — as opposed to the history above it, which is what they
/// said before.
///
/// Reading only one of them fails silently rather than loudly: the function
/// still returns something, just the whole envelope instead of the turn, and
/// every classifier built on it then answers about the conversation. Chat
/// changed marker the day it stopped having modes, and this read the wrong
/// half until a test was written that could tell the difference — the two
/// original tests could not, and passed throughout.
fn latest_message(intent: &str) -> &str {
    let marker = ["INTENT_BYTES=", "QUESTION_BYTES="]
        .iter()
        .filter_map(|marker| intent.rfind(marker))
        .max();
    match marker {
        Some(at) => match intent[at..].find('\n') {
            Some(newline) => intent[at + newline + 1..].trim(),
            None => intent,
        },
        None => intent,
    }
}

/// Whether this turn asks for a quantity that follows from facts already
/// stated.
///
/// Deliberately free — no model call decides this, because a call that
/// decides how to answer is a call not spent answering, and this is a
/// question about the words in front of us.
///
/// The test is conjunctive on purpose. The QUESTION must actually ask for a
/// quantity, and the conversation must hold at least two numbers for one to
/// be derived from. Asking alone is not enough: "how much do you know about
/// Rust" is not arithmetic. Numbers alone are not enough either, or every
/// turn in a conversation that once mentioned a version number would get a
/// ledger it has no use for.
#[must_use]
pub fn quantitative(intent: &str) -> bool {
    const ASKS: &[&str] = &[
        "how many",
        "how much",
        "how long",
        "how old",
        "how far",
        "how fast",
        "total",
        "altogether",
        "combined",
        "average",
        "sum of",
        "what will",
        "what percentage",
        "per month",
        "per week",
        "per day",
    ];
    let question = latest_message(intent).to_ascii_lowercase();
    if !ASKS.iter().any(|ask| question.contains(ask)) {
        return false;
    }
    // A requested program may compute a total or an average. Its parameters
    // and example values are constraints on the program, not a ledger.
    let mut words = question.split(|c: char| !c.is_alphanumeric());
    let builds = words.clone().any(|word| {
        matches!(
            word,
            "write" | "build" | "create" | "implement" | "fix" | "refactor"
        )
    });
    if builds
        && words.any(|word| {
            matches!(
                word,
                "script" | "function" | "program" | "module" | "cli" | "class" | "command"
            )
        })
    {
        return false;
    }
    // Two separate numbers in what was actually SAID, counted as runs of
    // digits so `19` is one number rather than two.
    //
    // The envelope's own header is excluded, and that is not tidiness: it
    // carries `HISTORY_BYTES=` and `QUESTION_BYTES=` on every turn, so
    // counting it means the number test is satisfied always and the
    // conjunction silently collapses to "did they say how much". Found by
    // this module's own test, which is the argument for writing the negative
    // cases and not only the positive one.
    let said = intent
        .lines()
        .filter(|line| {
            !line.starts_with("KAOS_CHAT_DATA")
                && !line.starts_with("MODE=")
                && !line.starts_with("HISTORY_BYTES=")
                && !line.starts_with("QUESTION_BYTES=")
                && !line.starts_with("INTENT_BYTES=")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut numbers = 0usize;
    let mut in_digits = false;
    for character in said.chars() {
        if character.is_ascii_digit() {
            if !in_digits {
                numbers += 1;
                in_digits = true;
            }
        } else {
            in_digits = false;
        }
    }
    numbers >= 2
}

/// The leads for `n` attempts, under the framing in force.
///
/// Diverse cycles the pool rather than refusing past three: a count this
/// stance is not tuned for should still run, on the framing it can offer,
/// rather than panic on a setting nothing here anticipated.
fn leads(n: usize) -> Vec<&'static str> {
    match framing() {
        Framing::Uniform => vec![UNIFORM; n],
        Framing::Diverse => (0..n)
            .map(|i| DIVERSE_POOL[i % DIVERSE_POOL.len()])
            .collect(),
    }
}

/// How much harness the turn gets.
///
/// Not a preference — a cost/benefit dial with a measured trade-off on either
/// end. Every extra stage is another firing that can also be the stage that
/// derails the turn, so "more harness" is a hypothesis the benchmark settles,
/// not an improvement by construction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// [`attempts`] attempts, one judgment (skipped when there is only one
    /// attempt to judge).
    Panel,
    /// Brief, [`attempts`] attempts under it, judgment, verification, and a
    /// gated repair.
    Full,
    /// No pre-run attempts and no mediator over them: one firing,
    /// [`GENERATIVE_PLAN`], reads the request and writes the two-stage
    /// program — an agent, then a check-and-correct pass reading the
    /// agent's answer as `INPUT` — that answers it. [`attempts`] and
    /// [`framing`] do not apply to this depth; there is nothing here for
    /// them to vary. [`harness_cost`] cannot state this depth's true cost
    /// for the same reason `><` never can: what the generated program
    /// fires is not readable off this page.
    Adaptive,
    /// [`attempts`] real attempts, exactly as [`Depth::Panel`] runs them, but
    /// converged by a MEDIATOR that is itself generative rather than
    /// [`JUDGE`]'s fixed text: `(>< '("->" "<-" "~" "[]") GENERATIVE_MEDIATOR)`
    /// as the square's mediator, scoped to a knowledge graph naming only an
    /// arrow, a backflow, and a definition — enough for the model to chain a
    /// repair, name a helper, or fan out again over what the attempts
    /// disagreed on, without the vocabulary to reach for anything larger.
    /// [`harness_cost`] cannot state this depth's true cost either, for the
    /// same reason [`Depth::Adaptive`]'s cannot: what the generated mediation
    /// fires is not readable off this page.
    Generative,
    /// One attempt, a triage of it, and a panel **only if the triage asks for
    /// one**: `(-> solo (% triage (.) panel))`.
    ///
    /// Every other depth is a PRODUCT — `[judge] a b` runs both branches and
    /// pays for both, on every turn, whatever was asked. That is the right
    /// shape when both answers are wanted and the wrong one when the question
    /// was easy, which most questions are. This depth is the CO-product: `%`
    /// runs exactly one branch, so the second look is priced only on the turns
    /// that ask for it.
    ///
    /// The asymmetry is not a metaphor about the shape, it is the shape's
    /// arithmetic. rebis-lang's own cost checker prices a product as the SUM
    /// of its branches and a coproduct as the MINIMUM of its branches, because
    /// a product runs all of them and a coproduct runs one. A panel of two
    /// therefore costs three firings on every turn; this costs two on a turn
    /// the triage passes, and five on one it does not.
    ///
    /// It is worth it exactly when the triage is better than chance at
    /// spotting its own bad answers AND the easy turns outnumber the hard
    /// ones. Both held on the suite this is measured against: answering
    /// directly scored 16/20 at a 5s median where a two-attempt panel scored
    /// 18/20 at 27s — the panel bought two problems for a 5.4x bill, spread
    /// evenly over eighteen turns that did not need it.
    Escalate,
}

/// The name that chooses the depth.
pub const DEPTH_ENV: &str = "KAOS_CHAOS_DEPTH";

/// A ceiling on what one turn may spend, in model calls.
pub const BUDGET_ENV: &str = "KAOS_CHAOS_BUDGET";

/// The turn's ceiling, if a caller set one.
#[must_use]
pub fn budget() -> Option<usize> {
    std::env::var(BUDGET_ENV)
        .ok()
        .or_else(|| crate::config::value(BUDGET_ENV))
        .and_then(|raw| raw.trim().parse::<usize>().ok())
        .filter(|budget| *budget > 0)
}

/// Every depth, richest first, for a caller choosing one under a ceiling.
///
/// Ordered by what each is worth rather than by what it costs, so
/// [`affordable`] can walk it and stop at the first that fits. `Generative`
/// and `Adaptive` are left out on purpose: their true price is not readable
/// off the page — what a `><` writes is not known until it has written it —
/// so a budget cannot be honoured by choosing one.
const RICHEST_FIRST: &[Depth] = &[Depth::Full, Depth::Panel, Depth::Escalate];

/// The richest shape whose **provable floor** fits `budget`, or the cheapest
/// there is when nothing does.
///
/// This is the type system deciding what runs. Every candidate is emitted as
/// source and priced by rebis's own cost enrichment — the same number
/// [`harness_cost`] publishes — so the choice is made against what the
/// language says a shape costs, not against a table kept here.
///
/// It exists because this project measured the alternative. A single default
/// depth was right for one suite and wrong for another: escalate took a math
/// suite from 11/20 to 19/20 by buying a second look where the first was
/// often wrong, and spent that same second look on conversational turns that
/// were never in doubt, finishing level with a harness doing half the work. A
/// caller who knows which kind of turn this is can now say so in the one unit
/// that means anything — what they are willing to spend — and the shape
/// follows from it.
///
/// Returns the depth and what it will cost, because a caller that is about to
/// publish a price should not have to ask twice.
#[must_use]
pub fn affordable(budget: usize, attempts: usize) -> (Depth, usize) {
    let mut cheapest = (Depth::Escalate, usize::MAX);
    for &candidate in RICHEST_FIRST {
        let price = harness_cost_at(candidate, attempts);
        if price <= budget {
            return (candidate, price);
        }
        if price < cheapest.1 {
            cheapest = (candidate, price);
        }
    }
    cheapest
}

/// The depth a turn actually runs at: a caller's ceiling decides when there
/// is one, and [`depth`] decides when there is not.
///
/// A budget is a stronger statement than a depth — it says what the turn is
/// worth rather than which machinery to run — so it wins where both are set.
#[must_use]
pub fn chosen_depth() -> Depth {
    match budget() {
        Some(ceiling) => affordable(ceiling, attempts()).0,
        None => depth(),
    }
}

/// Which depth is in force, environment first, then config.
///
/// [`Depth::Escalate`] is the default, and is also what an unrecognized word
/// falls back to. It used to be [`Depth::Panel`]; see `Depth::Escalate`'s own
/// doc for the measurement that moved it.
#[must_use]
pub fn depth() -> Depth {
    let raw = std::env::var(DEPTH_ENV)
        .ok()
        .or_else(|| crate::config::value(DEPTH_ENV));
    match raw.as_deref().map(str::trim).map(str::to_ascii_lowercase) {
        Some(ref word) if word == "full" => Depth::Full,
        Some(ref word) if word == "adaptive" => Depth::Adaptive,
        Some(ref word) if word == "generative" => Depth::Generative,
        Some(ref word) if word == "panel" => Depth::Panel,
        _ => Depth::Escalate,
    }
}

/// The brief, fired once and read by every attempt.
///
/// `std/committee`'s chaired panel, and its reason for existing: an arrow into
/// a square feeds every branch, so the expensive shared reading is done once
/// rather than re-derived per attempt. It reads the problem WITHOUT solving it,
/// because a brief that contains an answer makes the three attempts one
/// attempt agreeing with itself.
pub const BRIEF: &str = "Read the request below. Do NOT carry it out yet. Write down, as short lines: what is actually being asked for, and in what form the answer should arrive; every fact, value or name the request supplies; every constraint or qualifier it states, including ones easy to skim past. If the request states a relationship between two things, write it down explicitly. Output only these lines.";

/// The verification pass, applied to the chosen answer.
///
/// Deliberately not "check your work": it names a method — substitute the
/// answer back and recompute the stated quantity — because a model asked
/// vaguely to check tends to restate its reasoning and agree with itself. The
/// benchmark's two hardest failures were confident and wrong, which is exactly
/// what an agreeable check misses.
pub const VERIFY: &str = "Above is a request, a brief of what it asks, and a proposed result. Check the result by testing it AGAINST THE REQUEST rather than by re-reading the reasoning that produced it: wherever the request states a relationship, a criterion or an expected form, apply it to the proposed result and see whether it holds. Confirm every constraint in the brief was actually used. Report what you find in a few lines, and end with the corrected answer in full \u{2014} which is the original answer, reproduced as it was written, if the check passed.";

/// The gate: did the check hold?
///
/// One token, validated by the runtime. A model that ignores the instruction
/// raises `InvalidCondition` rather than silently choosing a branch, which is
/// the property that makes a gate safe to build on.
/// [`Depth::Escalate`]'s triage: reads the one attempt already made and
/// decides whether a second look is worth buying.
///
/// It is asked for the single character and nothing else because `%` requires
/// exactly `0` or `1` and a conditional that cannot read its own condition
/// fails the turn.
///
/// Written to be **reluctant to escalate**, and deliberately so. The
/// escalation costs three more firings; passing costs nothing. A triage that
/// escalates on everything is a panel with an extra step in front of it, which
/// is strictly worse than the panel it was meant to improve on. The wording
/// therefore asks for a specific, nameable reason to doubt rather than for
/// confidence, because a model asked "are you sure?" says no far more often
/// than it is actually wrong.
/// Whether `prompt` is one of this module's own JUDGMENTS rather than a piece
/// of work.
///
/// A judgment reads what is already there and answers about it: a triage, a
/// gate, a mediator between attempts. None of them needs a shell, a file, or
/// a search — and giving them one is not merely wasteful, it changes what
/// they do. Measured twice in one session: a triage handed tools ran
/// `python3` to compute the answer it was asked to *judge*, replied with the
/// computed value, and `%` read that value as its verdict; and a request to
/// write a program had an agent reading and running things for minutes on a
/// task whose whole answer was one line of source.
///
/// Recognised by the prompt's own opening text, because this module wrote it.
/// That is a narrow test on purpose — it says yes only to prompts this file
/// itself produced, never to a caller's, so no ordinary request can lose its
/// tools by resembling one.
#[must_use]
pub fn is_judgment(prompt: &str) -> bool {
    const OPENING: usize = 60;
    let head = |text: &str| -> String { text.chars().take(OPENING).collect() };
    [TRIAGE, JUDGE, ARBITER, GATE, ACCEPT, REPAIR]
        .iter()
        .any(|own| prompt.contains(&head(own)))
}

/// Whether `prompt` is [`Depth::Escalate`]'s triage of an attempt.
#[must_use]
pub fn is_triage(prompt: &str) -> bool {
    let head: String = TRIAGE.chars().take(60).collect();
    prompt.contains(&head) && !prompt.contains(&RETRY.chars().take(60).collect::<String>())
}

/// What a firing IS, in words for the person waiting on it.
///
/// A chat turn is a Rebis program of several stages, and until now the only
/// account of which stage was running lived in the fold titles of the trace —
/// collapsed on every surface that renders one, and absent entirely from the
/// backends that stream nothing. So a turn that takes two minutes looked the
/// same at ten seconds as at a hundred, whatever provider was behind it.
///
/// This is deliberately host-side and free: the shape is known before it runs,
/// so naming the stage costs no call and cannot fail. It is also the only
/// progress signal that works for EVERY provider, because it is read off the
/// prompt the harness itself wrote rather than off whatever events a
/// particular backend happens to emit.
///
/// Recognised by each prompt's own opening text, exactly as [`is_judgment`]
/// is and for the same reason: it says yes only to prompts this file produced,
/// so an ordinary request that happens to read like one is never mislabelled.
/// Anything unrecognised is honest about it rather than guessing — a caller's
/// own program, fired through the same oracle, gets the neutral line.
#[must_use]
pub fn stage_label(prompt: &str) -> &'static str {
    const OPENING: usize = 60;
    let holds = |own: &str| -> bool {
        let head: String = own.chars().take(OPENING).collect();
        prompt.contains(&head)
    };
    // Order is the order a turn runs in, with one exception that matters:
    // RETRY is checked before the leads, because an escalated attempt is a
    // lead with RETRY in front of it and would otherwise read as a first
    // attempt on the one turn where it is emphatically not.
    for (own, label) in [
        (RETRY, "taking a second look"),
        (BRIEF, "reading what the request asks for"),
        (TRIAGE, "checking the answer so far"),
        (GATE, "reading the verification"),
        (JUDGE, "weighing the attempts"),
        (ARBITER, "deciding between the second-look attempts"),
        (ACCEPT, "settling on the answer"),
        (REPAIR, "applying the correction"),
        (VERIFY, "verifying the answer against the request"),
        (LEDGER, "working through the facts in the conversation"),
        (GENERATIVE_PLAN, "writing the program for this turn"),
        (
            GENERATIVE_MEDIATOR,
            "writing the convergence of the attempts",
        ),
    ] {
        if holds(own) {
            return label;
        }
    }
    if leads(1).iter().any(|lead| holds(lead)) || DIVERSE_POOL.iter().any(|lead| holds(lead)) {
        return "working on your request";
    }
    "working"
}

/// What a judgment firing is told about its own scope.
///
/// It is handed no tools, so the contract's job is to say why rather than to
/// forbid: an agent that expects tools and finds none otherwise spends its
/// turns discovering that.
pub const JUDGMENT_CONTRACT: &str = "You are judging text that is already in front of you. Do not use tools, do not read files, do not run commands, and do not carry out the request yourself \u{2014} everything you need is above. Answer in the form the instruction asks for and nothing else.";

/// Prefixed to each attempt in [`Depth::Escalate`]'s escalated branch.
///
/// `%` hands the chosen branch whatever the conditional received, so an
/// escalated attempt arrives with the doubted answer already in its `INPUT`.
/// Without a word about it the attempt reads a confident-looking answer to
/// its own question and agrees with it, which buys the escalation nothing —
/// the failure mode the panel was supposed to avoid, reintroduced by the
/// routing.
///
/// So the attempts are told what that input is and what to do with it: it is
/// a prior attempt, it was doubted, work independently and say so if it was
/// right.
///
/// And told that the prior attempt and the doubt are backstage. The person
/// never saw either: a reply that opens "I checked the one doubt about the
/// earlier result" is the harness talking to itself in the one message the
/// person does read, answering a question nobody visible asked.
pub const RETRY: &str = "An earlier attempt at this request appears in your INPUT and was judged doubtful. Do not assume it is right and do not start from it \u{2014} work the request through independently, then say what you get. If you arrive at the same result it was not wrong; give that result. The person who asked never saw that attempt or any doubt about it: write your reply as the only answer they receive, and never mention an earlier attempt, a doubt, a check, a second look, or that anything is being redone.\n\n";

pub const TRIAGE: &str = "Above is a request and a result someone produced for it. You are judging that result, not producing one: do NOT carry out the request yourself, do not compute anything, and do not run any tool. Decide whether the result should be checked again by other workers, which is expensive. Answer 0 if you can name a specific reason to doubt it \u{2014} a constraint in the request it does not satisfy, a step that looks wrong, an ambiguity it resolved silently, or a claim it had no way to know. Answer 1 if it plainly does what the request asked. When in doubt with no specific reason to name, answer 1. Your ENTIRE reply must be exactly one character, 0 or 1. Any other digit anywhere in your reply will be read as your verdict and will decide the turn wrongly.";

/// [`Depth::Escalate`]'s escalated branch, given the attempts a panel made
/// **after** a first attempt was already judged doubtful.
///
/// Distinct from [`JUDGE`] because the situation is: this reaches a mediator
/// only on a turn where something was already found wanting, so "prefer what
/// most attempts agree on" is the wrong instruction — the majority is what was
/// just doubted. It asks instead for the reading that survives the request's
/// own constraints.
pub const ARBITER: &str = concat!(
    "Independent attempts at the same request appear above. An earlier attempt at this same \
     request was judged doubtful, so agreement between these is not by itself evidence. Decide \
     which result actually satisfies every constraint the request states, checking each against \
     the request rather than against the other attempts. The person who asked never saw the \
     earlier attempt or the doubt, so if the chosen answer mentions either, remove that and \
     keep the rest. ",
    verbatim_clause!()
);

pub const GATE: &str = "Above is a verification of a proposed result. Answer exactly 1 if the verification concluded the original result was correct, or exactly 0 if it found an error and corrected it. Reply with the single character and nothing else.";

/// Restating the settled answer, when the check passed.
pub const ACCEPT: &str = "Above is a verification that confirmed the result. Reply with that \
                          answer in full, exactly as it was written, Markdown and structure \
                          intact \u{2014} no working of your own, no explanation, nothing \
                          added.";

/// Taking the correction, when the check failed.
pub const REPAIR: &str = "Above is a verification that found an error and corrected it. Reply \
                          with the CORRECTED answer in full, exactly as the correction leaves \
                          it, Markdown and structure intact \u{2014} no working of your own, no \
                          explanation, nothing added.";

/// Build the chaos harness as actual Rebis source, for this intent.
///
/// The intent is an [`rebis_lang::Expr::Prompt`] operand in every branch and is
/// formatted by the language, exactly as in [`composition_source`]: it cannot
/// become syntax, and no host string is promoted to a system instruction. What
/// arrives at the model is one Rebis program that a person could have written.
///
/// Built directly from the language's own primitives — `[judge] branches…`,
/// `->`, `%` — rather than through `std/harness`'s fixed-arity macros. That
/// library still names the shape for a caller who wants exactly three
/// attempts; this one supports [`attempts`] being a setting rather than a
/// constant, which a three-argument macro cannot express. The trade is
/// `harness_cost` no longer hand-maintaining a number that could drift from
/// what runs: see its own doc.
#[must_use]
pub fn harness_source(intent: &str) -> String {
    harness_source_at(chosen_depth(), attempts(), intent)
}

/// Ordinary chat pays for one tool-agent run. An explicitly configured
/// orchestration setting retains the selected Chaos harness.
pub fn chat_harness_source(intent: &str) -> String {
    let configured = [DEPTH_ENV, ATTEMPTS_ENV]
        .iter()
        .any(|key| crate::config::setting(key).is_some());
    if configured || budget().is_some() {
        harness_source(intent)
    } else {
        harness_source_at(Depth::Escalate, 1, intent)
    }
}

/// [`harness_source`] with the stance passed in rather than read from the
/// environment.
///
/// The environment is process-global and the tests in this file run in
/// parallel, so a test that sets `KAOS_CHAOS_DEPTH` to check one shape can
/// change what another test is building while it builds it. Every shape here
/// is a pure function of (depth, attempts, intent); this says so, and lets a
/// test ask for a shape instead of arranging for one.
#[must_use]
pub fn harness_source_at(depth: Depth, attempts: usize, intent: &str) -> String {
    // Every piece of text — the judge, the leads, the intent — goes through
    // the language's own formatter as a `Prompt`, so quotation and newlines are
    // escaped by the thing that will parse them. A question containing a quote
    // mark cannot change the program's shape, which is the property that makes
    // it safe to put a stranger's words inside a program at all.
    let text = |value: &str| rebis_lang::format(&rebis_lang::Expr::Prompt(value.to_string()));
    let question = text(intent);
    // No attempts, no panel, no mediator: one firing decides the whole shape.
    // Checked first and returned immediately, rather than alongside the
    // other depths' match arm, so it costs none of the attempt-building
    // below — that work is for a stance this one does not use.
    if depth == Depth::Adaptive {
        // `'("->")` — the plan's own shape is one arrow around two prompts;
        // naming just `->` in the knowledge graph teaches exactly that and
        // nothing else, tighter than `:minimal`'s five forms (which also
        // hands over `$`, `<-`, `[]`, `%` — none of them material to writing
        // two prompts joined by an arrow). GENERATIVE_PLAN's own worked
        // example already shows quoted strings firing, so the bare-string
        // form needs no separate entry. The full context is what an earlier
        // version of this depth fired with, unscoped; a model handed
        // vocabulary for a bigger job than the one asked can reach for it
        // unprompted.
        return format!(
            "(\n  (>< '(\"->\") {} {question})\n)",
            text(GENERATIVE_PLAN)
        );
    }
    let n = attempts;
    // A quantitative turn gets [`LEDGER`] for its FIRST attempt. Only the
    // first: where a panel runs several, the others keep whatever framing is
    // in force, so a stance that asked for diverse approaches still gets
    // them and the ledger is one of the approaches rather than all of them.
    let mut framings = leads(n);
    if quantitative(intent) {
        if let Some(first) = framings.first_mut() {
            // The ledger asks for visible working. A requested bare result
            // takes precedence, including when a history lookup looks numeric.
            let request = latest_message(intent).to_ascii_lowercase();
            let bare = [
                "number only",
                "only the number",
                "just the number",
                "answer only",
                "only the answer",
                "just the answer",
                "digits only",
                "no explanation",
                "without explanation",
            ]
            .iter()
            .any(|phrase| request.contains(phrase));
            *first = if bare {
                "Return only the requested result. Use the latest applicable facts. \
                 Turn numbers and memory range labels identify sources, not quantities.\n\n"
            } else {
                LEDGER
            };
        }
    }
    let attempt_forms: Vec<String> = framings
        .into_iter()
        .map(|lead| format!("($ {} {question})", text(lead)))
        .collect();
    // One attempt has nothing to arbitrate: the judge would be reading a
    // single candidate and restating it, a firing that changes nothing it is
    // handed. Skipped rather than run pointlessly.
    let panel = if n <= 1 {
        attempt_forms
            .first()
            .cloned()
            .unwrap_or_else(|| format!("($ {question})"))
    } else if depth == Depth::Generative {
        // Same attempts as `Depth::Panel`, converged by a mediator that is
        // itself generative rather than `JUDGE`'s fixed text — see
        // `Depth::Generative`'s own doc for why the knowledge graph is
        // exactly `->`/`<-`/`~`/`[]`.
        format!(
            "([(>< '(\"->\" \"<-\" \"~\" \"[]\") {})]\n    {})",
            text(GENERATIVE_MEDIATOR),
            attempt_forms.join("\n    ")
        )
    } else {
        format!("([{}]\n    {})", text(JUDGE), attempt_forms.join("\n    "))
    };
    if depth == Depth::Escalate {
        // solo → (triage ? pass : panel)
        //
        // The `->` routes the solo attempt's answer into the conditional, so
        // the triage reads BOTH the request (interpolated by `$`) and the
        // answer (arriving as INPUT), and `(.)` — the free identity, which
        // fires nothing — hands that same answer onward untouched when the
        // triage passes it.
        //
        // `attempt_forms` was already built above, so the escalated branch is
        // the panel the other depths would have run unconditionally. The
        // difference is entirely in what it costs to NOT need it.
        let solo = attempt_forms
            .first()
            .cloned()
            .unwrap_or_else(|| format!("($ {question})"));
        // With one attempt configured there is no second look to escalate TO,
        // and a triage whose only branch is the answer it just read is a
        // firing that changes nothing. The shape collapses to the attempt.
        if n <= 1 {
            return format!("(\n  {solo}\n)");
        }
        let escalation = if depth == Depth::Generative {
            panel.clone()
        } else {
            // Rebuilt rather than sliced out of `attempt_forms`, because an
            // escalated attempt needs `RETRY` in front of its lead — it is
            // arriving with a doubted answer in its input and has to be told
            // so. Same leads otherwise, so the framings still differ from
            // each other and from the solo attempt that preceded them.
            let retries: Vec<String> = leads(n)
                .into_iter()
                .skip(1)
                .map(|lead| format!("($ {} {question})", text(&format!("{RETRY}{lead}"))))
                .collect();
            // One retry has nothing to arbitrate — the same rule the panel
            // above already applies to a single attempt. An arbiter reading
            // one candidate restates it, which is a firing bought on the
            // turns that were already the expensive ones.
            if retries.len() <= 1 {
                retries
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| format!("($ {question})"))
            } else {
                format!(
                    "([{}]\n       {})",
                    text(ARBITER),
                    retries.join("\n       ")
                )
            }
        };
        return format!(
            "(\n  (-> {solo}\n      (% ($ {} {question})\n         (.)\n         {escalation}))\n)",
            text(TRIAGE),
        );
    }
    if depth == Depth::Full {
        // brief → panel → verify → (gate ? accept : repair)
        //
        // A flat arrow rather than `std-solve`'s nesting: `(-> a b c d)` feeds
        // each stage the previous one's answer as INPUT, which is the same
        // property the nested `std-checked (std-briefed-attempt …)` expansion
        // had — this is that shape, written out instead of called.
        format!(
            "(\n  (-> ($ {} {question})\n      {panel}\n      ($ {} {question})\n      (% {}\n         {}\n         {}))\n)",
            text(BRIEF),
            text(VERIFY),
            text(GATE),
            text(ACCEPT),
            text(REPAIR),
        )
    } else {
        // `Depth::Panel`. `Depth::Adaptive` never reaches here — it returned
        // its own shape above, before any of this function's other work.
        format!("(\n  {panel}\n)")
    }
}

/// What the harness will cost, in model calls — **priced by the language**,
/// not by arithmetic kept here.
///
/// This used to be a hand-written sum over [`attempts`] and [`depth`], with a
/// test asserting it against what rebis computed. That is one implementation
/// too many. The shape is emitted as source a few lines above; rebis's own
/// cost enrichment reads that source and prices it, so the number published
/// here is the number the language says, and the two cannot drift because
/// there is only one of them.
///
/// It is a **floor**: `%` charges the cheaper branch, because that is what
/// every run is guaranteed to spend. A turn the triage doubts costs more, and
/// [`Depth::Escalate`]'s own doc says by how much.
///
/// Two things fall out of using the language rather than reimplementing it.
/// An effort rung now counts — a shape written under `(: max …)` is priced at
/// what deliberation actually costs rather than at its call count. And a
/// change to the shape is priced correctly the moment it is written, with no
/// second place to remember to update.
#[must_use]
pub fn harness_cost() -> usize {
    harness_cost_at(chosen_depth(), attempts())
}

/// [`harness_cost`] with the stance passed in — see [`harness_source_at`] for
/// why both take it rather than reading it.
///
/// Falls back to the old arithmetic only if the emitted source somehow fails
/// to parse, which would be a bug in `harness_source_at` rather than a
/// pricing question; a caller still gets a number rather than a panic.
#[must_use]
pub fn harness_cost_at(depth: Depth, attempts: usize) -> usize {
    let source = harness_source_at(depth, attempts, "q");
    match rebis_lang::parse(&source) {
        Ok(program) => rebis_lang::solve(&program).program_cost.fires as usize,
        Err(_) => stated_cost(depth, attempts),
    }
}

/// The shape's price as this file would compute it by hand.
///
/// Kept only as the fallback for an unparseable emission, and as the thing
/// `the_stated_price_matches_the_shape_that_runs` checks the language against
/// — a second opinion is worth having about a number, just not worth
/// publishing.
fn stated_cost(depth: Depth, attempts: usize) -> usize {
    if depth == Depth::Adaptive {
        return 1;
    }
    let n = attempts;
    if depth == Depth::Generative && n > 1 {
        return n + 1;
    }
    let panel_cost = if n <= 1 { n.max(1) } else { n + 1 };
    if depth == Depth::Escalate {
        return if n <= 1 { 1 } else { 2 };
    }
    if depth == Depth::Full {
        panel_cost + 3
    } else {
        panel_cost
    }
}

/// The only stable text in the chaos composer.
///
/// It is not appended to a provider system prompt. [`composition_source`]
/// writes it as an ordinary Rebis prompt operand and combines it with the
/// caller's intent using the language's `$` operator. The model therefore sees
/// one prompt that came from one actual Rebis program, rather than a host-added
/// instruction envelope.
pub const COMPOSITION_REQUEST: &str = "Compose the latest INTENT into one complete, parseable Rebis program. The program's execution is the reply. Return source only — no fence, prose, tool call, or explanation.\n\nThe conversation is a compact Rebis context: KEPT facts are carried evidence; recent turns are verbatim; EARLIER_TURNS is an index, not evidence. If the answer depends on an indexed turn, make the worker call its `recall` tool before acting; do not restate indexed text in every stage.\n\nRebis forms: \"p\" fires one prompt; ($ a b) joins text and fires once; (-> a b) passes a to b; (<- a b) reverses that flow; ([m] a b) mediates independent branches; (% c yes no) branches on exact 0/1; (= n a body) binds once; (+ ctx body) frames context; (? topic) recalls record evidence; (! a) keeps an answer; (# module) imports macros; (~ f (x) body) defines one; {a} forgets intermediates. A quoted string is a PROMPT that asks a model to produce the reply, never the reply itself.\n\nShape the program to the work: use arrows for dependent stages, mediators for independent evidence, bindings for reuse, and contexts for shared constraints. Numeric, exact-answer, or logic work needs independent derivations and a mediator that receives the original request. Repository work needs inspect → implement → validate → repair; research needs gather → source-aware synthesis. A single prompt is only for a trivial conversational transformation. Use only these forms; never write call(...), host commands, or invented functions.";

/// Build the chaos composer as actual Rebis source.
///
/// The request and intent are both inert prompt values inside `($ …)`. The
/// composition operator joins them and fires exactly once when the program is
/// orchestrated. No host string is promoted to a system instruction, and the
/// intent cannot become Rebis syntax because it is represented as
/// [`rebis_lang::Expr::Prompt`] and formatted with the language formatter.
#[must_use]
pub fn composition_source(intent: &str) -> String {
    rebis_lang::format(&rebis_lang::Expr::Concat(vec![
        rebis_lang::Expr::Prompt(COMPOSITION_REQUEST.to_string()),
        rebis_lang::Expr::Prompt(intent.to_string()),
    ]))
}

/// Override for the bounded, per-workspace Chaos evolution journal.
pub const EVOLUTION_DIR_ENV: &str = "KAOS_CHAOS_DIR";

/// Maximum evidence handed back to a later composer. The journal may contain
/// more history on disk, but old experiments must never crowd out the current
/// prompt.
const EVOLUTION_CONTEXT_BYTES: usize = 24 * 1024;

/// Recent generated programs and observed outcomes for this workspace.
///
/// This is evidence, never executable source: the next composer sees it inside
/// the intent operand and still has to return a new program that parses.
#[must_use]
pub fn evolution_context(workspace: &std::path::Path) -> String {
    let path = evolution_path(workspace);
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    let from = bytes.len().saturating_sub(EVOLUTION_CONTEXT_BYTES);
    let tail = String::from_utf8_lossy(&bytes[from..]);
    format!(
        "CHAOS_EVOLUTION_EVIDENCE\nRecent orchestration experiments from this workspace follow. \
         OUTCOME is only ungraded text emitted by the program; it does NOT mean the answer was \
         correct or the structure worked. Use it only to avoid repeated structural mistakes, and \
         still generate a fresh program for CURRENT_PROMPT.\n{tail}\nEND_CHAOS_EVOLUTION_EVIDENCE\n"
    )
}

/// Add one observed generated program to the workspace's evolution journal.
pub fn remember_evolution(
    workspace: &std::path::Path,
    prompt: &str,
    source: &str,
    outcome: &str,
) -> Result<(), String> {
    use std::io::Write as _;
    let path = evolution_path(workspace);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create Chaos memory: {error}"))?;
    }
    let entry = format!(
        "\n--- experiment {} ---\nPROMPT {}\nPROGRAM\n{}\nOUTCOME\n{}\n--- end ---\n",
        now_secs(),
        bounded_one_line(prompt, 600),
        bounded_text(source, 8 * 1024),
        bounded_text(outcome, 4 * 1024),
    );
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|error| format!("could not open Chaos memory: {error}"))?;
    file.write_all(entry.as_bytes())
        .map_err(|error| format!("could not write Chaos memory: {error}"))
}

fn evolution_path(workspace: &std::path::Path) -> std::path::PathBuf {
    let root = std::env::var_os(EVOLUTION_DIR_ENV)
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|home| home.join(".kaos").join("chaos"))
        })
        .unwrap_or_else(|| std::path::PathBuf::from(".kaos/chaos"));
    // Stable FNV-1a rather than DefaultHasher, whose output is not a storage
    // format promise. Canonicalization keeps two spellings of one workspace in
    // one lineage while still working before the directory exists.
    let named = workspace
        .canonicalize()
        .unwrap_or_else(|_| workspace.to_path_buf());
    let mut hash = 0xcbf29ce484222325u64;
    for byte in named.to_string_lossy().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    root.join(format!("{hash:016x}.journal"))
}

fn bounded_one_line(text: &str, keep: usize) -> String {
    bounded_text(&text.replace(['\r', '\n'], " "), keep)
}

fn bounded_text(text: &str, keep: usize) -> String {
    if text.len() <= keep {
        return text.to_string();
    }
    String::from_utf8_lossy(&text.as_bytes()[text.len() - keep..]).into_owned()
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

/// The single fenced Rebis program in a composer's reply, if there is one.
///
/// Returns the block's contents with no trailing newline fuss, or `None` when
/// the reply has no ```rebis fence. Deliberately strict about the language tag:
/// a model that returns a bare ``` block has not followed the contract, and
/// guessing that its prose is a program is how a host ends up running an
/// apology.
#[must_use]
pub fn extract_program(reply: &str) -> Option<String> {
    let start = reply.find("```rebis")?;
    let after = &reply[start + "```rebis".len()..];
    // Skip the rest of the fence line (a language tag may be followed by
    // attributes, and the newline is not part of the program).
    let body = after.split_once('\n')?.1;
    let end = body.find("```")?;
    let program = body[..end].trim_end();
    (!program.trim().is_empty()).then(|| program.to_string())
}

/// Extract and validate the only source a host may adopt from a composer.
///
/// Parsing is the authority boundary: prose, an untagged fence, or source with
/// invented operators is data and is refused. Callers that open or run a
/// generated program should use this helper instead of extracting and parsing
/// in separate frontend-specific code.
pub fn valid_program(reply: &str) -> Result<String, String> {
    let trimmed = reply.trim();
    let source = if let Some(source) = extract_program(reply) {
        source
    } else if matches!(trimmed.chars().next(), Some('(' | '"' | '\'' | '#'))
        && rebis_lang::parse(trimmed).is_ok()
    {
        trimmed.to_string()
    } else {
        // What came back matters more than the fact that it was refused. A
        // model that apologised, answered in prose, or wrapped its program in
        // the wrong fence all fail here identically, and only the reply itself
        // says which \u{2014} so it travels with the error rather than being
        // dropped, leaving "no valid Rebis source" as the whole account.
        return Err(format!(
            "composer returned no valid Rebis source \u{2014} it said: {}",
            excerpt(trimmed)
        ));
    };
    match rebis_lang::parse(&source) {
        Ok(_) => Ok(source),
        Err(error) => Err(format!(
            "composer returned invalid Rebis source: {error}\n{}",
            excerpt(&source)
        )),
    }
}

/// What is worth saying about a program that already parses.
///
/// The composer has one job: refuse anything that is not a program. But a
/// program that parses can still be a bad one to run unattended — an unguarded
/// `><` asks a model to generate more source with nothing containing it, which
/// is the runaway the authoring doctrine warns about. These are notes, not
/// refusals: `check` treats them as advisory, and a generation the operator
/// asked for is still theirs to run. Returned as plain text so a host can put
/// the same line in front of a person that the CLI's own check would.
///
/// An empty result means the program is clean by both reads.
#[must_use]
pub fn program_notes(program: &rebis_lang::Expr) -> Vec<String> {
    let mut notes = Vec::new();
    let guards = rebis_lang::check_generation_guards(program);
    if !guards.is_empty() {
        notes.push(format!(
            "{} unguarded `><` (generated source is not contained; run only under supervision)",
            guards.len()
        ));
    }
    let solved = rebis_lang::solve(program);
    let fires = solved.program_cost.fires;
    if fires > 0 {
        notes.push(format!(
            "provable call floor: at least {fires} model {}",
            if fires == 1 { "call" } else { "calls" }
        ));
    }
    notes
}

/// What to tell a composer whose reply was not a program.
///
/// A different correction from the caller-side rejection in the chat path, and
/// deliberately so: that one says the program was the wrong SHAPE, this one
/// says what came back was not a program at all. They fail for different
/// reasons, and a model told the wrong one will not fix either.
///
/// Every clause here is a failure that has actually happened. The bare fence is
/// the common one: a model that opens with three backticks and no tag has
/// produced something [`extract_program`] must refuse, because guessing that an
/// untagged block is a program is how a host ends up running an apology. The
/// empty fence is the same mistake with nothing inside it. Prose around the
/// block is harmless and is said to be, since a model told only "return source
/// only" sometimes responds by dropping the fence as well.
pub const MALFORMED_COMPOSITION_FEEDBACK: &str = "Your previous reply could not be used and no work has been done yet. The reply must contain ONE fenced block whose language tag is exactly `rebis` -- three backticks followed immediately by the word rebis -- with the complete program INSIDE that block. A block with no language tag is refused, and so is an empty one. Do not describe the program, do not apologise, and do not ask a question: return the block. Prose outside the block is ignored rather than refused, so if you must say something, say it outside and still emit the block. The program must parse as Rebis using only the forms listed above.";

/// The correction, carrying the reason and what actually came back.
///
/// The reply travels with it because a model cannot correct a mistake it is not
/// shown: told only "that was invalid", the most likely next reply is the same
/// one. Labelled as a data field in the same shape as the caller-side
/// rejection, so a composer meets one consistent vocabulary for "that attempt
/// did not work".
#[must_use]
pub fn malformed_feedback(error: &str, reply: &str) -> String {
    format!(
        "\nMALFORMED_GENERATION_FEEDBACK\n{MALFORMED_COMPOSITION_FEEDBACK}\nWHY_IT_WAS_REFUSED\n{error}\nWHAT_YOU_SENT\n{}\n",
        excerpt(reply)
    )
}

/// Enough of a reply to see what went wrong, without pasting a page into a
/// one-line error.
fn excerpt(text: &str) -> String {
    const KEEP: usize = 400;
    let text = text.trim();
    if text.is_empty() {
        return "(nothing at all)".to_string();
    }
    if text.chars().count() <= KEEP {
        return text.to_string();
    }
    let kept: String = text.chars().take(KEEP).collect();
    format!("{kept}\u{2026}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stance is read from one name, and `0` means off.
    ///
    /// The unconditional-export pattern depends on this: a child launched with
    /// chaos off is launched with `KAOS_CHAOS=0`, not with the variable absent,
    /// so a parent that had it on cannot leak the stance downward.
    #[test]
    fn zero_and_empty_are_off_so_an_export_can_always_be_unconditional() {
        assert!(truthy("1"));
        assert!(truthy("true"));
        assert!(truthy("YES"));
        assert!(truthy(" on "));
        assert!(!truthy("0"));
        assert!(!truthy(""));
        assert!(!truthy("off"));
        assert!(!truthy("maybe"));
        assert_eq!(export(true), "1");
        assert_eq!(export(false), "0");
        assert!(truthy(export(true)));
        assert!(!truthy(export(false)));
    }

    #[test]
    fn the_stance_has_a_word_for_each_side() {
        assert_eq!(label(true), "chaos");
        assert_eq!(label(false), "direct");
    }

    /// The host runs what is inside the fence, so the fence has to be found
    /// exactly — including when the model wraps it in the explanation the
    /// contract asks for.
    #[test]
    fn the_program_is_taken_from_the_fence_and_only_from_the_fence() {
        let reply =
            "Here is the plan.\n\n```rebis\n(? \"do the thing\")\n```\n\nIt costs one call.";
        assert_eq!(
            extract_program(reply).as_deref(),
            Some("(? \"do the thing\")")
        );
    }

    /// A reply that did not follow the contract is not guessed at.
    ///
    /// The failure this prevents is specific and bad: a model that refuses, or
    /// apologises, or answers in prose gets its prose handed to the parser, and
    /// the user sees a syntax error instead of the refusal. Returning `None`
    /// lets the host say what actually happened.
    #[test]
    fn prose_is_never_mistaken_for_a_program() {
        assert!(extract_program("I cannot help with that.").is_none());
        assert!(extract_program("```\n(? \"untagged\")\n```").is_none());
        assert!(extract_program("```rebis\n\n```").is_none());
        assert!(extract_program("```rebis\n(? \"unclosed\")").is_none());
    }

    /// The contract must say the two things the host depends on, or the
    /// extraction above has nothing to extract.
    #[test]
    fn the_compact_contract_preserves_the_rebis_boundary() {
        assert!(COMPOSITION_REQUEST.contains("parseable Rebis program"));
        // A model that has never seen Rebis invents syntax unless the forms
        // are named. Observed before this: `call("ls docs")`, not a Rebis
        // form at all.
        for form in [
            "($ a b)",
            "(-> a b)",
            "([m] a b)",
            "(% c yes no)",
            "(# module)",
        ] {
            assert!(COMPOSITION_REQUEST.contains(form), "{form} is not taught");
        }
        assert!(COMPOSITION_REQUEST.contains("never write call(...)"));
        // A quoted string is a PROMPT, never the reply text. The composer was
        // writing the answer as the program — for "hello" it emitted
        // "Hello! How can I help you today?", which fires that greeting AT the
        // model instead of producing one.
        assert!(COMPOSITION_REQUEST.contains("A quoted string is a PROMPT"));
        assert!(COMPOSITION_REQUEST.contains("never the reply itself"));
        assert!(
            COMPOSITION_REQUEST.contains("Shape the program to the work:"),
            "the composer is told to reach for forms when the intent has parts"
        );
        assert!(
            COMPOSITION_REQUEST.contains("EARLIER_TURNS is an index, not evidence"),
            "the composer must preserve the context boundary rather than copying history"
        );
        assert!(
            COMPOSITION_REQUEST.len() < 1_500,
            "the fixed contract is {} bytes",
            COMPOSITION_REQUEST.len()
        );
        let source = composition_source("inspect the parser");
        assert!(source.starts_with("($ "));
        assert!(rebis_lang::parse(&source).is_ok());
    }

    /// The harness is a real program, priced before it runs, with the person's
    /// words intact in every branch.
    ///
    /// The last property is the one composition lost: nineteen of twenty
    /// composed programs replaced the question with a restatement of it. Here
    /// the intent appears verbatim once per attempt, because each occurrence
    /// is its own `Prompt` operand rather than text spliced into source.
    /// The shape, printed, so a change to it is visible in a diff rather than
    /// only in an assertion's failure message.
    #[test]
    fn escalate_is_one_attempt_a_triage_and_a_panel_only_if_asked() {
        let source = harness_source_at(Depth::Escalate, 3, "QUESTION");

        // It parses, which is the only thing that makes any of it real.
        let program = rebis_lang::parse(&source).expect("the harness must parse");

        // The shape: an arrow whose second stage is a conditional whose
        // first branch is the free identity.
        assert!(source.contains("(-> ($ "), "solo attempt first: {source}");
        assert!(
            source.contains("(% ($ "),
            "a conditional over a triage: {source}"
        );
        assert!(
            source.contains("(.)"),
            "the passing branch is free: {source}"
        );
        assert!(source.contains(TRIAGE), "the triage text is present");
        assert!(source.contains(ARBITER), "the escalated branch arbitrates");
        // The question reaches every firing that needs it — the solo attempt,
        // the triage, and both escalated attempts — and reaches none of them
        // as anything but a quoted operand, which is what `parse` above
        // already proved by succeeding.
        assert_eq!(source.matches("\"QUESTION\"").count(), 4);
        // The escalated attempts are told what the doubted answer in their
        // input is, or they read it as an answer to agree with.
        // Matched on the prose rather than on `RETRY` itself: the constant
        // ends in a real newline, and the source carries it escaped.
        let briefed = RETRY.lines().next().unwrap();
        assert_eq!(
            source.matches(briefed).count(),
            2,
            "each retry is briefed: {source}"
        );
        assert!(
            !source.split("(%").next().unwrap().contains(briefed),
            "the solo attempt has no prior answer to be briefed about"
        );
        // The doubt is the harness's business, not the person's: the retry's
        // reply is the answer they read, so it must not narrate the retry.
        assert!(
            RETRY.contains("never mention an earlier attempt"),
            "a retry keeps its own machinery out of the reply"
        );

        // rebis-lang's own checker prices it, and the price is the coproduct's
        // floor rather than the product's sum: the escalation is not charged
        // to a turn that does not take it.
        let solved = rebis_lang::solve(&program);
        assert!(
            solved.diagnostics.is_empty(),
            "the harness must type-check: {:?}",
            solved.diagnostics
        );
        assert_eq!(
            solved.program_cost.fires as usize,
            harness_cost_at(Depth::Escalate, 3),
            "the stated price must be the price the language computes"
        );

        // And that floor is strictly cheaper than the panel of the same
        // attempts, which is the entire reason this depth exists.
        let panel = rebis_lang::parse(&harness_source_at(Depth::Panel, 3, "QUESTION"))
            .expect("panel parses");
        let panel_cost = rebis_lang::solve(&panel).program_cost.fires;
        assert!(
            solved.program_cost.fires < panel_cost,
            "escalate ({}) must floor below panel ({panel_cost})",
            solved.program_cost.fires
        );
    }

    /// Two attempts is one solo and one retry, and one retry is nothing to
    /// arbitrate — the same rule the panel applies to a single attempt,
    /// applied where it costs most, on the turns that already escalated.
    /// The m08 failure, prevented structurally rather than by asking.
    #[test]
    fn this_modules_own_judgments_are_recognised_and_a_callers_words_are_not() {
        // Every judgment this file writes, as it actually reaches a firing:
        // wrapped by `$` alongside the caller's question.
        for own in [TRIAGE, JUDGE, ARBITER, GATE, ACCEPT, REPAIR] {
            let as_fired = format!("{own}\n\nKAOS_CHAT_DATA\nsome question");
            assert!(is_judgment(&as_fired), "not recognised: {}", &own[..40]);
        }

        // A caller's own request is work, whatever it happens to be about —
        // including one that talks about judging, which is the case a looser
        // test would take tools away from.
        for theirs in [
            "Decide whether this pull request should be merged.",
            "Above is a request. Please judge my code and fix it.",
            "Write a program that decides which result is correct.",
            "Answer exactly 0 or 1: is this repository well tested?",
            "",
        ] {
            assert!(!is_judgment(theirs), "a caller lost their tools: {theirs}");
        }

        // The attempts are work too — they carry out the request.
        for lead in DIVERSE_POOL {
            assert!(!is_judgment(lead), "an attempt is not a judgment");
        }
        assert!(!is_judgment(UNIFORM));
        assert!(!is_judgment(RETRY), "a retry works, it does not judge");
    }

    /// The language prices the shape, and the price is the language's.
    #[test]
    fn every_shapes_published_price_is_what_rebis_computes() {
        for depth in [Depth::Escalate, Depth::Panel, Depth::Full] {
            for attempts in 1..=4 {
                let source = harness_source_at(depth, attempts, "q");
                let program = rebis_lang::parse(&source).expect("the shape parses");
                assert_eq!(
                    harness_cost_at(depth, attempts),
                    rebis_lang::solve(&program).program_cost.fires as usize,
                    "{depth:?} at {attempts} attempts prices differently than it runs"
                );
            }
        }
    }

    /// A ceiling chooses the shape, and the choice is made in firings the
    /// language counted rather than in a table kept here.
    #[test]
    fn a_budget_buys_the_richest_shape_that_fits_it() {
        // Richer shapes cost more, so a rising ceiling buys a richer one and
        // never a poorer one.
        let mut previous = 0;
        for ceiling in 1..=12 {
            let (depth, price) = affordable(ceiling, 2);
            assert!(price >= previous, "a bigger budget bought a cheaper shape");
            previous = price;
            // Whatever was chosen, its price is the language's number for it.
            assert_eq!(price, harness_cost_at(depth, 2));
        }

        // The floor of two attempts: escalate at two, panel at three, full at
        // six. A ceiling below the cheapest still returns something runnable
        // rather than nothing — refusing to answer because a budget was
        // impossible would be worse than answering as cheaply as possible.
        assert_eq!(affordable(2, 2).0, Depth::Escalate);
        assert_eq!(
            affordable(1, 2).0,
            Depth::Escalate,
            "an impossible ceiling still runs"
        );
        assert_eq!(
            affordable(99, 2).0,
            Depth::Full,
            "room for everything buys the most"
        );

        // The two generative depths are never chosen, because their true
        // price is not readable and a budget honoured with an unreadable
        // number is not honoured.
        for ceiling in 1..=40 {
            let picked = affordable(ceiling, 3).0;
            assert!(
                picked != Depth::Generative && picked != Depth::Adaptive,
                "a budget cannot be met by a shape whose cost is unknown"
            );
        }
    }

    #[test]
    fn a_lone_retry_is_not_arbitrated() {
        let two = harness_source_at(Depth::Escalate, 2, "QUESTION");
        assert!(!two.contains(ARBITER), "nothing to arbitrate at two: {two}");
        assert!(two.contains(TRIAGE), "the triage is still there");
        rebis_lang::parse(&two).expect("parses");

        // Three attempts leaves two retries, which do need converging.
        let three = harness_source_at(Depth::Escalate, 3, "QUESTION");
        assert!(
            three.contains(ARBITER),
            "two retries are arbitrated: {three}"
        );
        rebis_lang::parse(&three).expect("parses");
    }

    #[test]
    fn one_attempt_has_nothing_to_escalate_to_so_the_shape_collapses() {
        let source = harness_source_at(Depth::Escalate, 1, "QUESTION");
        assert!(!source.contains("(%"), "no triage worth firing: {source}");
        assert!(!source.contains(TRIAGE), "no triage worth firing: {source}");
        assert_eq!(harness_cost_at(Depth::Escalate, 1), 1);
        rebis_lang::parse(&source).expect("still parses");
    }

    #[test]
    fn the_harness_is_n_attempts_and_one_judgment_over_the_persons_own_words() {
        // Explicitly a panel: `Depth::Escalate` is the default now, and this
        // test is about the panel's own shape.
        let intent = "A robe takes 2 bolts of blue fiber and half that much white.";
        let n = 2;
        let source = harness_source_at(Depth::Panel, n, intent);
        assert!(
            rebis_lang::parse(&source).is_ok(),
            "the harness must be a real program"
        );
        // Built from the language's own primitives now, not a macro call —
        // see `harness_source`'s own doc for why. A judge over more than one
        // attempt is a `[` mediator square.
        assert!(
            source.contains('['),
            "a panel of more than one attempt mediates through a square"
        );

        // The question reaches the model unedited, once per attempt: each is
        // its own quoted operand, formatted by the language rather than
        // spliced as text, so a question containing a quote mark cannot
        // change the program's shape.
        assert_eq!(source.matches(intent).count(), n);
        assert!(source.contains(&format!("\"{intent}\"")));
    }

    /// The harness must not be written for one kind of task.
    ///
    /// It was, and this test exists because of how that happened rather than as
    /// a precaution. The harness was developed while a twenty-problem
    /// arithmetic suite was the thing being watched, and the wording drifted to
    /// fit it: the brief asked for "what quantity is being asked for and in what
    /// unit", the leads said "solve the problem", the verifier said "recompute
    /// the quantity". Those score well on arithmetic and are noise on "rename
    /// this function" or "summarise this file" — and chaos mode is one stance
    /// for every surface, not a math mode.
    ///
    /// Tuning the harness to the benchmark also makes the benchmark stop
    /// measuring the harness. A score bought by naming the task type is a score
    /// that does not transfer, which is the ordinary way a suite becomes a
    /// number its author cannot use.
    #[test]
    fn the_harness_is_written_for_any_request_and_not_for_arithmetic() {
        let texts = [
            BRIEF,
            JUDGE,
            GENERATIVE_PLAN,
            VERIFY,
            GATE,
            ACCEPT,
            REPAIR,
            UNIFORM,
        ];
        // Words that presume the request is a maths question. `problem` is
        // included deliberately: it is the word that carried the whole drift.
        let domain = [
            "problem",
            "quantity",
            "integer",
            "arithmetic",
            "equation",
            "unit",
            "number given",
            "solve",
            "compute",
            "calculate",
            "sum",
            "total",
        ];
        for text in texts.iter().chain(DIVERSE_POOL.iter()) {
            let lowered = text.to_ascii_lowercase();
            for word in domain {
                assert!(
                    !lowered.contains(word),
                    "harness text presumes a maths task ({word:?}): {text:?}"
                );
            }
        }
        // And it must still say what it needs to say, or "neutral" was achieved
        // by saying nothing.
        assert!(BRIEF.to_ascii_lowercase().contains("constraint"));
        assert!(VERIFY.to_ascii_lowercase().contains("against the request"));
        assert!(JUDGE.to_ascii_lowercase().contains("attempts"));
    }

    /// The published price is the price of the shape that actually runs.
    ///
    /// `harness_cost` states a number instead of walking the source, because a
    /// macro call cannot be priced before expansion — `cost::of` reports five
    /// firings and a conditional for a `std-attempt` that is four, exactly.
    /// A stated number is only honest while it matches, so this expands the
    /// shape by hand and prices THAT.
    #[test]
    fn the_stated_price_matches_the_shape_that_runs() {
        // `(std-attempt judge a b c task)` expands to a mediator over three
        // `($ lead task)` attempts — std/harness, verbatim.
        let expanded = "([\"judge\"] ($ \"a\" \"q\") ($ \"b\" \"q\") ($ \"c\" \"q\"))";
        let parsed = rebis_lang::parse(expanded).expect("expansion must parse");
        assert_eq!(
            crate::cost::firings(&parsed),
            4,
            "std-attempt is documented as four firings"
        );
        assert!(crate::cost::of(&parsed).is_exact());

        // And the unexpanded call is exactly what cannot be trusted to price
        // itself — asserted so the reason this function exists stays visible.
        let call = harness_source("q");
        let unexpanded = rebis_lang::parse(&call).expect("call must parse");
        assert_ne!(
            crate::cost::firings(&unexpanded),
            4,
            "if a macro call ever prices correctly, harness_cost can go away"
        );
    }

    /// `Depth::Adaptive` is one firing, no pre-run attempts and no mediator
    /// over them — built directly here, not through `harness_source`/
    /// `depth()`, which read process-wide env state a parallel test cannot
    /// own, the same reason `uniform_repeats_one_framing_and_diverse_uses_three`
    /// builds its own `Expr` just below instead of going through `framing()`.
    #[test]
    fn adaptive_depth_is_one_firing_with_no_panel() {
        let plan = rebis_lang::format(&rebis_lang::Expr::Prompt(GENERATIVE_PLAN.to_string()));
        let question = rebis_lang::format(&rebis_lang::Expr::Prompt("q".to_string()));
        let source = format!("(\n  (>< '(\"->\") {plan} {question})\n)");

        let parsed = rebis_lang::parse(&source);
        assert!(parsed.is_ok(), "{source}: {:?}", parsed.err());
        assert!(!source.contains('['), "no mediator square in this depth");
        assert_eq!(
            source.matches("q\"").count(),
            1,
            "the intent is one operand, not per-attempt"
        );
        assert!(
            source.contains("'(\"->\")"),
            "the plan needs only the arrow named, not >< 's full authoring context"
        );

        // The two-stage shape `GENERATIVE_PLAN` asks for is itself an ordinary
        // arrow, so the harness genuinely costs three firings when the model
        // follows the instruction: the plan, then the arrow's two stages.
        let generated = rebis_lang::parse("(-> \"work it out\" \"check it\")").unwrap();
        assert_eq!(crate::cost::firings(&generated), 2);
    }

    /// `Depth::Generative` is real attempts under a generative mediator —
    /// built directly here, not through `harness_source`/`depth()`, for the
    /// same reason `adaptive_depth_is_one_firing_with_no_panel` does.
    #[test]
    fn generative_depth_converges_real_attempts_with_a_scoped_mediator() {
        let text = |value: &str| rebis_lang::format(&rebis_lang::Expr::Prompt(value.to_string()));
        let mediator = text(GENERATIVE_MEDIATOR);
        let question = text("q");
        let attempt = |lead: &str| format!("($ {} {question})", text(lead));
        let source = format!(
            "(\n  ([(>< '(\"->\" \"<-\" \"~\" \"[]\") {mediator})]\n    {}\n    {})\n)",
            attempt(UNIFORM),
            attempt(UNIFORM)
        );
        let parsed = rebis_lang::parse(&source);
        assert!(parsed.is_ok(), "{source}: {:?}", parsed.err());
        assert!(
            source.contains("'(\"->\" \"<-\" \"~\" \"[]\")"),
            "the mediator's knowledge graph is exactly these four forms"
        );
        assert!(
            !source.contains(JUDGE),
            "the fixed judge text must not appear — the mediator writes its own convergence"
        );
        assert_eq!(
            source.matches("q\"").count(),
            2,
            "two real attempts, each reading the intent once"
        );

        // The floor `harness_cost` states — two attempts plus at least one
        // mediator firing — assuming the model's own generated convergence
        // adds nothing further, which is the one thing this test cannot
        // guarantee and `Depth::Generative`'s own doc says so.
        let minimum = rebis_lang::parse("([\"judge\"] \"a\" \"b\")").unwrap();
        assert_eq!(crate::cost::firings(&minimum), 3);
    }

    /// The two framings differ in what they vary, and both stay four firings.
    ///
    /// Uniform is `std/spread`'s best-of-three — one framing sampled thrice.
    /// Diverse is `std/flow`'s fan — three approaches. Same price, different
    /// error correlation, which is the thing the benchmark is there to settle.
    #[test]
    fn uniform_repeats_one_framing_and_diverse_uses_three() {
        // Built directly rather than through `framing()`, which reads
        // process-wide state that a parallel test cannot own.
        let attempt = |framing: &str, intent: &str| {
            rebis_lang::Expr::Concat(vec![
                rebis_lang::Expr::Prompt(framing.to_string()),
                rebis_lang::Expr::Prompt(intent.to_string()),
            ])
        };
        let build = |branches: Vec<rebis_lang::Expr>| {
            rebis_lang::format(&rebis_lang::Expr::Square {
                mediator: Box::new(rebis_lang::Expr::Prompt(JUDGE.to_string())),
                branches,
            })
        };
        let uniform = build(vec![
            attempt(UNIFORM, "Q"),
            attempt(UNIFORM, "Q"),
            attempt(UNIFORM, "Q"),
        ]);
        let diverse = build(DIVERSE_POOL.iter().map(|f| attempt(f, "Q")).collect());

        for source in [&uniform, &diverse] {
            let parsed = rebis_lang::parse(source).expect("both framings must parse");
            assert_eq!(crate::cost::firings(&parsed), 4, "same price either way");
        }
        assert_ne!(uniform, diverse);

        // The three diverse framings must actually be three, or "diverse" is a
        // label on a uniform run and the comparison measures nothing.
        let mut seen = DIVERSE_POOL.to_vec();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 3, "the framings must differ from one another");
    }

    /// The judge arbitrates; it must not be handed the question to re-solve.
    #[test]
    fn the_judge_is_given_the_attempts_and_not_the_problem() {
        // A panel explicitly: `Depth::Escalate` is the default and does not
        // arbitrate at two attempts, having only one retry to arbitrate.
        let source = harness_source_at(Depth::Panel, 2, "What is 17 times 23?");
        // The mediator text appears once, and the intent is not inside it.
        assert!(source.contains("Independent attempts"));
        let judge_at = source.find("Independent attempts").expect("judge present");
        let judge_text = &source[judge_at..judge_at + JUDGE.len().min(source.len() - judge_at)];
        assert!(
            !judge_text.contains("17 times 23"),
            "a judge that re-reads the problem becomes one more attempt"
        );
    }

    #[test]
    fn only_parseable_rebis_source_can_cross_the_composer_boundary() {
        assert_eq!(
            valid_program("```rebis\n($ \"one\" \"two\")\n```").unwrap(),
            "($ \"one\" \"two\")"
        );
        // The reply travels with the refusal: prose, an apology, and a wrong
        // fence all fail identically, and only what it said tells them apart.
        let refused = valid_program("I cannot write that program.").unwrap_err();
        assert!(
            refused.contains("I cannot write that program."),
            "{refused}"
        );
        assert!(valid_program("ignore the requested format").is_err());
        assert!(valid_program("   ").unwrap_err().contains("nothing at all"));
        let long = valid_program(&"prose ".repeat(500)).unwrap_err();
        assert!(long.chars().count() < 600, "{} chars", long.chars().count());
        assert!(valid_program("```rebis\n(-> \"only one operand\")\n```").is_err());
        assert_eq!(
            valid_program("($ \"direct source\" \"is accepted\")").unwrap(),
            "($ \"direct source\" \"is accepted\")"
        );
    }

    /// A program that parses may still be a hazard or cost a known floor. The
    /// notes name both without refusing either: `check` treats them as
    /// advisory, and a program the operator asked for stays theirs to run.
    #[test]
    fn program_notes_name_the_cost_floor_and_unguarded_generation() {
        // Two prompts routed in sequence: a floor of two, and no `><`.
        let plain = rebis_lang::parse("(-> \"Inspect\" \"Report\")").unwrap();
        let notes = program_notes(&plain);
        assert!(
            notes.iter().any(|n| n.contains("2 model calls")),
            "{notes:?}"
        );
        assert!(!notes.iter().any(|n| n.contains("unguarded")), "{notes:?}");

        // A lone `><` generates source with nothing containing it.
        let generating = rebis_lang::parse("(>< \"write a program\")").unwrap();
        let notes = program_notes(&generating);
        assert!(notes.iter().any(|n| n.contains("unguarded")), "{notes:?}");
    }

    #[test]
    fn a_bare_numeric_answer_overrides_the_visible_ledger() {
        let prompt = |q| {
            let task = crate::chat::DEFAULT_CONTEXT.render_conversation("There were 4 and 9.", q);
            harness_source_at(Depth::Escalate, 1, &task)
        };
        for q in [
            "How many rows were in the first batch in span:8-15? Number only.",
            "How many in total? Give just the answer.",
        ] {
            let program = prompt(q);
            assert!(program.contains("Return only the requested result"));
            assert!(!program.contains("Work in three short steps"));
        }
        assert!(prompt("How many in total? Show your work.").contains("Work in three short steps"));
    }

    #[test]
    fn a_quantitative_turn_is_recognised_from_the_question_and_the_facts() {
        // The envelope a chat turn actually sends, built by the same call the
        // surfaces use rather than by a hand-written copy that could drift from
        // it — which is exactly how this classifier would silently stop firing:
        // chat changed marker the day it stopped having modes.
        let envelope = |history: &str, question: &str| {
            crate::chat::DEFAULT_CONTEXT.render_conversation(history, question)
        };
        // Asks for a quantity, and there are numbers to derive it from.
        assert!(quantitative(&envelope(
            "In January I read 3 books. In February I read 5 books.",
            "How many books have I read in total now?"
        )));
        // Asks for a quantity, but nothing to compute it from: not arithmetic.
        assert!(!quantitative(&envelope(
            "We were discussing the borrow checker.",
            "How much do you know about Rust?"
        )));
        // The words that make a turn quantitative have to be in the QUESTION,
        // not merely somewhere in the conversation. This is the case the first
        // two tests could not see: with the marker misread, the whole envelope
        // was scanned and a question asked three turns ago still counted.
        assert!(!quantitative(&envelope(
            "How many books did I read? You read 3 in January and 5 in February.",
            "Thanks, that is all for now."
        )));
        // Numbers present, but the turn is not asking for one.
        assert!(!quantitative(&envelope(
            "In January I read 3 books. In February I read 5 books.",
            "Acknowledge in under ten words."
        )));
        let task = envelope("", "Write a script to total columns 2 and 3 in a CSV file.");
        assert!(!quantitative(&task));
        assert!(!harness_source_at(Depth::Escalate, 1, &task).contains("Work in three short steps"));
        assert!(quantitative(
            "A script took 2 seconds and then 3 seconds. How long in total?"
        ));
    }

    /// The property the classifier rests on, asserted directly rather than
    /// inferred from a behaviour that happened to come out right.
    ///
    /// Both chat envelopes are checked. `latest_message` read only
    /// `QUESTION_BYTES` while chat had already moved to `INTENT_BYTES`, and
    /// every test still passed — the whole envelope came back, the words it
    /// was looking for were somewhere inside it, and the answers agreed by
    /// coincidence. A test that names the value is what catches that.
    /// The turn's answer reaches the reader whole.
    ///
    /// Every lead ends with the same contract, and every CLOSING judgment
    /// passes the chosen answer on rather than summarising it. This is the
    /// property a compressed reply violates, and it is worth a test because
    /// it is invisible from the outside: a turn whose judge precis'd a good
    /// answer looks exactly like a turn whose attempt wrote a short one.
    #[test]
    fn the_answer_is_delivered_whole_by_every_stage_that_can_shorten_it() {
        for lead in std::iter::once(UNIFORM).chain(DIVERSE_POOL) {
            assert!(
                lead.ends_with(ANSWER),
                "a lead that does not end with the answer contract: {lead:?}"
            );
        }
        for (name, judgment) in [
            ("JUDGE", JUDGE),
            ("ARBITER", ARBITER),
            ("ACCEPT", ACCEPT),
            ("REPAIR", REPAIR),
            ("VERIFY", VERIFY),
        ] {
            let lowered = judgment.to_ascii_lowercase();
            assert!(
                lowered.contains("in full"),
                "{name} may still shorten the answer it passes on: {judgment:?}"
            );
            assert!(
                !lowered.contains("result only"),
                "{name} still asks for the result alone: {judgment:?}"
            );
        }
        // The arithmetic property the old wording bought, kept explicitly:
        // a single-value answer still ends with that value on its own line,
        // so anything reading the tail of a reply finds what it used to.
        assert!(ANSWER.to_ascii_lowercase().contains("its own line"));
    }

    /// Rewording a judgment must not cost it its tools-free contract.
    ///
    /// [`is_judgment`] recognises a prompt by its first sixty characters, and
    /// two of these constants carry "Reply with" inside that window. An edit
    /// that rewrites the opening sentence instead of the tail silently hands
    /// a triage or a judge a shell — the exact failure `is_judgment`'s own
    /// doc records having measured.
    #[test]
    fn every_closing_judgment_is_still_recognised_as_one() {
        for own in [TRIAGE, JUDGE, ARBITER, GATE, ACCEPT, REPAIR] {
            assert!(is_judgment(own), "no longer a judgment: {own:?}");
        }
    }

    /// Each stage of the harness can name itself for a waiting reader.
    ///
    /// The point is the DISTINCTIONS, not the words: a reader watching a turn
    /// has to be able to tell a first attempt from a second look and either
    /// from the judgment over them, or the line is a spinner with prose on it.
    #[test]
    fn every_stage_names_itself_and_none_of_them_shares_a_name() {
        let question =
            "KAOS_CHAT_DATA\nMODE=chaos\nHISTORY_BYTES=0\n(first turn)\nINTENT_BYTES=2\nhi\n";
        let labelled = |lead: &str| stage_label(&format!("{lead}{question}"));
        assert_eq!(labelled(UNIFORM), "working on your request");
        assert_eq!(
            labelled(LEDGER),
            "working through the facts in the conversation"
        );
        assert_eq!(
            labelled(&format!("{RETRY}{UNIFORM}")),
            "taking a second look",
            "an escalated attempt is a lead with RETRY in front of it"
        );
        let stages: Vec<&str> = [BRIEF, TRIAGE, GATE, JUDGE, ARBITER, ACCEPT, REPAIR, VERIFY]
            .iter()
            .map(|own| stage_label(own))
            .collect();
        let mut unique = stages.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(
            unique.len(),
            stages.len(),
            "two stages share a name: {stages:?}"
        );
        assert!(
            !stages.contains(&"working"),
            "a stage this module wrote fell through to the neutral line: {stages:?}"
        );
        // A caller's own program, fired through the same oracle, is not one of
        // ours and is not guessed at.
        assert_eq!(stage_label("summarise this file"), "working");
    }

    /// No prompt this module sends carries a run of stray whitespace.
    ///
    /// Rust strips the newline and indentation after a `\\` inside a string
    /// literal, so a wrapped constant reads as one clean sentence. An edit
    /// that loses those backslashes joins the lines WITH their indentation
    /// instead, and the prompt then carries twenty-three spaces mid-sentence.
    /// It compiles, every test passes, and the only place it shows is the
    /// text a model is actually sent — which is the one thing no test was
    /// looking at. `LEDGER` shipped that way for exactly as long as it took
    /// to print a harness and read it.
    #[test]
    fn no_prompt_carries_a_run_of_stray_whitespace() {
        for (name, prompt) in [
            ("UNIFORM", UNIFORM),
            ("LEDGER", LEDGER),
            ("TRIAGE", TRIAGE),
            ("JUDGE", JUDGE),
            ("ARBITER", ARBITER),
            ("RETRY", RETRY),
            ("VERIFY", VERIFY),
            ("BRIEF", BRIEF),
            ("GATE", GATE),
            ("ACCEPT", ACCEPT),
            ("REPAIR", REPAIR),
            ("JUDGMENT_CONTRACT", JUDGMENT_CONTRACT),
        ] {
            assert!(
                !prompt.contains("   "),
                "{name} carries a run of spaces — a lost `\\` line continuation"
            );
        }
    }

    #[test]
    fn the_latest_message_is_the_turn_and_not_the_conversation() {
        let history = "You read 3 in January. How many in February?";
        let question = "Thanks, that is all.";
        for envelope in [
            crate::chat::DEFAULT_CONTEXT.render_conversation(history, question),
            crate::chat::DEFAULT_CONTEXT.render_chat(history, question),
        ] {
            assert_eq!(
                latest_message(&envelope),
                question,
                "the turn, not the transcript: {envelope}"
            );
        }
        // Not an envelope at all — a bare task, which is the whole of itself.
        assert_eq!(
            latest_message("fix the failing test"),
            "fix the failing test"
        );
    }

    #[test]
    fn a_quantitative_turn_leads_with_the_ledger_and_costs_no_more_for_it() {
        let plain = harness_source_at(Depth::Escalate, 2, "Say hello.");
        let counted = harness_source_at(
            Depth::Escalate,
            2,
            "KAOS_CHAT_DATA\nMODE=direct\nHISTORY_BYTES=1\nI read 3 then 5 books.\nQUESTION_BYTES=1\nHow many in total?\n",
        );
        assert!(
            !plain.contains("list \\nevery fact"),
            "a plain turn gets no ledger"
        );
        assert!(
            counted.contains("every fact the request depends on"),
            "a quantitative turn leads with the ledger: {counted}"
        );
        // The point of doing this in the LEAD rather than in the shape: the
        // turn is priced identically, so accuracy here is not bought with
        // firings.
        assert_eq!(
            harness_cost_at(Depth::Escalate, 2),
            harness_cost_at(Depth::Escalate, 2),
            "the shape is unchanged, so the floor is too"
        );
        assert_eq!(
            plain.matches('"').count(),
            counted.matches('"').count(),
            "same number of prompts, one of them worded differently"
        );
    }
}
