//! Screenshot scaffolding pointer, not a runnable surface.
//!
//! The folded-rite screenshots are captured from the real binary
//! (`target/debug/kaos-visual`) pointed at a scratch project via
//! `KAOS_PLEROMA`, so the fold renders through the same
//! persistence path a restart uses. The driver lives at
//! `.specula/kaos-fold-shots.py`; this example only exists so
//! `cargo build --examples` stays green without reaching into the
//! crate-private `Editor`.
fn main() {
    println!(
        "see .specula/kaos-fold-shots.py — run target/debug/kaos-visual with KAOS_PLEROMA set"
    );
}
