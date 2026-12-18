//! The dispatch contract has one home.
//!
//! There were two implementations of the dispatch protocol in this crate:
//! this standalone module — an earlier draft, referenced only by `lib.rs` —
//! and the one the live dispatch path actually drives,
//! [`crate::host::dispatch_protocol`], written over the run journal and
//! called by `delivery_dispatch.rs`. Keeping both invited edits to the dead
//! one, so the dead one is gone: this module is now a re-export of the live
//! protocol, and `crate::dispatch_protocol::…` paths keep resolving to it.
//!
//! The earlier draft's own `#[cfg(test)]` module died with the code it
//! exercised. The live protocol's tests live beside it, in `host.rs`'s test
//! module, and cover the lease, idempotency, digest and receipt behaviour
//! the dispatch path depends on.

pub use crate::host::dispatch_protocol::*;
