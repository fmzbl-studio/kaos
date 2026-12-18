//! Dispatch policies compose by maximum restriction. Every claim runs
//! gate-dispatch, and claims with a known balance also run gate-charge.
//!
//! A plugin lives under `<universe>/plugins/<name>/manifest.rebis`. The
//! Credit Budget plugin is the first client of the seam: its `gate-charge`
//! hook decides whether a queued charge may spend at the current remaining
//! balance. Thresholds live in the plugin's Scheme body, not in Rust, so
//! raising or lowering them is editing the plugin — not recompiling the
//! dispatcher. With no plugin installed the dispatcher behaves exactly as
//! before (allow).

#[cfg(feature = "api")]
mod delivery;
#[cfg(feature = "api")]
pub use delivery::deliver;

use std::path::Path;
use std::rc::Rc;

use kaos_plugin::{registry::Registry, Plugin};
use kaos_scheme::Value as Datum;

/// Ordered from least to most restrictive so policies compose by maximum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gate {
    /// Spend normally.
    Allow,
    /// Between the floor and the working ceiling: only plan-needed work —
    /// a person's direct order, Abraxas's brief, or an explicitly high
    /// priority charge.
    PlanOnly,
    /// At or under the hard floor: nothing starts.
    Deny,
}

impl Gate {
    /// The word the dispatch log carries.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Gate::Allow => "allow",
            Gate::PlanOnly => "plan-needed only",
            Gate::Deny => "deny",
        }
    }
}

/// All enabled charge policies for one dispatch pass.
pub struct ChargeGate {
    plugins: Vec<Plugin>,
    names: String,
}

const POLICIES: [(&str, usize); 2] = [("gate-dispatch", 1), ("gate-charge", 2)];

impl ChargeGate {
    /// Validate all enabled policies before spending, even if an earlier
    /// plugin would allow every charge.
    pub fn load(store: &Path) -> Result<Option<Self>, String> {
        let registry = Registry::for_project(crate::universe_dir_in(store).join("plugins"));
        let mut plugins = Vec::new();
        for (id, enabled, manifest) in registry.entries()? {
            if !enabled {
                continue;
            }
            // Avoid creating VMs for unrelated commands on every dispatch pass.
            let hooks = manifest?.hooks;
            if POLICIES.iter().any(|(name, _)| hooks.contains_key(*name)) {
                plugins.push(registry.load(&id)?);
            }
        }
        if plugins.is_empty() {
            return Ok(None);
        }
        let names = plugins
            .iter()
            .map(|p| p.manifest.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        Ok(Some(Self { plugins, names }))
    }

    /// Participating policy names in evaluation order, for receipts.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.names
    }

    /// Apply the strongest restriction. A failing policy blocks spending
    /// even if another policy returned an explicit decision.
    pub fn check(&self, charge: &str, remaining_cents: u64) -> Result<Gate, String> {
        self.evaluate(charge, Some(remaining_cents))
    }

    /// Only policies that consume credit need a live balance.
    pub(crate) fn balance(&self, store: &Path) -> Result<Option<u64>, String> {
        if self
            .plugins
            .iter()
            .any(|p| p.manifest.hooks.contains_key("gate-charge"))
        {
            checked_credit_cents(store)
        } else {
            Ok(None)
        }
    }

    pub(crate) fn evaluate(&self, charge: &str, remaining: Option<u64>) -> Result<Gate, String> {
        let mut args = vec![Datum::Str(Rc::new(charge.to_string()))];
        if let Some(cents) = remaining {
            args.push(Datum::Int(i64::try_from(cents).unwrap_or(i64::MAX)));
        }
        let mut decision = Gate::Allow;
        for plugin in &self.plugins {
            for (hook, arity) in POLICIES {
                if args.len() < arity || !plugin.manifest.hooks.contains_key(hook) {
                    continue;
                }
                let gate = plugin
                    .fire(hook, &args[..arity])
                    .and_then(Self::decode)
                    .map_err(|e| format!("{}: {hook}: {e}", plugin.manifest.name))?;
                decision = decision.max(gate);
            }
        }
        Ok(decision)
    }

    fn decode(result: Datum) -> Result<Gate, String> {
        let word = match result {
            Datum::Str(value) | Datum::Sym(value) => value.to_string(),
            other => {
                return Err(format!(
                    "returned {}, expected a word",
                    kaos_scheme::write(&other)
                ))
            }
        };
        match word.trim().to_ascii_lowercase().as_str() {
            "allow" => Ok(Gate::Allow),
            "plan" | "plan-only" | "plan_only" => Ok(Gate::PlanOnly),
            "deny" => Ok(Gate::Deny),
            other => Err(format!("returned {other:?}, expected allow, plan or deny")),
        }
    }
}

/// The remaining credit in cents from `KAOS_CREDIT_REMAINING_CENTS`, or the
/// store's `<universe>/credits.json` (`{"remaining_cents": N}`). Absent means
/// no balance is known and the gate stays inactive rather than guessing.
#[must_use]
pub fn remaining_credit_cents(store: &Path) -> Option<u64> {
    checked_credit_cents(store).ok().flatten()
}

/// Missing data leaves the optional gate inactive. A configured balance
/// that cannot be read must not silently turn an installed gate off.
pub(crate) fn checked_credit_cents(store: &Path) -> Result<Option<u64>, String> {
    if let Some(value) = kaos_core::config::setting("KAOS_CREDIT_REMAINING_CENTS") {
        return value
            .trim()
            .parse::<u64>()
            .map(Some)
            .map_err(|_| "invalid KAOS_CREDIT_REMAINING_CENTS".to_string());
    }
    let path = crate::universe_dir_in(store).join("credits.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    value["remaining_cents"]
        .as_u64()
        .map(Some)
        .ok_or_else(|| format!("{}: invalid remaining_cents", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUDGETER: &str = r#"(plugin "credit-budget"
  (hook gate-charge (charge remaining)
    (if (< remaining 200) "deny"
        (if (< remaining 1500) "plan" "allow"))))"#;

    fn store_with_manifest(label: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("kaos-plugin-{label}-{}", crate::stamp()));
        let dir = crate::universe_dir_in(&root)
            .join("plugins")
            .join("credit-budget");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("manifest.rebis"), BUDGETER).unwrap();
        root
    }

    #[test]
    fn dispatch_rules_apply_even_without_a_balance() {
        let store = store_with_manifest("dispatch");
        let registry = Registry::new(crate::universe_dir_in(&store).join("plugins"));
        registry
            .install(
                r#"(plugin "pause"
            (hook gate-dispatch (charge) (if (string=? charge "paused") 'deny 'allow)))"#,
            )
            .unwrap();
        let gate = ChargeGate::load(&store).unwrap().unwrap();
        assert_eq!(gate.evaluate("paused", None).unwrap(), Gate::Deny);
        assert_eq!(gate.evaluate("work", None).unwrap(), Gate::Allow);
        assert_eq!(gate.check("work", 1).unwrap(), Gate::Deny);
        assert_eq!(gate.check("paused", 2000).unwrap(), Gate::Deny);
        registry.set_enabled("credit-budget", false).unwrap();
        std::fs::write(crate::universe_dir_in(&store).join("credits.json"), "{").unwrap();
        let gate = ChargeGate::load(&store).unwrap().unwrap();
        assert_eq!(gate.balance(&store).unwrap(), None);
        std::fs::remove_dir_all(store).unwrap();
    }

    #[test]
    fn strongest_enabled_policy_wins_and_errors_are_attributed() {
        let store = store_with_manifest("compose");
        let registry = Registry::new(crate::universe_dir_in(&store).join("plugins"));
        registry
            .install(r#"(plugin "limit" (hook gate-charge (charge remaining) 'plan))"#)
            .unwrap();
        let gate = ChargeGate::load(&store).unwrap().unwrap();
        assert_eq!(gate.check("work", 10).unwrap(), Gate::Deny);
        assert_eq!(gate.check("work", 2000).unwrap(), Gate::PlanOnly);
        registry.set_enabled("limit", false).unwrap();
        let gate = ChargeGate::load(&store).unwrap().unwrap();
        assert_eq!(gate.check("work", 2000).unwrap(), Gate::Allow);
        registry
            .install(r#"(plugin "wrong" (hook gate-charge (charge remaining) 42))"#)
            .unwrap();
        let gate = ChargeGate::load(&store).unwrap().unwrap();
        assert!(gate.check("work", 10).unwrap_err().contains("wrong"));
        std::fs::remove_dir_all(store).unwrap();
    }

    #[test]
    fn budget_caps_come_from_the_plugin_not_the_host() {
        let store = store_with_manifest("caps");
        let gate = ChargeGate::load(&store).unwrap().expect("installed");
        assert_eq!(gate.name(), "credit-budget");
        assert_eq!(gate.check("routine work", 199).unwrap(), Gate::Deny);
        assert_eq!(gate.check("routine work", 200).unwrap(), Gate::PlanOnly);
        assert_eq!(gate.check("routine work", 1499).unwrap(), Gate::PlanOnly);
        assert_eq!(gate.check("routine work", 1500).unwrap(), Gate::Allow);
        // Moving the threshold in the plugin changes the gate with no host
        // constant touched.
        let dir = crate::universe_dir_in(&store)
            .join("plugins")
            .join("credit-budget");
        std::fs::write(
            dir.join("manifest.rebis"),
            r#"(plugin "credit-budget"
  (hook gate-charge (charge remaining)
    (if (< remaining 50) "deny" "allow")))"#,
        )
        .unwrap();
        let raised = ChargeGate::load(&store).unwrap().unwrap();
        assert_eq!(raised.check("routine work", 199).unwrap(), Gate::Allow);
        let _ = std::fs::remove_dir_all(&store);
    }

    #[test]
    fn remaining_balance_comes_from_env_or_store_file_and_absent_stays_none() {
        let store = store_with_manifest("balance");
        assert_eq!(remaining_credit_cents(&store), None);
        std::fs::write(
            crate::universe_dir_in(&store).join("credits.json"),
            r#"{"remaining_cents": 734}"#,
        )
        .unwrap();
        assert_eq!(remaining_credit_cents(&store), Some(734));
        let _ = std::fs::remove_dir_all(&store);
    }

    #[test]
    fn broken_gate_manifest_is_reported_not_ignored() {
        let root = std::env::temp_dir().join(format!("kaos-plugin-bad-{}", crate::stamp()));
        let dir = crate::universe_dir_in(&root).join("plugins").join("bad");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("manifest.rebis"),
            "(plugin \"bad\" (hook gate-charge (x) x))",
        )
        .unwrap();
        assert!(ChargeGate::load(&root).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
