//! Vigils: what makes a being permanent.
//!
//! A consecrated being is charged with its vigil again every time it has been
//! idle for its interval, for as long as its God is running. That is the whole
//! mechanism — no scheduler, no daemon, no second process. A vigil turn that
//! answers exactly `nothing` does not wake the being's lord, which is Rebis's
//! own refusal convention and the only reason a watcher can run all day without
//! burying its manager in reports.

use serde_json::{json, Value};

/// The floor on how often a vigil may fire. A being that wakes every few
/// seconds is a spend loop, not a watcher.
pub const MINIMUM_SECONDS: u64 = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vigil {
    /// Seconds of idleness before the charge is delivered again.
    pub every: u64,
    /// What the being is asked, every time.
    pub charge: String,
    /// When it last fired, in epoch milliseconds; 0 means never.
    pub last: u64,
}

impl Vigil {
    /// A vigil, with the interval clamped to something a wallet survives.
    ///
    /// # Errors
    ///
    /// Returns a message when the charge is empty.
    pub fn new(every: u64, charge: &str) -> Result<Self, String> {
        if charge.trim().is_empty() {
            return Err("a vigil needs something to ask".into());
        }
        Ok(Self {
            every: every.max(MINIMUM_SECONDS),
            charge: charge.trim().to_string(),
            last: 0,
        })
    }

    #[must_use]
    pub fn saved(&self) -> Value {
        json!({"every":self.every,"charge":self.charge,"last":self.last})
    }

    #[must_use]
    pub fn restored(value: &Value) -> Option<Self> {
        let charge = value["charge"].as_str()?.to_string();
        if charge.trim().is_empty() {
            return None;
        }
        Some(Self {
            every: value["every"]
                .as_u64()
                .unwrap_or(MINIMUM_SECONDS)
                .max(MINIMUM_SECONDS),
            charge,
            last: value["last"].as_u64().unwrap_or_default(),
        })
    }

    /// Whether the charge should be delivered now.
    ///
    /// `busy` covers a being that is working or has anything queued: a vigil
    /// never interrupts, it only fills silence. The interval is measured from
    /// the last firing, so a being that was busy for an hour is asked once when
    /// it goes quiet rather than sixty times in a row.
    #[must_use]
    pub const fn due(&self, now: u64, busy: bool) -> bool {
        !busy && now >= self.last + self.every * 1000
    }

    /// Whether the charge should be delivered now, when the being's own time
    /// ran `lived` milliseconds since the last firing (see [`crate::time`]).
    /// Its time may run faster than the wall, but never the wallet: the wall
    /// must still have passed [`MINIMUM_SECONDS`] since it last fired.
    #[must_use]
    pub const fn due_after(&self, now: u64, busy: bool, lived: u64) -> bool {
        !busy
            && (self.last == 0
                || lived >= self.every * 1000 && now >= self.last + MINIMUM_SECONDS * 1000)
    }

    /// What a vigil turn looks like to the being that receives it.
    ///
    /// The firing's own time is stamped into the envelope, and that stamp is
    /// the watch's per-firing identity: the host keys the attempt bound on a
    /// digest of this text, so a standing watch whose words never change must
    /// not present the same bytes firing after firing. It did once, and the
    /// consequence was exactly the defect this stamp removes: one operation id
    /// re-derived forever, eight lifetime attempts spent, and the watch refused
    /// for the rest of its life with "attempt 9 exceeds the host bound of 8".
    /// Callers set [`Self::last`] to the firing time before asking for the
    /// envelope, so the stamp names the firing, and two firings can never share
    /// it — [`Self::due`] admits at least [`MINIMUM_SECONDS`] between them.
    ///
    /// The stamp is appended after the charge, so a one-shot charge's text —
    /// and therefore its operation id — is unchanged by this. Only a watch
    /// carries it, and only because a watch is the thing that repeats.
    #[must_use]
    pub fn envelope(&self) -> String {
        format!(
            "VIGIL\nYou are a permanent being: this is your standing watch, not a new assignment. Carry it out with the tools and context you have.\nIf there is nothing to report — nothing changed, nothing needs doing — answer exactly `nothing` so your lord is not woken. Otherwise report only what is new since your last watch.\n\n{}\n\n[watch stamp: this firing began at {}. It names the firing only — the standing charge above is unchanged; carry it out as written.]",
            self.charge, self.last
        )
    }

    /// Whether a completed vigil turn should stay silent.
    #[must_use]
    pub fn quiet(reply: &str) -> bool {
        let reply = reply.trim();
        reply.eq_ignore_ascii_case("nothing") || reply.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vigil_fills_silence_without_interrupting_or_running_hot() {
        let mut vigil = Vigil::new(5, "Check the build.").unwrap();
        assert_eq!(vigil.every, MINIMUM_SECONDS, "intervals are clamped");
        assert!(
            vigil.due(crate::stamp(), false),
            "a new vigil fires at once"
        );
        assert!(
            !vigil.due(crate::stamp(), true),
            "never while the being is working"
        );
        vigil.last = 1_000_000;
        assert!(!vigil.due(1_030_000, false));
        assert!(vigil.due(1_060_000, false));
        assert_eq!(Vigil::restored(&vigil.saved()).unwrap(), vigil);
        assert!(Vigil::new(60, "  ").is_err());
        assert!(Vigil::quiet(" Nothing "));
        assert!(!Vigil::quiet("the build is red"));
        assert!(vigil.envelope().contains("Check the build."));
    }
}
