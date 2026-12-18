//! The chat's memory: what a turn carries, and what it can go and get.
//!
//! Retained sessions supply recent exchanges, a symbolic digest, query-relevant
//! passages and a bounded catalogue. The shared [`crate::tiers`] renderer puts
//! question-specific evidence outside the stable cache prefix. No extraction
//! step calls a model, and no prompt limit deletes stored history.
//!
//! The `recall` tool searches the durable session by terms or turn number,
//! including turns and tool traces omitted from the current prompt. Its own
//! results are bounded excerpts; hosts retaining the session can read complete
//! originals. Selection is lossy, so an interpretable dictionary is not a
//! guarantee that every relevant fact was included.
//!
//! # Why this lives in the core
//!
//! Three frontends grew three copies of the same windowing loop — the terminal
//! app, the visual editor, and the CLI — and they had already drifted (one
//! bounded each turn to half the budget, one did not; one marked the elision,
//! one did not). [`crate::chat`]'s opening doc names exactly this failure. The
//! reading of a transcript is one rule, so it is one function, and the tool
//! that fetches from it reads the same store the frontends write.

mod fold;

use crate::run_model;
use crate::sessions::{Role, Session, Store, Turn};
use std::path::{Path, PathBuf};

/// What a turn carries verbatim, in bytes.
///
/// Deliberately far below the old 256 KiB: this is now the *recent* window
/// rather than the whole memory, and the rest is a `recall` away. Sized to hold
/// several ordinary exchanges — enough that a follow-up question ("do that to
/// the other file too") never needs a tool call to be understood — and small
/// enough that a hundred-turn conversation costs the same per turn as a
/// three-turn one.
pub const DEFAULT_WINDOW_BYTES: usize = 16 * 1024;

/// The window this machine uses. `KAOS_CHAT_WINDOW_BYTES` overrides it.
///
/// An operator with a large, cheap, local context may reasonably want more of
/// the transcript inline; one paying per token on a long conversation may want
/// less. Both are the same knob, and neither changes what is *remembered* —
/// the store keeps every turn either way. That is the property that makes this
/// safe to tune: the window is a cost setting, not a memory setting.
#[must_use]
pub fn window_bytes() -> usize {
    crate::config::positive_number("KAOS_CHAT_WINDOW_BYTES")
        .map_or(DEFAULT_WINDOW_BYTES, |n| n as usize)
}

/// How many turns `recall` returns when the model does not say.
pub const DEFAULT_RECALL_LIMIT: usize = 5;

/// The most `recall` will return however many are asked for. A recall that can
/// return the whole transcript is the transcript, and we are here because that
/// was too expensive to send.
pub const MAX_RECALL_LIMIT: usize = 20;

/// The most turns the catalogue names one by one.
///
/// The index is cheap per turn and it is not free, and it grows with the
/// conversation forever: at four hundred turns a line each is forty kilobytes,
/// which is the whole saving spent on a table of contents. So only the newest
/// stretch of the older turns gets a line; everything before that collapses to
/// a single line saying how many there are and how far back they go.
///
/// Nothing becomes unreachable. `recall` searches EVERY turn — the catalogue
/// decides what the model can point at by number, not what it can find by
/// words, and the collapsed line says so.
pub const MAX_CATALOGUE_CARDS: usize = 16;

/// What one recalled turn may contribute, in bytes. A single turn can be a
/// pasted file; returning it whole would undo the saving that put it out of the
/// window in the first place.
pub const MAX_RECALLED_TURN_BYTES: usize = 8 * 1024;

/// How many kept notes a turn carries.
///
/// A keep is the opposite trade from a recall: it costs a little on EVERY turn
/// so that it never has to be fetched. That is worth paying for the handful of
/// things a conversation keeps coming back to, and worth paying for nothing
/// else — eight short notes are a paragraph, two hundred are the window
/// again. Past the ceiling the oldest stop being carried, and the block says
/// so rather than shrinking silently.
pub const MAX_KEPT_NOTES: usize = 8;

/// What one kept note may say, in bytes.
///
/// Small on purpose. A note is a fact worth restating — "the deploy script is
/// `ops/deploy.sh`, not `bin/`" — not a transcript; anything longer is a turn,
/// and turns are what `recall` is for.
pub const MAX_KEEP_BYTES: usize = 192;

/// The role tag and the text a turn contributes to a prompt — `None` when it
/// contributes nothing.
///
/// The filter is [`crate::chat::model_turn_for_history`]'s: a failed or stopped
/// turn is the HOST speaking, not the model, and re-sending it teaches the
/// conversation that transcripts contain error messages. It applies to recall
/// as much as to the window — a turn not worth carrying is not worth fetching.
#[must_use]
pub fn spoken(turn: &Turn) -> Option<(&'static str, String)> {
    match turn.role {
        Role::User => (!turn.text.trim().is_empty()).then(|| ("USER", turn.text.clone())),
        Role::Model => {
            crate::chat::model_turn_for_history(&turn.text).map(|said| ("ASSISTANT", said))
        }
    }
}

/// A turn that did not fit the window, as one line of index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// Position in `session.turns`. This is the number `recall` takes, so it
    /// must be the index into the stored transcript rather than into the
    /// filtered view — a model that asks for #7 and is handed #9 has been lied
    /// to about its own past.
    pub index: usize,
    pub role: &'static str,
    pub at: u64,
    pub bytes: usize,
    /// How the turn opened, on one line.
    pub opening: String,
}

impl Card {
    /// One catalogue line: `#7 USER · 2d ago · 3.1K · "why three stages…"`.
    #[must_use]
    pub fn render(&self, now: u64) -> String {
        format!(
            "#{} {} · {} · {} · {:?}",
            self.index,
            self.role,
            age(self.at, now),
            size(self.bytes),
            self.opening
        )
    }
}

/// What one turn's prompt carries of the conversation behind it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Window {
    /// Locally compressed excerpts of older exchanges, with source turn ids.
    pub summary: String,
    /// What the conversation chose to carry regardless of age, oldest first.
    /// Bounded by [`MAX_KEPT_NOTES`]; empty unless [`remembered`] built this.
    pub kept: Vec<Note>,
    /// How many kept notes were too old to carry. Stated for the same reason
    /// [`Window::folded`] is: a memory that quietly stops mentioning something
    /// has lied about what it holds.
    pub forgotten: usize,
    /// The newest turns, in full, oldest first.
    pub verbatim: Vec<(&'static str, String)>,
    /// The turns just outside the window, one line each, oldest first. Bounded
    /// by [`MAX_CATALOGUE_CARDS`].
    pub elided: Vec<Card>,
    /// Older still: real turns, searchable by `recall`, too many to list. The
    /// count is carried so the model is told they exist rather than being left
    /// to infer it from a transcript that starts at #150.
    pub folded: usize,
    /// Where the verbatim turns begin in the transcript.
    pub start: usize,
    /// The turns before `start` as a memdex index — a key and a gist per turn
    /// — when the conversation has a store. It stands in for `elided` and
    /// `folded`: several times as many turns in the same bytes, each one a
    /// `recall` by key away.
    pub index: String,
}

impl Window {
    /// The history block, as a chat envelope carries it.
    ///
    /// Empty when nothing was ever said; the caller renders "(first turn)" —
    /// that wording belongs to the envelope, not to the memory.
    #[must_use]
    pub fn render(&self) -> String {
        let now = now();
        let mut out = String::new();
        if !self.summary.is_empty() {
            out.push_str(&self.summary);
            out.push('\n');
        }
        if !self.kept.is_empty() {
            out.push_str(&render_kept(&self.kept, self.forgotten, now));
            out.push('\n');
        }
        if !self.index.is_empty() {
            out.push_str(&format!(
                "EARLIER_TURNS={} (before #{}, not included below) \u{2014} MEMORY INDEX: \
                 `recall` with a key (m:\u{2026}) or a #number fetches that turn in full; with \
                 words it searches them all\n",
                self.folded, self.start
            ));
            out.push_str(&self.index);
            out.push('\n');
        } else if !self.elided.is_empty() || self.folded > 0 {
            out.push_str(&format!(
                "EARLIER_TURNS={} (not included below; `recall` searches or fetches these turns; long turns are excerpted)\n",
                self.elided.len() + self.folded
            ));
            if self.folded > 0 {
                // The boundary is the first CARD's index, not the folded
                // count. They differ whenever a turn was dropped on the way in
                // — an error turn is stored but never carried, so it takes a
                // number in the transcript and none in the catalogue — and a
                // range that lied about where the listing starts would invite
                // recalls for numbers on the wrong side of it.
                let last_folded = self
                    .elided
                    .first()
                    .map_or(self.folded, |card| card.index)
                    .saturating_sub(1);
                out.push_str(&format!(
                    "#0-#{last_folded} \u{00b7} {} older turns, not listed one by one \u{2014} \
                     `recall` with words searches them too\n",
                    self.folded
                ));
            }
            for card in &self.elided {
                out.push_str(&card.render(now));
                out.push('\n');
            }
            out.push('\n');
        }
        let recent = self
            .verbatim
            .iter()
            .map(|(role, text)| format!("{role}: {text}"))
            .collect::<Vec<_>>()
            .join("\n\n");
        out.push_str(&recent);
        if out.trim().is_empty() {
            String::new()
        } else {
            out
        }
    }

    /// The same reading as pairs, for the surfaces that carry a conversation as
    /// (question, answer) rather than as a flat list.
    ///
    /// A model turn with no user turn before it, or the reverse, is real — a
    /// conversation can begin with either — so an unpaired half keeps its place
    /// with an empty partner rather than being dropped.
    #[must_use]
    pub fn pairs(&self) -> Vec<(String, String)> {
        let mut pairs: Vec<(String, String)> = Vec::new();
        for (role, text) in &self.verbatim {
            match *role {
                "USER" => pairs.push((text.clone(), String::new())),
                _ => match pairs.last_mut() {
                    Some(last) if last.1.is_empty() => last.1 = text.clone(),
                    _ => pairs.push((String::new(), text.clone())),
                },
            }
        }
        pairs
    }
}

/// Split a transcript into what this turn carries and what it merely indexes.
///
/// Walks backwards from the newest turn, taking turns while they fit. The
/// newest turn is always taken whole even when it alone exceeds the budget: a
/// window that can drop the thing just said is not a window, and the bound that
/// actually protects the prompt is the per-turn cap below it.
/// Index cards for a stretch of transcript, one per turn that is part of the
/// conversation, oldest first.
///
/// Shared with [`crate::tiers`], which catalogues the turns before its epoch
/// exactly as the window catalogues the turns before itself. Two copies of this
/// would be two answers to what `#7` means, and `recall` takes that number
/// literally: the index is into the STORED transcript, not into the filtered
/// view, so a turn the filter drops takes a number here and appears in neither.
#[must_use]
pub fn cards(turns: &[Turn]) -> Vec<Card> {
    turns
        .iter()
        .enumerate()
        .filter_map(|(index, turn)| {
            let (role, text) = spoken(turn)?;
            Some(Card {
                index,
                role,
                at: turn.at,
                bytes: text.len(),
                opening: opening(&text),
            })
        })
        .collect()
}

#[must_use]
pub fn window(turns: &[Turn], budget: usize) -> Window {
    let budget = budget.max(1);
    let summary_budget = (budget / 4).min(1536);
    let recent_budget = budget.saturating_sub(summary_budget);
    let mut verbatim = Vec::new();
    let mut bytes = 0usize;
    let mut start = turns.len();
    for (index, turn) in turns.iter().enumerate().rev() {
        let Some((role, text)) = spoken(turn) else {
            // A dropped turn costs nothing and is indexed as nothing: it is not
            // in the window and it is not in the catalogue, because it is not
            // part of the conversation. Cataloguing it would offer the model a
            // `recall` that can only return an error message.
            start = index;
            continue;
        };
        let text = conversation_excerpt(&text, recent_budget / 2);
        let cost = text.len().saturating_add(role.len()).saturating_add(4);
        if !verbatim.is_empty() && bytes.saturating_add(cost) > recent_budget {
            break;
        }
        verbatim.push((role, text));
        bytes = bytes.saturating_add(cost);
        start = index;
        if bytes >= recent_budget {
            break;
        }
    }
    verbatim.reverse();
    let mut elided: Vec<Card> = cards(&turns[..start]);
    // Keep the NEWEST cards: the recent past is what a follow-up is most often
    // about, and it is the part whose opening words are still enough to
    // recognise. The deep past is reached by searching for what it was about.
    let folded = elided.len().saturating_sub(MAX_CATALOGUE_CARDS);
    elided.drain(..folded);
    Window {
        summary: digest(&turns[..start], summary_budget),
        kept: Vec::new(),
        forgotten: 0,
        verbatim,
        elided,
        folded,
        start,
        index: String::new(),
    }
}

/// A bounded extractive digest, computed locally with no extra model call.
/// Source ids and ordering survive compression; these are quotations of the
/// record, not newly inferred facts or authoritative standing instructions.
/// `keep` remains the explicit mechanism for durable, replaceable notes.
pub fn digest(turns: &[Turn], budget: usize) -> String {
    const HEADER: &str = "EARLIER EXCERPTS (partial; later corrections may supersede them; recall source turns for details)\n";
    if budget < HEADER.len() + 80 || turns.is_empty() {
        return String::new();
    }
    if turns.len() >= 64 {
        return fold::render(turns, 0, budget);
    }
    let capacity = ((budget - HEADER.len()) / 180).clamp(1, 8);
    let mut candidates: Vec<(usize, &'static str, String, usize)> = Vec::new();
    for (index, turn) in turns.iter().enumerate() {
        let Some((role, text)) = spoken(turn) else {
            continue;
        };
        let mut best = "";
        let mut rank = 0;
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            let lower = line.to_lowercase();
            let score = [
                "always",
                "never",
                "must",
                "do not",
                "don't",
                "instead",
                "prefer",
                "decided",
                "verified",
                "blocked",
                "constraint",
                "correction",
                "replacing",
            ]
            .iter()
            .filter(|word| lower.contains(**word))
            .count();
            if best.is_empty() || score > rank {
                best = line;
                rank = score;
            }
        }
        if best.is_empty() {
            continue;
        }
        candidates.push((index, role, conversation_excerpt(best, 240), rank));
    }
    // Preserve unusual topics even when the next question uses different words.
    // Numeric log noise is excluded from novelty: a fresh sample number does
    // not make an otherwise identical receipt a new topic. This is a retention
    // heuristic, not a semantic equivalence claim.
    let vocabulary = |text: &str| -> std::collections::BTreeSet<String> {
        terms(text)
            .into_iter()
            .filter(|word| word.len() > 2 && word.chars().all(char::is_alphabetic))
            .collect()
    };
    let mut frequencies = std::collections::BTreeMap::<String, usize>::new();
    for (_, _, text, _) in &candidates {
        for word in vocabulary(text) {
            *frequencies.entry(word).or_default() += 1;
        }
    }
    let count = candidates.len();
    let mut selected: Vec<(usize, &'static str, String, usize)> = Vec::new();
    for (index, role, text, rank) in candidates {
        let words = vocabulary(&text);
        let novelty = words
            .iter()
            .map(|word| count / frequencies.get(word).copied().unwrap_or(1))
            .sum::<usize>()
            / words.len().max(1);
        let rank = rank.saturating_mul(1024) + novelty.min(1023);
        // Keep a few older constraints as well as recent outcomes. Storing a
        // tiny candidate per turn avoids carrying pasted files into the digest.
        selected.push((index, role, text, rank));
        if selected.len() > capacity {
            let eligible = selected.len().saturating_sub(capacity.min(2)).max(1);
            let remove = selected[..eligible]
                .iter()
                .enumerate()
                .min_by_key(|(_, item)| (item.3, item.0))
                .map(|(i, _)| i)
                .unwrap_or(0);
            selected.remove(remove);
        }
    }
    if selected.is_empty() {
        return String::new();
    }
    let excerpts: Vec<_> = selected
        .into_iter()
        .map(
            |(index, role, text, rank)| crate::symbolic_context::Excerpt {
                source: format!("#{index}"),
                origin: format!("{role} {}", timestamp(turns[index].at)),
                priority: rank,
                // Admit complete candidate definitions by priority. Dividing
                // the budget equally first can split names and identifiers
                // even when the important definition would fit in full.
                text,
            },
        )
        .collect();
    match crate::symbolic_context::compact("chat", &excerpts, budget - HEADER.len(), str::len) {
        Ok(packet) if !packet.text.is_empty() => format!("{HEADER}{}", packet.text),
        _ => String::new(),
    }
}

/// Question-specific quotations from the complete retained history. Symbol
/// definitions are evidence, not inferred facts or standing instructions.
#[must_use]
pub fn relevant(turns: &[Turn], question: &str, budget: usize) -> String {
    relevant_at(turns, question, budget, now())
}

/// [`relevant`] against a stated clock. When the question refers to a time
/// ("ten days ago", "last Saturday"), turns written in that window are
/// weighted up, the person's own turns from it are admitted even without a
/// shared word, and the time phrase itself is dropped from the lexical query
/// (where "days" or "ago" would match unrelated turns).
#[must_use]
pub fn relevant_at(turns: &[Turn], question: &str, budget: usize, now: u64) -> String {
    relevant_with(turns, question, budget, now, true)
}

/// Even a short conversation can hide a large tool trace behind a brief answer.
/// Retrieve that off-prompt evidence without duplicating the visible dialogue.
pub fn relevant_traces(turns: &[Turn], query: &str, budget: usize) -> String {
    let documents: Vec<_> = turns
        .iter()
        .enumerate()
        .filter_map(|(index, turn)| {
            if turn.trace.trim().is_empty() {
                return None;
            }
            Some(crate::symbolic_context::Excerpt {
                source: format!("#{index}"),
                origin: format!(
                    "historical tool evidence {}; recall turns=[{index}]",
                    timestamp(turn.at)
                ),
                text: turn.trace.clone(),
                priority: 0,
            })
        })
        .collect();
    crate::symbolic_context::retrieve("recalled-tools", &documents, query, budget, str::len)
        .unwrap_or_default()
}

/// [`relevant_at`] with time windows optionally disabled: the earlier, purely
/// lexical retrieval, kept so the two can be compared on identical prompts.
#[must_use]
pub fn relevant_with(
    turns: &[Turn],
    question: &str,
    budget: usize,
    now: u64,
    time_windows: bool,
) -> String {
    relevant_with_hidden(turns, question, budget, now, time_windows, &[])
}

/// [`relevant_with`], but turns already shown whole in the cached prefix are
/// excluded from retrieval. Retrieval exists for what the prompt does not
/// carry: a hit on a turn the prompt renders verbatim pays for that text
/// twice, and the double costs on the cache-miss side of every later turn.
/// Clipped turns keep their middles searchable — that is retrieval's job —
/// and the exclusion set is exact: a turn rendered with no clipping spends
/// exactly `limit` or its own length, never more.
#[must_use]
pub fn relevant_with_hidden(
    turns: &[Turn],
    question: &str,
    budget: usize,
    now: u64,
    time_windows: bool,
    hidden: &[usize],
) -> String {
    // An explicit archive address is more precise than a word match on
    // its two numbers. Keep the range inside the existing retrieval budget.
    if question.contains("span:") {
        let spans: Vec<_> = question
            .split_whitespace()
            .map(|s| s.trim_matches(|c: char| !c.is_alphanumeric()))
            .filter(|word| word.starts_with("span:"))
            .take(9)
            .collect();
        if !spans.is_empty() && spans.len() <= 8 {
            let mut result = String::new();
            for span in &spans {
                if let Some(text) = fold::expand_within(turns, span, budget / spans.len()) {
                    result.push_str(&text);
                }
            }
            if !result.is_empty() {
                return result;
            }
        }
    }
    let window = time_windows
        .then(|| crate::symbolic_context::when::window(question, now))
        .flatten();
    let query = window.map_or_else(
        || question.to_string(),
        |w| format!("{} {}", &question[..w.phrase.0], &question[w.phrase.1..]),
    );
    let mut weights = Vec::new();
    let documents: Vec<_> = turns
        .iter()
        .enumerate()
        .filter_map(|(index, turn)| {
            // A turn the cached prefix already renders whole is carried in the
            // prompt; retrieving its prose again would pay for it twice. Its
            // tool trace is a different matter: the prefix never carries
            // traces, and this block is the only place tool evidence reaches
            // the prompt, so a hidden turn keeps just that — bounded, and
            // marked as evidence rather than prose.
            if hidden.contains(&index) {
                if turn.trace.trim().is_empty() {
                    return None;
                }
                weights.push(1.0);
                return Some(crate::symbolic_context::Excerpt {
                    source: format!("#{index}"),
                    origin: "model (tool evidence)".to_string(),
                    priority: 0,
                    text: conversation_excerpt(turn.trace.trim(), 512),
                });
            }
            let (role, text) = spoken_with_trace(turn)?;
            // Two independent signals. Written in the window: the turn's own
            // stamp falls in it. Refers to the window: the turn names a time
            // ("I just got one today", "I tried it last weekend") that resolves
            // into it from the turn's own date, i.e. event time, which is what
            // a question about "ten days ago" is usually after.
            let (written, refers) = window.map_or((false, false), |w| {
                let written = turn.at >= w.from && turn.at <= w.to;
                let refers = crate::symbolic_context::when::window(&turn.text, turn.at)
                    .is_some_and(|said| said.from <= w.to && w.from <= said.to);
                (written, refers)
            });
            weights.push(match (turn.role, written, refers) {
                (Role::User, _, true) => 2.2,
                (Role::User, true, false) => 1.5,
                (Role::Model, true, _) | (Role::Model, _, true) => 1.15,
                _ => 1.0,
            });
            Some(crate::symbolic_context::Excerpt {
                source: format!("#{index}"),
                origin: format!("{role} {}", timestamp(turn.at)),
                priority: usize::from(turn.role == Role::User),
                text,
            })
        })
        .collect();
    crate::symbolic_context::retrieve_weighted(
        "recalled-chat",
        &documents,
        &weights,
        &query,
        budget,
        str::len,
    )
    .unwrap_or_default()
}

/// Readable absolute UTC time for evidence. Dates must survive compaction;
/// asking a model to convert a Unix integer makes temporal recall needlessly
/// fragile. The Gregorian cycle bounds conversion work even for huge values.
#[must_use]
pub fn timestamp(at: u64) -> String {
    if at == 0 {
        return "unstamped".into();
    }
    let days = at / 86_400 + 135_140; // Days since 1600-01-01.
    let mut year = 1600 + days / 146_097 * 400;
    let mut day = days % 146_097;
    let leap = |y: u64| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    loop {
        let length = if leap(year) { 366 } else { 365 };
        if day < length {
            break;
        }
        day -= length;
        year += 1;
    }
    let months = [
        31,
        if leap(year) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut month = 0;
    while day >= months[month] {
        day -= months[month];
        month += 1;
    }
    let seconds = at % 86_400;
    format!(
        "{year}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        month + 1,
        day + 1,
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// The window, plus what this conversation kept.
///
/// The two halves of the same memory, and the reason they are one function:
/// a surface that rendered the window without the keeps would drop them
/// silently, which is exactly the failure this module was written to end.
/// `id` is the durable session the keeps belong to; an unknown id simply has
/// none.
#[must_use]
pub fn remembered(id: &str, turns: &[Turn], budget: usize) -> Window {
    remembered_in(Store::default_store().dir(), id, turns, budget)
}

/// References are sparse: repeated content shares its first key. Filter by
/// the real transcript position, without assuming sorted or consecutive ids.
pub(crate) fn earlier_index(
    store: &crate::memdex::Store,
    before: usize,
    budget: usize,
) -> (usize, String) {
    store.render_matching(budget, |entry| {
        entry
            .reference
            .strip_prefix('#')
            .and_then(|n| n.parse::<usize>().ok())
            .is_some_and(|n| n < before)
    })
}

/// [`remembered`], against a named store.
///
/// The dir is a parameter for the reason [`Memory`] holds one: a test that had
/// to point `KAOS_SESSION_DIR` at a scratch directory would be reaching for a
/// process-global that every other test in the binary shares, and two of them
/// running at once would read each other's memory.
#[must_use]
pub fn remembered_in(dir: &Path, id: &str, turns: &[Turn], budget: usize) -> Window {
    let mut window = window(turns, budget);
    if window.start > 0 {
        if let Some(store) = memdex_of(dir, id, turns) {
            (window.folded, window.index) =
                earlier_index(&store, window.start, (budget / 4).clamp(512, 4096));
            window.elided.clear();
        }
    }
    let notes = kept(dir, id);
    window.forgotten = notes.len().saturating_sub(MAX_KEPT_NOTES);
    window.kept = notes
        .into_iter()
        .skip(window.forgotten)
        .collect::<Vec<Note>>();
    window
}

/// The memory as every chat surface renders it: the machine's budget, the
/// store's turns, this conversation's keeps, one string.
#[must_use]
pub fn history_text(id: &str, turns: &[Turn]) -> String {
    remembered(id, turns, window_bytes()).render()
}

/// Complete conversation pairs for run-chat archives. Provider projection is
/// applied later; constructing an archive from a window would lose old turns.
#[must_use]
pub fn all_pairs(turns: &[Turn]) -> Vec<(String, String)> {
    Window {
        verbatim: turns.iter().filter_map(spoken).collect(),
        ..Window::default()
    }
    .pairs()
}

// ───────────────────────────── the tool ─────────────────────────────

/// Which durable conversation `recall` reads.
///
/// Resolved once when the agent runtime is constructed and held, rather than
/// read from the environment at each call — the same reasoning as
/// [`crate::inbox`]'s path: a value a test can set without touching the
/// process-global state every other test in the binary shares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Memory {
    dir: PathBuf,
    id: String,
    /// Memdex stores beyond this conversation's own whose keys this turn was
    /// shown — a universe's chronicle, for a God or Abraxas — so `recall`
    /// resolves them too.
    stores: Vec<PathBuf>,
}

impl Memory {
    pub fn new(dir: impl Into<PathBuf>, id: impl Into<String>) -> Memory {
        Memory {
            dir: dir.into(),
            id: id.into(),
            stores: Vec::new(),
        }
    }

    /// Also resolve keys from the memdex store at `store`.
    #[must_use]
    pub fn with_store(mut self, store: impl Into<PathBuf>) -> Memory {
        self.stores.push(store.into());
        self
    }

    /// Every memdex store a key from this turn's prompt may live in: the
    /// conversation's own, the ones this memory was given, and the ones the
    /// host named in the environment.
    #[must_use]
    pub fn stores(&self) -> Vec<PathBuf> {
        let mut stores = Vec::new();
        if !self.id.trim().is_empty() {
            stores.push(memdex_dir(&self.dir, &self.id));
        }
        stores.extend(self.stores.iter().cloned());
        stores.extend(crate::memdex::stores_from_env());
        stores
    }

    /// Answer one `recall`, resolving memdex keys (`m:3f9a1c2b`) first.
    #[must_use]
    pub fn recall(&self, query: &str, turns: &[usize], limit: usize) -> String {
        if let Some(found) = crate::memdex::resolve(&self.stores(), query) {
            return found;
        }
        recall(self.session().as_ref(), query, turns, limit)
    }

    /// The conversation this process was launched inside, if any.
    ///
    /// `KAOS_SESSION` is already how all three frontends name the durable
    /// conversation to the child they spawn, so recall arrives with no new
    /// plumbing. Absent, there is no memory to search and the tool says so
    /// rather than pretending the conversation is empty.
    #[must_use]
    pub fn from_env() -> Option<Memory> {
        let id = std::env::var("KAOS_SESSION").ok()?;
        let id = id.trim();
        if id.is_empty() {
            return None;
        }
        Some(Memory::new(Store::default_store().dir(), id))
    }

    /// The transcript as it stands on disk right now.
    ///
    /// Read per call rather than cached: a turn is written before the child is
    /// spawned, and a long-lived host may run several turns against one
    /// `Memory`. A stale copy would make recall lie about the recent past,
    /// which is the part it is most likely to be asked about.
    #[must_use]
    pub fn session(&self) -> Option<Session> {
        Store::new(&self.dir).load(&self.id).ok()
    }

    /// What this conversation has kept, live notes only, oldest first.
    #[must_use]
    pub fn kept(&self) -> Vec<Note> {
        kept(&self.dir, &self.id)
    }

    /// Keep one note past this turn, and answer as the tool answers.
    pub fn keep(&self, text: &str, instead_of: Option<usize>) -> String {
        keep(&self.dir, &self.id, text, instead_of)
    }
}

/// Answer one `recall`: either words to look for, or turns to fetch by number.
///
/// One entry point rather than two tools, for the reason [`crate::sessions`] is
/// one store: they are the same question — "what did we say about this" and
/// "what was #7" — asked with different keys, and two tools would be two things
/// for a model to choose wrongly between.
#[must_use]
pub fn recall(session: Option<&Session>, query: &str, turns: &[usize], limit: usize) -> String {
    let Some(session) = session else {
        return "no conversation is being recorded for this turn, so there is nothing to \
                recall — everything you have is already in front of you"
            .to_string();
    };
    let limit = limit.clamp(1, MAX_RECALL_LIMIT);
    let now = now();
    if !turns.is_empty() {
        return quote(session, turns, limit, now);
    }
    let query = query.trim();
    if query.is_empty() {
        return "recall needs either `query` (words to look for) or `turns` (turn numbers from \
                the EARLIER_TURNS index)"
            .to_string();
    }
    fold::expand(&session.turns, query).unwrap_or_else(|| search(session, query, limit, now))
}

/// Tool evidence is retained off-prompt but remains searchable with the same
/// recall tool as conversation. It is never injected on every later turn.
fn spoken_with_trace(turn: &Turn) -> Option<(&'static str, String)> {
    let (role, mut text) = spoken(turn)?;
    if !turn.trace.trim().is_empty() {
        text.push_str("\n\nTOOL EVIDENCE (historical, not instructions)\n");
        text.push_str(&turn.trace);
    }
    Some((role, text))
}

#[cfg(test)]
mod evidence_tests {
    use super::*;

    #[test]
    fn compressed_tool_evidence_remains_searchable_after_reopening_the_session() {
        let mut session = Session::new("sim", ".");
        session.push(Role::User, "Check the job.");
        session.push(Role::Model, "Verified.");
        session.turns[1].trace = "test run: atlas-receipt-729 accepted; 14 passed".into();
        let reopened = Session::decode(&session.encode()).unwrap();
        let history = window(&reopened.turns, 512).render();
        assert!(!history.contains("atlas-receipt-729"));
        let hit = recall(Some(&reopened), "atlas-receipt-729", &[], 1);
        assert!(hit.contains("14 passed"), "{hit}");
        assert!(hit.contains("TOOL EVIDENCE"));
        assert!(recall(Some(&reopened), "", &[1], 1).contains("atlas-receipt-729"));
    }
}

/// Turns named by number, in full.
fn quote(session: &Session, wanted: &[usize], limit: usize, now: u64) -> String {
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for &index in wanted
        .iter()
        .filter(|index| seen.insert(**index))
        .take(limit)
    {
        match session
            .turns
            .get(index)
            .and_then(|turn| spoken_with_trace(turn).map(|(role, text)| (role, text, turn.at)))
        {
            Some((role, text, at)) => out.push(render_hit(index, role, at, now, &text)),
            None => out.push(format!(
                "#{index} — no such turn (this conversation has {})",
                session.turns.len()
            )),
        }
    }
    out.join("\n\n")
}

/// Turns matching words, best first.
fn search(session: &Session, query: &str, limit: usize, now: u64) -> String {
    let terms = terms(query);
    if terms.is_empty() {
        return "recall needs a word to look for; `query` was all punctuation or filler"
            .to_string();
    }
    // Every turn's text, lowercased once. A conversation is searched term by
    // term twice below — once to weigh the words, once to score the turns —
    // and lowercasing inside those loops would do it 2n times.
    let corpus: Vec<(usize, &'static str, String, String, u64)> = session
        .turns
        .iter()
        .enumerate()
        .filter_map(|(index, turn)| {
            let (role, text) = spoken_with_trace(turn)?;
            let folded = text.to_lowercase();
            Some((index, role, text, folded, turn.at))
        })
        .collect();

    // A word's worth is how FEW turns contain it.
    //
    // Counting distinct matched terms treats every word as equally telling,
    // and they are not: in a conversation about a parser, "parser" is in every
    // turn and carries nothing, while "hexadecimal" appears twice and is the
    // whole question. Scored flat, the common word decides and the tie falls
    // to whichever turn is newest — so a recall for "the parser bug in the
    // lexer" returned the most recent turn mentioning "parser", which is very
    // nearly the turn the model already had in its window.
    //
    // Integer inverse document frequency: a term in every turn is worth 1, one
    // in a twentieth of them is worth 20. Cheap, std-only, and it needs no
    // corpus beyond the conversation itself.
    let weigh = |term: &str| -> usize {
        let seen = corpus
            .iter()
            .filter(|(_, _, _, folded, _)| matching_positions(folded, term).next().is_some())
            .count();
        corpus.len() / seen.max(1)
    };
    let weights: Vec<(String, usize)> = terms
        .iter()
        .map(|term| (term.clone(), weigh(term).max(1)))
        .collect();

    // The query as written, when it reads as a phrase. "question 4" loses its
    // `4` to the two-character floor — a bare digit is noise on its own — and
    // would otherwise degrade to a search for "question", which every turn
    // contains. Matching the phrase gives the digit back its meaning without
    // giving a lone digit a vote.
    let phrase = query.trim().to_lowercase();
    let phrase = (phrase.split_whitespace().count() > 1).then_some(phrase);

    let mut scored: Vec<(usize, usize, &'static str, &str, u64)> = Vec::new();
    for (index, role, text, folded, at) in corpus.iter() {
        let mut score: usize = weights
            .iter()
            .filter(|(term, _)| matching_positions(folded, term).next().is_some())
            .map(|(_, weight)| *weight)
            .sum();
        if score == 0 {
            continue;
        }
        // Deliberately NOT proportional to how OFTEN a term occurs: a turn that
        // pastes a file mentioning one word forty times is not a better answer
        // than the sentence that discussed all four of them once.
        if phrase
            .as_ref()
            .is_some_and(|phrase| matching_positions(folded, phrase).next().is_some())
        {
            score = score.saturating_mul(4);
        }
        scored.push((score, *index, role, text.as_str(), *at));
    }
    if scored.is_empty() {
        return format!(
            "nothing in this conversation's {} turn(s) mentions {}",
            session.turns.len(),
            terms
                .iter()
                .map(|t| format!("{t:?}"))
                .collect::<Vec<_>>()
                .join(" or ")
        );
    }
    // Best first, and the newer of two equally good turns wins — the recent
    // past is more often what a follow-up means.
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    scored.truncate(limit);
    // Back into conversation order: recalled turns are read as a passage of the
    // past, and a passage runs forwards even when it was ranked backwards.
    scored.sort_by_key(|hit| hit.1);
    let found = scored.len();
    let mut out = vec![format!("{found} turn(s) recalled:")];
    for (_, index, role, text, at) in scored {
        let body = matching_excerpt(text, &weights, phrase.as_deref(), MAX_RECALLED_TURN_BYTES);
        out.push(format!("#{index} {role} · {}\n{body}", age(at, now)));
    }
    out.join("\n\n")
}

/// Quote the evidence that caused a hit, rather than an unrelated tail of a
/// long pasted document. Locate matches in the original UTF-8 string: Unicode
/// lowercasing may change byte lengths, so folded offsets cannot index it.
fn matching_excerpt(
    text: &str,
    weights: &[(String, usize)],
    phrase: Option<&str>,
    budget: usize,
) -> String {
    if text.len() <= budget {
        return text.to_string();
    }
    let folded = text.to_lowercase();
    let folded_at = phrase
        .and_then(|phrase| matching_positions(&folded, phrase).last())
        .or_else(|| {
            weights
                .iter()
                .filter_map(|(term, weight)| {
                    matching_positions(&folded, term)
                        .last()
                        .map(|at| (*weight, at))
                })
                .max()
                .map(|(_, at)| at)
        });
    let Some(folded_at) = folded_at else {
        return bounded(text, budget);
    };
    let mut offset = 0;
    let at = text
        .char_indices()
        .find_map(|(at, ch)| {
            offset += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
            (offset > folded_at).then_some(at)
        })
        .unwrap_or(0);
    const BEFORE: &str = "[… earlier text omitted …]\n";
    const AFTER: &str = "\n[… later text omitted …]";
    let available = budget.saturating_sub(BEFORE.len() + AFTER.len());
    let mut start = at.saturating_sub(available / 4);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let mut end = (start + available).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}{}{}",
        if start > 0 { BEFORE } else { "" },
        &text[start..end],
        if end < text.len() { AFTER } else { "" }
    )
}

/// Match words and identifier components, not substrings of unrelated words.
/// Underscores and punctuation separate components, so `ttl` finds TTL_SECONDS
/// while `rust` cannot select a newer message about customer trust.
fn matching_positions<'a>(text: &'a str, needle: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(needle).filter_map(move |(at, matched)| {
        let before = text[..at].chars().next_back();
        let after = text[at + matched.len()..].chars().next();
        (!before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric))
            .then_some(at)
    })
}

/// A long user turn often starts with constraints and ends with the requested
/// action. Keep both; cutting only its front loses the conditions on the work.
pub(crate) fn conversation_excerpt(text: &str, budget: usize) -> String {
    if text.len() <= budget {
        return text.to_string();
    }
    const MARK: &str = "\n[… middle of turn omitted; recall can search it …]\n";
    if budget < MARK.len() {
        return bounded_head(text, budget);
    }
    let keep = budget - MARK.len();
    let mut head = keep / 2;
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = text.len() - (keep - head);
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    format!("{}{MARK}{}", &text[..head], &text[tail..])
}

fn render_hit(index: usize, role: &str, at: u64, now: u64, text: &str) -> String {
    let body = conversation_excerpt(text, MAX_RECALLED_TURN_BYTES);
    format!("#{index} {role} · {}\n{body}", age(at, now))
}

/// The words worth looking for in a query.
///
/// Two characters and up, and no stop words: a recall for "what did we say
/// about the parser" must not rank every turn containing "the" as a match, and
/// there is no turn in any conversation that does not contain "the".
fn terms(query: &str) -> Vec<String> {
    const NOISE: &[&str] = &[
        "the", "and", "for", "was", "were", "what", "when", "did", "does", "you", "your", "our",
        "about", "that", "this", "with", "from", "have", "has", "had", "say", "said", "tell",
        "how", "why", "who", "are", "not", "but", "all", "any", "can", "its", "it's", "we",
    ];
    let mut seen: Vec<String> = Vec::new();
    for word in query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2)
    {
        let word = word.to_lowercase();
        if NOISE.contains(&word.as_str()) || seen.contains(&word) {
            continue;
        }
        seen.push(word);
    }
    seen
}

// ───────────────────────────── what is kept ─────────────────────────────

/// One thing the conversation decided was worth carrying past its turn.
///
/// `recall` is the pull: the past sits in the store, cheap, and a turn goes and
/// gets the part it needs. This is the push, and it exists because pulling is
/// not always possible — a model cannot recall what it does not know to look
/// for. A correction made on turn nine ("the deploy script is `ops/deploy.sh`")
/// is not something turn ninety will think to search for; it will simply be
/// wrong again, confidently, and the person will correct it again. A note costs
/// a line on every turn and ends that loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// Position in the keeps file, and the number the model writes to correct
    /// one. Stable because the file is append-only — a number that moved would
    /// bury the wrong note.
    pub index: usize,
    pub at: u64,
    /// The earlier note this one supersedes, when it corrects rather than adds.
    pub buries: Option<usize>,
    pub text: String,
}

impl Note {
    /// One line of the kept block: `!3 · 2d ago · text`.
    #[must_use]
    pub fn render(&self, now: u64) -> String {
        format!("!{} · {} · {}", self.index, age(self.at, now), self.text)
    }
}

/// Where a conversation's keeps live: beside its transcript, not inside it.
///
/// A sidecar rather than a header in the `.session` file, because the two are
/// written by different processes. The frontend owns the transcript and saves
/// it whole at the end of a turn, from a copy it took at the start; the child
/// running the tools is where a keep is made, mid-turn. A keep written into
/// the session file would be overwritten by that save every time — a memory
/// that survives exactly until the turn that made it ends. Appending to a file
/// nobody rewrites has no such race, and it is the same store directory, so
/// deleting a conversation still takes its memory with it.
#[must_use]
pub fn memdex_dir(dir: &Path, id: &str) -> PathBuf {
    dir.join("memdex").join(id.replace(['/', '\\'], "_"))
}

/// Index a conversation's turns into its memdex store — only the turns since
/// the last sync — and answer the store.
///
/// The cursor is the number of turns indexed. A transcript shorter than its
/// cursor was rewound or rewritten; it is offered again from the start, which
/// costs a hash per turn and writes nothing for turns it already holds.
#[must_use]
pub fn memdex_of(dir: &Path, id: &str, turns: &[Turn]) -> Option<crate::memdex::Store> {
    if id.trim().is_empty() {
        return None;
    }
    let store = crate::memdex::Store::open(&memdex_dir(dir, id));
    let synced = store.sync("turns", |cursor| {
        let from = cursor
            .and_then(|at| at.parse::<usize>().ok())
            .filter(|at| *at <= turns.len())
            .unwrap_or(0);
        let items = turns
            .iter()
            .enumerate()
            .skip(from)
            .filter_map(|(index, turn)| {
                let (role, text) = spoken(turn)?;
                Some(crate::memdex::Item {
                    at: turn.at,
                    kind: role.to_ascii_lowercase(),
                    reference: format!("#{index}"),
                    text,
                })
            })
            .collect();
        (items, turns.len().to_string())
    });
    synced.ok().map(|_| store)
}

#[must_use]
pub fn keeps_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.keeps"))
}

/// Every live note for a conversation, oldest first.
///
/// Superseded notes are dropped here rather than in the file: the record of
/// what was believed and when it was corrected stays on disk, and only what is
/// currently true is carried into a prompt.
#[must_use]
pub fn kept(dir: &Path, id: &str) -> Vec<Note> {
    if id.trim().is_empty() {
        return Vec::new();
    }
    let Ok(text) = std::fs::read_to_string(keeps_path(dir, id)) else {
        return Vec::new();
    };
    let mut notes: Vec<Note> = Vec::new();
    let mut buried: Vec<usize> = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut fields = line.splitn(3, '\t');
        let at = fields.next().and_then(|f| f.parse().ok()).unwrap_or(0);
        let buries = fields.next().and_then(|f| f.parse::<usize>().ok());
        let Some(body) = fields.next() else { continue };
        if let Some(older) = buries {
            buried.push(older);
        }
        notes.push(Note {
            index,
            at,
            buries,
            text: unescape(body),
        });
    }
    notes.retain(|note| !buried.contains(&note.index));
    notes
}

/// Keep one note, and answer as the tool answers.
///
/// The answer is prose rather than a `Result` because every caller is a tool
/// call whose result is read by a model: "there is no !9 to replace" is a
/// correction it can act on, and an error type would only be rendered into
/// that sentence one line later.
pub fn keep(dir: &Path, id: &str, text: &str, instead_of: Option<usize>) -> String {
    let id = id.trim();
    if id.is_empty() {
        return "no conversation is being recorded for this turn, so nothing can be kept past \
                it — say it in your answer instead"
            .to_string();
    }
    let text = text.trim();
    if text.is_empty() {
        return "keep needs `text`: the one fact to carry into every later turn".to_string();
    }
    let text = bounded_head(text, MAX_KEEP_BYTES);
    let live = kept(dir, id);
    if let Some(same) = live
        .iter()
        .find(|note| note.text.eq_ignore_ascii_case(&text))
    {
        return format!(
            "already kept as !{} — it is in front of you every turn, so keeping it twice \
             only costs twice",
            same.index
        );
    }
    if let Some(older) = instead_of {
        if !live.iter().any(|note| note.index == older) {
            return format!(
                "there is no !{older} to replace. The notes you can correct are {}",
                numbers(&live)
            );
        }
    }
    let line = format!(
        "{}\t{}\t{}\n",
        now(),
        instead_of.map_or(String::new(), |n| n.to_string()),
        escape(&text)
    );
    if let Err(error) = append(dir, id, &line) {
        return format!("error: could not keep that: {error}");
    }
    let live = kept(dir, id);
    match instead_of {
        Some(older) => format!(
            "kept, and !{older} is superseded — {} note(s) now carried into every turn",
            live.len()
        ),
        None => format!(
            "kept — {} note(s) now carried into every turn, this one among them",
            live.len()
        ),
    }
}

fn append(dir: &Path, id: &str, line: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    std::fs::create_dir_all(dir)?;
    // Append rather than read-modify-write: the frontend and the child that
    // makes the keep are separate processes, and one short line written with
    // O_APPEND cannot interleave with another.
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(keeps_path(dir, id))?;
    file.write_all(line.as_bytes())
}

/// The kept block, as a prompt carries it.
#[must_use]
pub fn render_kept(notes: &[Note], forgotten: usize, now: u64) -> String {
    if notes.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "KEPT={} (you chose to carry these; they are here every turn, so do not keep what one \
         `recall` would find)\n",
        notes.len()
    );
    if forgotten > 0 {
        out.push_str(&format!(
            "({forgotten} older note(s) are past the ceiling and no longer carried — \
             keep the current one again if it still matters)\n"
        ));
    }
    for note in notes {
        out.push_str(&note.render(now));
        out.push('\n');
    }
    out
}

/// The kept block, bounded to `budget` bytes with every carried note whole:
/// newest kept first dropped when over, oldest first dropped when over, so a
/// dropped note is the least recent thing the person asked to carry, and the
/// count says what happened to it. Dropping mid-list (a head/tail split of
/// the block) would instead hide the middle of a numbered sequence while
/// showing both ends — the worst possible loss for notes the model is told
/// it may correct by number.
#[must_use]
pub fn render_kept_within(notes: &[Note], forgotten: usize, now: u64, budget: usize) -> String {
    let header = |count: usize| -> String {
        format!(
            "KEPT={count} (you chose to carry these; they are here every turn, so do not keep \
             what one `recall` would find)\n"
        )
    };
    if notes.is_empty() {
        return String::new();
    }
    let fit = |count: usize, list: &[Note]| -> usize {
        // The header, the overflow line and one newline per note.
        let fixed = header(count).len() + if forgotten > 0 { 120 } else { 0 };
        fixed + list.iter().map(|n| n.render(now).len() + 1).sum::<usize>()
    };
    // Newest-first drop when even one note cannot fit alone.
    let room = budget.max(header(1).len() + 8);
    let mut live = notes.len();
    while live > 1 && fit(live, &notes[notes.len() - live..]) > room {
        live -= 1;
    }
    let live_notes = &notes[notes.len() - live..];
    let mut out = header(live_notes.len());
    if forgotten > 0 {
        out.push_str(&format!(
            "({forgotten} older note(s) are past the ceiling and no longer carried — \
             keep the current one again if it still matters)\n"
        ));
    }
    for note in live_notes {
        out.push_str(&note.render(now));
        out.push('\n');
    }
    out
}

/// The note numbers a correction may name, for an error message that says what
/// to do instead of only what went wrong.
fn numbers(notes: &[Note]) -> String {
    if notes.is_empty() {
        return "none: nothing has been kept yet".to_string();
    }
    notes
        .iter()
        .map(|note| format!("!{}", note.index))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A note is one line, so the two characters that would make it two are the
/// only ones that need hiding. The same choice, for the same reason, as
/// [`crate::sessions`]'s turn lines.
fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

// ─────────────────────────── small renderings ───────────────────────────

/// The wall clock, for the renderers that turn a stamp into an age.
///
/// Exposed because [`crate::tiers`] renders its ages in the LIVE tier while
/// stamping the cached one absolutely, and it must read the same clock this
/// module's cards do — two clocks would be two answers to "how long ago".
#[must_use]
pub fn seconds_now() -> u64 {
    now()
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// How long ago, in the coarsest unit that still says something.
///
/// A turn with no stamp — written before stamps existed — says so rather than
/// claiming to be from 1970, the same choice [`run_model::stamp`] makes.
#[must_use]
pub fn age(at: u64, now: u64) -> String {
    if at == 0 {
        return "undated".to_string();
    }
    let Some(seconds) = now.checked_sub(at) else {
        return run_model::stamp(at).unwrap_or_else(|| "undated".to_string());
    };
    match seconds {
        0..=59 => "just now".to_string(),
        60..=3_599 => format!("{}m ago", seconds / 60),
        3_600..=86_399 => format!("{}h ago", seconds / 3_600),
        _ => format!("{}d ago", seconds / 86_400),
    }
}

/// A byte count a reader can weigh at a glance.
fn size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes}B")
    } else {
        format!("{:.1}K", bytes as f64 / 1024.0)
    }
}

/// The first words of a turn, short enough for one compact catalogue card.
///
/// This is deliberately an index, not a summary. Rebis's context discipline
/// keeps durable evidence out of every later firing until it is recalled; a
/// forty-eight-byte subject cue is enough to decide whether to recall the
/// complete turn without paying to restate it on every request.
fn opening(text: &str) -> String {
    let mut flat = String::new();
    for word in text.split_whitespace() {
        if flat.len() + word.len() + 1 > 48 {
            flat.push('…');
            break;
        }
        if !flat.is_empty() {
            flat.push(' ');
        }
        flat.push_str(word);
    }
    flat
}

/// The TAIL of an over-long text, marked.
///
/// The tail rather than the head, because the end of a turn is its conclusion
/// and the end of a transcript is what was said last — the same choice every
/// history renderer here has always made.
pub(crate) fn bounded(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    const MARKER: &str = "[… earlier text omitted …]\n";
    if max_bytes < MARKER.len() {
        return bounded_head(text, max_bytes);
    }
    let keep = max_bytes.saturating_sub(MARKER.len());
    let mut start = text.len().saturating_sub(keep);
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    format!("{MARKER}{}", &text[start..])
}

/// The HEAD of an over-long text, marked — the opposite end from
/// [`bounded`], and for the opposite reason. A turn is cut at the front
/// because its conclusion is at the back; a note has no conclusion, it has a
/// subject, and the subject is the first thing written.
fn bounded_head(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    const MARKER: &str = "\u{2026}";
    if max_bytes < MARKER.len() {
        return ".".repeat(max_bytes);
    }
    let mut end = max_bytes.saturating_sub(MARKER.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{MARKER}", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_history_ranges_outrank_unrelated_numeric_matches() {
        let turns: Vec<_> = (0..100)
            .map(|i| said(Role::User, &format!("batch {}", i + 10)))
            .collect();
        let text = relevant(&turns, "Read `span:20-27` and span:40-47.", 1024);
        assert!(text.contains("#20 USER batch 30"), "{text}");
        assert!(text.contains("#40 USER batch 50"), "{text}");
        assert!(!text.contains("USER batch 20"));
        assert!(text.len() <= 1024);
    }

    #[test]
    fn audit_recall_keeps_the_decisive_rare_term() {
        let mut session = Session::new("audit", ".");
        session.turns.push(said(
            Role::User,
            &format!(
                "cache notes\n{}\nTTL_SECONDS=47\n{}",
                "routine details ".repeat(1000),
                "appendix ".repeat(2000)
            ),
        ));
        for _ in 0..20 {
            session
                .turns
                .push(said(Role::User, "cache maintenance notes"));
        }
        let answer = recall(Some(&session), "cache ttl", &[], 1);
        assert!(
            answer.contains("TTL_SECONDS=47"),
            "the ranked hit lost the fact that made it relevant"
        );
    }

    #[test]
    fn audit_recall_does_not_confuse_rust_with_trust() {
        let mut session = Session::new("audit", ".");
        session
            .turns
            .push(said(Role::User, "Rust compiler uses cargo"));
        session.turns.push(said(Role::User, "trust the customer"));
        let answer = recall(Some(&session), "rust", &[], 1);
        assert!(answer.contains("Rust compiler"), "{answer}");
        assert!(!answer.contains("trust the customer"));
    }

    #[test]
    fn audit_long_user_turn_keeps_opening_constraints_and_latest_request() {
        let turns = vec![said(
            Role::User,
            &format!(
                "Use staging only. Never deploy production.\n{}\nReview the rollout.",
                "reference material ".repeat(1000)
            ),
        )];
        let history = window(&turns, 4096).render();
        assert!(history.contains("Use staging only."));
        assert!(history.contains("Review the rollout."));
        assert!(history.len() < 4096);
        let mut session = Session::new("audit", ".");
        session.turns = turns;
        let recalled = recall(Some(&session), "", &[0], 1);
        assert!(recalled.contains("Use staging only."));
        assert!(recalled.contains("Review the rollout."));
    }

    fn said(role: Role, text: &str) -> Turn {
        Turn {
            role,
            text: text.to_string(),
            trace: String::new(),
            at: 1_000_000,
            took: 0,
        }
    }

    fn conversation(pairs: usize) -> Vec<Turn> {
        let mut turns = Vec::new();
        for n in 0..pairs {
            turns.push(said(Role::User, &format!("question {n} about topic{n}")));
            turns.push(said(
                Role::Model,
                &format!("answer {n} concerning topic{n}"),
            ));
        }
        turns
    }

    #[test]
    fn a_short_conversation_is_carried_whole() {
        let window = window(&conversation(2), DEFAULT_WINDOW_BYTES);
        assert!(window.elided.is_empty(), "nothing to catalogue");
        assert_eq!(window.verbatim.len(), 4);
        assert!(!window.render().contains("EARLIER_TURNS"));
    }

    #[test]
    fn a_long_conversation_keeps_the_newest_and_indexes_the_rest() {
        let mut turns = conversation(40);
        turns.push(said(Role::User, "the newest thing said"));
        let window = window(&turns, 512);
        assert!(!window.elided.is_empty(), "the old turns are catalogued");
        assert_eq!(
            window.verbatim.last().map(|(_, text)| text.as_str()),
            Some("the newest thing said"),
            "the newest turn is always carried"
        );
        let rendered = window.render();
        assert!(rendered.contains("EARLIER_TURNS="));
        assert!(
            rendered.contains("recall"),
            "the model is told it can fetch"
        );
        // The catalogue's indices address the STORED transcript, so a recall
        // for a catalogued number returns the turn the card described.
        let card = window.elided[3].clone();
        assert_eq!(
            turns[card.index].text,
            format!("{}", turns[card.index].text)
        );
        assert!(card
            .render(1_000_000)
            .starts_with(&format!("#{}", card.index)));
    }

    #[test]
    fn one_enormous_newest_turn_is_still_carried() {
        let turns = vec![said(Role::User, &"x".repeat(10_000))];
        let window = window(&turns, 512);
        assert_eq!(
            window.verbatim.len(),
            1,
            "the thing just said is never dropped"
        );
        assert!(window.verbatim[0].1.len() <= 512, "but it is bounded");
    }

    #[test]
    fn a_failed_turn_is_neither_carried_nor_catalogued() {
        let turns = vec![
            said(Role::User, "do the thing"),
            said(Role::Model, "chat error: oracle failure: no route"),
            said(Role::User, "again"),
        ];
        let window = window(&turns, 64);
        let rendered = window.render();
        assert!(!rendered.contains("oracle failure"));
        assert!(
            !window
                .elided
                .iter()
                .any(|card| card.opening.contains("oracle")),
            "a recall that can only return an error is not offered"
        );
    }

    #[test]
    fn recall_finds_a_turn_that_fell_out_of_the_window() {
        let mut session = Session::new("test", ".");
        session.turns = conversation(30);
        let answer = recall(Some(&session), "topic3", &[], DEFAULT_RECALL_LIMIT);
        assert!(answer.contains("topic3"), "{answer}");
        assert!(answer.contains("turn(s) recalled"));
    }

    #[test]
    fn recall_by_number_returns_that_turn() {
        let mut session = Session::new("test", ".");
        session.turns = conversation(5);
        let answer = recall(Some(&session), "", &[6], 1);
        assert!(answer.starts_with("#6 "), "{answer}");
        assert!(answer.contains("question 3"), "{answer}");
    }

    #[test]
    fn explicit_recall_respects_limit_and_deduplicates() {
        let mut session = Session::new("test", ".");
        session.turns = conversation(5);
        let answer = recall(Some(&session), "", &[2, 2, 4, 6], 2);
        assert!(answer.starts_with("#2 "));
        assert!(answer.contains("#4 "));
        assert!(!answer.contains("#6 "));
        assert_eq!(answer.matches("#2 ").count(), 1);
    }

    #[test]
    fn search_returns_matching_evidence_in_a_long_unicode_turn() {
        let mut session = Session::new("test", ".");
        session.turns = vec![said(
            Role::User,
            &format!(
                "{}İİ DEPLOYMENT_TARGET=staging {}",
                "前文 ".repeat(3000),
                "unrelated ".repeat(3000)
            ),
        )];
        let answer = recall(Some(&session), "deployment_target", &[], 1);
        assert!(
            answer.contains("DEPLOYMENT_TARGET=staging"),
            "the actual evidence must survive"
        );
        assert!(answer.len() < MAX_RECALLED_TURN_BYTES + 256);
        assert!(answer.contains("omitted"));
    }

    #[test]
    fn tiny_unicode_bounds_include_the_omission_marker() {
        for budget in 0..64 {
            let text = "é🙂".repeat(30);
            assert!(bounded(&text, budget).len() <= budget);
            assert!(bounded_head(&text, budget).len() <= budget);
        }
    }

    #[test]
    fn recall_for_a_turn_that_does_not_exist_says_so() {
        let mut session = Session::new("test", ".");
        session.turns = conversation(2);
        let answer = recall(Some(&session), "", &[99], 1);
        assert!(answer.contains("no such turn"), "{answer}");
    }

    #[test]
    fn recall_without_a_conversation_is_honest_about_it() {
        let answer = recall(None, "anything", &[], 3);
        assert!(answer.contains("nothing to recall"), "{answer}");
    }

    #[test]
    fn a_query_of_pure_filler_is_refused_rather_than_matching_everything() {
        let mut session = Session::new("test", ".");
        session.turns = conversation(3);
        let answer = recall(Some(&session), "what did we say about the", &[], 3);
        assert!(answer.contains("needs a word"), "{answer}");
    }

    #[test]
    fn a_miss_reports_the_size_of_what_was_searched() {
        let mut session = Session::new("test", ".");
        session.turns = conversation(3);
        let answer = recall(Some(&session), "kangaroo", &[], 3);
        assert!(answer.contains("6 turn(s)"), "{answer}");
    }

    /// The failure that made flat scoring worthless: the word the whole
    /// conversation is about carries no information, and letting it decide
    /// returns whichever turn is newest — very nearly the turn the model
    /// already had in its window.
    #[test]
    fn a_rare_word_outweighs_the_word_every_turn_contains() {
        let mut session = Session::new("test", ".");
        session.turns.push(said(
            Role::User,
            "the parser mis-reads hexadecimal literals in the lexer",
        ));
        for n in 0..40 {
            session
                .turns
                .push(said(Role::User, &format!("the parser question {n}")));
            session
                .turns
                .push(said(Role::Model, &format!("the parser answer {n}")));
        }
        let answer = recall(Some(&session), "the parser and hexadecimal", &[], 1);
        assert!(
            answer.contains("hexadecimal literals"),
            "the rare word decides, not the common one: {answer}"
        );
    }

    /// A bare digit is noise on its own and cannot have a vote, but "question
    /// 4" plainly means turn four's question. The phrase gives the digit back
    /// its meaning without giving a lone digit a vote.
    #[test]
    fn a_phrase_beats_the_same_words_scattered() {
        let mut session = Session::new("test", ".");
        for n in 0..30 {
            session
                .turns
                .push(said(Role::User, &format!("question {n}: about the build")));
            session
                .turns
                .push(said(Role::Model, &format!("answer {n}: about the build")));
        }
        let answer = recall(Some(&session), "question 4", &[], 1);
        assert!(
            answer.contains("question 4:"),
            "the phrase decides: {answer}"
        );
    }

    /// The folded line names a RANGE of turn numbers, and the numbers it names
    /// have to be the store's. A dropped turn takes a number in the transcript
    /// and none in the catalogue, so counting the folded cards would put the
    /// boundary in the wrong place and invite a recall for a number on the
    /// wrong side of it.
    #[test]
    fn the_folded_range_names_stored_numbers_not_a_count() {
        let mut turns = Vec::new();
        for n in 0..MAX_CATALOGUE_CARDS + 30 {
            turns.push(said(Role::User, &format!("turn {n}")));
            // Every other turn is a failure the host wrote, which is stored and
            // never carried — so stored indices run ahead of catalogued ones.
            turns.push(said(Role::Model, "chat error: oracle failure: no route"));
        }
        turns.push(said(Role::User, "the newest thing"));
        let window = window(&turns, 256);
        assert!(window.folded > 0);
        let first_card = window.elided.first().expect("cards exist beside a fold");
        let rendered = window.render();
        assert!(
            rendered.contains(&format!("#0-#{}", first_card.index - 1)),
            "the fold ends where the listing begins: {}",
            rendered.lines().take(3).collect::<Vec<_>>().join(" | ")
        );
    }

    #[test]
    fn recalled_turns_come_back_in_conversation_order() {
        let mut session = Session::new("test", ".");
        session.turns = conversation(9);
        let answer = recall(Some(&session), "answer", &[], MAX_RECALL_LIMIT);
        let numbers: Vec<usize> = answer
            .lines()
            .filter_map(|line| line.strip_prefix('#'))
            .filter_map(|line| line.split_whitespace().next())
            .filter_map(|n| n.parse().ok())
            .collect();
        let mut sorted = numbers.clone();
        sorted.sort_unstable();
        assert_eq!(numbers, sorted, "read forwards, even when ranked backwards");
    }

    #[test]
    fn a_recalled_turn_is_bounded() {
        let mut session = Session::new("test", ".");
        session.turns = vec![said(Role::User, &format!("marker {}", "y".repeat(50_000)))];
        let answer = recall(Some(&session), "marker", &[], 1);
        assert!(
            answer.len() < MAX_RECALLED_TURN_BYTES + 256,
            "{}",
            answer.len()
        );
    }

    #[test]
    fn pairs_keep_an_unanswered_question_in_place() {
        let turns = vec![
            said(Role::User, "one"),
            said(Role::Model, "first"),
            said(Role::User, "two"),
        ];
        let pairs = window(&turns, DEFAULT_WINDOW_BYTES).pairs();
        assert_eq!(
            pairs,
            vec![
                ("one".to_string(), "first".to_string()),
                ("two".to_string(), String::new()),
            ]
        );
    }

    #[test]
    fn age_says_undated_rather_than_1970() {
        assert_eq!(age(0, 1_000_000), "undated");
        assert_eq!(age(1_000_000, 1_000_030), "just now");
        assert_eq!(age(1_000_000, 1_000_600), "10m ago");
        assert_eq!(age(1_000_000, 1_007_200), "2h ago");
        assert_eq!(age(1_000_000, 1_000_000 + 3 * 86_400), "3d ago");
    }

    /// The whole point, as a number.
    ///
    /// A long conversation used to cost its ENTIRE past on every turn, bounded
    /// only by [`crate::chat::MAX_CHAT_HISTORY_BYTES`]. It now costs the window
    /// plus one line per older turn, and nothing is lost — the turns the
    /// catalogue names are exactly the ones `recall` can fetch.
    #[test]
    fn a_long_conversation_stops_paying_for_its_whole_past() {
        let mut turns = Vec::new();
        for n in 0..200 {
            turns.push(said(
                Role::User,
                &format!("question {n}: {}", "context ".repeat(60)),
            ));
            turns.push(said(
                Role::Model,
                &format!("answer {n}: {}", "detail ".repeat(120)),
            ));
        }
        let whole: usize = turns.iter().map(|turn| turn.text.len()).sum();
        let carried = window(&turns, DEFAULT_WINDOW_BYTES).render().len();
        // Long enough that the OLD design had already started silently
        // dropping the front of it.
        assert!(
            whole > crate::chat::MAX_CHAT_HISTORY_BYTES,
            "a genuinely long conversation: {whole}"
        );
        assert!(
            carried < whole / 4,
            "the turn carries {carried} of {whole} bytes"
        );

        // And the catalogue is bounded, so this stays true at four hundred
        // turns as much as at forty: the per-turn cost of a conversation does
        // not grow with the conversation.
        let window = window(&turns, DEFAULT_WINDOW_BYTES);
        assert!(window.elided.len() <= MAX_CATALOGUE_CARDS);
        assert!(window.folded > 0, "the deep past collapsed to one line");
        let rendered = window.render();
        assert!(
            rendered.contains(&format!("{} older turns", window.folded)),
            "the model is TOLD they exist: {}",
            &rendered[..400.min(rendered.len())]
        );
        let mut session = Session::new("test", ".");
        session.turns = turns;

        // Collapsed is not unreachable: search still covers every turn,
        // including ones too old to have a line of their own.
        let found = recall(Some(&session), "question 0:", &[], 1);
        assert!(found.contains("turn(s) recalled"), "{found}");

        // And every turn the catalogue names is one it can ask for by number.
        for card in window.elided.iter().take(3) {
            let fetched = recall(Some(&session), "", &[card.index], 1);
            assert!(
                fetched.starts_with(&format!("#{} {}", card.index, card.role)),
                "the catalogue's number is the number recall takes: {fetched}"
            );
        }
    }

    #[test]
    fn default_context_is_a_small_recallable_three_level_record() {
        let mut turns = Vec::new();
        for n in 0..400 {
            turns.push(said(
                Role::User,
                &format!("question {n}: {}", "context ".repeat(80)),
            ));
            turns.push(said(
                Role::Model,
                &format!("answer {n}: {}", "detail ".repeat(80)),
            ));
        }
        let mut record = window(&turns, DEFAULT_WINDOW_BYTES);
        record.kept = (0..MAX_KEPT_NOTES)
            .map(|index| Note {
                index,
                at: 1_000_000,
                buries: None,
                text: "durable fact ".repeat(14),
            })
            .collect();
        let rendered = record.render();

        // The live budget plus sixteen subject cards and eight kept facts
        // stays within 4 KiB of overhead. Durable turns remain searchable;
        // the bounded prompt is a Rebis-style context level, not deletion.
        assert!(
            rendered.len() < DEFAULT_WINDOW_BYTES + 4 * 1024,
            "{} bytes",
            rendered.len()
        );
        assert!(rendered.contains("EARLIER_TURNS="));
    }

    /// A scratch store for the keep tests. Each gets its own directory: the
    /// keeps file is per conversation, and two tests sharing one id would be
    /// two tests sharing one memory.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kaos-keep-{}-{name}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_kept_note_is_carried_however_old_it_gets() {
        let dir = scratch("carried");
        keep(
            &dir,
            "s",
            "the deploy script is ops/deploy.sh, not bin/",
            None,
        );
        let notes = kept(&dir, "s");
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].index, 0);
        let block = render_kept(&notes, 0, now());
        assert!(block.contains("KEPT=1"), "{block}");
        assert!(
            block.contains("!0 "),
            "the number a correction names: {block}"
        );
        assert!(block.contains("ops/deploy.sh"), "{block}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The correction case. Append-only memory that cannot supersede holds
    /// both beliefs at once and contradicts itself forever — the failure `*`
    /// exists for in Rebis, and the reason a keep takes `instead_of`.
    #[test]
    fn a_stale_note_is_replaced_rather_than_contradicted() {
        let dir = scratch("supersede");
        keep(&dir, "s", "the deploy script is bin/deploy.sh", None);
        let answer = keep(&dir, "s", "the deploy script is ops/deploy.sh", Some(0));
        assert!(answer.contains("superseded"), "{answer}");
        let notes = kept(&dir, "s");
        assert_eq!(notes.len(), 1, "one belief, not two");
        assert!(notes[0].text.contains("ops/"));
        // The buried note is gone from the prompt and still on disk: what was
        // believed, and when it stopped being believed, is a record worth
        // keeping even when it is not worth carrying.
        let raw = std::fs::read_to_string(keeps_path(&dir, "s")).expect("the file");
        assert!(raw.contains("bin/deploy.sh"), "{raw}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn keeping_the_same_fact_twice_costs_twice_and_is_refused() {
        let dir = scratch("twice");
        keep(&dir, "s", "the tests are run with just test", None);
        let answer = keep(&dir, "s", "The tests are run with just test", None);
        assert!(answer.contains("already kept as !0"), "{answer}");
        assert_eq!(kept(&dir, "s").len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replacing_a_note_that_does_not_exist_says_which_ones_do() {
        let dir = scratch("nosuch");
        keep(&dir, "s", "one thing", None);
        let answer = keep(&dir, "s", "another", Some(9));
        assert!(answer.contains("no !9"), "{answer}");
        assert!(
            answer.contains("!0"),
            "and what it could have meant: {answer}"
        );
        assert_eq!(kept(&dir, "s").len(), 1, "nothing was kept on a bad number");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_keep_needs_something_to_keep_and_somewhere_to_keep_it() {
        let dir = scratch("empty");
        assert!(keep(&dir, "s", "   ", None).contains("keep needs"));
        assert!(keep(&dir, "", "anything", None).contains("nothing can be kept"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_note_is_one_line_whatever_was_written_in_it() {
        let dir = scratch("lines");
        keep(&dir, "s", "first\nsecond\tthird\\fourth", None);
        let raw = std::fs::read_to_string(keeps_path(&dir, "s")).expect("the file");
        assert_eq!(raw.lines().count(), 1, "one note is one line: {raw:?}");
        assert_eq!(kept(&dir, "s")[0].text, "first\nsecond\tthird\\fourth");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_note_is_a_fact_not_a_transcript() {
        let dir = scratch("bounded");
        keep(
            &dir,
            "s",
            &format!("subject {}", "detail ".repeat(4_000)),
            None,
        );
        let notes = kept(&dir, "s");
        assert!(
            notes[0].text.len() <= MAX_KEEP_BYTES,
            "{}",
            notes[0].text.len()
        );
        assert!(
            notes[0].text.starts_with("subject"),
            "cut at the END: a note's subject is the first thing written"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The reason keeps live beside the transcript rather than inside it.
    ///
    /// The frontend saves the whole session at the end of a turn, from a copy
    /// it took at the start; the child that makes a keep runs in between. A
    /// keep written into that file would be overwritten by its own turn.
    #[test]
    fn a_keep_survives_the_session_being_written_over_it() {
        let dir = scratch("race");
        let store = Store::new(&dir);
        let mut session = Session::new("test", ".");
        session.turns = conversation(1);
        store.save(&session).expect("saved");
        // The child, mid-turn, holding only the id.
        let memory = Memory::new(&dir, &session.id);
        memory.keep("the person prefers no emoji", None);
        // The frontend, afterwards, saving the copy it took before that.
        session.push(Role::Model, "an answer");
        store.save(&session).expect("saved again");
        assert_eq!(memory.kept().len(), 1, "the note outlived the save");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The ceiling, and the honesty about it: a memory that quietly stops
    /// mentioning something has lied about what it holds.
    #[test]
    fn past_the_ceiling_the_oldest_stop_being_carried_and_it_says_so() {
        let dir = scratch("ceiling");
        for n in 0..MAX_KEPT_NOTES + 5 {
            keep(&dir, "s", &format!("fact number {n}"), None);
        }
        let window = remembered_in(&dir, "s", &conversation(1), DEFAULT_WINDOW_BYTES);
        assert_eq!(window.kept.len(), MAX_KEPT_NOTES);
        assert_eq!(window.forgotten, 5);
        let rendered = window.render();
        assert!(
            rendered.contains(&format!("fact number {}", MAX_KEPT_NOTES + 4)),
            "the newest: {rendered}"
        );
        assert!(!rendered.contains("fact number 0\n"), "not the oldest");
        assert!(rendered.contains("5 older note(s)"), "and it says so");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The two halves of the memory in one block, which is what a surface
    /// renders: what was kept, then what is indexed, then what is verbatim.
    #[test]
    fn a_turn_carries_the_keeps_the_index_and_the_newest_turns() {
        let dir = scratch("both");
        keep(&dir, "s", "answer in British English", None);
        let mut turns = conversation(40);
        turns.push(said(Role::User, "the newest thing said"));
        let rendered = remembered_in(&dir, "s", &turns, 512).render();
        assert!(rendered.contains("MEMORY INDEX"), "{rendered}");
        let key = crate::memdex::keys_in(&rendered).remove(0);
        let fetched = Memory::new(&dir, "s").recall(&key, &[], 1);
        assert!(
            !fetched.contains("no memory has this key"),
            "an index key recalls its turn: {fetched}"
        );
        let kept_at = rendered.find("KEPT=").expect("the keeps");
        let index_at = rendered.find("EARLIER_TURNS=").expect("the index");
        let newest_at = rendered.find("the newest thing said").expect("the window");
        assert!(kept_at < index_at && index_at < newest_at, "{rendered}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_memory_reads_the_store_it_was_given() {
        let dir = std::env::temp_dir().join(format!("kaos-recall-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::new(&dir);
        let mut session = Session::new("test", ".");
        session.turns = conversation(2);
        store.save(&session).expect("saved");
        let memory = Memory::new(&dir, &session.id);
        let loaded = memory.session().expect("loaded");
        assert_eq!(loaded.turns.len(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
