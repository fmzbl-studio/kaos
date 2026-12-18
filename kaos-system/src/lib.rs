// SPDX-License-Identifier: AGPL-3.0-only
//! **kaos-system** — a framework for building AI systems that are checked,
//! priced and reusable before they are run.
//!
//! A system here is not a prompt and not a pile of glue. It is a
//! [`System`]: a manifest saying what it is, a [`Contract`] saying what it
//! takes and promises, a [`Profile`] saying what it refuses to spend, and an
//! executable Rebis program. You can build one from Rust, from a JSON file,
//! from the command line, from a conversation with a model, or by drawing it
//! — and all five produce the same artifact, because there is only one.
//!
//! ```no_run
//! use kaos_system::{Edit, Endpoint, System, Target};
//!
//! let mut system = System::default();
//! system.apply_all(kaos_system::spec::edit::parse(
//!     "/name Change Reviewer
//!      /about Reads a diff and says whether it is sound.
//!      /input diff: the change to read
//!      /expect grounded: every objection quotes the diff
//!      /ceiling 4
//!      /place source as change
//!      /place escalate as review
//!      /place out as verdict
//!      /wire change -> review
//!      /wire review -> verdict",
//! ).edits)?;
//!
//! let built = system.ready()?;          // validated, compiled, priced, under its ceiling
//! println!("{} calls at least", built.price.fires);
//! system.save("reviewer.system.json")?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # The four ideas the rest follows from
//!
//! **The system is one artifact.** Authoring, review, storage, execution and
//! reuse all address the same [`System`]. A framework with a design-time
//! model and a separate run-time model is a framework whose two models
//! disagree in production, and the disagreement is discovered by a user.
//!
//! **Shapes, not primitives.** A node graph hands you `->`, `%` and `[]` and
//! lets you assemble; you spend the day wiring, and the wiring is where the
//! mistakes are. The Rebis standard library already holds the compositions
//! worth having, several of them measured — so [`Element`] offers *those*: a
//! panel, an escalation, a verification, a refinement. Primitives are kept
//! to the few with no higher form. See [`spec::element`].
//!
//! **The price is provable and one-sided.** Rebis computes a floor: the
//! calls a program cannot avoid. Anything it cannot see through contributes
//! zero rather than a guess, so a system may spend more than the number,
//! never less. That is what makes it honest to show a price before the money
//! is spent, and what makes a budget refusal never a false alarm. See
//! [`spec::cost`].
//!
//! **Everything that edits, edits the same way.** A pointer on a canvas, a
//! line a model wrote, and a call from a build script all become one
//! [`Edit`], applied through one transactional door and checked by the same
//! language. An agent's system is under exactly the discipline yours is.
//! See [`spec::edit`].
//!
//! # Layout
//!
//! - [`spec`] — what a system is. Draws nothing, opens nothing, spends
//!   nothing.
//! - [`run`] — the gates, and the handoff to the Kaos host that executes.
//! - [`takes`] — kept runs, and the only kind of regression test a
//!   non-deterministic system admits.
//! - [`evaluate`] — replaying kept runs against a contract's expectations.
//! - [`mind`] — the one seam through which anything asks a model.
//! - [`session`] — a system and the conversation that built it, kept together.
//! - `ui` — the visual studio, behind the `studio` feature. The framework
//!   does not depend on it, which is why the command line and a build script
//!   can use all of the above without linking a window toolkit.

pub mod evaluate;
pub mod mind;
pub mod run;
pub mod session;
pub mod settings;
pub mod spec;
pub mod takes;

#[cfg(feature = "studio")]
pub mod ui;

pub use evaluate::{Evaluation, Judged, Verdict};
pub use mind::{Mind, Scripted};
pub use run::Outcome;
pub use session::Session;
pub use spec::{
    source_hash, Applied, Built, Component, Components, Contract, Done, Edit, EditError, Effort,
    Element, Endpoint, Expectation, Family, Field, Flow, Graph, Manifest, Node, NodeId, Policy,
    Position, Price, Profile, ProfileErrors, Program, Provenance, System, SystemError, Target,
    ValidationErrors, ValidationIssue, Wire, SPEC_VERSION,
};
pub use takes::{Take, Takes};

/// Where Kaos keeps what it keeps.
///
/// One root for sessions, components and everything else this crate writes,
/// so a portable `KAOS_HOME` moves all of it together rather than splitting
/// a person's work across two places depending on which part wrote it.
#[must_use]
pub fn kaos_home() -> std::path::PathBuf {
    std::env::var_os("KAOS_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".kaos")))
        .unwrap_or_else(|| std::path::PathBuf::from(".kaos"))
}
