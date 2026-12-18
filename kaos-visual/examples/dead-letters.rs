//! The dead-letter path of the mid-turn inbox: what happens to a message
//! that was sent to a turn which ended without ever taking it.
//!
//! Run with, from `kaos-visual`:
//!
//! ```text
//! cargo run --example dead-letters
//! ```
//!
//! A message typed while a conversation is working is handed to that
//! conversation's inbox file and recorded in the transcript as said —
//! see `kaos_core::inbox`. The turn is supposed to take it at its next
//! tool boundary. But a turn can die first: it can finish without
//! reaching another boundary, or run on a subscription CLI whose own
//! tool loop Kaos does not drive and which therefore has no boundary to
//! offer. The message is then a DEAD LETTER — written, watched being
//! accepted, never heard.
//!
//! Nobody can un-send at the source, so the terminal app does the next
//! best thing when the job ends: `App::poll_actions` (src/lib.rs, beside
//! where the inbox is handed out) drains the inbox via `Desk::take_unread`
//! (src/actions.rs), finds the lines it
//! recorded on
//! the sender's behalf, un-records them and queues them — so the words
//! go out as the next turn and are heard by an actual mind, instead of
//! sitting in the transcript as something the conversation apparently
//! ignored. This example walks that path against a real inbox file,
//! `kaos_core::inbox` doing the work and only the terminal's `App`
//! standing in for.

use std::path::Path;

fn main() {
    // A scratch inbox, the way the TUI makes one per `code` job: per
    // process and per job, and any leftover from a previous holder of the
    // path removed first, so its messages are never read as ours.
    let inbox =
        std::env::temp_dir().join(format!("kaos-example-dead-letters-{}", std::process::id()));
    let _ = std::fs::remove_file(&inbox);
    let _ = std::fs::remove_file(inbox.with_extension("taking"));

    // ── 1. The person speaks mid-turn ────────────────────────────────────
    //
    // `inbox::send` appends, so a second thought does not overwrite the
    // first. The TUI also records the line in the session at this moment,
    // on the assumption the turn will take it — that recorded copy is
    // what reclaim undoes later.
    kaos_core::inbox::send(&inbox, "and the dead letters?").unwrap();
    kaos_core::inbox::send(&inbox, "the ones the turn never read").unwrap();
    println!("1. said to the working turn (the file as it lies on disk):");
    println!("{}", indented(&std::fs::read_to_string(&inbox).unwrap()));

    // ── 2. The turn ends without taking it ───────────────────────────────
    //
    // No tool boundary was reached: the agent finished, or its tool loop
    // is one Kaos does not drive. The file survives the turn. The words
    // do not survive as heard.
    println!("2. the turn ends; the inbox file is still there, still unread");

    // ── 3. Reclaim: drain what was left behind ───────────────────────────
    //
    // `drain` takes everything and clears the file, renaming before it
    // reads — a message arriving during the drain itself lands in the
    // new file and is never lost. Both lines come back, in order.
    let unread = kaos_core::inbox::drain(&inbox);
    println!(
        "3. reclaimed {} message(s) the turn never read:",
        unread.len()
    );
    for message in &unread {
        println!("     ⇄ {message:?}");
    }
    assert_eq!(unread.len(), 2, "everything said arrives, in order");

    // ── 4. Un-record, and queue as the next turn ─────────────────────────
    //
    // The body of the reclaim in App::poll_actions, shown without a terminal: the
    // recorded copy is removed (so sending it does not double it in the
    // transcript) and the line is queued at the front, in reverse, so the
    // original order survives ahead of anything typed since. Dispatch
    // then sends it as its own turn and the ordinary path records it
    // again, in its real place.
    let mut recorded: Vec<String> = vec![
        "and the dead letters?".to_string(),
        "the ones the turn never read".to_string(),
    ];
    let mut queue: Vec<String> = Vec::new();
    for message in unread.iter().rev() {
        if let Some(index) = recorded.iter().rposition(|turn| turn == message) {
            recorded.remove(index);
        }
        queue.insert(0, message.clone());
    }
    println!("4. un-recorded; the transcript now holds {recorded:?}");
    println!("   queued as the next turn: {queue:?}");
    assert!(queue == vec!["and the dead letters?", "the ones the turn never read"]);
    println!("\nthe dead letters are delivered: sent as their own turn, said in\nthe transcript once, and heard by a mind this time.");

    // ── 5. The one failure this channel must not have ────────────────────
    //
    // A send that lands while a drain is in progress: the file was
    // renamed away, so the write creates it anew and the next drain folds
    // it in ahead of anything newer. The sender watched their words be
    // accepted; dropping them unread is not allowed to happen.
    kaos_core::inbox::send(&inbox, "late, but it lands").unwrap();
    std::fs::rename(&inbox, inbox.with_extension("taking")).unwrap();
    kaos_core::inbox::send(&inbox, "sent during the drain").unwrap();
    let taken = kaos_core::inbox::drain(&inbox);
    println!("5. a send racing a drain is still delivered: {taken:?}");
    assert_eq!(taken, vec!["late, but it lands", "sent during the drain"]);
    assert!(
        kaos_core::inbox::drain(&inbox).is_empty(),
        "a drained inbox is empty"
    );

    cleanup(&inbox);
}

fn cleanup(inbox: &Path) {
    let _ = std::fs::remove_file(inbox);
    let _ = std::fs::remove_file(inbox.with_extension("taking"));
}

fn indented(text: &str) -> String {
    text.lines()
        .map(|line| format!("     {line:?}"))
        .collect::<Vec<_>>()
        .join("\n")
}
