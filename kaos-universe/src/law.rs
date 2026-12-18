//! Laws: standing instructions every being reads, until they are repealed.
//!
//! A law is the passive half of "a ritual affects everything". It costs no
//! message, wakes nobody, and is read by every being in the universe at the
//! start of every turn — including beings that did not exist when it was
//! decreed. That is what makes it a law rather than a broadcast.
//!
//! Laws — the Fates of an Aeon — live in one Rebis record per universe,
//! `fates.rebis`, a `(fate …)` form each (a universe that kept them as JSON
//! before is read from `laws.json` until its next decree rewrites it), and
//! reach further through bonds:
//! [`in_force`] collects this universe's laws and then every universe its
//! `law` bonds reach, nearest first.

use serde_json::{json, Value};

use crate::universes::{Flow, Registry, Universe};
use crate::{atomic_write, stamp};

/// One standing instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Law {
    /// The handle it is repealed by. Decreeing an existing name replaces it.
    pub name: String,
    pub text: String,
    /// The universe that decreed it, which may not be the one reading it.
    pub universe: String,
    /// Empty for a law of the whole universe; a God id for a law only that
    /// God's beings read. A name is unique within its scope: decreeing it again
    /// for the same God (or universe-wide) replaces it, and repealing a name
    /// removes it at every scope.
    pub god: String,
    pub decreed: u64,
}

impl Law {
    #[must_use]
    pub fn new(name: &str, text: &str, universe: &str) -> Self {
        Self {
            name: name.trim().to_string(),
            text: text.trim().to_string(),
            universe: universe.to_string(),
            god: String::new(),
            decreed: stamp(),
        }
    }

    /// The same law, binding only one God's beings.
    #[must_use]
    pub fn for_god(mut self, god: &str) -> Self {
        self.god = god.trim().to_string();
        self
    }

    #[must_use]
    pub fn saved(&self) -> Value {
        json!({"name":self.name,"text":self.text,"universe":self.universe,"god":self.god,"decreed":self.decreed})
    }

    fn restored(value: &Value, universe: &str) -> Option<Self> {
        let name = value["name"].as_str()?.trim().to_string();
        let text = value["text"].as_str()?.to_string();
        if name.is_empty() || text.trim().is_empty() {
            return None;
        }
        Some(Self {
            name,
            text,
            universe: value["universe"].as_str().unwrap_or(universe).to_string(),
            god: value["god"].as_str().unwrap_or_default().to_string(),
            decreed: value["decreed"].as_u64().unwrap_or_default(),
        })
    }
}

/// The laws this universe decreed itself, oldest first.
#[must_use]
pub fn read(universe: &Universe) -> Vec<Law> {
    if let Ok(text) = std::fs::read_to_string(universe.laws_path()) {
        return crate::record::read(&text)
            .iter()
            .filter(|form| form.head == "fate")
            .filter_map(|form| {
                Law::restored(
                    &json!({"name":form.at(0),"text":form.at(1),"god":form.at(2),
                        "decreed":form.at(3).parse::<u64>().unwrap_or_default(),
                        "universe":Some(form.at(4)).filter(|u| !u.is_empty())}),
                    &universe.id,
                )
            })
            .collect();
    }
    std::fs::read_to_string(universe.legacy_laws_path())
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value["laws"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|law| Law::restored(law, &universe.id))
        .collect()
}

/// Add or replace a law.
///
/// # Errors
///
/// Returns a message when the law is empty or the file cannot be written.
pub fn decree(universe: &Universe, law: &Law) -> Result<(), String> {
    if law.name.is_empty() || law.text.trim().is_empty() {
        return Err("a law needs a name and a text".into());
    }
    let mut laws: Vec<Law> = read(universe)
        .into_iter()
        // A name is unique per scope: a universe-wide law, and each God's own.
        // Two Gods may each hold a "review-gate" without one erasing the other.
        .filter(|existing| existing.name != law.name || existing.god != law.god)
        .collect();
    laws.push(law.clone());
    write(universe, &laws)
}

/// Remove a law by name.
///
/// # Errors
///
/// Returns a message when no law had that name, or the file cannot be written.
pub fn repeal(universe: &Universe, name: &str) -> Result<(), String> {
    let laws = read(universe);
    let kept: Vec<Law> = laws
        .iter()
        .filter(|law| law.name != name.trim())
        .cloned()
        .collect();
    if kept.len() == laws.len() {
        return Err(format!(
            "{universe} decreed no law called {name:?}",
            universe = universe.id
        ));
    }
    write(universe, &kept)
}

fn write(universe: &Universe, laws: &[Law]) -> Result<(), String> {
    let forms: Vec<crate::record::Form> = laws
        .iter()
        .map(|law| {
            crate::record::Form::new("fate")
                .text(&law.name)
                .text(&law.text)
                .text(&law.god)
                .text(law.decreed)
                .text(&law.universe)
        })
        .collect();
    atomic_write(
        &universe.laws_path(),
        &crate::record::document(
            "The Fates of this Aeon: (fate name text archon decreed aeon). An empty\n\
             archon is Fate for the whole Aeon. Written by (decree …) and (repeal …).",
            &forms,
        ),
    )?;
    // The JSON it was kept in before is now only a stale copy.
    let _ = std::fs::remove_file(universe.legacy_laws_path());
    Ok(())
}

/// Every law binding a being of `universe`: its own, then the ones reaching it
/// through `law` bonds. A name decreed nearer wins, so a sandbox can override
/// a law it inherits without asking the universe that decreed it.
#[must_use]
pub fn in_force(registry: &Registry, universe: &Universe) -> Vec<Law> {
    let mut laws: Vec<Law> = Vec::new();
    for source in registry.reach(universe, Flow::Law) {
        for law in read(&source) {
            if !laws
                .iter()
                .any(|existing| existing.name == law.name && existing.god == law.god)
            {
                laws.push(law);
            }
        }
    }
    laws
}

/// The laws that bind the beings of one God: every universe-wide law, and the
/// ones decreed for that God alone. A God-scoped law never reaches another God,
/// including through a bond, because God ids are unique across the multiverse.
#[must_use]
pub fn binding(laws: Vec<Law>, god: &str) -> Vec<Law> {
    laws.into_iter()
        .filter(|law| law.god.is_empty() || law.god == god)
        .collect()
}

/// The block of text a being reads before its own assignment.
///
/// Empty when there are no laws, so a universe nobody has legislated adds
/// nothing at all to a prompt.
#[must_use]
pub fn preamble(laws: &[Law], universe: &Universe) -> String {
    if laws.is_empty() {
        return String::new();
    }
    let mut text = format!(
        "\nUNIVERSE LAW ({} · {})\nThese are standing instructions of the Universe you exist in. They bind every God and every agent, including you, and they outrank your own preferences but never the user's explicit instruction in this turn. A law you cannot satisfy is a blocker to report, not a rule to reinterpret.\n",
        universe.name, universe.id
    );
    for law in laws {
        let origin = match (law.universe == universe.id, law.god.is_empty()) {
            (true, true) => String::new(),
            (true, false) => " (this God only)".to_string(),
            (false, _) => format!(" (from {})", law.universe),
        };
        text.push_str(&format!("- {}{}: {}\n", law.name, origin, law.text));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearer_laws_shadow_bonded_ones_and_repeal_is_scoped() {
        let root = std::env::temp_dir().join(format!("kaos-law-{}", stamp()));
        let mut registry = Registry::open_in(&root).unwrap();
        let here = registry.create("here", "Here").unwrap();
        let there = registry.create("there", "There").unwrap();
        decree(&there, &Law::new("tone", "Be formal.", &there.id)).unwrap();
        decree(&there, &Law::new("logs", "Keep logs.", &there.id)).unwrap();
        decree(&here, &Law::new("tone", "Be blunt.", &here.id)).unwrap();
        registry
            .bond(&here, &there, &Flow::parse_set("law").unwrap())
            .unwrap();

        let laws = in_force(&registry, &here);
        assert_eq!(laws.len(), 2);
        assert_eq!(laws[0].text, "Be blunt.", "the nearer law wins");
        assert!(preamble(&laws, &here).contains("(from there)"));
        // A law arriving through a bond is not this universe's to repeal.
        assert!(repeal(&here, "logs").is_err());
        repeal(&there, "logs").unwrap();
        assert_eq!(in_force(&registry, &here).len(), 1);
        assert!(preamble(&[], &here).is_empty());

        // A God-scoped law binds that God and no other.
        decree(
            &here,
            &Law::new("quiet", "Report only failures.", &here.id).for_god("a1b2"),
        )
        .unwrap();
        let all = in_force(&registry, &here);
        assert!(binding(all.clone(), "a1b2")
            .iter()
            .any(|law| law.name == "quiet"));
        assert!(!binding(all, "beef").iter().any(|law| law.name == "quiet"));
        assert!(preamble(&read(&here), &here).contains("(this God only)"));

        // A God's own law of a name does not erase another God's of the same
        // name: three teams may each keep a "review-gate".
        decree(
            &here,
            &Law::new("gate", "Review A.", &here.id).for_god("aaaa"),
        )
        .unwrap();
        decree(
            &here,
            &Law::new("gate", "Review B.", &here.id).for_god("bbbb"),
        )
        .unwrap();
        decree(
            &here,
            &Law::new("gate", "Review A again.", &here.id).for_god("aaaa"),
        )
        .unwrap();
        let gates: Vec<Law> = read(&here)
            .into_iter()
            .filter(|law| law.name == "gate")
            .collect();
        assert_eq!(gates.len(), 2, "{gates:?}");
        assert!(gates
            .iter()
            .any(|law| law.god == "aaaa" && law.text == "Review A again."));
        repeal(&here, "gate").unwrap();
        assert!(
            !read(&here).iter().any(|law| law.name == "gate"),
            "repeal removes the name at every scope"
        );
        std::fs::remove_dir_all(&root).ok();
    }
}
