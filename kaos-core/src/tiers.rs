//! Bounded, cache-stable conversation context shared by every chat.
//!
//! Recent turns remain verbatim. On overflow the epoch advances in batches,
//! leaving space for new exchanges without invalidating the prefix each turn.
//! A local extractive digest carries older constraints and outcomes with source
//! ids; question-relevant passages, kept notes and a small catalogue remain
//! available alongside it. Query-specific evidence lives after the cache
//! boundary. Full
//! conversations stay in the session store and are searchable with `recall`.
//! Model-aware callers allocate this budget through `context_budget::Budget`.
//! No compression step makes an additional model call.

use crate::recall::{self, Card, Note};
use crate::sessions::Turn;

/// Default maximum conversation context for cache-capable providers.
pub const DEFAULT_ANCHOR_BYTES: usize = 32 * 1024;

/// The anchor this machine uses. `KAOS_CHAT_ANCHOR_BYTES` overrides it.
///
/// The same kind of knob as [`crate::recall::window_bytes`] and with the same
/// guarantee behind it: it changes what one request carries, never what the
/// conversation remembers. An operator on a provider with a long cache window
/// and a long conversation may want more; one whose turns are minutes apart —
/// past the provider's cache TTL, so every turn re-writes the block — should
/// set it to something near the window and take the ordinary path.
#[must_use]
pub fn anchor_bytes() -> usize {
    crate::config::positive_number("KAOS_CHAT_ANCHOR_BYTES")
        .map_or(DEFAULT_ANCHOR_BYTES, |n| n as usize)
}

/// A prompt split at its cache boundary.
///
/// Joined, it is one envelope and reads as one. Apart, it is the two things a
/// provider needs to be told apart: what it has already been given, and what is
/// new. A caller that has no way to say that — a CLI backend, a local model —
/// uses [`Tiered::joined`] and loses nothing but the saving.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tiered {
    /// Tiers 0-1. Byte-stable within an epoch, extended only at the end.
    pub anchored: String,
    /// Tiers 2-3. Rebuilt every turn, and small.
    pub live: String,
    /// Where the anchored transcript starts in `session.turns`. Carried so a
    /// caller can log or test the epoch without re-deriving it.
    pub epoch: usize,
}

impl Tiered {
    /// The whole envelope, for a provider with nothing to cache it in.
    #[must_use]
    pub fn joined(&self) -> String {
        format!("{}{}", self.anchored, self.live)
    }

    /// What one turn puts in front of the model, in bytes.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.anchored.len() + self.live.len()
    }
}

/// The cost one turn contributes to the anchored block.
///
/// The rendered length, not the text's: the block is what gets billed, so the
/// index line and the separators are part of what has to fit. Computed from the
/// same function that renders, so the budget and the block cannot drift.
fn cost(index: usize, turn: &Turn, limit: usize) -> usize {
    render_turn_within(index, turn, limit).map_or(0, |line| line.len())
}

/// One turn of the anchored transcript, or `None` when it is not part of the
/// conversation.
///
/// The filter is [`crate::recall::spoken`]'s — a failed or stopped turn is the
/// host speaking, and re-sending it teaches the conversation that transcripts
/// contain error messages.
///
/// The stamp is ABSOLUTE. This is the one line of this module that would be
/// easy to write wrong and impossible to notice: rendering `2d ago` here, the
/// way the catalogue does, would produce a block whose bytes change every time
/// it is rendered — a cache that misses for a reason no reader would connect to
/// a date format. `NOW=` in the live tier is what turns these back into ages,
/// and it costs one line per turn instead of one per message.
#[cfg(test)]
fn render_turn(index: usize, turn: &Turn) -> Option<String> {
    render_turn_within(index, turn, MAX_ANCHORED_TURN_BYTES)
}

fn render_turn_within(index: usize, turn: &Turn, limit: usize) -> Option<String> {
    let (role, text) = recall::spoken(turn)?;
    let text = recall::conversation_excerpt(&text, limit);
    Some(format!(
        "#{index} {role} at={} {}\n{text}\n\n",
        turn.at,
        recall::timestamp(turn.at)
    ))
}

/// What one anchored turn may contribute.
///
/// A single turn can be a pasted file, and one of those inside the anchor would
/// spend the whole budget on itself and force a re-anchor on the next turn. The
/// same ceiling [`crate::recall`] puts on a recalled turn, for the same reason.
pub const MAX_ANCHORED_TURN_BYTES: usize = 8 * 1024;

/// Where the cached transcript begins, given the whole of it.
///
/// A pure function of `turns`, deliberately: see the module header on why a
/// remembered epoch would be a disagreement between frontends rather than a
/// saving.
///
/// Walks forward, accumulating rendered cost. While the block fits `budget` the
/// epoch does not move — that is the cache hit, and it is the common case.
/// When it does not fit, the epoch jumps to leave `budget / 2` behind, so the
/// next jump is half a budget away instead of one turn away.
#[must_use]
pub fn epoch_start(turns: &[Turn], budget: usize) -> usize {
    let budget = budget.max(1);
    let limit = (budget / 2).min(MAX_ANCHORED_TURN_BYTES);
    let mut start = 0usize;
    let mut bytes = 0usize;
    for (index, turn) in turns.iter().enumerate() {
        let spent = cost(index, turn, limit);
        if spent == 0 {
            continue;
        }
        bytes = bytes.saturating_add(spent);
        if bytes <= budget {
            continue;
        }
        // Re-anchor. The newest turn is always kept whole even when it alone
        // exceeds the half-budget: an epoch that can begin after the thing just
        // said is an epoch with no conversation in it, and the per-turn ceiling
        // above is the bound that actually protects the block.
        let keep = budget / 2;
        let mut kept = spent;
        start = index;
        for (earlier, turn) in turns[..index].iter().enumerate().rev() {
            let spent = cost(earlier, turn, limit);
            if spent == 0 {
                continue;
            }
            if kept.saturating_add(spent) > keep {
                break;
            }
            kept = kept.saturating_add(spent);
            start = earlier;
        }
        bytes = kept;
    }
    start
}

/// Split one conversational turn into what the provider may cache and what it
/// may not.
///
/// `id` is the durable session, for the kept notes; `turns` is the transcript
/// as stored, oldest first; `question` is what was just said. `mode` is the
/// envelope's `MODE=` — `"chaos"` for a conversation, `"direct"` for a plain
/// completion — kept as a parameter rather than assumed so this stays the one
/// renderer for both, which is the whole reason [`crate::chat`] exists.
#[must_use]
pub fn tiered(id: &str, turns: &[Turn], question: &str, mode: &str) -> Tiered {
    tiered_within(id, turns, question, mode, anchor_bytes())
}

/// [`tiered`], against a named budget. Separate so a test can drive a re-anchor
/// without a 64 KiB fixture, and so an operator's override is applied in exactly
/// one place.
#[must_use]
pub fn tiered_within(
    id: &str,
    turns: &[Turn],
    question: &str,
    mode: &str,
    budget: usize,
) -> Tiered {
    tiered_within_store(
        crate::sessions::Store::default_store().dir(),
        id,
        turns,
        question,
        mode,
        budget,
    )
}

/// [`tiered_within`], reading kept notes from a named session store — for a
/// host that keeps its conversation somewhere other than the default store.
#[must_use]
pub fn tiered_within_store(
    dir: &std::path::Path,
    id: &str,
    turns: &[Turn],
    question: &str,
    mode: &str,
    budget: usize,
) -> Tiered {
    tiered_within_store_query(dir, id, turns, question, question, mode, budget)
}

/// Render a live request with a separate retrieval query. Hosts carrying a
/// world snapshot beside the user's words should search with the user's words.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn tiered_within_store_query(
    dir: &std::path::Path,
    id: &str,
    turns: &[Turn],
    question: &str,
    query: &str,
    mode: &str,
    budget: usize,
) -> Tiered {
    tiered_at(
        dir,
        id,
        turns,
        question,
        query,
        mode,
        budget,
        recall::seconds_now(),
    )
}

/// [`tiered_within_store_query`] against a stated clock, which resolves
/// relative time in the query and stamps `NOW=`.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn tiered_at(
    dir: &std::path::Path,
    id: &str,
    turns: &[Turn],
    question: &str,
    query: &str,
    mode: &str,
    budget: usize,
    now: u64,
) -> Tiered {
    tiered_with(dir, id, turns, question, query, mode, budget, now, true)
}

/// [`tiered_at`] with time-window retrieval optionally disabled, for paired
/// evaluation against the earlier lexical retrieval. Everything else,
/// including the clock used for ages and `NOW=`, is identical.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn tiered_with(
    dir: &std::path::Path,
    id: &str,
    turns: &[Turn],
    question: &str,
    query: &str,
    mode: &str,
    budget: usize,
    now: u64,
    time_windows: bool,
) -> Tiered {
    // Do not split a fitting conversation into recent excerpts plus retrieval
    // of that same text. Besides duplicating evidence, that churns the cached
    // prefix and can cost more tokens than the complete conversation.
    let mut complete = format!("KAOS_CHAT_DATA\nMODE={mode}\nCONVERSATION_FROM=#0\n\n");
    let trace_budget = if turns.iter().any(|turn| !turn.trace.trim().is_empty()) {
        (budget / 4).min(4096)
    } else {
        0
    };
    let full_limit = budget.saturating_sub(256 + trace_budget);
    let mut fits = complete.len() <= full_limit;
    if fits {
        for (index, turn) in turns.iter().enumerate() {
            if let Some((role, text)) = recall::spoken(turn) {
                let header = format!(
                    "#{index} {role} at={} {}\n",
                    turn.at,
                    recall::timestamp(turn.at)
                );
                if complete
                    .len()
                    .saturating_add(header.len())
                    .saturating_add(text.len())
                    .saturating_add(2)
                    > full_limit
                {
                    fits = false;
                    break;
                }
                complete.push_str(&header);
                complete.push_str(&text);
                complete.push_str("\n\n");
            }
        }
    }
    // Explicit kept notes still need their established allocation and path.
    let notes = kept_notes(dir, id);
    if fits && notes.is_empty() {
        let evidence = recall::relevant_traces(turns, query, trace_budget);
        let marker = if mode == "chaos" {
            "INTENT_BYTES"
        } else {
            "QUESTION_BYTES"
        };
        return Tiered {
            live: format!(
                "NOW={}\n{evidence}HISTORY_BYTES={}\n{marker}={}\n{question}\n",
                now,
                complete.len(),
                question.len()
            ),
            anchored: complete,
            epoch: 0,
        };
    }
    let retrieval_budget = budget / 2;
    let memory_budget = (budget / 6).min(2048);
    let transcript_budget = budget.saturating_sub(memory_budget + retrieval_budget + 256);
    let epoch = if transcript_budget < 128 {
        turns.len()
    } else {
        epoch_start(turns, transcript_budget)
    };

    // ── tiers 0-1: the cache prefix ────────────────────────────────
    //
    // Nothing in here may depend on the clock, on a count, or on anything
    // outside `turns[epoch..]`. Every line below is a function of one turn.
    let mut anchored = format!("KAOS_CHAT_DATA\nMODE={mode}\nCONVERSATION_FROM=#{epoch}\n\n");
    // The digest changes only at a re-anchor, keeping the whole prefix stable
    // between compressions. It is extractive and costs no summarization call.
    anchored.push_str(&recall::digest(&turns[..epoch], memory_budget / 2));
    for (index, turn) in turns.iter().enumerate().skip(epoch) {
        if let Some(line) = render_turn_within(
            index,
            turn,
            (transcript_budget / 2).min(MAX_ANCHORED_TURN_BYTES),
        ) {
            anchored.push_str(&line);
        }
    }

    // ── tier 2: the index, the notes, and the clock ────────────────
    let mut live = format!("NOW={now}\n");
    // This block depends on the question; keep it outside the cached prefix.
    // Search the record, including middles clipped from recent turns — but not
    // the turns the cached prefix already carries whole: retrieving those
    // again would pay for their text twice on the uncached side of every
    // later turn. The exclusion set is a pure function of the same limit the
    // anchored block rendered with, so it moves exactly when the prefix does.
    let anchor_limit = (transcript_budget / 2).min(MAX_ANCHORED_TURN_BYTES);
    let hidden: Vec<usize> = turns
        .iter()
        .enumerate()
        .skip(epoch)
        .filter(|(_, turn)| {
            recall::spoken(turn).is_some_and(|(_, text)| {
                // The excerpt passes the text through untouched when it fits
                // the limit, so an equal-length is exactly "rendered whole".
                recall::conversation_excerpt(&text, anchor_limit).len() == text.len()
            })
        })
        .map(|(index, _)| index)
        .collect();
    live.push_str(&recall::relevant_with_hidden(
        turns,
        query,
        retrieval_budget,
        now,
        time_windows,
        &hidden,
    ));
    let forgotten = notes.len().saturating_sub(recall::MAX_KEPT_NOTES);
    let notes: Vec<Note> = notes.into_iter().skip(forgotten).collect();
    if !notes.is_empty() {
        // Notes are read whole or not at all: a head/tail split of the LIST
        // would hide the middle notes while keeping the oldest and newest,
        // exactly backwards for a channel whose purpose is to carry a
        // correction forward. The budget is the designed ceiling for a full
        // block (MAX_KEPT_NOTES × MAX_KEEP_BYTES + headers), so nothing is
        // lost in the ordinary case; a heavier block drops oldest first.
        live.push_str(&recall::render_kept_within(
            &notes,
            forgotten,
            now,
            memory_budget,
        ));
    }
    // With a store, the turns before the epoch are shown as their memdex
    // index: a key and a gist per turn, several times as many turns as cards
    // fit in the same bytes, each one `recall` away by key. Only the turns
    // since the last sync are indexed.
    let indexed = if epoch > 0 {
        recall::memdex_of(dir, id, turns)
    } else {
        None
    };
    if let Some(store) = indexed {
        let heading = |count| {
            format!(
                "EARLIER_TURNS={count} (before #{epoch}, not included above) — MEMORY INDEX: \
             `recall` with a key (m:…) or a #number fetches that turn in full; with \
             words it searches them all\n"
            )
        };
        let room = (retrieval_budget + memory_budget / 2)
            .saturating_sub(live.len() + heading(epoch).len());
        let (count, index) = recall::earlier_index(&store, epoch, room);
        live.push_str(&heading(count));
        live.push_str(&index);
    }
    let cards = if indexed_shown(&live) {
        Vec::new()
    } else {
        catalogue(&turns[..epoch])
    };
    if !indexed_shown(&live) && (!cards.is_empty() || epoch > 0) {
        let listed = cards.len();
        let folded = turns[..epoch]
            .iter()
            .filter(|turn| recall::spoken(turn).is_some())
            .count()
            .saturating_sub(listed);
        live.push_str(&format!(
            "EARLIER_TURNS={} (before #{epoch}, not included above; `recall` fetches any of \
             them in full)\n",
            listed + folded
        ));
        if folded > 0 {
            let boundary = cards.first().map_or(epoch, |card| card.index);
            live.push_str(&format!(
                "#0-#{} \u{00b7} {folded} older turns, not listed one by one \u{2014} `recall` \
                 with words searches them too\n",
                boundary.saturating_sub(1)
            ));
        }
        for card in &cards {
            let line = card.render(now);
            if live.len() + line.len() + 1 > retrieval_budget + memory_budget / 2 {
                break;
            }
            live.push_str(&line);
            live.push('\n');
        }
    }

    // ── tier 3: what was just said ─────────────────────────────────
    //
    // `INTENT_BYTES=`/`QUESTION_BYTES=` stays immediately above the message,
    // which is the contract `crate::chaos::latest_message` reads by. It reads
    // the LAST occurrence, so moving the counters below the transcript — which
    // is what made the transcript cacheable — leaves that read exact.
    let marker = if mode == "chaos" {
        "INTENT_BYTES"
    } else {
        "QUESTION_BYTES"
    };
    live.push_str(&format!("HISTORY_BYTES={}\n", anchored.len()));
    live.push_str(&format!("{marker}={}\n{question}\n", question.len()));

    Tiered {
        anchored,
        live,
        epoch,
    }
}

/// The turns before the epoch, as index cards, newest first kept.
///
/// The same bound and the same reasoning as [`crate::recall::window`]'s: the
/// recent past is the part a follow-up is most often about and the part whose
/// opening words are still enough to recognise; the deep past is reached by
/// searching for what it was about.
fn catalogue(before: &[Turn]) -> Vec<Card> {
    let mut cards = recall::cards(before);
    let folded = cards.len().saturating_sub(recall::MAX_CATALOGUE_CARDS);
    cards.drain(..folded);
    cards
}

/// Whether the memdex index already stands in for the catalogue.
fn indexed_shown(live: &str) -> bool {
    live.contains("MEMORY INDEX: `recall`")
}

/// This conversation's kept notes, or none when there is no store to read.
fn kept_notes(dir: &std::path::Path, id: &str) -> Vec<Note> {
    if id.trim().is_empty() {
        return Vec::new();
    }
    recall::kept(dir, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::Role;

    #[test]
    fn fitting_chat_retrieves_hidden_tool_evidence_without_rewriting_its_anchor() {
        let mut turns = vec![said(
            Role::Model,
            "Checked the configuration.",
            1_700_000_000,
        )];
        turns[0].trace = format!(
            "{}\natlas_retry_limit = 37\n{}",
            "unrelated\n".repeat(2000),
            "padding\n".repeat(2000)
        );
        let question = "What was atlas_retry_limit?";
        for budget in [2048, 8192, 32768] {
            let prompt = tiered_within("", &turns, question, "direct", budget);
            assert_eq!(prompt.epoch, 0);
            assert!(
                prompt.live.contains("atlas_retry_limit = 37"),
                "{}",
                prompt.live
            );
            assert!(prompt.live.contains("#0"));
            assert!(prompt.bytes() <= budget + question.len() + 512);
            let other = tiered_within("", &turns, "Tell me about zebras", "direct", budget);
            assert_eq!(prompt.anchored, other.anchored);
            assert!(!other.live.contains("atlas_retry_limit = 37"));
        }
        assert!(turns[0].trace.len() > 30000, "the archive stays complete");
    }

    /// A turn the cached prefix renders whole must be excluded from retrieval
    /// (its prose would otherwise be paid for twice on the uncached side of
    /// every later turn), while a clipped neighbour stays searchable — its
    /// clipped-out middles are the very thing retrieval exists to reach.
    #[test]
    fn whole_anchored_turns_are_carried_once_and_never_retrieved_again() {
        let fitting = "Atlas retry cap sits at 37 for production.".repeat(4);
        let mut turns = vec![said(Role::User, &fitting, 1_700_000_000)];
        turns.push(said(
            Role::Model,
            &format!("Checked. {}", "routine\n".repeat(2000)),
            1_700_000_100,
        ));
        turns[1].trace = "exit 0\natlas_retry_limit = 37".to_string();
        let prompt = tiered_within("", &turns, "What is the atlas retry cap?", "direct", 4096);
        assert_eq!(prompt.epoch, 0, "both turns sit above the epoch");
        // The fitting turn is carried whole in the cached prefix…
        assert!(prompt.anchored.contains("Atlas retry cap sits at 37"));
        // …so retrieval must not carry its prose a second time.
        assert_eq!(
            prompt.live.matches("Atlas retry cap sits").count(),
            0,
            "whole-anchored prose was retrieved again: {}",
            prompt.live
        );
        // Its trace is nowhere in the prefix and stays reachable…
        assert!(
            prompt.live.contains("atlas_retry_limit = 37"),
            "{}",
            prompt.live
        );
        // …and the clipped neighbour's line shows the cut, never silence.
        assert!(
            prompt
                .anchored
                .contains("[… middle of turn omitted; recall can search it …]"),
            "clipped turns mark the cut"
        );
        assert!(prompt.bytes() <= 4096 + 512, "{}", prompt.bytes());
    }

    #[test]
    fn fitting_history_is_kept_once_without_retrieval_or_symbol_overhead() {
        let text = "Unique mathematical constraint ".repeat(350);
        let turns = vec![said(Role::User, &text, 1_700_000_000)];
        let projected = tiered_within("", &turns, "Which constraint?", "direct", 16 * 1024);
        assert_eq!(projected.epoch, 0);
        assert!(projected.anchored.contains(text.trim()));
        assert!(!projected.live.contains("Unique mathematical constraint"));
        assert!(!projected.joined().contains("SYMBOLS"));
        assert!(projected.bytes() < 16 * 1024);
        let overflow = tiered_within("", &turns, "Which constraint?", "direct", 1024);
        assert!(overflow.bytes() <= 1024 + 512);
    }

    #[test]
    fn thousands_of_turns_compress_without_losing_the_archive_or_current_request() {
        let mut turns = conversation(4_000, 500);
        turns[0].text = "Never deploy to production; always use staging.".into();
        let original = turns[1500].text.clone();
        let question = "Now inspect the latest failure: 日本語 🦀";
        for budget in [512, 2048, 4096, 16 * 1024] {
            let prompt = tiered_within("", &turns, question, "direct", budget);
            assert!(
                prompt.bytes() <= budget + question.len() + 512,
                "{} > {budget}",
                prompt.bytes()
            );
            assert!(prompt.joined().ends_with(&format!("{question}\n")));
            assert!(prompt.epoch > 0);
        }
        let prompt = tiered_within("", &turns, question, "direct", 16 * 1024);
        assert!(prompt.anchored.contains("Never deploy to production"));
        assert_eq!(turns[1500].text, original);
        let mut session = crate::sessions::Session::new("sim", ".");
        session.turns = turns;
        assert!(crate::recall::recall(Some(&session), "", &[1500], 1).contains(&original));
    }

    fn said(role: Role, text: &str, at: u64) -> Turn {
        Turn {
            role,
            text: text.to_string(),
            trace: String::new(),
            at,
            took: 0,
        }
    }

    /// A conversation of `turns` exchanges, each about `bytes` of text.
    fn conversation(turns: usize, bytes: usize) -> Vec<Turn> {
        (0..turns)
            .map(|n| {
                let role = if n % 2 == 0 { Role::User } else { Role::Model };
                said(
                    role,
                    &format!("turn {n}: {}", "x".repeat(bytes)),
                    1_000 + n as u64,
                )
            })
            .collect()
    }

    /// The property the whole module exists for.
    ///
    /// Not "the block is similar" or "the block starts the same way" — a cache
    /// matches bytes, so the test matches bytes. Turn *n*'s anchored block must
    /// be a literal prefix of turn *n+1*'s for every turn inside an epoch, or
    /// the saving is imaginary and the bigger prompt is a pure loss.
    #[test]
    fn the_anchor_is_a_byte_exact_prefix_of_the_next_turns() {
        let turns = conversation(40, 200);
        let budget = 64 * 1024; // Far above the whole conversation: one epoch.
        let mut misses = 0;
        for n in 1..turns.len() {
            let before = tiered_within("", &turns[..n], "q", "chaos", budget);
            let after = tiered_within("", &turns[..n + 1], "q", "chaos", budget);
            assert_eq!(before.epoch, after.epoch, "the epoch moved inside a budget");
            if !after.anchored.starts_with(&before.anchored) {
                misses += 1;
            }
        }
        assert_eq!(misses, 0, "{misses} turns would have missed the cache");
    }

    /// The same property across a re-anchor, which is where it is allowed to
    /// fail — but only there, and only rarely.
    ///
    /// This is the test that would have caught the obvious implementation. A
    /// "start at the oldest turn that still fits" rule passes every test about
    /// budgets and produces a cache miss on EVERY turn once the budget is full,
    /// which is the one outcome that makes the feature worse than not having it.
    #[test]
    fn re_anchoring_is_rare_rather_than_every_turn() {
        let turns = conversation(200, 400);
        let budget = 8 * 1024;
        let mut epochs = Vec::new();
        for n in 1..=turns.len() {
            let epoch = epoch_start(&turns[..n], budget);
            if epochs.last() != Some(&epoch) {
                epochs.push(epoch);
            }
        }
        let anchors = epochs.len().saturating_sub(1);
        // The block holds ~20 turns at this size, and half of it is released on
        // each jump, so ~10 turns of conversation are bought per re-anchor.
        assert!(
            anchors < turns.len() / 5,
            "{anchors} re-anchors over {} turns is a miss on nearly every turn",
            turns.len()
        );
        assert!(
            anchors > 0,
            "the budget was never reached; test asserts nothing"
        );
    }

    /// The block never exceeds the budget it was given.
    #[test]
    fn the_anchor_stays_inside_its_budget() {
        let turns = conversation(200, 400);
        let budget = 8 * 1024;
        for n in 1..=turns.len() {
            let tiers = tiered_within("", &turns[..n], "q", "chaos", budget);
            // The header and the final turn are the two things the budget
            // cannot refuse; everything else is bounded by it.
            let header = tiers.anchored.find("\n\n").map_or(0, |at| at + 2);
            assert!(
                tiers.anchored.len() - header <= budget + MAX_ANCHORED_TURN_BYTES,
                "turn {n}: {} bytes over a {budget} budget",
                tiers.anchored.len()
            );
        }
    }

    /// What the change is FOR, as arithmetic rather than as a claim.
    ///
    /// Both readings are simulated over the same two-hundred-turn conversation
    /// at published cache prices — a cache read is a tenth of an input token, a
    /// cache write is 1.25 of one — and the anchor has to come out cheaper per
    /// turn while reserving room for query-specific evidence. If a future change
    /// to the sizes makes it more expensive, this fails and says by how much.
    #[test]
    fn the_anchor_is_cheaper_per_turn_than_the_window_it_replaces() {
        let turns = conversation(200, 400);
        let window = crate::recall::DEFAULT_WINDOW_BYTES;
        let anchor = DEFAULT_ANCHOR_BYTES;

        // The window: everything it carries is bought at full price, every turn.
        let mut window_cost = 0f64;
        let mut window_seen = 0usize;
        for n in 1..=turns.len() {
            let carried = crate::recall::window(&turns[..n], window)
                .verbatim
                .iter()
                .map(|(role, text)| role.len() + text.len())
                .sum::<usize>();
            window_cost += carried as f64;
            window_seen += carried;
        }

        // The anchor: the bytes that survive from the previous turn are read
        // from the cache, the rest is written into it.
        let mut anchor_cost = 0f64;
        let mut anchor_seen = 0usize;
        let mut previous = String::new();
        for n in 1..=turns.len() {
            let block = tiered_within("", &turns[..n], "q", "chaos", anchor).anchored;
            let hit = if block.starts_with(&previous) {
                previous.len()
            } else {
                0
            };
            anchor_cost += hit as f64 * 0.1 + (block.len() - hit) as f64 * 1.25;
            anchor_seen += block.len();
            previous = block;
        }

        eprintln!(
            "MEASURED window={window_cost:.0} anchor={anchor_cost:.0}              ratio={:.3} window_seen={window_seen} anchor_seen={anchor_seen} ratio={:.2}",
            anchor_cost / window_cost,
            anchor_seen as f64 / window_seen as f64,
        );
        assert!(
            anchor_cost < window_cost,
            "the anchor cost {anchor_cost:.0} against the window's {window_cost:.0}"
        );
    }

    /// The counters moved below the transcript to make it cacheable. The one
    /// reader that depends on their position must still find the turn.
    #[test]
    fn the_latest_message_is_still_readable_from_the_joined_envelope() {
        let turns = conversation(6, 100);
        let tiers = tiered_within("", &turns, "how many in total?", "chaos", 64 * 1024);
        let joined = tiers.joined();
        assert!(joined.trim_end().ends_with("how many in total?"));
        assert!(joined.contains("INTENT_BYTES=18\n"));
        // Nothing that changes per render may appear in the cached half.
        assert!(!tiers.anchored.contains("NOW="));
        assert!(!tiers.anchored.contains("HISTORY_BYTES="));
        assert!(!tiers.anchored.contains(" ago"));
    }

    /// An empty conversation is a first turn, not an error.
    #[test]
    fn a_first_turn_anchors_at_nothing_and_still_renders() {
        let tiers = tiered_within("", &[], "hello", "chaos", 64 * 1024);
        assert_eq!(tiers.epoch, 0);
        assert!(!tiers.live.contains("EARLIER_TURNS="));
        assert!(tiers.joined().ends_with("hello\n"));
    }
    #[test]
    fn audit_cached_turn_keeps_its_opening_constraint() {
        let turn = said(
            Role::User,
            &format!(
                "Use staging only.\n{}\nReview deployment.",
                "reference ".repeat(2000)
            ),
            1000,
        );
        let rendered = render_turn(0, &turn).unwrap();
        assert!(rendered.contains("Use staging only."));
        assert!(rendered.contains("Review deployment."));
        assert!(rendered.len() < MAX_ANCHORED_TURN_BYTES + 128);
    }

    /// With a store, the turns behind the epoch are a memdex index — keys and
    /// gists, far more turns than cards in the same bytes — every one fetched
    /// whole by key, and a later turn indexes only what it added.
    #[test]
    fn earlier_turns_are_an_index_of_keys_that_recall_fetches_whole() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-tiers-memdex-{}-{}",
            std::process::id(),
            crate::recall::seconds_now()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let mut turns = conversation(600, 400);
        turns[3].text = format!("The vault code is 7741-alpha.\n{}", "x ".repeat(300));
        let prompt = tiered_within_store(&dir, "long", &turns, "What next?", "direct", 16 * 1024);
        assert!(prompt.epoch > 3, "{}", prompt.epoch);
        assert!(prompt.live.contains("MEMORY INDEX"), "{}", prompt.live);
        let keys = crate::memdex::keys_in(&prompt.live);
        assert!(
            keys.len() > recall::MAX_CATALOGUE_CARDS * 2,
            "{}",
            keys.len()
        );
        assert!(prompt.bytes() <= 16 * 1024 + 512, "{}", prompt.bytes());

        let store = recall::memdex_of(&dir, "long", &turns).unwrap();
        let vault = store.search("vault code", 1).remove(0).0;
        let memory = recall::Memory::new(&dir, "long");
        let fetched = memory.recall(&store.short(vault.key), &[], 1);
        assert!(fetched.contains("7741-alpha"), "{fetched}");
        assert!(fetched.contains("x x x x"), "fetched whole: {fetched}");

        // One more exchange: only it is indexed.
        let before = std::fs::metadata(dir.join("memdex/long/table"))
            .unwrap()
            .len();
        turns.push(said(Role::User, "and one more question", 1_790_000_000));
        let _ = tiered_within_store(&dir, "long", &turns, "Again?", "direct", 16 * 1024);
        let grew = std::fs::metadata(dir.join("memdex/long/table"))
            .unwrap()
            .len()
            - before;
        assert!(
            grew < 256,
            "indexed only the new turn, not the past: {grew}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
