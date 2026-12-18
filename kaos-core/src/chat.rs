//! Shared prompt contracts for every Kaos conversation.
//!
//! A chat is not only a string sent to a provider. It needs a stable language
//! reference, a way to carry prior turns, and—when discussing execution—a
//! complete run snapshot. Keeping those rules here prevents the terminal,
//! visual editor, sigil supervisor, and run chat from slowly developing
//! incompatible prompt dialects.

use std::fmt::Write as _;
use std::sync::OnceLock;

/// The auditable Rebis authoring and testing reference available to explicit
/// documentation tooling. It is never automatically appended to a provider
/// prompt or a Rebis node.
pub const REBIS_AUTHORING_GUIDE: &str = include_str!("../../docs/REBIS_CHAT_CONTEXT.md");
/// Compatibility constant retained for downstream callers. Rebis authoring
/// doctrine is intentionally not injected into ordinary Kaos calls; the Rebis
/// runtime supplies it exclusively to the `><` source-generation form.
pub const REBIS_AGENT_SEED: &str = "";
/// The hard ceiling on a rendered history block, whatever produced it.
///
/// It used to be the working window as well: every surface handed the model the
/// newest quarter-megabyte of transcript on every turn. That is now
/// [`crate::recall::window_bytes`]'s job and a much smaller number — the newest
/// turns go in verbatim, everything older goes in as an index the `recall` tool
/// fetches from, and a long conversation stops paying for its whole past on
/// every turn.
///
/// This remains as the envelope's own bound, because [`ChatContext::render_chat`]
/// takes history from a CALLER and a caller can be wrong. Durable sessions still
/// retain every turn; only what one request carries is bounded.
pub const MAX_CHAT_HISTORY_BYTES: usize = 256 * 1024;

/// Configured work budget for each outer structural context operation. The
/// same setting applies to explicit Rebis runs and chat harnesses; zero
/// disables traversal, while absent or invalid values use the language default.
#[must_use]
pub fn context_visit_limit() -> usize {
    crate::config::setting("KAOS_REBIS_MAX_CONTEXT_VISITS")
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(rebis_lang::MAX_CONTEXT_VISITS)
}

/// The mark a stopped turn carries, so history can tell it from an answer.
pub const STOPPED_MARK: &str = "\u{25a0} stopped";

/// What a turn that produced nothing is recorded as. It is a note to the
/// reader, not something the model said, so it never re-enters a prompt.
pub const EMPTY_TURN_NOTICE: &str = "(the task ended without output)";

/// The full Rebis reference, from the `rebis-lang` crate this build links.
///
/// It used to be read live from a directory named by `KAOS_REBIS_DOCS`, which
/// had three failures with one cause. It was a path per machine. Unset — the
/// default — the toggle silently did nothing, so a chat asked to write Rebis
/// went looking for the source instead of being handed the reference. And a
/// checkout is whatever revision happens to be sitting there, so the text could
/// describe operators the linked parser does not have.
///
/// The reference now travels with the dependency: `rebis_lang::reference`
/// compiles it in, so it arrives without configuration and is pinned to the
/// same revision as the parser that implements it. Both ship in the bundled
/// `vendor/rebis-lang` package, so no separately configured documentation
/// checkout can drift from the language actually linked by the host.
///
/// Assembled once per process. It is on the order of a hundred kilobytes, and
/// joining it on every chat turn would be paying repeatedly for a value that
/// cannot change while the process runs.
fn rebis_library() -> &'static str {
    static JOINED: OnceLock<String> = OnceLock::new();
    JOINED.get_or_init(rebis_lang::reference::joined).as_str()
}

/// What a stored model turn contributes to the history sent to a model —
/// `None` when it contributes nothing.
///
/// A saved conversation keeps everything, including turns that are the HOST
/// speaking rather than the model: a provider failure, or a turn the reader
/// stopped. Those belong on screen — they are what happened — but sending them
/// back is a mistake with teeth. Each failed turn is stored, re-sent, and
/// re-fails, so a conversation that hits one error carries every error it has
/// ever hit into the next prompt: the history grows with text nobody wrote,
/// crowding out the real conversation and teaching the model that transcripts
/// contain error messages. Seen in the wild as a chat whose whole context had
/// become `ASSISTANT: chat error: oracle failure: …` repeated.
///
/// So an error turn is dropped, and a stopped turn keeps the part the model
/// actually wrote with the host's mark cut off the end.
#[must_use]
pub fn model_turn_for_history(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.starts_with("chat error:")
        || trimmed.starts_with("oracle failure:")
        || trimmed == EMPTY_TURN_NOTICE
    {
        return None;
    }
    let said = match trimmed.find(STOPPED_MARK) {
        Some(at) => trimmed[..at].trim_end(),
        None => trimmed,
    };
    (!said.is_empty()).then(|| said.to_string())
}

/// Whether a delivered turn is a FAILURE that asking again could fix.
///
/// The same three shapes [`model_turn_for_history`] refuses to carry forward,
/// which is not a coincidence: a turn not worth remembering is a turn that did
/// not happen, and a turn that did not happen is one worth asking again.
///
/// A STOPPED turn is not one of them, whatever else it says. Somebody pressed
/// stop; re-asking would be the host overruling them, and it is the one failure
/// mode a self-healing stance must not have — a conversation you cannot get out
/// of. The provider's own transient ladder has already run by the time a `chat
/// error:` reaches a caller, so this names a failure that survived it.
#[must_use]
pub fn turn_failed(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.contains(STOPPED_MARK) {
        return false;
    }
    trimmed.starts_with("chat error:")
        || trimmed.starts_with("oracle failure:")
        || trimmed == EMPTY_TURN_NOTICE
}

/// Render the host data envelope available to one Rebis node.
///
/// Rebis already carries structural context through `+`, arrows, mediators,
/// ports, and the record. This envelope carries the immutable run facts that
/// are outside the language value itself — scope, selected model, workspace,
/// directive metadata, and attachment metadata — so every provider-backed agent
/// knows where it is running. It is data, not a system instruction: the actual
/// node prompt remains a separate, length-delimited field at the end.
///
/// # What only a generator gets
///
/// The program's own source and the initial record used to go to EVERY node,
/// and they should not. Two reasons, and the second is the one that matters.
///
/// It is repetition. A node is usually a tool agent being told to run a command
/// and report what it printed, and it was handed the whole program first — for
/// a program of seven kilobytes over thirty calls a round, two hundred
/// kilobytes of identical prefix that no node asked for and most cannot use.
///
/// And it takes a decision away from the program. Rebis HAS a form for a node
/// that wants the source: `<>` puts it in the prompt where the author put it,
/// and `?` recalls from the record. A host that injects both regardless makes
/// those forms redundant and makes the language's cost model a fiction — the
/// page says one prompt and the wire carries the program.
///
/// So they go to the one call that is genuinely working FROM them: `><`, whose
/// answer is parsed as Rebis and executed. `rebis_lang::generates_source` names
/// that call by recognising the runtime's own mark, so this is exact rather
/// than a guess about what a prompt looks like.
///
/// The keys stay in the envelope either way, at zero bytes when withheld. A
/// reader parsing it sees a field deliberately empty rather than an envelope
/// that changes shape depending on which node it came from.
#[derive(Clone, Copy, Debug)]
pub struct RebisAgentContext<'a> {
    pub source: &'a str,
    pub record: &'a str,
    pub scope: &'a str,
    pub model: &'a str,
    pub workspace: &'a str,
    pub directive: Option<&'a str>,
    pub attachments: &'a [(&'a str, &'a str)],
    pub node_prompt: &'a str,
}

impl RebisAgentContext<'_> {
    /// Whether this node is the `><` form, and so the one that works from the
    /// program's source rather than merely inside it.
    #[must_use]
    fn generating(&self) -> bool {
        rebis_lang::generates_source(self.node_prompt)
    }
}

#[must_use]
pub fn render_rebis_agent_context(context: RebisAgentContext<'_>) -> String {
    let mut rendered = render_rebis_agent_context_prefix(context);
    append_context_field(&mut rendered, "NODE_PROMPT", context.node_prompt);
    rendered
}

/// Render a cache-tiered Rebis node envelope around a chat prompt.
///
/// `data` must be the exact chat envelope embedded in `context.node_prompt`.
/// The current Rebis stage often surrounds it with a lead, an `INPUT:` result,
/// or both. Replacing that whole node prompt with the chat history would lose
/// the stage instruction — notably a triage or a repair request — and make a
/// cache hit answer a different question. We instead move only the known chat
/// data into its append-only transport tier and preserve the surrounding node
/// text as distinct fields after it.
///
/// The cache envelope is version 3. Its stable chat block deliberately has its
/// boundary *after* the block: a changing byte count before it would make a
/// prefix cache miss before a provider reached one byte of history. Version 2
/// remains the normal, length-delimited node envelope used by every non-tiered
/// call.
///
/// Returns `None` when the exact data is not embedded exactly once. That is a
/// semantic safety boundary, not an optimisation miss: ordinary rendering is
/// preferable to guessing which part of an arbitrary Rebis prompt is chat.
#[must_use]
pub fn tier_rebis_agent_context(
    context: RebisAgentContext<'_>,
    prompt: &crate::tiers::Tiered,
) -> Option<crate::tiers::Tiered> {
    tier_rebis_agent_context_with_data(context, prompt, &prompt.joined())
}

/// [`tier_rebis_agent_context`] with the exact source envelope made explicit.
///
/// The public convenience above is useful for callers that already fire a
/// tiered prompt verbatim. A Rebis harness wraps its envelope in per-stage
/// text, so it passes the original pre-tiered `data` here instead.
#[must_use]
pub fn tier_rebis_agent_context_with_data(
    context: RebisAgentContext<'_>,
    prompt: &crate::tiers::Tiered,
    data: &str,
) -> Option<crate::tiers::Tiered> {
    if data.is_empty() {
        return None;
    }
    let (before, after) = context.node_prompt.split_once(data)?;
    // Two exact copies make the location ambiguous. Do not select one based on
    // position: a repeated user payload is data, not proof of which occurrence
    // the harness intended to carry.
    if after.contains(data) {
        return None;
    }

    let mut anchored = render_rebis_agent_context_prefix_at(context, 3);
    // Keep the stage lead where it was in the original node prompt. It is
    // normally constant for the same harness firing across chat turns, so it
    // can join the cache key without moving an instruction behind its data.
    let _ = writeln!(anchored, "NODE_PROMPT_PREFIX_BYTES={}", before.len());
    anchored.push_str(before);
    anchored.push_str("NODE_CHAT_CONTEXT_ANCHORED\n");
    anchored.push_str(&prompt.anchored);

    // Everything below the anchor is per firing and may change. The original
    // node text is present byte-for-byte, divided only where the chat data
    // stood; no lead, input result, or task suffix is discarded for a cache.
    let live = format!(
        "NODE_CHAT_CONTEXT_LIVE\n{}NODE_PROMPT_SUFFIX_BYTES={}\n{}",
        prompt.live,
        after.len(),
        after,
    );
    Some(crate::tiers::Tiered {
        anchored,
        live,
        epoch: prompt.epoch,
    })
}

/// The immutable leading fields of a Rebis node envelope.
///
/// Kept separate from [`render_rebis_agent_context`] because cache-aware
/// providers need an append-only boundary immediately before the node prompt.
/// Every normal caller still uses the complete renderer above.
fn render_rebis_agent_context_prefix(context: RebisAgentContext<'_>) -> String {
    render_rebis_agent_context_prefix_at(context, 2)
}

/// Render the leading node facts at one declared envelope version.
fn render_rebis_agent_context_prefix_at(context: RebisAgentContext<'_>, version: u8) -> String {
    // VERSION 2: `PROGRAM` and `INITIAL_RECORD` are present for a `><`
    // generation and empty for every other node. See the type's documentation
    // for why, and `rebis_lang::generates_source` for how the two are told
    // apart.
    let mut rendered = format!("KAOS_REBIS_AGENT_CONTEXT\nVERSION={version}\n");
    append_context_field(&mut rendered, "SCOPE", context.scope);
    append_context_field(&mut rendered, "MODEL", context.model);
    append_context_field(&mut rendered, "WORKSPACE", context.workspace);
    let generating = context.generating();
    append_context_field(
        &mut rendered,
        "PROGRAM",
        if generating { context.source } else { "" },
    );
    append_context_field(
        &mut rendered,
        "INITIAL_RECORD",
        if generating { context.record } else { "" },
    );
    append_context_field(
        &mut rendered,
        "SUPERVISOR_DIRECTIVE",
        context.directive.unwrap_or(""),
    );
    let _ = writeln!(rendered, "ATTACHMENT_COUNT={}", context.attachments.len());
    for (index, (name, media_type)) in context.attachments.iter().enumerate() {
        append_context_field(&mut rendered, &format!("ATTACHMENT_{index}_NAME"), name);
        append_context_field(
            &mut rendered,
            &format!("ATTACHMENT_{index}_MEDIA_TYPE"),
            media_type,
        );
    }
    rendered
}

fn append_context_field(rendered: &mut String, name: &str, value: &str) {
    let _ = writeln!(rendered, "{name}_BYTES={}", value.len());
    rendered.push_str(value);
    rendered.push('\n');
}

/// The shared context handle used by terminal, visual, supervisory, and
/// reusable agent chats. It is deliberately a zero-sized capability marker:
/// the host must not inject documentation or instructions into a user's data.
#[derive(Clone, Copy, Debug, Default)]
pub struct ChatContext;

impl ChatContext {
    /// The standard Kaos context, backed by the checked-in Rebis guide.
    #[must_use]
    pub const fn rebis() -> Self {
        Self
    }

    /// The checked-in reference for callers that explicitly render help.
    #[must_use]
    pub const fn guide(self) -> &'static str {
        REBIS_AUTHORING_GUIDE
    }

    /// Preserve the provider's system contract exactly.
    ///
    /// This method remains as a compatibility seam for frontends that share a
    /// context object, but it does not augment the contract. Rebis knowledge is
    /// supplied by actual Rebis source or explicit user input, never hidden
    /// prompt text.
    #[must_use]
    pub fn augment_system(self, system: &str) -> String {
        system.to_string()
    }

    /// Add the full Rebis reference to the system contract, when a caller has
    /// asked for it and there is one to add.
    ///
    /// Separate from [`ChatContext::augment_system`] so a host that has no
    /// library, or does not want a conversation reading one, keeps the
    /// reading-only contract by construction rather than by remembering to
    /// strip something. Granting the capability is a call the host makes —
    /// concretely, `KAOS_REBIS_KNOWLEDGE` being on, which a person sets
    /// explicitly (a persisted default, or a per-conversation toggle in the
    /// visual chat pane), never a host default.
    ///
    /// The toggle being off degrades to [`ChatContext::augment_system`]; that
    /// is the ordinary case. There is no longer a second way to fail: the
    /// reference is compiled into the `rebis-lang` this build links, so a
    /// toggle that is on always has something to attach. It previously
    /// depended on `KAOS_REBIS_DOCS` naming a checkout, and unset — the
    /// default — turning the toggle on did nothing at all.
    ///
    /// The addition carries an explicit `REBIS_KNOWLEDGE_BYTES=` boundary,
    /// the same shape [`ChatContext::render_chat`] already marks history and
    /// question with, so what was added is exactly as inspectable as
    /// everything else in the envelope rather than an unmarked splice.
    #[must_use]
    pub fn augment_system_with_library(self, system: &str) -> String {
        if !crate::config::enabled("KAOS_REBIS_KNOWLEDGE") {
            return self.augment_system(system);
        }
        let library = rebis_library();
        let system = self.augment_system(system);
        format!(
            "{system}\n\nREBIS_KNOWLEDGE_BYTES={}\n{library}",
            library.len()
        )
    }

    /// Render an ordinary conversation turn.
    ///
    /// This is a data envelope, not an instruction envelope. Length fields make
    /// the boundary inspectable and keep user/model history from becoming a
    /// host-authored directive.
    #[must_use]
    pub fn render_chat(self, history: &str, question: &str) -> String {
        let history = crate::symbolic_context::project(
            "chat-history",
            history,
            question,
            crate::recall::window_bytes().min(MAX_CHAT_HISTORY_BYTES),
        );
        format!(
            "KAOS_CHAT_DATA\nMODE=direct\nHISTORY_BYTES={}\n{}\nQUESTION_BYTES={}\n{}\n",
            history.len(),
            if history.trim().is_empty() {
                "(first turn)"
            } else {
                history.as_str()
            },
            question.len(),
            question
        )
    }

    /// Render the same data boundary with a mode marker for the actual Rebis
    /// composer. The composer itself is built by [`crate::chaos::composition_source`].
    #[must_use]
    pub fn augment_system_for_chaos(self, system: &str) -> String {
        self.augment_system(system)
    }

    /// Render a conversation turn that is to be answered with a program.
    ///
    /// The history and intent remain data. No host-authored natural-language
    /// composer contract is smuggled into the request.
    #[must_use]
    pub fn render_chaos_chat(self, history: &str, question: &str) -> String {
        let history = crate::symbolic_context::project(
            "chat-history",
            history,
            question,
            crate::recall::window_bytes().min(MAX_CHAT_HISTORY_BYTES),
        );
        format!(
            "KAOS_CHAT_DATA\nMODE=chaos\nHISTORY_BYTES={}\n{}\nINTENT_BYTES={}\n{}\n",
            history.len(),
            if history.trim().is_empty() {
                "(first turn)"
            } else {
                history.as_str()
            },
            question.len(),
            question
        )
    }

    /// One conversational turn, as every chat surface renders it.
    ///
    /// This used to take a `chaos: bool` and pick between two renderings. It
    /// no longer does, because **a conversation has one mode**. The terminal
    /// app had already been passing `true` unconditionally; the CLI was the
    /// last surface still choosing, and it chose with a process-global
    /// environment variable that a conversation has no way to mean.
    ///
    /// The stance was worth having while it was a hypothesis. It was measured
    /// instead: composing a program for the turn resolved 4 of 6 SWE-bench
    /// instances against a direct answer's 1, and took an arithmetic suite
    /// from 11/20 to 19/20. A dial whose other setting is worse everywhere it
    /// was measured is not a choice a person should have to find.
    ///
    /// `KAOS_CHAOS` still governs the surfaces where direct remains a real
    /// choice — a queued Rebis run, a `/code` job — because those are not
    /// conversations and the trade there is different.
    #[must_use]
    pub fn render_conversation(self, history: &str, question: &str) -> String {
        self.render_chaos_chat(history, question)
    }

    /// Render a question about a live, paused, queued, or completed run.
    #[must_use]
    pub fn render_run(
        self,
        snapshot: &RunSnapshot<'_>,
        history: &[(String, String)],
        question: &str,
    ) -> String {
        render_run(snapshot, history, question)
    }
}

/// The default context handle used by frontends and agents.
pub const DEFAULT_CONTEXT: ChatContext = ChatContext::rebis();

/// Read only the byte-framed fields of a frontend prompt. Marker-looking text
/// inside history, source or the latest question is never treated as a header.
#[derive(Clone, Copy, Debug)]
pub struct ConversationData<'a> {
    pub mode: &'a str,
    pub history: &'a str,
    pub question: &'a str,
    pub snapshot: Option<&'a str>,
}

impl<'a> ConversationData<'a> {
    pub fn read(data: &'a str) -> Option<Self> {
        fn field<'a>(rest: &mut &'a str, name: &str) -> Option<&'a str> {
            let (header, body) = rest.split_once('\n')?;
            let len: usize = header.strip_prefix(name)?.parse().ok()?;
            let text = body.get(..len)?;
            *rest = body.get(len..)?.strip_prefix('\n')?;
            Some(text)
        }
        let (mut rest, mode, snapshot) =
            if let Some(rest) = data.strip_prefix("KAOS_CHAT_DATA\nMODE=") {
                let (mode, rest) = rest.split_once('\n')?;
                (rest, mode, None)
            } else {
                let mut rest = data.strip_prefix("KAOS_RUN_CHAT_DATA\n")?;
                let snapshot = field(&mut rest, "SNAPSHOT_BYTES=")?;
                (rest, "run", Some(snapshot))
            };
        let history = if let Some(tail) = rest.strip_prefix("HISTORY_BYTES=0\n(first turn)\n") {
            rest = tail;
            ""
        } else {
            field(&mut rest, "HISTORY_BYTES=")?
        };
        let marker = if rest.starts_with("INTENT_BYTES=") {
            "INTENT_BYTES="
        } else {
            "QUESTION_BYTES="
        };
        let question = field(&mut rest, marker)?;
        if !rest.is_empty() {
            return None;
        }
        Some(Self {
            mode,
            history,
            question,
            snapshot,
        })
    }

    /// Project historical context and retained run material. The current request
    /// stays exact; complete source material remains in the separate archive.
    pub fn within(&self, bytes: usize) -> String {
        if let Some(snapshot) = self.snapshot {
            let snapshot = crate::symbolic_context::project(
                "run-snapshot",
                snapshot,
                self.question,
                bytes / 2,
            );
            let history = crate::symbolic_context::project(
                "run-chat",
                self.history,
                self.question,
                bytes.saturating_sub(snapshot.len()),
            );
            format!("KAOS_RUN_CHAT_DATA\nSNAPSHOT_BYTES={}\n{snapshot}\nHISTORY_BYTES={}\n{history}\nQUESTION_BYTES={}\n{}\n",
                snapshot.len(), history.len(), self.question.len(), self.question)
        } else {
            let history = crate::symbolic_context::project(
                "chat-history",
                self.history,
                self.question,
                bytes,
            );
            let marker = if self.mode == "chaos" {
                "INTENT_BYTES"
            } else {
                "QUESTION_BYTES"
            };
            format!(
                "KAOS_CHAT_DATA\nMODE={}\nHISTORY_BYTES={}\n{history}\n{marker}={}\n{}\n",
                self.mode,
                history.len(),
                self.question.len(),
                self.question
            )
        }
    }
}

#[cfg(test)]
mod compression_tests {
    use super::*;

    #[test]
    fn compression_preserves_framing_and_current_text_even_with_fake_headers() {
        let question = "QUESTION_BYTES=300\nDo not change this 🦀";
        let history = format!(
            "opening constraint\n{}\nlatest decision",
            "old data ".repeat(5000)
        );
        for data in [
            DEFAULT_CONTEXT.render_conversation(&history, question),
            format!("KAOS_RUN_CHAT_DATA\nSNAPSHOT_BYTES=5\nrun 1\nHISTORY_BYTES={}\n{history}\nQUESTION_BYTES={}\n{question}\n", history.len(), question.len()),
        ] {
            let compact = ConversationData::read(&data).unwrap().within(1024);
            let decoded = ConversationData::read(&compact).unwrap();
            assert_eq!(decoded.question, question);
            assert!(decoded.history.len() <= 1024);
            assert!(decoded.history.contains("opening constraint"), "{}", decoded.history);
            assert!(decoded.history.contains("latest decision"), "{}", decoded.history);
        }
        assert!(
            ConversationData::read("KAOS_CHAT_DATA\nMODE=direct\nHISTORY_BYTES=999\nx\n").is_none()
        );
    }
}

/// The provider-independent facts about one retained Rebis evaluation.
/// Frontends own process handles and timers; this view owns the prompt shape.
#[derive(Clone, Copy, Debug)]
pub struct RunSnapshot<'a> {
    pub id: u64,
    pub state: &'a str,
    pub paused: bool,
    pub pause_reason: &'a str,
    pub scope: &'a str,
    pub mode: &'a str,
    pub lane: &'a str,
    pub timer: &'a str,
    pub child: &'a str,
    pub source: &'a str,
    pub input: &'a str,
    pub output: &'a [String],
}

/// Tokenize the complete retained run and its conversation for Rebis `?< ... >`.
/// No UI window or prompt byte limit is applied to the searchable archive.
#[must_use]
pub fn run_context(
    snapshot: &RunSnapshot<'_>,
    history: &[(String, String)],
) -> rebis_lang::ContextTree {
    use rebis_lang::{ContextOrigin, ContextTree};
    let mut context = ContextTree::default();
    context.append(ContextOrigin::Source, snapshot.source);
    context.append(ContextOrigin::Input, snapshot.input);
    for output in snapshot.output {
        context.append(ContextOrigin::Output, output);
    }
    for (user, assistant) in history {
        context.append(ContextOrigin::ChatUser, user);
        if let Some(said) = model_turn_for_history(assistant) {
            context.append(ContextOrigin::ChatAssistant, &said);
        }
    }
    context
}

/// Build searchable tokens from every saved chat turn, including turns older
/// than the model's rendered history window. Host failure markers are filtered
/// by the same rule used for ordinary chat history.
#[must_use]
pub fn session_context(session: &crate::sessions::Session) -> rebis_lang::ContextTree {
    use rebis_lang::{ContextOrigin, ContextTree};
    let mut context = ContextTree::default();
    for turn in &session.turns {
        context.append(ContextOrigin::Trace, &turn.trace);
        if let Some((role, text)) = crate::recall::spoken(turn) {
            context.append(
                if role == "USER" {
                    ContextOrigin::ChatUser
                } else {
                    ContextOrigin::ChatAssistant
                },
                &text,
            );
        }
    }
    context
}

/// Carry the complete run archive to a chat subprocess separately from the
/// bounded provider prompt. Each payload is UTF-8 byte framed; delimiters in
/// user text cannot create archive entries or executable syntax.
#[must_use]
pub fn run_chat_transport(
    snapshot: &RunSnapshot<'_>,
    history: &[(String, String)],
    question: &str,
) -> String {
    use std::fmt::Write;
    let context = run_context(snapshot, history);
    let mut transport = format!(
        "KAOS_CONTEXT_DATA\nVERSION=1\nENTRIES={}\n",
        context.entries().len()
    );
    for entry in context.entries() {
        let origin = match entry.origin {
            rebis_lang::ContextOrigin::Source => "source",
            rebis_lang::ContextOrigin::Input => "input",
            rebis_lang::ContextOrigin::Output => "output",
            rebis_lang::ContextOrigin::ChatUser => "chat-user",
            rebis_lang::ContextOrigin::ChatAssistant => "chat-assistant",
            _ => unreachable!("run_context only constructs run and conversation entries"),
        };
        let text = entry.text();
        let _ = writeln!(
            transport,
            "ORIGIN={origin}\nTEXT_BYTES={}\n{text}",
            text.len()
        );
    }
    let prompt = render_run_chat(snapshot, history, question);
    let _ = writeln!(transport, "PROMPT_BYTES={}\n{prompt}", prompt.len());
    transport
}

/// Decode the host archive without exposing its transport to a provider.
/// Ordinary chat data passes through with no additional archive. Malformed
/// framing is an error; partial archives are never executed.
pub fn read_context_transport(data: &str) -> Result<(rebis_lang::ContextTree, &str), String> {
    use rebis_lang::{ContextOrigin, ContextTree};
    fn line<'a>(rest: &mut &'a str, prefix: &str) -> Result<&'a str, String> {
        let (head, tail) = rest.split_once('\n').ok_or("incomplete context header")?;
        let value = head.strip_prefix(prefix).ok_or("invalid context header")?;
        *rest = tail;
        Ok(value)
    }
    fn payload<'a>(rest: &mut &'a str, prefix: &str) -> Result<&'a str, String> {
        let count: usize = line(rest, prefix)?
            .parse()
            .map_err(|_| "invalid context length")?;
        let text = rest.get(..count).ok_or("invalid context byte boundary")?;
        *rest = rest
            .get(count..)
            .and_then(|tail| tail.strip_prefix('\n'))
            .ok_or("missing context payload separator")?;
        Ok(text)
    }
    let Some(mut rest) = data.strip_prefix("KAOS_CONTEXT_DATA\n") else {
        return Ok((ContextTree::default(), data));
    };
    if line(&mut rest, "VERSION=")? != "1" {
        return Err("unsupported context transport version".into());
    }
    let count: usize = line(&mut rest, "ENTRIES=")?
        .parse()
        .map_err(|_| "invalid context entry count")?;
    if count > rest.len() / 10 {
        return Err("context entry count exceeds payload".into());
    }
    let mut entries = Vec::new();
    for _ in 0..count {
        let origin = match line(&mut rest, "ORIGIN=")? {
            "source" => ContextOrigin::Source,
            "input" => ContextOrigin::Input,
            "output" => ContextOrigin::Output,
            "chat-user" => ContextOrigin::ChatUser,
            "chat-assistant" => ContextOrigin::ChatAssistant,
            _ => return Err("invalid host context origin".into()),
        };
        entries.push((origin, payload(&mut rest, "TEXT_BYTES=")?));
    }
    let prompt = payload(&mut rest, "PROMPT_BYTES=")?;
    if !rest.is_empty() || !prompt.starts_with("KAOS_RUN_CHAT_DATA\n") {
        return Err("invalid context prompt boundary".into());
    }
    let mut context = ContextTree::default();
    for (origin, text) in entries {
        context.append(origin, text);
    }
    Ok((context, prompt))
}

/// Wrap an ordinary conversational turn with the same Rebis knowledge used by
/// run supervision. `history` is already rendered by the caller so the core
/// does not need to own a session store or a frontend transcript type.
#[must_use]
pub fn render_chat_prompt(history: &str, question: &str) -> String {
    DEFAULT_CONTEXT.render_chat(history, question)
}

/// Turn one already-rendered chat data envelope into an executable Rebis
/// prompt. The envelope remains a quoted prompt operand, so user/model text can
/// contain arbitrary delimiters without becoming Rebis syntax.
#[must_use]
pub fn chat_program_source(data: &str) -> String {
    rebis_lang::format(&rebis_lang::Expr::Prompt(data.to_string()))
}

/// Render a question about a live, paused, queued, or completed run. The
/// complete retained output is deliberately included as data; callers must not
/// trim it just because the run is finished or because the UI is currently
/// scrolled.
#[must_use]
pub fn render_run_chat(
    snapshot: &RunSnapshot<'_>,
    history: &[(String, String)],
    question: &str,
) -> String {
    DEFAULT_CONTEXT.render_run(snapshot, history, question)
}

/// Render the retained run itself for a frontend chat transcript.
///
/// This is deliberately free of model instructions. It is the same evidence
/// that [`render_run_chat`] carries in a provider prompt, but exposed as a
/// readable block so opening a run chat does not hide the source and output
/// that the question is about.
#[must_use]
pub fn render_run_snapshot(snapshot: &RunSnapshot<'_>) -> String {
    let output = if snapshot.output.is_empty() {
        "(no retained output yet)".to_string()
    } else {
        snapshot.output.join("\n")
    };
    format!(
        "RUN #{}\nstate: {}\npaused: {}\npause reason: {}\nscope: {}\nmode: {}\nlane: {}\ntimer: {}\nresident child: {}\n\nSOURCE\n{}\n\nRECORD / INPUT\n{}\n\nFULL RETAINED OUTPUT\n{}",
        snapshot.id,
        snapshot.state,
        snapshot.paused,
        snapshot.pause_reason,
        snapshot.scope,
        snapshot.mode,
        snapshot.lane,
        snapshot.timer,
        snapshot.child,
        snapshot.source,
        if snapshot.input.is_empty() {
            "(empty)"
        } else {
            snapshot.input
        },
        output,
    )
}

/// The history a btw turn carries: the main conversation it runs beside, as
/// that conversation's own window renders it (`main`), then the side chat's
/// own turns (`side`).
///
/// A btw is a parallel conversation: the main chat keeps working in its own
/// pane while this one is asked about it. It reads the main conversation and
/// never speaks in it. Every surface — the window's btw pane, the terminal's
/// `/btw` — frames it with these words, so the model is told the same thing
/// wherever it is asked.
#[must_use]
pub fn side_chat_history(main: &str, working: bool, side: &str) -> String {
    format!(
        "MAIN CONVERSATION — running in parallel{}. This is a side chat (btw) beside it: read \
         the main conversation as context and answer here. Do not continue its work or speak \
         as though you were in it; nothing said here is added to it.\n{}\n\nTHIS SIDE CHAT\n{}",
        if working {
            " and working right now"
        } else {
            ""
        },
        if main.trim().is_empty() {
            "(nothing said yet)"
        } else {
            main.trim_end()
        },
        if side.trim().is_empty() {
            "(first turn)"
        } else {
            side
        },
    )
}

/// Remove terminal presentation from text before it becomes durable chat
/// history. Child processes may emit CSI colors, OSC hyperlinks, carriage
/// returns, or a visible `␛` representation when a terminal renderer is not
/// present; none of those belong in a model's next conversational turn.
#[must_use]
pub fn clean_chat_reply(text: &str) -> String {
    strip_terminal_escapes(text).trim().to_string()
}

/// Extract the answer from a streamed chat child.
///
/// Interactive front ends ask the child to emit its visible work as foldable
/// sections before a `chat    final answer` line. Those sections belong in the
/// live transcript, not in the durable conversation history. Older/final-only
/// children do not emit that delimiter, so the fallback keeps their complete
/// output compatible.
#[must_use]
pub fn extract_chat_reply(text: &str) -> String {
    let mut final_answer = Vec::new();
    let mut fallback = Vec::new();
    let mut collecting_final = false;
    let mut saw_final = false;
    let mut saw_fold = false;
    let mut saw_chat_line = false;
    // Folded output is otherwise kept — a turn whose only output was a section
    // should not vanish from the session — with one exception: the composed
    // program. Chaos mode emits it as a named section whatever the trace
    // setting, and a surface that asked for no trace has no `chat ` line to
    // mark the output as narration, so the fallback swept the program up and
    // delivered it as if the model had said it. A program is the artifact of a
    // turn, never the answer to one.
    let mut depth = 0usize;
    let mut composed = None::<usize>;

    for raw in text.lines() {
        match crate::fold::classify(raw) {
            crate::fold::Marker::Open(title) => {
                saw_fold = true;
                depth += 1;
                if composed.is_none() && crate::chaos::is_composed_section(title) {
                    composed = Some(depth);
                }
                continue;
            }
            crate::fold::Marker::Close => {
                saw_fold = true;
                if composed == Some(depth) {
                    composed = None;
                }
                depth = depth.saturating_sub(1);
                continue;
            }
            // Progress narration is not the answer, and it is not part of the
            // fallback either: a turn whose only output was "still reading
            // src/tui.rs" has not answered, and returning that as the reply
            // would be worse than returning nothing.
            crate::fold::Marker::Loud(_) => continue,
            crate::fold::Marker::Line(_) => {}
        }
        if composed.is_some() {
            continue;
        }
        let line = strip_terminal_escapes(raw);
        // What the turn cost is written for the host, not for the reader of
        // the conversation. It is emitted as a top-level line so no fold hides
        // it, which is exactly why it has to be dropped here: without this it
        // would be swept into the answer of any turn that printed no `chat
        // final answer` delimiter, and the model would appear to have replied
        // with its own accounting.
        if crate::tokens::is_record_line(&line) {
            continue;
        }
        if line.trim_start().starts_with("chat    ") || line.trim_start().starts_with("chat ") {
            saw_chat_line = true;
        }
        if line.trim_start().starts_with("chat    final answer")
            || line.trim_start().starts_with("chat final answer")
        {
            collecting_final = true;
            saw_final = true;
            continue;
        }
        if collecting_final {
            final_answer.push(line);
        } else {
            fallback.push(line);
        }
    }

    let fallback = fallback
        .iter()
        .find(|line| line.trim_start().starts_with("chat error:"))
        .cloned()
        .unwrap_or_else(|| {
            if saw_fold {
                if saw_chat_line {
                    String::new()
                } else {
                    fallback.join("\n")
                }
            } else {
                fallback.join("\n")
            }
        });
    let output = if saw_final {
        final_answer.join("\n")
    } else {
        fallback
    };
    clean_chat_reply(&output)
}

/// What a finished chat turn cost, read back from its own output.
///
/// The counter in [`crate::tokens`] is process-global, so it can only price
/// work this process did. A God's beings, a run desk's jobs and the terminal's
/// chat all run their turns as child processes, and this is how their spending
/// reaches the surface that has to display it. Cumulative checkpoints replace
/// earlier totals from the same child; records from distinct children add.
/// Legacy incremental records remain readable.
#[must_use]
pub fn usage_in(text: &str) -> crate::tokens::Usage {
    let mut ledger = crate::run_model::TokenLedger::default();
    ledger.observe_records(text);
    ledger.total()
}

/// Keep the foldable work sections from a streamed chat response.
///
/// The final answer is deliberately excluded: it is stored as the model turn
/// itself. The returned text retains the shared fold markers and all lines
/// inside them, allowing both frontends to render the work after the child has
/// exited and the answer has been delivered.
#[must_use]
pub fn extract_chat_trace(text: &str) -> String {
    let mut depth = 0usize;
    let mut trace = Vec::new();
    for raw in text.lines() {
        match crate::fold::classify(raw) {
            crate::fold::Marker::Open(_) => {
                depth += 1;
                trace.push(raw.to_string());
            }
            crate::fold::Marker::Close => {
                if depth > 0 {
                    trace.push(raw.to_string());
                    depth -= 1;
                }
            }
            // Kept whatever the depth, and kept as the marker it is, so the
            // frontend that renders the retained trace puts it back at the top
            // level rather than a section deep. A status line is written from
            // inside the step trace but is not part of it.
            crate::fold::Marker::Loud(_) => trace.push(raw.to_string()),
            crate::fold::Marker::Line(_) if depth > 0 => trace.push(raw.to_string()),
            crate::fold::Marker::Line(line)
                if crate::tokens::is_record_line(&strip_terminal_escapes(line)) =>
            {
                trace.push(raw.to_string())
            }
            crate::fold::Marker::Line(_) => {}
        }
    }
    trace.join("\n")
}

/// Strip terminal escapes — CSI colours, OSC hyperlinks, carriage returns —
/// leaving the text itself exactly as it was, indentation included.
///
/// The primitive under [`clean_chat_reply`], separate because a streamed line is
/// not a chat reply: trimming it would flatten the leading spaces that give a
/// run's trace its shape. Reach for this wherever child output is shown by
/// something that does not render escapes at all, such as the visual editor.
#[must_use]
pub fn strip_terminal_escapes(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        if matches!(character, '\u{1b}' | '\u{241b}') {
            match chars.next() {
                Some('[') => {
                    // Capture the parameter digits rather than just draining
                    // them: a model that corrects itself mid-generation can
                    // send real cursor-back-N (`D`) sequences, and dropping
                    // the bytes without applying what they meant leaves the
                    // superseded text sitting in front of its replacement —
                    // "Waf" + cursor-back-3 + "Waffles." reads as "WafWaffles."
                    // once the escape is merely deleted. Applying `D` here
                    // keeps this the single place callers can trust for
                    // "what the words actually are," which is the property
                    // every caller of this function relies on.
                    let mut params = String::new();
                    let mut final_byte = None;
                    for sequence in chars.by_ref() {
                        if ('@'..='~').contains(&sequence) {
                            final_byte = Some(sequence);
                            break;
                        }
                        params.push(sequence);
                    }
                    if final_byte == Some('D') {
                        let back = params.parse::<usize>().unwrap_or(1);
                        for _ in 0..back {
                            if output.pop().is_none() {
                                break;
                            }
                        }
                    }
                }
                Some(']') => {
                    let mut previous_escape = false;
                    for sequence in chars.by_ref() {
                        if sequence == '\u{7}' {
                            break;
                        }
                        if previous_escape && sequence == '\\' {
                            break;
                        }
                        previous_escape = sequence == '\u{1b}' || sequence == '\u{241b}';
                    }
                }
                Some(_) | None => {}
            }
            continue;
        }
        if character == '\r' {
            continue;
        }
        output.push(character);
    }
    output
}

fn render_run(snapshot: &RunSnapshot<'_>, history: &[(String, String)], question: &str) -> String {
    let budget = crate::tiers::anchor_bytes();
    let snapshot_text = crate::symbolic_context::project(
        "run-snapshot",
        &render_run_snapshot(snapshot),
        question,
        budget / 2,
    );
    let history = if history.is_empty() {
        "(first question)".to_string()
    } else {
        let rendered = history
            .iter()
            .map(|(user, assistant)| {
                format!(
                    "USER:\n{user}\n\nASSISTANT:\n{}",
                    if assistant.is_empty() {
                        "(turn still running)"
                    } else {
                        assistant.as_str()
                    }
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        crate::symbolic_context::project(
            "run-chat",
            &rendered,
            question,
            budget.saturating_sub(snapshot_text.len()),
        )
    };
    format!(
        "KAOS_RUN_CHAT_DATA\nSNAPSHOT_BYTES={}\n{}\nHISTORY_BYTES={}\n{}\nQUESTION_BYTES={}\n{}\n",
        snapshot_text.len(),
        snapshot_text,
        history.len(),
        history,
        question.len(),
        question
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_btw_reads_the_main_conversation_and_says_it_is_beside_it() {
        let history = super::side_chat_history("#3 USER rename the flag\n#4 KAOS done", true, "");
        assert!(
            history.starts_with("MAIN CONVERSATION — running in parallel and working right now.")
        );
        assert!(
            history.contains("rename the flag")
                && history.contains("nothing said here is added to it")
        );
        assert!(history.ends_with("THIS SIDE CHAT\n(first turn)"));
        let later = super::side_chat_history("", false, "USER: is it tested?\n\nASSISTANT: yes\n");
        assert!(later.contains("(nothing said yet)") && later.ends_with("ASSISTANT: yes\n"));
    }

    #[test]
    fn a_failed_turn_is_worth_asking_again_and_a_stopped_one_is_not() {
        assert!(turn_failed(
            "chat error: oracle failure: ollama http: timed out"
        ));
        assert!(turn_failed("oracle failure: connection refused"));
        assert!(turn_failed(crate::chat::EMPTY_TURN_NOTICE));
        assert!(!turn_failed("here is your answer"));
        // Somebody pressed stop. Re-asking would overrule them, and a
        // conversation you cannot get out of is the one failure a self-healing
        // stance must not have.
        assert!(!turn_failed(&format!(
            "{} before the model answered",
            crate::chat::STOPPED_MARK
        )));
        assert!(!turn_failed(&format!(
            "chat error: something\n{}",
            crate::chat::STOPPED_MARK
        )));
    }
    use super::*;

    #[test]
    fn a_failed_turn_never_becomes_part_of_the_next_prompt() {
        // The bug this closes: a provider failure was stored as though the
        // model had said it, so every retry carried all previous errors into
        // the prompt — a context that filled with "chat error: oracle failure"
        // and crowded out the actual conversation.
        assert_eq!(
            model_turn_for_history("chat error: oracle failure: ollama http: timed out"),
            None
        );
        assert_eq!(model_turn_for_history("oracle failure: no answer"), None);
        assert_eq!(model_turn_for_history("   "), None);
        // The host's own placeholder for a turn that produced nothing.
        assert_eq!(model_turn_for_history(EMPTY_TURN_NOTICE), None);
        // An ordinary answer is untouched.
        assert_eq!(
            model_turn_for_history("The parser reads the header first."),
            Some("The parser reads the header first.".to_string())
        );
    }

    #[test]
    fn a_stopped_turn_carries_what_the_model_wrote_without_the_hosts_mark() {
        // Stopping keeps the partial answer on screen WITH a mark saying it was
        // stopped. The mark is the host talking, so it must not travel into the
        // next prompt — but the words the model actually wrote should.
        let stored = format!("It parses the header first.\n\n{STOPPED_MARK} mid-answer");
        assert_eq!(
            model_turn_for_history(&stored),
            Some("It parses the header first.".to_string())
        );
        // Stopped before it said anything: nothing to carry.
        assert_eq!(
            model_turn_for_history(&format!("{STOPPED_MARK} before the model answered")),
            None
        );
    }

    /// Every Rebis example in the authoring reference must actually run.
    ///
    /// This file is checked as documentation, so a broken example is caught
    /// before it becomes a misleading authoring reference. Parsing is not
    /// enough to catch that: an undefined macro parses fine and only fails when
    /// the program is run.
    #[test]
    fn every_example_in_the_reference_resolves_and_runs() {
        use std::cell::RefCell;

        struct Any(RefCell<usize>);
        impl rebis_lang::Oracle for Any {
            fn fire(&self, _prompt: &str) -> Option<String> {
                *self.0.borrow_mut() += 1;
                // `1` so a `%` gate takes a branch instead of diagnosing.
                Some("1".to_string())
            }
        }

        // ```rebis fences only: ```text blocks are notation, not programs.
        let mut examples: Vec<(usize, String)> = Vec::new();
        let mut current: Option<(usize, Vec<&str>)> = None;
        for (number, line) in REBIS_AUTHORING_GUIDE.lines().enumerate() {
            match current.as_mut() {
                None if line.trim() == "```rebis" => current = Some((number + 2, Vec::new())),
                None => {}
                Some(_) if line.trim() == "```" => {
                    let (start, body) = current.take().expect("open fence");
                    examples.push((start, body.join("\n")));
                }
                Some((_, body)) => body.push(line),
            }
        }
        assert!(
            examples.len() >= 7,
            "the reference should carry its worked examples; found {}",
            examples.len()
        );

        for (line, source) in examples {
            let expression = rebis_lang::parse(&source)
                .unwrap_or_else(|error| panic!("line {line}: {error}\n{source}"));
            let oracle = Any(RefCell::new(0));
            let mut record = rebis_lang::Record::from_texts::<&str>(&[]);
            let result = rebis_lang::orchestrate(&expression, &mut record, &oracle);
            assert!(
                result.diagnostics.is_empty(),
                "line {line}: {:?}\n{source}",
                result.diagnostics
            );
        }
    }

    #[test]
    fn ordinary_chat_keeps_the_reference_out_of_user_data() {
        let prompt = render_chat_prompt("", "help me write a sigil");
        assert!(!prompt.contains("REBIS AUTHORING AND TESTING REFERENCE"));
        assert!(prompt.contains("KAOS_CHAT_DATA"));
        assert!(prompt.contains("MODE=direct"));
        assert!(prompt.contains("help me write a sigil"));
    }

    #[test]
    fn every_chat_turn_has_a_parseable_rebis_prompt_source() {
        let source = chat_program_source(&render_chat_prompt("", "say (hello) and $ safely"));
        let expression = rebis_lang::parse(&source).expect("chat source should parse");
        assert!(matches!(expression, rebis_lang::Expr::Prompt(_)));
        assert!(source.contains("KAOS_CHAT_DATA"));
        assert!(source.contains("say (hello) and $ safely"));
    }

    /// A node prompt that is not the `><` generation. Every ordinary call in a
    /// program is one of these.
    fn prose_context<'a>(node_prompt: &'a str) -> RebisAgentContext<'a> {
        RebisAgentContext {
            source: "(-> \"inspect\" \"write\")",
            record: "seed answer",
            scope: "s2:b1",
            model: "ollama:qwen3.6:35b",
            workspace: "/workspace",
            directive: Some("check the regression"),
            attachments: &[("diagram.pdf", "application/pdf")],
            node_prompt,
        }
    }

    #[test]
    fn rebis_agent_context_is_complete_data_with_explicit_boundaries() {
        let rendered =
            render_rebis_agent_context(prose_context("write\nINPUT:\nRESULT 1:\nanswer"));
        assert!(rendered.starts_with("KAOS_REBIS_AGENT_CONTEXT\nVERSION=2\n"));
        assert!(rendered.contains("SCOPE_BYTES=5\ns2:b1\n"));
        assert!(rendered.contains("WORKSPACE_BYTES=") && rendered.contains("/workspace\n"));
        assert!(
            rendered.contains("SUPERVISOR_DIRECTIVE_BYTES=")
                && rendered.contains("check the regression\n")
        );
        assert!(
            rendered.contains("ATTACHMENT_0_MEDIA_TYPE_BYTES=")
                && rendered.contains("application/pdf\n")
        );
        assert!(rendered.contains("NODE_PROMPT_BYTES="));
        assert!(rendered.contains("INPUT:\nRESULT 1:\nanswer"));
    }

    #[test]
    fn tiered_rebis_context_keeps_the_stable_node_prefix_cacheable() {
        use crate::sessions::{Role, Turn};

        let turns = vec![
            Turn {
                role: Role::User,
                text: "the project is called orbit".into(),
                trace: String::new(),
                at: 1,
                took: 0,
            },
            Turn {
                role: Role::Model,
                text: "noted".into(),
                trace: String::new(),
                at: 2,
                took: 0,
            },
        ];
        let first =
            crate::tiers::tiered_within("", &turns, "rename orbit to helios", "chaos", 64 * 1024);
        let data = DEFAULT_CONTEXT.render_conversation(
            "USER: the project is called orbit\nASSISTANT: noted",
            "rename orbit to helios",
        );
        let before = "Follow the current Rebis stage.\n\n";
        let after = "\nINPUT:\nRESULT 1: prior candidate";
        let node = format!("{before}{data}{after}");
        let cached = tier_rebis_agent_context_with_data(prose_context(&node), &first, &data)
            .expect("the exact chat data inside a node is safe to tier");

        assert!(cached
            .anchored
            .starts_with("KAOS_REBIS_AGENT_CONTEXT\nVERSION=3\n"));
        assert!(cached.anchored.contains("NODE_CHAT_CONTEXT_ANCHORED\n"));
        assert!(cached.anchored.contains("KAOS_CHAT_DATA\nMODE=chaos\n"));
        assert!(cached.live.starts_with("NODE_CHAT_CONTEXT_LIVE\n"));
        // The cache transport may reframe the chat data, but it must not erase
        // the node-specific instruction or an upstream stage result.
        assert!(cached.anchored.contains(&format!(
            "NODE_PROMPT_PREFIX_BYTES={}\n{before}",
            before.len()
        )));
        assert!(cached.live.contains(&format!(
            "NODE_PROMPT_SUFFIX_BYTES={}\n{after}",
            after.len()
        )));

        let mut later_turns = turns;
        later_turns.push(Turn {
            role: Role::User,
            text: "rename orbit to helios".into(),
            trace: String::new(),
            at: 3,
            took: 0,
        });
        later_turns.push(Turn {
            role: Role::Model,
            text: "renamed".into(),
            trace: String::new(),
            at: 4,
            took: 0,
        });
        let next = crate::tiers::tiered_within(
            "",
            &later_turns,
            "now update the docs",
            "chaos",
            64 * 1024,
        );
        let next_data = DEFAULT_CONTEXT.render_conversation(
            "USER: the project is called orbit\nASSISTANT: noted\nUSER: rename orbit to helios\nASSISTANT: renamed",
            "now update the docs",
        );
        let next_node = format!("{before}{next_data}{after}");
        let next_cached =
            tier_rebis_agent_context_with_data(prose_context(&next_node), &next, &next_data)
                .expect("the later node still contains the chat data once");
        assert!(
            next_cached.anchored.starts_with(&cached.anchored),
            "the outer Rebis envelope must not break the chat cache"
        );

        // No exact chat boundary means no transport rewrite. This is the
        // guard that prevents a cache optimisation from changing a Rebis node
        // into a generic conversation prompt.
        assert!(tier_rebis_agent_context_with_data(
            prose_context("a different stage"),
            &first,
            &data
        )
        .is_none());
        assert!(tier_rebis_agent_context_with_data(
            prose_context(&format!("{data}\n{data}")),
            &first,
            &data,
        )
        .is_none());
    }

    /// The program and the record went to every node, and they should not. A
    /// tool agent told to run a command was handed the whole program first —
    /// repetition it never asked for, on every call of every round. The
    /// language already has `<>` and `?` for a node that wants them, and using
    /// them is the program's decision rather than the host's.
    #[test]
    fn an_ordinary_node_is_not_handed_the_program_or_the_record() {
        let rendered = render_rebis_agent_context(prose_context("write the report"));
        assert!(
            rendered.contains("PROGRAM_BYTES=0\n"),
            "the program leaked into a prose node:\n{rendered}"
        );
        assert!(
            rendered.contains("INITIAL_RECORD_BYTES=0\n"),
            "the record leaked into a prose node:\n{rendered}"
        );
        assert!(
            !rendered.contains("(-> \"inspect\" \"write\")"),
            "the source is in there somewhere:\n{rendered}"
        );
        // The keys stay, at zero bytes: a field deliberately empty, not an
        // envelope that changes shape depending on which node it came from.
        assert!(rendered.contains("PROGRAM_BYTES") && rendered.contains("INITIAL_RECORD_BYTES"));
    }

    /// And `><` still gets both, because it is the one call that works FROM
    /// them: its answer is parsed as Rebis and executed.
    ///
    /// The generation prompt is taken from an actual `><` run rather than
    /// written out here. `generates_source` matches the runtime's mark exactly,
    /// which is what makes it a recognition rather than a guess — and it also
    /// means a fixture that merely looks like one would not be one.
    #[test]
    fn a_generation_request_is_handed_the_program_and_the_record() {
        use std::cell::RefCell;

        #[derive(Default)]
        struct Capture(RefCell<Vec<String>>);
        impl rebis_lang::Oracle for Capture {
            fn fire(&self, prompt: &str) -> Option<String> {
                self.0.borrow_mut().push(prompt.to_string());
                Some("\"generated\"".into())
            }
        }
        let oracle = Capture::default();
        let mut record = rebis_lang::Record::from_texts::<&str>(&[]);
        let _ = rebis_lang::orchestrate(
            &rebis_lang::parse("(>< \"rewrite it\")").expect("the fixture parses"),
            &mut record,
            &oracle,
        );
        let fired = oracle.0.into_inner();
        let generation = fired
            .iter()
            .find(|prompt| rebis_lang::generates_source(prompt))
            .expect("a `><` run fires exactly one generation request");

        let rendered = render_rebis_agent_context(prose_context(generation));
        assert!(rendered.contains("(-> \"inspect\" \"write\")\n"));
        assert!(rendered.contains("INITIAL_RECORD_BYTES=11\nseed answer\n"));
    }

    #[test]
    fn ordinary_chat_uses_recent_context_without_retaining_an_unbounded_prompt() {
        let history = format!(
            "oldest sentinel\n{}\nnewest sentinel",
            "history ".repeat(MAX_CHAT_HISTORY_BYTES)
        );
        let prompt = render_chat_prompt(&history, "continue");

        assert!(prompt.contains("oldest sentinel"));
        assert!(prompt.contains("newest sentinel"));
        assert!(prompt.contains("SYMBOLIC_CONTEXT"));
        assert!(prompt.len() < MAX_CHAT_HISTORY_BYTES + 2_000);
    }

    /// Serializes every test below that touches `KAOS_REBIS_KNOWLEDGE` or
    /// `XDG_CONFIG_HOME` — both process-wide, and `cargo test` runs this
    /// file's tests on separate threads of the same process.
    static KNOWLEDGE_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Isolates `config::enabled`/`config::setting`'s file-fallback branch
    /// from whatever `~/.config/kaos/config` actually holds on the machine
    /// running the test.
    ///
    /// `config::path()` resolves through `HOME`/`.config` when
    /// `XDG_CONFIG_HOME` is unset, which is a REAL file on a real developer's
    /// machine — and both keys these tests exercise are ordinary, documented
    /// settings a person adopting this feature would plausibly have actually
    /// set there. A test that only clears the environment variable still
    /// reads that file's value once the variable is gone, so "off by
    /// default" or "no docs path" passed only by coincidence, on whichever
    /// machine happened not to have the setting turned on yet — precisely
    /// the failure this guard exists to make impossible instead of unlikely.
    /// Pointing `XDG_CONFIG_HOME` at an empty, never-created directory makes
    /// the fallback see nothing, on any machine, always.
    struct IsolatedConfig {
        previous: Option<std::ffi::OsString>,
    }

    impl IsolatedConfig {
        fn new(scratch: &std::path::Path) -> Self {
            let previous = std::env::var_os("XDG_CONFIG_HOME");
            std::env::set_var("XDG_CONFIG_HOME", scratch);
            std::env::remove_var("KAOS_REBIS_KNOWLEDGE");
            Self { previous }
        }
    }

    impl Drop for IsolatedConfig {
        fn drop(&mut self) {
            match &self.previous {
                Some(value) => std::env::set_var("XDG_CONFIG_HOME", value),
                None => std::env::remove_var("XDG_CONFIG_HOME"),
            }
            std::env::remove_var("KAOS_REBIS_KNOWLEDGE");
        }
    }

    #[test]
    fn system_contract_is_not_augmented_by_chat_context() {
        let _guard = KNOWLEDGE_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _isolated = IsolatedConfig::new(
            &std::env::temp_dir()
                .join(format!("kaos-config-isolated-plain-{}", std::process::id())),
        );
        let system = DEFAULT_CONTEXT.augment_system("base contract");
        assert_eq!(system, "base contract");
        assert_eq!(
            DEFAULT_CONTEXT.augment_system_with_library("base contract"),
            "base contract"
        );
    }

    #[test]
    fn the_library_is_added_only_with_the_toggle_on() {
        let _guard = KNOWLEDGE_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _isolated = IsolatedConfig::new(&std::env::temp_dir().join(format!(
            "kaos-config-isolated-library-{}",
            std::process::id()
        )));

        assert_eq!(
            DEFAULT_CONTEXT.augment_system_with_library("base contract"),
            "base contract",
            "off by default: this is ~80K tokens on every turn"
        );

        std::env::set_var("KAOS_REBIS_KNOWLEDGE", "1");
        let augmented = DEFAULT_CONTEXT.augment_system_with_library("base contract");
        assert!(augmented.starts_with("base contract"));
        assert!(augmented.contains("REBIS_KNOWLEDGE_BYTES="));
        // The real reference, from the crate this build links — labelled by
        // file, so a reader can see what was attached and go find the original.
        assert!(augmented.contains("## file: README.md"));
        assert!(augmented.contains("## file: docs/SPEC.md"));
        assert!(augmented.contains("## file: paper/systems-paper.md"));
    }

    #[test]
    fn the_toggle_on_always_has_something_to_attach() {
        let _guard = KNOWLEDGE_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _isolated = IsolatedConfig::new(&std::env::temp_dir().join(format!(
            "kaos-config-isolated-present-{}",
            std::process::id()
        )));
        std::env::set_var("KAOS_REBIS_KNOWLEDGE", "1");
        // The failure this design removes. The reference used to be read from a
        // directory named by `KAOS_REBIS_DOCS`, and unset — the default — the
        // toggle silently did nothing: a chat asked to write Rebis went looking
        // for the source instead of being handed the reference. There is no
        // configuration left to forget.
        let augmented = DEFAULT_CONTEXT.augment_system_with_library("base contract");
        assert_ne!(augmented, "base contract");
        assert!(
            augmented.len() > "base contract".len() + 50_000,
            "the whole reference, not a fragment: {} bytes",
            augmented.len()
        );
    }

    #[test]
    fn chat_reply_cleaner_removes_terminal_sequences_and_overwrites() {
        assert_eq!(
            clean_chat_reply("\u{1b}[31mred\u{1b}[0m\r\nnext\u{1b}]8;;url\u{7}link\u{1b}]8;;\u{7}"),
            "red\nnextlink"
        );
        assert_eq!(clean_chat_reply("␛[2mvisible␛[0m"), "visible");
    }

    #[test]
    fn streamed_chat_reply_excludes_folded_work() {
        let stream = concat!(
            "\u{1e}FOLD_OPEN\u{1f}model turn 1 · working\n",
            "chat    generating turn 1\n",
            "\u{1e}FOLD_CLOSE\n",
            "chat    final answer\n",
            "Here is the answer.\n",
            "\n",
            "Second paragraph.\n",
        );
        assert_eq!(
            extract_chat_reply(stream),
            "Here is the answer.\n\nSecond paragraph."
        );
    }

    #[test]
    fn streamed_chat_trace_keeps_work_after_the_answer_is_delivered() {
        let stream = concat!(
            "started     chat\n",
            "\u{1e}FOLD_OPEN\u{1f}model turn 1 · complete response\n",
            "model    generated a Rebis program\n",
            "\u{1e}FOLD_CLOSE\n",
            "chat    final answer\n",
            "Here is the summary.\n",
            "complete     process exited 0\n",
        );
        assert_eq!(
            extract_chat_trace(stream),
            concat!(
                "\u{1e}FOLD_OPEN\u{1f}model turn 1 · complete response\n",
                "model    generated a Rebis program\n",
                "\u{1e}FOLD_CLOSE"
            )
        );
    }

    #[test]
    fn final_only_chat_reply_stays_compatible() {
        assert_eq!(
            extract_chat_reply("plain answer\nnext line\n"),
            "plain answer\nnext line"
        );
    }

    #[test]
    fn retained_usage_survives_plain_and_folded_streams_without_double_counting() {
        let stream = concat!(
            "tokens   200 in · 30 out · 2 calls · cumulative a\n",
            "\u{1e}FOLD_SAY\u{1f}tokens   500 in · 90 out · 150 cached · 20 cache-written · 4 calls · cumulative a\n",
            "tokens   500 in · 90 out · 150 cached · 20 cache-written · 4 calls · cumulative a\n",
            "tokens   20 in · 5 out · cumulative b\n",
            "chat    final answer\nThe answer.\n",
        );
        let trace = extract_chat_trace(stream);
        assert_eq!(
            usage_in(&trace),
            crate::tokens::Usage {
                prompt: 520,
                output: 95,
                cached: 150,
                written: 20,
                calls: 5,
            }
        );
        assert_eq!(extract_chat_reply(stream), "The answer.");
    }

    #[test]
    fn folded_non_chat_output_is_not_dropped_from_the_session() {
        let stream = concat!(
            "\u{1e}FOLD_OPEN\u{1f}inner working\n",
            "model    editing the requested file\n",
            "\u{1e}FOLD_CLOSE\n",
        );
        assert_eq!(
            extract_chat_reply(stream),
            "model    editing the requested file"
        );
    }

    /// The composed program reaches the trace, and only the trace.
    ///
    /// Both halves of one complaint: it was not being shown, and the fix for
    /// that — emitting it whatever the trace setting — would have posted it
    /// into the conversation as if the model had written it.
    #[test]
    fn a_composed_program_is_kept_as_work_and_never_as_the_answer() {
        let mut stream = String::new();
        stream.push_str("\u{1e}FOLD_SAY\u{1f}\u{25c8} rebis chaos composed this\n");
        stream.push('\u{1e}');
        stream.push_str("FOLD_OPEN\u{1f}");
        stream.push_str(&crate::chaos::composed_summary(42));
        stream.push('\n');
        stream.push_str(&crate::chaos::composed_line("(-> \"gather\" \"report\")"));
        stream.push('\n');
        stream.push_str(&crate::chaos::composed_line("  \"a second line\""));
        stream.push('\n');
        stream.push_str("\u{1e}FOLD_CLOSE\n");
        stream.push_str("the answer itself\n");

        assert_eq!(extract_chat_reply(&stream), "the answer itself");
        let trace = extract_chat_trace(&stream);
        assert!(trace.contains("(-> \"gather\" \"report\")"), "{trace}");
        assert!(
            trace.contains(crate::chaos::COMPOSED_TITLE),
            "the section keeps the one name every surface looks for: {trace}"
        );
        // And the source comes back out of it, indentation and all, which is
        // what the visual editor paints.
        let body: Vec<&str> = trace
            .lines()
            .filter(|line| line.starts_with(crate::chaos::COMPOSED_LINE_PREFIX))
            .collect();
        assert_eq!(
            crate::chaos::composed_source(&body),
            "(-> \"gather\" \"report\")\n  \"a second line\""
        );
    }

    #[test]
    fn interrupted_stream_does_not_become_a_model_answer() {
        let stream = concat!(
            "\u{1e}FOLD_OPEN\u{1f}model turn 1 · working\n",
            "chat    model turn 1 · working\n",
            "\u{1e}FOLD_CLOSE\n",
        );
        assert!(extract_chat_reply(stream).is_empty());
        assert_eq!(
            extract_chat_reply(
                "\u{1e}FOLD_OPEN\u{1f}work\nchat error: offline\n\u{1e}FOLD_CLOSE\n"
            ),
            "chat error: offline"
        );
    }

    #[test]
    fn stripping_escapes_keeps_the_text_and_its_indentation() {
        // A streamed trace line carries its shape in its leading spaces, so the
        // primitive must not trim — only the chat cleaner does.
        let painted = "     \u{1b}[38;2;16;16;16m\u{2192} exit 0\u{1b}[0m";
        assert_eq!(strip_terminal_escapes(painted), "     \u{2192} exit 0");
        assert_eq!(
            clean_chat_reply(painted),
            "\u{2192} exit 0",
            "the chat cleaner still trims, as durable history wants"
        );

        // The exact shape the visual editor was showing: a true-colour run with
        // a background, both codes leaking through as their own digits.
        let leaked = "\u{1b}[48;2;250;250;250;38;2;74;124;240m- 1964-1973\u{1b}[0m";
        assert_eq!(strip_terminal_escapes(leaked), "- 1964-1973");

        // Text with no escapes is returned untouched, whitespace included.
        assert_eq!(strip_terminal_escapes("  plain  "), "  plain  ");
    }

    #[test]
    fn a_self_correcting_stream_erases_what_it_backed_over() {
        // A live multi-turn chat test caught this for real: a model backed up
        // over "Waf" mid-answer and retyped "Waffles." — dropping the escape
        // bytes without applying the cursor-back they named left both on the
        // page, and a judge reading that as one of two `RESULT`s returned the
        // fused fragment as the whole turn's answer.
        let corrected = "Your dog's name is Waf\u{1b}[3D\u{1b}[KWaffles.";
        assert_eq!(
            strip_terminal_escapes(corrected),
            "Your dog's name is Waffles."
        );
        // A bare cursor-back with no prior text has nothing to erase.
        assert_eq!(strip_terminal_escapes("\u{1b}[5Dhello"), "hello");
        // More columns than were written erases only what exists.
        assert_eq!(strip_terminal_escapes("ab\u{1b}[9Dcd"), "cd");
    }

    #[test]
    fn run_chat_keeps_every_output_line_and_previous_turns() {
        let output = vec!["first".to_string(), "second".to_string()];
        let snapshot = RunSnapshot {
            id: 7,
            state: "RUNNING",
            paused: false,
            pause_reason: "none",
            scope: "program",
            mode: "DIRECT",
            lane: "serial",
            timer: "TIME 1s",
            child: "yes",
            source: "\"inspect\"",
            input: "record",
            output: &output,
        };
        let prompt = render_run_chat(
            &snapshot,
            &[("what happened?".to_string(), "first answer".to_string())],
            "what is next?",
        );
        let visible = render_run_snapshot(&snapshot);
        assert!(visible.contains("SOURCE\n\"inspect\""));
        assert!(visible.contains("RECORD / INPUT\nrecord"));
        assert!(prompt.contains("first\nsecond"));
        assert!(prompt.contains("what happened?"));
        assert!(prompt.contains("what is next?"));
    }

    /// The stance decides the envelope, and one call site is all a frontend
    /// needs — the terminal app, the visual editor and `kaos chat` each pass a
    /// boolean here rather than each writing its own branch.
    #[test]
    fn the_stance_selects_the_envelope_and_neither_loses_the_conversation() {
        let history = "USER: earlier\nASSISTANT: noted";
        let direct = DEFAULT_CONTEXT.render_chat(history, "rename the flag");
        let chaos = DEFAULT_CONTEXT.render_conversation(history, "rename the flag");

        assert_eq!(
            direct,
            DEFAULT_CONTEXT.render_chat(history, "rename the flag")
        );
        assert_eq!(
            chaos,
            DEFAULT_CONTEXT.render_chaos_chat(history, "rename the flag")
        );
        // A composed turn still answers a conversation: the turn before it is
        // often what says which file the program is about.
        for rendered in [&direct, &chaos] {
            assert!(rendered.contains("earlier"), "history was dropped");
            assert!(rendered.contains("rename the flag"));
        }
        assert!(chaos.contains("MODE=chaos"));
        assert!(direct.contains("MODE=direct"));
    }

    #[test]
    fn chaos_turn_is_data_for_the_rebis_composer_not_a_hidden_contract() {
        let chaos = DEFAULT_CONTEXT.render_chaos_chat("", "count the macros");
        let direct = DEFAULT_CONTEXT.render_chat("", "count the macros");
        assert!(chaos.contains("MODE=chaos"));
        assert!(!chaos.contains(crate::chaos::COMPOSITION_REQUEST));
        assert!(!direct.contains(crate::chaos::COMPOSITION_REQUEST));
        assert!(!chaos.contains("```rebis"));
    }

    #[test]
    fn chaos_system_context_does_not_inject_a_composer_contract() {
        let system = DEFAULT_CONTEXT.augment_system_for_chaos("BASE CONTRACT");
        assert_eq!(system, "BASE CONTRACT");
        assert!(!system.contains(REBIS_AUTHORING_GUIDE));
        assert!(!system.contains(crate::chaos::COMPOSITION_REQUEST));
    }
}
