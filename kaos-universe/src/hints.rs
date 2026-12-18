//! Hint grants: how many hint shots a universe's beings get per run.
//!
//! A universe can set its beings a puzzle and ration the help: each worker's
//! run starts with a few hint shots, spends one per question to an oracle, and
//! gets one back every so many steps. The mechanism is the agent loop's
//! ([`kaos_agent::hint`]); this module holds the half that belongs to the
//! Universe: who is granted what, kept on disk beside the laws.
//!
//! A grant is either universe-wide or for one God's beings, and the God's own
//! wins — a God working the hard puzzle can be given more, or none, without
//! touching its neighbours. Unlike a law, a grant does not travel through
//! bonds: hints are a budget, and a budget one universe sets should not be
//! spent by another.

use serde_json::{json, Value};

use crate::universes::Universe;
use crate::{atomic_write, stamp};

/// One grant of hint shots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    /// Shots a run starts with, and the most it can hold.
    pub shots: usize,
    /// Steps between two returning shots.
    pub every: usize,
    /// The model that answers. Empty means the being's own.
    pub oracle: String,
    /// Empty for the whole universe; a God id for that God's beings alone.
    pub god: String,
    pub granted: u64,
}

impl Grant {
    /// A grant, clamped the way the loop will clamp it, so what the universe
    /// records is what a run actually gets.
    ///
    /// # Errors
    ///
    /// Returns a message for a grant of no shots — withhold hints instead.
    pub fn new(shots: usize, every: usize, oracle: &str) -> Result<Self, String> {
        if shots == 0 {
            return Err(
                "a hint grant needs at least one shot; withhold hints to take them away".into(),
            );
        }
        Ok(Self {
            shots: shots.min(kaos_agent::hint::MAX_SHOTS),
            every: every.max(kaos_agent::hint::MIN_EVERY),
            oracle: oracle.trim().to_string(),
            god: String::new(),
            granted: stamp(),
        })
    }

    /// The same grant, for one God's beings only.
    #[must_use]
    pub fn for_god(mut self, god: &str) -> Self {
        self.god = god.trim().to_string();
        self
    }

    #[must_use]
    pub fn saved(&self) -> Value {
        json!({"shots":self.shots,"every":self.every,"oracle":self.oracle,"god":self.god,"granted":self.granted})
    }

    #[must_use]
    pub fn restored(value: &Value) -> Option<Self> {
        let shots = usize::try_from(value["shots"].as_u64()?).ok()?;
        let every = usize::try_from(value["every"].as_u64().unwrap_or(20)).ok()?;
        let mut grant =
            Self::new(shots, every, value["oracle"].as_str().unwrap_or_default()).ok()?;
        grant.god = value["god"].as_str().unwrap_or_default().to_string();
        grant.granted = value["granted"].as_u64().unwrap_or_default();
        Some(grant)
    }

    /// How a worker process is told: the variables
    /// [`kaos_agent::hint::Hints::from_env`] reads.
    #[must_use]
    pub fn env(&self) -> Vec<(String, String)> {
        vec![
            (
                "KAOS_HINTS".into(),
                format!("{}/{}", self.shots, self.every),
            ),
            ("KAOS_HINT_MODEL".into(), self.oracle.clone()),
        ]
    }

    /// The allowance for one run, answered by `oracle` when the grant names
    /// one and by `own` otherwise.
    #[must_use]
    pub fn hints(&self, own: &kaos_agent::provider::Spec) -> Option<kaos_agent::hint::Hints> {
        let spec = if self.oracle.is_empty() {
            own.clone()
        } else {
            kaos_agent::provider::Spec::parse(&self.oracle)
        };
        kaos_agent::hint::Hints::new(
            self.shots,
            self.every,
            std::sync::Arc::new(kaos_agent::conductor::ProviderChat {
                spec,
                timeout_s: kaos_core::config::chat_timeout_s(),
                sampling: None,
            }),
        )
    }

    /// One line a person can read.
    #[must_use]
    pub fn describe(&self) -> String {
        format!(
            "sophia: {} hint{}, one back every {} steps{}",
            self.shots,
            if self.shots == 1 { "" } else { "s" },
            self.every,
            if self.oracle.is_empty() {
                String::new()
            } else {
                format!(", speaking through {}", self.oracle)
            }
        )
    }
}

/// Every grant this universe made, universe-wide first.
#[must_use]
pub fn read(universe: &Universe) -> Vec<Grant> {
    let mut grants: Vec<Grant> = std::fs::read_to_string(universe.hints_path())
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value["grants"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(Grant::restored)
        .collect();
    grants.sort_by_key(|grant| !grant.god.is_empty());
    grants
}

/// Make or replace the grant at this grant's scope.
///
/// # Errors
///
/// Returns a message when the file cannot be written.
pub fn grant(universe: &Universe, grant: &Grant) -> Result<(), String> {
    let mut grants: Vec<Grant> = read(universe)
        .into_iter()
        .filter(|existing| existing.god != grant.god)
        .collect();
    grants.push(grant.clone());
    write(universe, &grants)
}

/// Take the grant at one scope away: `god` empty for the universe-wide one.
///
/// # Errors
///
/// Returns a message when there was no grant there, or the file cannot be
/// written.
pub fn withhold(universe: &Universe, god: &str) -> Result<(), String> {
    let grants = read(universe);
    let kept: Vec<Grant> = grants
        .iter()
        .filter(|grant| grant.god != god.trim())
        .cloned()
        .collect();
    if kept.len() == grants.len() {
        return Err(if god.trim().is_empty() {
            format!("{} grants no hints", universe.id)
        } else {
            format!(
                "{} grants god {} no hints of its own",
                universe.id,
                god.trim()
            )
        });
    }
    write(universe, &kept)
}

/// What one God's beings get: its own grant, else the universe's, else none.
#[must_use]
pub fn binding(universe: &Universe, god: &str) -> Option<Grant> {
    let grants = read(universe);
    grants
        .iter()
        .find(|grant| !grant.god.is_empty() && grant.god == god)
        .or_else(|| grants.iter().find(|grant| grant.god.is_empty()))
        .cloned()
}

fn write(universe: &Universe, grants: &[Grant]) -> Result<(), String> {
    atomic_write(
        &universe.hints_path(),
        &json!({"grants":grants.iter().map(Grant::saved).collect::<Vec<_>>(),"updated":stamp()})
            .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::universes::Registry;

    #[test]
    fn a_gods_own_grant_outranks_the_universes_and_withholding_is_scoped() {
        let root = std::env::temp_dir().join(format!("kaos-hints-{}", stamp()));
        let mut registry = Registry::open_in(&root).unwrap();
        let here = registry.create("here", "Here").unwrap();
        assert_eq!(
            binding(&here, "a1b2"),
            None,
            "nothing granted, nothing held"
        );

        grant(&here, &Grant::new(2, 15, "").unwrap()).unwrap();
        grant(
            &here,
            &Grant::new(5, 8, "openrouter/some-oracle")
                .unwrap()
                .for_god("a1b2"),
        )
        .unwrap();
        assert_eq!(
            binding(&here, "beef").unwrap().shots,
            2,
            "the universe's grant"
        );
        let own = binding(&here, "a1b2").unwrap();
        assert_eq!((own.shots, own.every), (5, 8), "the God's own wins");
        assert_eq!(
            own.env(),
            vec![
                ("KAOS_HINTS".to_string(), "5/8".to_string()),
                (
                    "KAOS_HINT_MODEL".to_string(),
                    "openrouter/some-oracle".to_string()
                ),
            ]
        );

        // Granting again at a scope replaces, never stacks.
        grant(&here, &Grant::new(3, 15, "").unwrap()).unwrap();
        assert_eq!(read(&here).len(), 2);
        assert_eq!(binding(&here, "beef").unwrap().shots, 3);

        withhold(&here, "a1b2").unwrap();
        assert_eq!(
            binding(&here, "a1b2").unwrap().shots,
            3,
            "back to the universe's"
        );
        assert!(withhold(&here, "a1b2").is_err());
        withhold(&here, "").unwrap();
        assert_eq!(binding(&here, "a1b2"), None);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_grant_is_clamped_to_what_a_run_will_actually_get() {
        let grant = Grant::new(99, 0, " ").unwrap();
        assert_eq!(grant.shots, kaos_agent::hint::MAX_SHOTS);
        assert_eq!(grant.every, kaos_agent::hint::MIN_EVERY);
        assert!(grant.oracle.is_empty());
        assert!(Grant::new(0, 10, "").is_err());
        assert_eq!(Grant::restored(&grant.saved()).unwrap().shots, grant.shots);
        assert_eq!(
            Grant::new(1, 20, "").unwrap().describe(),
            "sophia: 1 hint, one back every 20 steps"
        );
    }
}
