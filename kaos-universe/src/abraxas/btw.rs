//! `/btw`: a side chat with Abraxas, running in parallel with its conversation.
//!
//! A question is answered at once, beside whatever Abraxas is doing, and is
//! never part of the conversation. A btw can go on: each question reads the
//! side chat's own earlier questions and answers (its `thread`), so it is a
//! conversation of its own beside the main one — but it stays out of it: the running turn is not interrupted or told, nothing
//! is written to the chat, no rite is planned and no tool runs. Abraxas reads
//! what it already knows — the recent conversation, what the live turn is
//! doing, who is in the multiverse — and answers in a few lines. Every surface
//! (Telegram, the window, the terminal) asks through [`ask`].

use std::path::Path;
use std::time::Duration;

/// Turns of the conversation a btw reads.
const TURNS: usize = 12;
/// Characters kept of each turn.
const TURN_CHARS: usize = 1500;

const SYSTEM: &str =
    "You are Abraxas, the mind of this Kaos multiverse, answering a quick side question — a btw. \
It is not part of the conversation and changes nothing: you plan no rites, run no tools and \
start no work. Answer from what is in front of you — the recent conversation, what your \
current turn is doing, who is in the multiverse — in a few short lines. If the answer needs \
real work, say so in one line and suggest asking it as a normal message. Never write a \
```rebis block.";

/// What a btw reads, gathered by the surface asking.
pub struct Context<'a> {
    /// Abraxas's conversation store.
    pub session_dir: &'a Path,
    /// The multiverse's registry, for who is where.
    pub registry: &'a Path,
    /// What the live turn is doing right now, if one is running.
    pub live: &'a str,
    /// The model to ask; empty follows Kaos's configured model.
    pub model: &'a str,
    /// This side chat so far: earlier btw questions and their answers, oldest
    /// first. Empty for a first question.
    pub thread: &'a [(String, String)],
}

/// The prompt a btw sends: context, then the question.
#[must_use]
pub fn prompt(context: &Context<'_>, question: &str) -> String {
    let mut out = String::new();
    let chat = super::Chat::open_in(context.session_dir, super::CHAT_ID);
    let turns = chat.turns();
    if !turns.is_empty() {
        out.push_str("RECENT CONVERSATION (for reference; this btw is not added to it)\n");
        for turn in turns.iter().skip(turns.len().saturating_sub(TURNS)) {
            let who = if matches!(turn.role, kaos_core::sessions::Role::User) {
                "PERSON"
            } else {
                "ABRAXAS"
            };
            out.push_str(&format!("{who}: {}\n\n", cut(turn.text.trim(), TURN_CHARS)));
        }
    }
    if !context.live.trim().is_empty() {
        out.push_str(&format!(
            "WHAT YOUR CURRENT TURN IS DOING\n{}\n\n",
            cut(context.live.trim(), 3000)
        ));
    }
    if let Ok(registry) = crate::universes::Registry::open_in(context.registry) {
        let cosmos =
            crate::cosmos::Cosmos::read_in(&crate::god_store_of(context.registry), &registry);
        out.push_str("THE MULTIVERSE\n");
        for universe in registry.all().iter().take(24) {
            let gods: Vec<String> = cosmos
                .in_universe(universe)
                .iter()
                .take(12)
                .map(|god| god.name.clone())
                .collect();
            out.push_str(&format!(
                "- {}{}\n",
                universe.name,
                if gods.is_empty() {
                    String::new()
                } else {
                    format!(": {}", gods.join(", "))
                }
            ));
        }
        out.push('\n');
    }
    if !context.thread.is_empty() {
        out.push_str("THIS SIDE CHAT SO FAR (btw questions and your answers; also not in the conversation)\n");
        for (asked, answered) in context
            .thread
            .iter()
            .skip(context.thread.len().saturating_sub(TURNS))
        {
            out.push_str(&format!(
                "PERSON: {}\nYOU: {}\n\n",
                cut(asked.trim(), TURN_CHARS),
                cut(answered.trim(), TURN_CHARS)
            ));
        }
    }
    out.push_str(&format!("BTW QUESTION\n{}", question.trim()));
    out
}

/// Ask Abraxas a btw and wait for the answer. Blocking: surfaces call it on
/// a thread of their own.
///
/// # Errors
///
/// Returns a message for an empty question or a failed model call.
pub fn ask(context: &Context<'_>, question: &str) -> Result<String, String> {
    if question.trim().is_empty() {
        return Err("usage: /btw QUESTION".into());
    }
    let model = if context.model.trim().is_empty() {
        kaos_agent::provider::global_model()
    } else {
        context.model.trim().to_string()
    };
    let spec = kaos_agent::provider::Spec::parse(&model);
    let answer = spec.complete(SYSTEM, &prompt(context, question), Duration::from_secs(120))?;
    let answer = kaos_core::chat::clean_chat_reply(&answer);
    if answer.trim().is_empty() {
        return Err("Abraxas answered nothing".into());
    }
    Ok(answer.trim().to_string())
}

/// Ask on a thread; the answer arrives on the returned channel.
#[must_use]
pub fn spawn(
    session_dir: &Path,
    registry: &Path,
    live: &str,
    model: &str,
    question: &str,
) -> std::sync::mpsc::Receiver<Result<String, String>> {
    spawn_in_thread(session_dir, registry, live, model, question, Vec::new())
}

/// [`spawn`], continuing a side chat: `thread` is its earlier questions and
/// answers, oldest first.
#[must_use]
pub fn spawn_in_thread(
    session_dir: &Path,
    registry: &Path,
    live: &str,
    model: &str,
    question: &str,
    thread: Vec<(String, String)>,
) -> std::sync::mpsc::Receiver<Result<String, String>> {
    let (tx, rx) = std::sync::mpsc::channel();
    let (session_dir, registry, live, model, question) = (
        session_dir.to_path_buf(),
        registry.to_path_buf(),
        live.to_string(),
        model.to_string(),
        question.to_string(),
    );
    std::thread::spawn(move || {
        let context = Context {
            session_dir: &session_dir,
            registry: &registry,
            live: &live,
            model: &model,
            thread: &thread,
        };
        let _ = tx.send(ask(&context, &question));
    });
    rx
}

fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    format!("{}…", text.chars().take(max).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_btw_reads_the_conversation_and_never_writes_it() {
        let dir = std::env::temp_dir().join(format!(
            "kaos-btw-{}-{}",
            std::process::id(),
            crate::stamp()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut chat = super::super::Chat::open_in(&dir, super::super::CHAT_ID);
        chat.record("build the shop", "Enthroning Shop with two Angels.")
            .unwrap();
        let before = super::super::Chat::open_in(&dir, super::super::CHAT_ID)
            .turns()
            .len();
        let thread = vec![(
            "is Shop live?".to_string(),
            "Yes, enthroned an hour ago.".to_string(),
        )];
        let context = Context {
            session_dir: &dir,
            registry: &dir.join("none"),
            live: "charging Shop",
            model: "",
            thread: &thread,
        };
        let prompt = prompt(&context, "who is Shop?");
        assert!(
            prompt.contains("build the shop")
                && prompt.contains("charging Shop")
                && prompt.ends_with("who is Shop?")
        );
        assert!(
            prompt.contains("is Shop live?") && prompt.contains("enthroned an hour ago"),
            "the side chat so far"
        );
        assert!(ask(&context, "  ").is_err());
        assert_eq!(
            super::super::Chat::open_in(&dir, super::super::CHAT_ID)
                .turns()
                .len(),
            before,
            "nothing was written"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
