// SPDX-License-Identifier: AGPL-3.0-only
//! The dependency-free heart of Kaos.
//!
//! Everything here is pure and std-only (bar the Rebis parser the mandala
//! model needs): no terminal, no window, no rendering, no network. That is the
//! point of the split — both front-ends, the ratatui terminal app and the egui
//! visual editor, are thin shells over this crate, and every rule they share
//! lives here once and is tested without either of them on screen.
//!
//! - [`config`] — the persistent, non-secret settings file.
//! - [`chaos`] — the stance: compose the work as a program, then run it.
//! - [`chat`] — shared Rebis-aware conversation and run-context prompts.
//! - [`theme`] — the monochrome palette and its two modes.
//! - [`sessions`] — durable chat transcripts.
//! - [`runs`] — deterministic, offline evaluation of a program.
//! - [`sigils`] — the personal library of saved Rebis programs.
//! - [`tabs`] — an ordered set of tabs, generic over what they hold.
//! - [`visual`] — the mandala model, Rebis code generation and loading.
//! - [`music`] — a program as sound: Fibonacci numbers, and a small synth.
//! - [`dream`] — what a run's `(! A)` decided to remember after it ended.

pub mod amnesia;
pub mod authority;
pub mod auto;
pub mod binary;
pub mod chaos;
pub mod chat;
pub mod collection;
pub mod config;
pub mod context_budget;
pub mod contracts;
pub mod cost;
pub mod dispatch;
pub mod dream;
pub mod fold;
pub mod inbox;
pub mod ink;
pub mod jobs;
pub mod ledger;
pub mod math_expert;
pub mod memdex;
pub mod memory;
pub mod music;
pub mod native;
pub mod nest;
pub mod outcome;
pub mod pneuma;
pub mod processes;
pub mod recall;
pub mod receipt;
pub mod multiverse_run_log;
pub mod recovery;
pub mod retained;
pub mod run_graph;
pub mod run_log;
pub mod run_model;
pub mod runs;
pub mod schedule;
pub mod scheduling;
pub mod sandbox;
pub mod scribe;
pub mod sessions;
pub mod spend_view;
pub mod sigils;
pub mod star;
pub mod symbolic_context;
pub mod tabs;
pub mod test_scratch;
pub mod theme;
pub mod think;
pub mod tiers;
pub mod tokens;
pub mod visual;
pub mod write_behind;

/// Serialises every test that repoints `KAOS_SESSION_DIR`.
///
/// The variable is process-wide and cargo runs these on threads of ONE
/// process, so two tests that both point it somewhere are two tests writing
/// one cell. It lived in `collection::tests` while that was the only module
/// doing it; `processes::tests` then needed the same thing for the reaper —
/// which reads the session store to find the background turns it must not
/// delete — and a second private lock is not a lock at all. The two modules
/// raced: one set the variable and the other REMOVED it, so whichever ran
/// second decided, and the collection tests began failing in full-suite runs
/// while passing alone.
#[cfg(test)]
pub(crate) static SESSION_DIR_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
