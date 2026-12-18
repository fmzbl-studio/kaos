//! The memdex: memory shown as an index, fetched by key.
//!
//! Implemented in Rebis — [`rebis_lang::memdex`] — so the same compression
//! serves every host of the language: a prompt carries one short line per
//! memory (`m:` key, a few words of gist) and `recall` fetches a memory whole
//! by its key. Chats, Abraxas, the universes' chronicles and every agent's
//! observations index into stores of this one shape; see `docs/MEMDEX.md`.
//!
//! Kaos adds only its own name for the variable that hands a spawned agent
//! the stores its prompt's keys come from.

use std::path::PathBuf;

pub use rebis_lang::memdex::{
    gist, key_of, keys_in, observe, resolve, Entry, Item, Store, GIST, MAX_TEXT, PREFIX, SHORT,
};

/// Environment: extra stores (a path list, like `PATH`) that `recall` also
/// resolves keys in. A host sets it for an agent it spawns so the keys the
/// agent's prompt shows from its universe resolve in that agent's process.
pub const STORES_ENV: &str = "KAOS_MEMDEX_STORES";

/// The stores named by [`STORES_ENV`].
#[must_use]
pub fn stores_from_env() -> Vec<PathBuf> {
    rebis_lang::memdex::stores_from_env_var(STORES_ENV)
}
