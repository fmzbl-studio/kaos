//! Kaos configuration, exposed without maintaining a second inventory.
//!
//! The system studio is a visual authoring surface for Rebis programs hosted by Kaos. Its
//! settings are therefore Kaos settings: the current harness's value types,
//! choices, defaults and documentation all come from `kaos_core::config`.
//! Legacy conclave/myth compatibility names stay readable in Kaos but are not
//! presented as controls in the system studio.

use std::collections::BTreeMap;

pub use kaos_core::config::ValueKind as Kind;

/// Kaos keeps these names as migration shims for old conclave/myth and
/// transcript experiments. They are not part of the current harness and
/// should not appear as editable system controls. Keeping the list here makes
/// the boundary explicit while older Kaos config files remain readable.
const RETIRED_CONFIG_KEYS: &[&str] = &[
    "KAOS_MYTH",
    "KAOS_K",
    "KAOS_AGENTIC",
    "KAOS_ARENA",
    "KAOS_MAX_CONCURRENCY",
    "KAOS_UNIT",
    "KAOS_BASE",
    "KAOS_RUNGS",
];

/// Current persistent Kaos controls. Legacy compatibility keys are omitted.
pub fn active_config_keys() -> impl Iterator<Item = &'static str> {
    kaos_core::config::CONFIG_KEYS
        .iter()
        .copied()
        .filter(|key| !RETIRED_CONFIG_KEYS.contains(key))
}

/// Documentation for controls the system studio should expose.
pub fn active_config_docs() -> impl Iterator<Item = &'static kaos_core::config::ConfigDoc> {
    kaos_core::config::CONFIG_DOCS
        .iter()
        .filter(|doc| !RETIRED_CONFIG_KEYS.contains(&doc.key))
}

#[must_use]
pub fn is_active_config(key: &str) -> bool {
    !RETIRED_CONFIG_KEYS.contains(&key) && kaos_core::config::CONFIG_KEYS.contains(&key)
}

/// The settings in force and anything the host could not load cleanly.
pub struct Settings {
    values: BTreeMap<String, String>,
    complaints: Vec<String>,
}

impl Settings {
    /// Read the current persistent Kaos configuration.
    #[must_use]
    pub fn load() -> Settings {
        let (mut values, mut complaints) = match kaos_core::config::values() {
            Ok(values) => (values, Vec::new()),
            Err(error) => (
                BTreeMap::new(),
                vec![format!("could not read Kaos configuration: {error}")],
            ),
        };
        for key in active_config_keys() {
            values
                .entry((*key).to_string())
                .or_insert_with(|| kaos_core::config::default_value(key).unwrap_or_default());
        }
        // The host keeps the file intentionally lossless, so validate at the
        // boundary and fall back only in the in-memory view. A malformed
        // value cannot make a control claim an option it cannot persist.
        for doc in active_config_docs() {
            let current = values.get(doc.key).cloned().unwrap_or_default();
            if let Err(error) = validate(doc, &current) {
                let fallback = kaos_core::config::default_value(doc.key).unwrap_or_default();
                complaints.push(format!(
                    "{} is invalid ({error}); showing the documented default `{fallback}` until it is corrected.",
                    doc.key
                ));
                values.insert(doc.key.to_string(), fallback);
            }
        }
        if effective_from(&values, "KAOS_MODEL").trim().is_empty() {
            complaints.push(
                "No model is set. Building, pricing and typechecking remain available; running \
                 needs KAOS_MODEL. `sim` is the offline option."
                    .to_string(),
            );
        }
        Settings { values, complaints }
    }

    #[must_use]
    pub fn get(&self, key: &str) -> &str {
        self.values.get(key).map_or("", String::as_str)
    }

    /// The value a child Kaos process will see. Explicit environment values
    /// win over the persistent file by Kaos's own precedence rule.
    #[must_use]
    pub fn effective(&self, key: &str) -> String {
        effective_from(&self.values, key)
    }

    #[must_use]
    pub fn overridden(&self, key: &str) -> bool {
        key.bytes().any(|byte| byte.is_ascii_uppercase()) && std::env::var_os(key).is_some()
    }

    /// Validate and persist one value through Kaos's own config store.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        if !is_active_config(key) {
            return Err(format!("{key} is a retired Kaos compatibility setting"));
        }
        let doc = kaos_core::config::documentation(key)
            .ok_or_else(|| format!("{key} is not a persistent Kaos setting"))?;
        let value = validate(doc, value)?;
        kaos_core::config::set_value(key, &value)?;
        self.values.insert(key.to_string(), value);
        Ok(())
    }

    /// Re-read Kaos's file after an external `kaos config` edit.
    pub fn reload(&mut self) {
        *self = Self::load();
    }

    /// Restore the documented Kaos defaults through the canonical store.
    pub fn restore_defaults(&mut self) -> Result<(), String> {
        kaos_core::config::restore_defaults()?;
        self.reload();
        Ok(())
    }

    #[must_use]
    pub fn complaints(&self) -> &[String] {
        &self.complaints
    }

    #[must_use]
    pub fn can_run(&self) -> bool {
        !self.effective("KAOS_MODEL").trim().is_empty()
    }
}

fn effective_from(values: &BTreeMap<String, String>, key: &str) -> String {
    if key.bytes().any(|byte| byte.is_ascii_uppercase()) {
        if let Ok(value) = std::env::var(key) {
            return value;
        }
    }
    values.get(key).cloned().unwrap_or_default()
}

fn validate(doc: &kaos_core::config::ConfigDoc, raw: &str) -> Result<String, String> {
    let value = raw.trim();
    match doc.kind {
        Kind::Boolean => match value.to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Ok("true".into()),
            "0" | "false" | "no" | "off" => Ok("false".into()),
            _ => Err(format!("{} must be true or false", doc.key)),
        },
        Kind::TriState => match value.to_ascii_lowercase().as_str() {
            "" => Ok(String::new()),
            "1" | "true" | "yes" | "on" => Ok("true".into()),
            "0" | "false" | "no" | "off" => Ok("false".into()),
            _ => Err(format!("{} must be inherit, true or false", doc.key)),
        },
        Kind::Choice => {
            let lower = value.to_ascii_lowercase();
            if kaos_core::config::choices(doc.key).contains(&lower.as_str()) {
                Ok(lower)
            } else {
                Err(format!(
                    "{} must be one of {}",
                    doc.key,
                    kaos_core::config::choices(doc.key).join(", ")
                ))
            }
        }
        Kind::Integer => {
            if value.is_empty() || value.parse::<u64>().is_ok() {
                Ok(value.to_string())
            } else {
                Err(format!(
                    "{} must be empty or a non-negative integer",
                    doc.key
                ))
            }
        }
        Kind::DurationSeconds => {
            if value.is_empty() || value.parse::<u64>().is_ok_and(|n| n > 0) {
                Ok(value.to_string())
            } else {
                Err(format!(
                    "{} must be empty or a positive number of seconds",
                    doc.key
                ))
            }
        }
        Kind::Url => {
            if value.is_empty() || value.contains("://") {
                Ok(value.to_string())
            } else {
                Err(format!("{} must be empty or an absolute URL", doc.key))
            }
        }
        Kind::Expression => {
            if value.is_empty() {
                Ok(String::new())
            } else {
                rebis_lang::parse(value)
                    .map(|_| value.to_string())
                    .map_err(|error| format!("{} is not valid Rebis: {error}", doc.key))
            }
        }
        Kind::Text => Ok(value.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_studio_exposes_every_current_kaos_setting() {
        let settings = Settings::load();
        for key in active_config_keys() {
            assert!(settings.values.contains_key(key), "missing {key}");
            assert!(
                kaos_core::config::documentation(key).is_some(),
                "undocumented {key}"
            );
        }
    }

    #[test]
    fn legacy_conclave_controls_are_not_editable() {
        for key in [
            "KAOS_MYTH",
            "KAOS_K",
            "KAOS_AGENTIC",
            "KAOS_ARENA",
            "KAOS_MAX_CONCURRENCY",
            "KAOS_UNIT",
            "KAOS_BASE",
            "KAOS_RUNGS",
        ] {
            assert!(
                !is_active_config(key),
                "legacy key leaked into system: {key}"
            );
        }
        assert!(is_active_config("KAOS_CHAOS"));
        assert!(is_active_config("KAOS_REBIS_MAX_CALLS"));
        let mut settings = Settings::load();
        assert!(settings.set("KAOS_MYTH", "fire").is_err());
    }

    #[test]
    fn typed_values_are_checked_before_they_reach_the_file() {
        let boolean = kaos_core::config::documentation("KAOS_CHAOS").unwrap();
        assert_eq!(validate(boolean, "yes").unwrap(), "true");
        assert!(validate(boolean, "sometimes").is_err());
        let number = kaos_core::config::documentation("KAOS_REBIS_MAX_CALLS").unwrap();
        assert_eq!(validate(number, "0").unwrap(), "0");
        assert!(validate(number, "many").is_err());
    }

    #[test]
    fn every_choice_has_options() {
        for doc in active_config_docs() {
            if doc.kind == Kind::Choice {
                assert!(
                    !kaos_core::config::choices(doc.key).is_empty(),
                    "{}",
                    doc.key
                );
            }
        }
    }
}
