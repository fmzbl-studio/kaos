//! The channel by which a person reaches a turn that is already running.
//!
//! A message typed while a mind is working used to have two possible fates,
//! and both were wrong. It could interrupt — killing a turn that had already
//! paid for its context — or it could wait for the turn to land and go out as
//! the next one, which is what this program did. Waiting is safe and it is
//! also, often, useless: the correction that matters ("not that file, the
//! other one") is worth having while the agent is still reading, and worth
//! nothing once it has finished reading the wrong file.
//!
//! So a message goes in here, and the agent takes it at its next TOOL
//! BOUNDARY — after an action completes and before it chooses the next one.
//! That is the only place in a turn where new information can change what
//! happens next without corrupting anything: the action just taken is
//! recorded, no request is in flight, and the transcript is about to be
//! rendered for the next model call anyway. The turn keeps its context, its
//! step budget and its journal, and the words arrive in time to matter.
//!
//! It sits in the core, like [`crate::nest`], because its two ends are on
//! opposite sides of the crate graph: every frontend writes to it, and the
//! agent runtime drains it.
//!
//! A file rather than the child's stdin. Stdin is the turn's own input and is
//! consumed before the loop starts; a second write to it would either be
//! swallowed or be read as part of the task. It also has to work for a child
//! nobody holds a pipe to — a detached run is exactly the case where "let me
//! add one thing" is most needed and least reachable.
//!
//! Unlike the input inlet, which holds one delivery, this accumulates: someone
//! may type three thoughts while the agent works, and all three are theirs.
//! Draining takes them all, in order, and clears the file.

use std::path::{Path, PathBuf};

/// Environment variable carrying one turn's inbox file.
pub const PATH_ENV: &str = "KAOS_AGENT_INBOX";

/// Separates one message from the next in the sidecar.
///
/// A character no keyboard produces and no model writes, so a message cannot
/// contain the separator and split itself in two.
const SEPARATOR: &str = "\x1e\n";

/// Resolve the inbox path once when a hosted child is constructed.
#[must_use]
pub fn path_from_env() -> Option<PathBuf> {
    std::env::var_os(PATH_ENV)
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
}

/// Hand a message to a turn already in flight (called by the host).
///
/// Appends, so a second thought does not overwrite the first. An empty message
/// is refused rather than delivered as a blank interruption the agent has to
/// interpret.
///
/// # Errors
///
/// Returns an I/O error when the message cannot be recorded.
pub fn send(path: &Path, message: &str) -> std::io::Result<()> {
    let message = message.trim();
    if message.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "an empty message is not a message",
        ));
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let joined = if existing.is_empty() {
        message.to_string()
    } else {
        format!("{existing}{SEPARATOR}{message}")
    };
    std::fs::write(path, joined)
}

/// Take everything said since the last check, clearing it (called by the
/// child).
///
/// Renamed before it is read, not deleted after. A message sent in the window
/// between reading and clearing would otherwise be thrown away unread — the
/// one failure this channel must not have, because the sender watched their
/// words be accepted and would have no way to know they were dropped.
///
/// A missing file means nothing has been said, which is the normal case at
/// every boundary.
#[must_use]
pub fn drain(path: &Path) -> Vec<String> {
    let taking = path.with_extension("taking");
    // A leftover from a child that died mid-drain: its messages were never
    // read, and they are still the person's. Fold them in ahead of anything
    // new rather than stepping over them.
    let carried = std::fs::read_to_string(&taking).unwrap_or_default();
    let fresh = match std::fs::rename(path, &taking) {
        Ok(()) => std::fs::read_to_string(&taking).unwrap_or_default(),
        // Nothing to take. Still clear the carry-over below.
        Err(_) => String::new(),
    };
    let _ = std::fs::remove_file(&taking);
    let mut messages = Vec::new();
    for chunk in [carried, fresh] {
        messages.extend(
            chunk
                .split(SEPARATOR)
                .map(str::trim)
                .filter(|message| !message.is_empty())
                .map(str::to_string),
        );
    }
    messages
}

/// Everything said to this turn, from the path its environment names.
///
/// `Vec::new()` when no inbox was given, so a child launched by something that
/// does not offer this is unaffected.
#[must_use]
pub fn drain_from_env() -> Vec<String> {
    path_from_env().map(|path| drain(&path)).unwrap_or_default()
}

/// How a mid-turn message is put to the mind.
///
/// Labelled, and labelled as a person speaking. An unlabelled string appended
/// to a tool observation reads as output — as something the agent's own action
/// produced — and an agent that mistakes an instruction for an observation will
/// treat "check the other file" as a fact about the file it just read.
///
/// It is framed as an INTERRUPTION, not as a note to bear in mind. The
/// difference is what the mind does next. Told to "take this into account", a
/// model reliably finishes the plan it had and mentions the new message at the
/// end — which is the behaviour of somebody who did not listen. Told that the
/// work stopped, that the plan is void, and that this is the instruction now,
/// it re-plans. The person typed mid-turn because they wanted the *current*
/// direction changed; anything less is a slower way of ignoring them.
///
/// `abandoned` names the actions that were dropped, so the mind can re-issue
/// whichever still apply rather than guessing what did and did not happen. An
/// interruption that left that ambiguous would trade one kind of wrong work for
/// another.
#[must_use]
pub fn framed(messages: &[String], abandoned: &[String]) -> Option<String> {
    framed_for(messages, abandoned, "")
}

/// [`framed`], with the request the turn is working on restated.
///
/// A mid-turn message is heard at once — that is the point of it — but it is
/// not the whole request. Framed as "this is your instruction now", several
/// of them in a row left a mind holding only the latest aside and the
/// original task gone, which is what queueing messages in Telegram did. So
/// the request is said again beside the message, and the message changes it
/// only where it actually does.
#[must_use]
pub fn framed_for(messages: &[String], abandoned: &[String], original: &str) -> Option<String> {
    if messages.is_empty() {
        return None;
    }
    let mut out = String::from(
        "INTERRUPTION. The person you are working for said this just now, while you \
         were working. Your work has been STOPPED here to give it to you.",
    );
    if !abandoned.is_empty() {
        out.push_str(
            "\n\nThese actions you had chosen were NOT carried out, and nothing they \
             would have done has happened:",
        );
        for action in abandoned {
            out.push_str("\n  - ");
            out.push_str(action);
        }
    }
    out.push_str(
        "\n\nHear it now, before your next action. Your request still stands unless \
         this message changes it: where it changes, narrows or replaces the request, \
         the new message wins; where it adds something, asks something on the side \
         or corrects a detail, fold it in and keep working toward the request. \
         Re-plan from what you actually know, say in one line how you have taken \
         it into account, and do not finish the previous plan first and mention \
         this at the end.",
    );
    let original = original.trim();
    if !original.is_empty() {
        let kept: String = original.chars().take(2000).collect();
        out.push_str("\n\nYOUR REQUEST, which still stands:\n");
        out.push_str(&kept);
        if original.chars().count() > 2000 {
            out.push('…');
        }
        out.push_str("\n\nTHE MESSAGE:");
    }
    for message in messages {
        out.push_str("\n\n");
        out.push_str(message);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "kaos-inbox-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("taking"));
        path
    }

    #[test]
    fn everything_said_arrives_once_and_in_order() {
        let path = scratch("order");
        send(&path, "first").unwrap();
        send(&path, "second").unwrap();
        assert_eq!(drain(&path), vec!["first", "second"]);
        assert!(drain(&path).is_empty(), "a drained inbox is empty");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_message_sent_during_a_drain_is_not_lost() {
        let path = scratch("race");
        send(&path, "early").unwrap();
        // The window the rename closes: the file is taken, and a send lands
        // before it is read. It creates the path anew, so nothing is dropped.
        let taking = path.with_extension("taking");
        std::fs::rename(&path, &taking).unwrap();
        send(&path, "late").unwrap();
        let taken = drain(&path);
        assert_eq!(taken, vec!["early", "late"], "the carry-over comes first");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_empty_message_is_refused_rather_than_delivered_blank() {
        let path = scratch("empty");
        assert!(send(&path, "   \n ").is_err());
        assert!(drain(&path).is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_mid_turn_message_is_framed_as_an_interruption_not_a_footnote() {
        assert_eq!(framed(&[], &[]), None, "nothing said, nothing added");
        let out = framed(&["use the other file".to_string()], &[]).expect("framed");
        assert!(out.contains("INTERRUPTION"));
        assert!(out.contains("use the other file"));
        // The whole point. Told merely to "take this into account", a model
        // finishes the plan it had and mentions the message at the end, which
        // is what not listening looks like.
        assert!(
            out.contains("Hear it now, before your next action"),
            "it is heard at once, not at the end: {out}"
        );
        assert!(out.contains("do not finish the previous plan first"));
        // Found in Telegram: a run of these left only the latest aside. The
        // request is said again, and a message changes it only where it does.
        let kept = framed_for(
            &["also check the tests".to_string()],
            &[],
            "Fix the login bug.",
        )
        .unwrap();
        assert!(
            kept.contains("YOUR REQUEST, which still stands:\nFix the login bug."),
            "{kept}"
        );
        assert!(kept.contains("still stands unless this message changes it"));
        assert!(kept.ends_with("also check the tests"));
    }

    #[test]
    fn an_interruption_says_what_was_dropped_so_it_can_be_reissued() {
        let out = framed(
            &["actually check the other one".to_string()],
            &["read src/tui.rs".to_string(), "bash cargo test".to_string()],
        )
        .expect("framed");
        assert!(out.contains("were NOT carried out"));
        assert!(out.contains("read src/tui.rs"));
        assert!(out.contains("bash cargo test"));
        // Leaving that ambiguous trades one kind of wrong work for another: a
        // mind that cannot tell what ran will either redo it or skip it.
        assert!(out.contains("nothing they would have done has happened"));
    }
}
