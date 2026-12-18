//! The working indicator: the star, turning.
//!
//! Eight rays, and a run that is working sweeps through them. Every other
//! spinner in every other program is an arbitrary shape that rotates in place —
//! braille dots, a clock face, a bouncing bar — and says "still working" and
//! nothing else, because there is nothing else it could say. This one turns
//! through the same eight arms the game draws and the palette takes its colour
//! from, so the one figure the app has is also the one thing on screen that
//! moves.
//!
//! One ray is lit per frame rather than the whole figure being drawn, because a
//! status line has one row and the figure has two dimensions. Eight frames is a
//! full turn.

/// The eight rays, in angular order, starting at north and going clockwise.
///
/// The same eight arrows the star is drawn with elsewhere, so the spinner is a
/// piece of that drawing rather than a second alphabet for the same idea.
pub const RAYS: [char; 8] = ['↑', '↗', '→', '↘', '↓', '↙', '←', '↖'];

/// How long one ray holds. Matches the cadence the braille spinner ran at, so
/// nothing else about the status line has to change its rhythm.
pub const STEP_MS: u128 = 90;

/// How many frames one full turn takes: one per ray.
#[must_use]
pub fn frames() -> usize {
    RAYS.len()
}

/// Which ray is lit at this frame.
///
/// It turns one way and keeps turning. The walk this replaces went out and came
/// back, because a line has two ends and reaching one means turning around; a
/// circle has no ends, so there is nothing to turn around at and the cycle joins
/// up on its own.
#[must_use]
pub fn ray(frame: usize) -> usize {
    frame % frames()
}

/// The lit ray for a frame.
///
/// One column, always — see [`width`]. A spinner that changed width would shift
/// every column after it once per frame, which is the one thing a thing that
/// animates forever must not do to a status line.
#[must_use]
pub fn frame(index: usize) -> String {
    RAYS[ray(index)].to_string()
}

/// The frame for a run that has been working this long.
///
/// Driven by elapsed wall-clock rather than by a redraw count, so the star turns
/// at the same speed whether the UI is repainting sixty times a second or twice
/// — the same reason the braille spinner it replaces was.
#[must_use]
pub fn at(elapsed: std::time::Duration) -> String {
    frame((elapsed.as_millis() / STEP_MS) as usize)
}

/// What to paint where a run's state word goes.
///
/// A run that is actually working shows the star turning instead of the word
/// `RUNNING` — which loses nothing, because the star says the same thing and
/// says it while also showing that time is passing. Every other state keeps its
/// word: a queued or complete run has nothing moving to depict, and a paused one
/// has a model that has stopped, which is the one thing a turning star would be
/// lying about.
///
/// Taking the word rather than the state keeps this out of the run model: which
/// states mean "a model is running" is the caller's business, and this is only
/// about what gets drawn.
///
/// `elapsed` is the run's OWN age, so two runs started a second apart are on
/// different rays. A row of them turning in lockstep would read as one animation
/// rather than as several things each working.
#[must_use]
pub fn spinning(word: &str, working: bool, elapsed: std::time::Duration) -> String {
    if working {
        at(elapsed)
    } else {
        word.to_string()
    }
}

/// How many columns the indicator occupies, for a caller budgeting a line.
///
/// A constant, by construction — see [`frame`]. The arrows are East-Asian
/// ambiguous width, which every terminal this runs in renders as one column, and
/// which is also what the game's own drawing of the star assumes.
#[must_use]
pub fn width() -> usize {
    1
}

/// Turn the star on a plain line while a blocking call runs, then wipe the line.
///
/// The two front ends with their own repaint loops — the fullscreen terminal and
/// the visual editor — only need [`at`], because they are already redrawing and
/// can ask what to draw. A plain line-based screen has no such loop: it calls
/// something that takes two minutes and shows nothing at all until it returns.
/// This is the star for that case, so a program that is waiting on a mind looks
/// like one that is working rather than one that has hung.
///
/// The note goes BEFORE the star so a caller's own indentation survives — the
/// star is the last thing on the line and the line is erased when the work ends.
///
/// Written to STDERR, so it cannot get into piped output, and skipped entirely
/// when stderr is not a terminal: a spinner in a log file is thousands of lines
/// of carriage returns, and a test that captures output should see none of this.
///
/// The colour is [`current`](crate::theme::current)'s accent read ONCE, before
/// the work starts. That both keeps the drawing thread away from the palette and
/// is what makes this take the player's colour in the game: the tint is set
/// before the call, so the star turns in whatever magic they chose.
pub fn while_working<T>(note: &str, work: impl FnOnce() -> T) -> T {
    use std::io::{IsTerminal, Write};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Instant;

    if !std::io::stderr().is_terminal() {
        return work();
    }

    let done = Arc::new(AtomicBool::new(false));
    let turning = Arc::clone(&done);
    let note = note.to_string();
    let accent = crate::theme::current().accent;
    let drawn = note.chars().count() + 1 + width();
    let turner = std::thread::spawn(move || {
        let began = Instant::now();
        let mut showing = false;
        let mut out = std::io::stderr();
        while !turning.load(Ordering::Relaxed) {
            let waited = began.elapsed();
            if waited >= GRACE {
                let _ = write!(out, "\r{note} {}", crate::theme::fg(accent, &at(waited)));
                let _ = out.flush();
                showing = true;
            }
            // Polled far faster than the star turns, so the line clears the
            // instant the work is done rather than one ray later. The frame
            // still comes from the clock, so the cadence is the same as every
            // other front end's.
            std::thread::sleep(POLL);
        }
        // Erase what was drawn rather than leaving it above the answer: a
        // spinner's last frame is a lie the moment the work is done.
        if showing {
            let _ = write!(out, "\r{}\r", " ".repeat(drawn));
            let _ = out.flush();
        }
    });

    let outcome = work();
    done.store(true, Ordering::Relaxed);
    let _ = turner.join();
    outcome
}

/// How long a blocking call is allowed to take before it is worth saying so.
///
/// Work that returns inside this shows nothing at all. A spinner that appears
/// and vanishes inside a fifth of a second is a flicker, and a flicker reads as
/// a glitch rather than as progress.
pub const GRACE: std::time::Duration = std::time::Duration::from_millis(180);

/// How often [`while_working`] checks whether the work has finished.
const POLL: std::time::Duration = std::time::Duration::from_millis(15);

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The whole point of one ray at a time: a status line that re-lays-out once
    /// per frame forever is worse than no animation at all.
    #[test]
    fn every_frame_is_one_column_wide() {
        for index in 0..64 {
            assert_eq!(
                frame(index).chars().count(),
                width(),
                "frame {index} changed the indicator's width"
            );
        }
    }

    /// Every frame is a ray of the star and nothing else — no fallback dot, no
    /// blank while it comes round.
    #[test]
    fn every_frame_is_a_ray() {
        for index in 0..64 {
            let drawn = frame(index).chars().next().expect("a frame is not empty");
            assert!(RAYS.contains(&drawn), "frame {index} drew {drawn:?}");
        }
    }

    /// It turns: all eight rays, once each, in angular order, and the cycle
    /// joins up so the eighth is followed by the first.
    #[test]
    fn one_cycle_turns_through_every_ray_in_order() {
        let turn: Vec<usize> = (0..frames()).map(ray).collect();
        assert_eq!(turn, vec![0, 1, 2, 3, 4, 5, 6, 7], "{turn:?}");
        let drawn: Vec<String> = (0..frames()).map(frame).collect();
        assert_eq!(drawn, vec!["↑", "↗", "→", "↘", "↓", "↙", "←", "↖"]);
        assert_eq!(ray(frames()), 0, "the turn does not come round");
        assert_eq!(ray(frames() + 3), 3, "the turn does not keep going");
    }

    /// One ray at a time, never two — the eight arrows are distinct, so this is
    /// really a check that no frame is composed of more than one of them.
    #[test]
    fn exactly_one_ray_is_lit_per_frame() {
        for index in 0..64 {
            let drawn = frame(index);
            let lit = RAYS.iter().filter(|ray| drawn.contains(**ray)).count();
            assert_eq!(lit, 1, "frame {index} lit {lit} rays: {drawn:?}");
        }
    }

    /// The star stands in for the word, and only for the one word that means a
    /// model is working right now.
    #[test]
    fn only_a_working_run_shows_the_star() {
        let age = Duration::from_millis(STEP_MS as u64 * 2);
        assert_eq!(spinning("RUNNING", true, age), frame(2));
        assert_eq!(spinning("PAUSED", false, age), "PAUSED");
        assert_eq!(spinning("QUEUED", false, age), "QUEUED");
        assert_eq!(spinning("DONE", false, age), "DONE");
    }

    /// Two runs of different ages are on different rays, so a list of them reads
    /// as several things working rather than one animation.
    #[test]
    fn runs_of_different_ages_turn_out_of_step() {
        let young = spinning("RUNNING", true, Duration::ZERO);
        let older = spinning("RUNNING", true, Duration::from_millis(STEP_MS as u64 * 3));
        assert_ne!(young, older);
    }

    /// The work runs exactly once and its value comes back untouched. Under
    /// `cargo test` stderr is captured, so this also exercises the path that
    /// draws nothing — which is the path a log file and a pipe get.
    #[test]
    fn wrapping_a_blocking_call_returns_its_value() {
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let answer = while_working("asking", || {
            calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            "an answer".to_string()
        });
        assert_eq!(answer, "an answer");
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 1);
    }

    /// Instant work is not slowed down by being wrapped. A spinner that costs a
    /// frame of latency on every call would be paid for by work that never
    /// needed it.
    #[test]
    fn wrapping_instant_work_costs_nothing() {
        let before = std::time::Instant::now();
        for _ in 0..8 {
            while_working("asking", || ());
        }
        assert!(
            before.elapsed() < GRACE,
            "eight wrapped no-ops took {:?}",
            before.elapsed()
        );
    }

    /// The grace period has to outlast a frame or it is not a grace period —
    /// the star would appear before it could turn even once.
    #[test]
    fn the_grace_period_is_longer_than_a_ray() {
        assert!(GRACE.as_millis() > STEP_MS, "{GRACE:?} vs {STEP_MS}ms");
        assert!(POLL.as_millis() < STEP_MS, "polling slower than the turn");
    }

    /// The turn is driven by the clock, so it does not depend on how often the
    /// frontend happens to redraw.
    #[test]
    fn elapsed_time_chooses_the_frame() {
        assert_eq!(at(Duration::ZERO), frame(0));
        assert_eq!(at(Duration::from_millis(STEP_MS as u64)), frame(1));
        assert_eq!(at(Duration::from_millis(STEP_MS as u64 * 5)), frame(5));
        // A long-running job keeps turning rather than running off the end.
        assert_eq!(at(Duration::from_secs(3600)).chars().count(), width());
    }
}
