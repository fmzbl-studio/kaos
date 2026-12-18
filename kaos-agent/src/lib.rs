// SPDX-License-Identifier: AGPL-3.0-only
//! The agent runtime: how Kaos actually talks to a model.
//!
//! Providers and backends, the conductor's tool-using loop, the familiar, and
//! the pause/resume machinery. This is everything that fires a prompt, spawns a
//! child, or reaches the network — deliberately separated from the Pact, which
//! is pure, and from the front-ends, which only display what happens here.
//!
//! Nothing in this crate knows about a terminal or a window.

pub mod agent;
pub mod attach;
pub mod auth;
pub mod backend;
/// Reading the open web through `kaos-browser`: robots-respecting fetches, a
/// crawler, and a search index over what was crawled. Present only with the
/// `browser` feature; without it the older [`web`] tools stand alone.
#[cfg(feature = "browser")]
pub mod browsing;
/// Every mind a picker can offer, fetched and ranked in one place. See
/// [`catalogue::snapshot`] for what each surface reads. Fetching needs the HTTP
/// crates, so it is present with the `api` feature.
#[cfg(feature = "api")]
pub mod catalogue;
pub mod composer;
pub mod conductor;
pub mod familiar;
pub mod gate;
pub mod god;
#[cfg(feature = "api")]
pub mod hand;
pub mod hearing;
pub mod hint;
pub mod inference;
pub mod speaking;

pub mod myth;
pub mod pause;
pub mod progress;
pub mod provider;
/// The bounded, read-only catalogue of Rebis modules the `rebis_modules` tool
/// answers from: every embedded `std/*` module and the collection in force.
pub mod rebis_modules;
pub mod rebis_worktree;
pub mod scriptorium;
pub mod scry;
pub mod solve;
pub mod spiral;
#[cfg(feature = "api")]
pub mod stream;
pub mod pneuma;
/// Compatibility path for hosts importing agent turn events.
pub use pneuma as turn;
/// Retained images and bounded, derived visual observations shared by providers.
#[cfg(feature = "api")]
pub mod visual_memory;
pub mod web;
pub mod working_evidence;
