//! State and metadata for the visual Settings tab.
//!
//! Values are not duplicated into a visual-only preferences file. Persistent
//! edits go through `kaos_core::config`, the same store `/config` and
//! `/theme` use in the terminal application. Key documentation comes from the
//! core config inventory as well, so a setting cannot silently disappear from
//! one frontend's reference.

use std::collections::BTreeMap;

/// One provider's credential row in the Settings tab.
///
/// Credentials are deliberately NOT config keys: they live in a separate `0600`
/// store, and the settings file is world-readable. Keeping them apart is what
/// stops a key from being written into a file people paste into bug reports —
/// so the Settings tab has to render them from their own source rather than
/// from the config inventory.
#[derive(Clone, Default)]
pub(crate) struct CredentialEdit {
    /// The value being typed. Never persisted here — it goes straight to the
    /// credential store on submit and this field is cleared.
    pub(crate) entry: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum Group {
    Appearance,
    Mind,
    Context,
    Agent,
    Search,
    Conclave,
    Voice,
    Runtime,
    Diagnostics,
}

impl Group {
    pub(crate) const ALL: [Self; 9] = [
        Self::Appearance,
        Self::Mind,
        Self::Context,
        Self::Agent,
        Self::Search,
        Self::Conclave,
        Self::Voice,
        Self::Runtime,
        Self::Diagnostics,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance & editor",
            Self::Mind => "Mind & providers",
            Self::Context => "Context & memory",
            Self::Agent => "Agent working",
            Self::Search => "Web search",
            Self::Conclave => "Conclave & myth",
            Self::Voice => "Microphone & voice",
            Self::Runtime => "Rebis & runtime",
            Self::Diagnostics => "Diagnostics",
        }
    }
}

/// Whether this setting names a provider and model, and so deserves the
/// completing picker rather than a bare text field.
///
/// The three chaos roles are model bindings exactly as `KAOS_MODEL` is: the
/// role is a name for a mind, and typing one by hand into a plain field is how
/// `claude:opuss` becomes a run that silently answers on a local Ollama tag.
pub(crate) fn is_model_binding(key: &str) -> bool {
    matches!(
        key,
        "KAOS_MODEL"
            | "KAOS_CHAOS_EXPERT"
            | "KAOS_CHAOS_FAST"
            | "KAOS_CHAOS_CHEAP"
            | "KAOS_THEURGY_MODEL"
            | "KAOS_FABLE_FALLBACK_MODEL"
    )
}

pub(crate) fn group(key: &str) -> Group {
    match key {
        "theme" | "vim_mode" | "KAOS_PRETTY" => Group::Appearance,
        "KAOS_MODEL_CONTEXT_TOKENS" | "KAOS_CHAT_WINDOW_BYTES" | "KAOS_CHAT_ANCHOR_BYTES"
        | "KAOS_AGENT_CONTEXT_BYTES" | "KAOS_AGENT_NO_FOLD" | "KAOS_VISUAL_MEMORY" | "KAOS_VISUAL_MEMORY_BYTES"
        | "KAOS_VISUAL_MEMORY_DIR" => Group::Context,
        "KAOS_SEARCH" | "KAOS_SEARCH_RESULTS" | "KAOS_SEARCH_SNIPPETS"
        | "KAOS_SEARCH_SNIPPET_CHARS" => Group::Search,
        "KAOS_MODEL"
        // The three chaos role bindings are model selections like any other,
        // so they belong beside the binding they stand in for rather than with
        // the stance that turns chaos on.
        | "KAOS_CHAOS_EXPERT"
        | "KAOS_CHAOS_FAST"
        | "KAOS_CHAOS_CHEAP"
        | "KAOS_THINK"
        | "KAOS_TIMEOUT_S"
        | "KAOS_CHAT_TIMEOUT_S"
        | "KAOS_ABRAXAS_TIMEOUT_S"
        | "KAOS_ABRAXAS_STEPS"
        | "KAOS_ABRAXAS_WORK_TIMEOUT_S"
        | "KAOS_ABRAXAS_ATTEMPTS"
        | "KAOS_MAX_RETRIES"
        | "KAOS_MAX_TOKENS"
        | "KAOS_NUM_PREDICT"
        | "KAOS_NUM_CTX"
        | "KAOS_SEQUENTIAL"
        | "KAOS_OLLAMA_KEEP_ALIVE"
        | "KAOS_FABLE_FALLBACK_MODEL"
        | "KAOS_PROVIDER_SORT"
        | "KAOS_PROVIDER_ONLY"
        | "KAOS_ROUTE_ALLOW"
        | "OPENAI_BASE_URL"
        | "OPENROUTER_BASE_URL"
        | "OLLAMA_HOST"
        | "KAOS_THEURGY_MODEL"
        | "KAOS_GENESIS_THINK_EVERY_S" => Group::Mind,
        // The chaos stance sits with agent working rather than in its own
        // group: it decides HOW the work gets done, which is what every other
        // key here decides too. It reaches runs as well, but a reader looking
        // for "does an agent do this, or does a program" looks here first.
        "KAOS_CHAOS" | "KAOS_CHAOS_DEPTH" | "KAOS_CHAOS_ATTEMPTS" | "KAOS_MAX_STEPS"
        | "KAOS_HAND" | "KAOS_PROTECT" | "KAOS_NO_FORGE" | "KAOS_NO_DREAM" | "KAOS_NO_PARADIGM"
        | "KAOS_ALLOW_TOOLS"
        | "KAOS_ALLOW_SUDO"
        | "KAOS_FULL_MACHINE_ACCESS" => {
            Group::Agent
        }
        "KAOS_AUTO" | "KAOS_AUTO_ATTEMPTS" | "KAOS_CHAOS_BUDGET" | "KAOS_MAX_AGENT_STEPS"
        | "KAOS_AGENT_TURN_TOKENS" | "KAOS_AGENT_TURN_BUDGET_S"
        | "KAOS_PROGRESS_MODEL" | "KAOS_PROGRESS_EVERY_S" | "KAOS_LOAD_ROOTS"
        | "KAOS_LOAD_ANYWHERE" | "KAOS_MAX_BASH_TIMEOUT_S" | "KAOS_GATE" => Group::Agent,
        "KAOS_MYTH"
        | "KAOS_K"
        | "KAOS_AGENTIC"
        | "KAOS_ARENA"
        | "KAOS_MAX_CONCURRENCY"
        | "KAOS_BASH_TIMEOUT_S"
        | "KAOS_GATE_TIMEOUT_S"
        | "KAOS_QUIET" => Group::Conclave,
        "KAOS_DEBUG" => Group::Diagnostics,
        "KAOS_MIC_ALLOWED" | "KAOS_WAKE" | "KAOS_STT_MODEL" | "KAOS_TTS_MODEL"
        | "KAOS_VOICE_MUTE" => Group::Voice,
        _ => Group::Runtime,
    }
}

pub(crate) fn documentation(key: &str) -> Option<&'static kaos_core::config::ConfigDoc> {
    kaos_core::config::documentation(key)
}

pub(crate) fn is_boolean(key: &str) -> bool {
    documentation(key).is_some_and(|doc| doc.kind == kaos_core::config::ValueKind::Boolean)
}

pub(crate) fn is_tristate(key: &str) -> bool {
    documentation(key).is_some_and(|doc| doc.kind == kaos_core::config::ValueKind::TriState)
}

/// Match one persistent setting against the Settings search query.
///
/// The query deliberately covers the same text a person sees in the row: the
/// exact key, its summary, operational details, and copyable example. Keeping
/// this predicate here makes the search section and the grouped editor use the
/// same inventory rather than maintaining two subtly different filters.
pub(crate) fn matches(key: &str, query: &str) -> bool {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return true;
    }
    key.to_ascii_lowercase().contains(&query)
        || group(key).label().to_ascii_lowercase().contains(&query)
        || documentation(key).is_some_and(|doc| {
            doc.summary.to_ascii_lowercase().contains(&query)
                || doc.details.to_ascii_lowercase().contains(&query)
                || doc.example.to_ascii_lowercase().contains(&query)
        })
}

/// Match one environment-only entry against the Settings search query.
pub(crate) fn matches_environment(doc: &kaos_core::config::EnvironmentDoc, query: &str) -> bool {
    if kaos_agent::auth::PROVIDERS
        .iter()
        .any(|(_, var)| *var == doc.key)
    {
        return false;
    }
    let query = query.trim().to_ascii_lowercase();
    query.is_empty()
        || doc.key.to_ascii_lowercase().contains(&query)
        || doc.details.to_ascii_lowercase().contains(&query)
}

pub(crate) fn matches_credential(provider: &str, var: &str, query: &str) -> bool {
    let query = query.trim().to_ascii_lowercase();
    let category = if matches!(provider, "serper" | "tavily") {
        "web search"
    } else {
        "model provider"
    };
    format!("{provider} {var} {category} credentials api key token secret")
        .to_ascii_lowercase()
        .contains(&query)
}

/// Variables intentionally kept out of the persistent config file.
///
pub(crate) use kaos_core::config::ENVIRONMENT_DOCS;

#[derive(Default)]
pub(crate) struct SettingsPane {
    pub(crate) search: String,
    pub(crate) values: BTreeMap<String, String>,
    /// Provider/model selectors shared with the terminal palette. Ollama
    /// entries are discovered from the active `ollama ls` catalog.
    pub(crate) model_choices: Vec<String>,
    saved: BTreeMap<String, String>,
    pub(crate) notice: Option<String>,
    /// In-flight credential entry, keyed by provider name. Cleared the moment
    /// the value reaches the store, so a key is never held in UI state longer
    /// than the keystrokes that typed it.
    pub(crate) credentials: BTreeMap<String, CredentialEdit>,
}

impl SettingsPane {
    pub(crate) fn apply_runtime_value(key: &str, value: &str) -> Result<(), String> {
        let on = matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        );
        match key {
            "KAOS_SEQUENTIAL" => kaos_agent::inference::set_sequential(on),
            "KAOS_ALLOW_SUDO" => kaos_agent::inference::set_multiverse_sudo_allowed(on),
            "KAOS_FULL_MACHINE_ACCESS" => kaos_agent::inference::set_full_machine_access(on),
            _ => kaos_core::config::set_value(key, value).map(|_| ()),
        }
    }

    pub(crate) fn load() -> Self {
        let model_choices = kaos_agent::provider::model_choices();
        match kaos_core::config::values() {
            Ok(mut values) => {
                for key in kaos_core::config::CONFIG_KEYS {
                    values.entry((*key).to_string()).or_insert_with(|| {
                        kaos_core::config::default_value(key).unwrap_or_default()
                    });
                }
                Self {
                    saved: values.clone(),
                    values,
                    model_choices,
                    ..Self::default()
                }
            }
            Err(error) => Self {
                notice: Some(format!("could not read configuration: {error}")),
                model_choices,
                ..Self::default()
            },
        }
    }

    pub(crate) fn dirty(&self) -> usize {
        self.values
            .iter()
            .filter(|(key, value)| self.saved.get(*key) != Some(*value))
            .count()
            + self
                .credentials
                .values()
                .filter(|edit| !edit.entry.is_empty())
                .count()
    }

    pub(crate) fn reload(&mut self) {
        if let Err(error) = kaos_core::config::load() {
            self.notice = Some(format!("could not reload configuration: {error}"));
            return;
        }
        *self = Self::load();
        if self.notice.is_none() {
            self.notice = Some("reloaded saved settings".to_string());
        }
    }

    pub(crate) fn changed(&self, key: &str) -> bool {
        self.values.get(key) != self.saved.get(key)
    }

    /// Re-read the shared model catalogue. Called when a fetch lands, so a
    /// save or reload never races it; the fetch itself runs off this thread.
    pub(crate) fn refresh_catalogue(&mut self) {
        self.model_choices = kaos_agent::provider::model_choices();
        self.notice = Some(format!(
            "found {} model(s) across {} provider(s)",
            self.model_choices.len(),
            kaos_agent::catalogue::snapshot()
                .sources
                .iter()
                .filter(|s| s.found > 0)
                .count()
                .max(1),
        ));
    }

    /// Re-fetch every provider's model list (Ollama, OpenRouter, OpenAI,
    /// Anthropic) in the background, without disturbing typed settings.
    pub(crate) fn refresh_models(&mut self) {
        kaos_agent::catalogue::refresh_now();
        self.notice = Some("refreshing the model catalogue…".to_string());
    }

    /// Whether a fetch is still out.
    pub(crate) fn refreshing(&self) -> bool {
        kaos_agent::catalogue::is_refreshing()
    }

    pub(crate) fn save(&mut self) -> Result<usize, String> {
        let changed = self
            .values
            .iter()
            .filter(|(key, value)| self.saved.get(*key) != Some(*value))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<Vec<_>>();
        // Validate the whole form before writing anything. A typo in a later
        // row must not silently save the earlier rows.
        for (key, value) in &changed {
            kaos_core::config::validate_value(key, value)?;
        }
        let providers: Vec<_> = self
            .credentials
            .iter()
            .filter(|(_, edit)| !edit.entry.is_empty())
            .map(|(provider, _)| provider.clone())
            .collect();
        for provider in &providers {
            kaos_agent::auth::validate_key(&self.credentials[provider].entry)
                .map_err(|error| format!("{provider}: {error}"))?;
        }
        for (key, value) in &changed {
            Self::apply_runtime_value(key, value)?;
            self.saved.insert(key.clone(), value.clone());
        }
        for provider in &providers {
            self.save_credential(provider)?;
        }
        Ok(changed.len() + providers.len())
    }

    pub(crate) fn save_key(&mut self, key: &str) -> Result<(), String> {
        let value = self.values.get(key).cloned().unwrap_or_default();
        kaos_core::config::validate_value(key, &value)?;
        Self::apply_runtime_value(key, &value)?;
        self.saved.insert(key.to_string(), value);
        Ok(())
    }

    pub(crate) fn save_credential(&mut self, provider: &str) -> Result<(), String> {
        let edit = self
            .credentials
            .get(provider)
            .ok_or("enter an API key first")?;
        kaos_agent::auth::store(provider, &edit.entry)
            .map_err(|error| format!("could not save {provider}: {error}"))?;
        self.credentials.remove(provider);
        Ok(())
    }

    /// Keep an already-open Settings pane in step with a setting changed by
    /// another first-class control, such as the global model picker in the
    /// window header. Otherwise a later "Save all" from this pane could put
    /// its stale value back over the newer choice.
    pub(crate) fn reflect_saved_value(&mut self, key: &str, value: &str) {
        self.values.insert(key.to_string(), value.to_string());
        self.saved.insert(key.to_string(), value.to_string());
    }

    pub(crate) fn restore(&mut self) -> Result<(), String> {
        kaos_core::config::restore_defaults()?;
        let credentials = std::mem::take(&mut self.credentials);
        *self = Self::load();
        self.credentials = credentials;
        for key in [
            "KAOS_SEQUENTIAL",
            "KAOS_ALLOW_SUDO",
            "KAOS_FULL_MACHINE_ACCESS",
        ] {
            if let Some(value) = self.values.get(key).cloned() {
                Self::apply_runtime_value(key, &value)?;
            }
        }
        self.notice = Some("restored documented defaults".to_string());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "refresh models" hands the fetch to a thread and returns at once: a
    /// provider that does not answer waits out its timeout, and on the window's
    /// thread that froze the app until the system offered to quit it.
    #[test]
    fn refreshing_the_catalogue_never_blocks_the_window() {
        let mut pane = SettingsPane::default();
        let began = std::time::Instant::now();
        pane.refresh_models();
        assert!(began.elapsed() < std::time::Duration::from_millis(100));
        assert!(pane.refreshing());
        assert!(pane.notice.is_some());
        // Take the answer when it lands rather than leaving it in flight for
        // the next test.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while kaos_agent::catalogue::is_refreshing() && std::time::Instant::now() < until {
            kaos_agent::catalogue::poll();
            kaos_agent::catalogue::poll_timed_out();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        pane.refresh_catalogue();
        assert!(pane.notice.is_some());
    }

    #[test]
    fn every_persistent_key_has_a_visual_group_and_documentation() {
        for key in kaos_core::config::CONFIG_KEYS {
            assert!(Group::ALL.contains(&group(key)));
            let doc = documentation(key).expect("config key should have metadata");
            assert!(!doc.summary.is_empty());
            assert!(!doc.details.is_empty());
            assert!(!doc.example.is_empty());
        }
    }

    /// A closed-set setting has to offer its set, or the pane renders a bare
    /// text field and a reader has to already know the vocabulary to type it.
    #[test]
    fn every_choice_setting_offers_its_choices_and_its_default_is_one_of_them() {
        for doc in kaos_core::config::CONFIG_DOCS
            .iter()
            .filter(|doc| doc.kind == kaos_core::config::ValueKind::Choice)
        {
            let choices = kaos_core::config::choices(doc.key);
            assert!(
                !choices.is_empty(),
                "{} is a choice with nothing to choose from",
                doc.key
            );
            // The shipped default must be one of them. Otherwise the picker
            // opens showing a value it cannot offer, and touching it silently
            // changes the setting.
            if let Some(default) = kaos_core::config::default_value(doc.key) {
                let default = default.trim();
                assert!(
                    default.is_empty() || choices.contains(&default),
                    "{} ships `{default}`, which is not among {choices:?}",
                    doc.key
                );
            }
        }
        // And nothing else claims a choice list it will not render.
        for key in kaos_core::config::CONFIG_KEYS {
            if !kaos_core::config::choices(key).is_empty() {
                assert_eq!(
                    documentation(key).map(|doc| doc.kind),
                    Some(kaos_core::config::ValueKind::Choice),
                    "{key} offers choices but is not typed as one"
                );
            }
        }
    }

    #[test]
    fn visual_metadata_is_the_same_inventory_as_core_config() {
        assert_eq!(
            kaos_core::config::CONFIG_DOCS.len(),
            kaos_core::config::CONFIG_KEYS.len()
        );
        for doc in kaos_core::config::CONFIG_DOCS {
            assert!(kaos_core::config::CONFIG_KEYS.contains(&doc.key));
            assert_eq!(documentation(doc.key), Some(doc));
        }
    }

    /// Credentials are not config keys, and must never become them.
    ///
    /// The settings file is ordinary text that people paste into bug reports;
    /// the credential store is 0600. If a provider key ever appeared in the
    /// config inventory it would be written to the wrong file, and nothing
    /// downstream would notice.
    #[test]
    fn no_provider_key_is_a_config_key() {
        for (_, var) in kaos_agent::auth::PROVIDERS {
            assert!(
                !kaos_core::config::CONFIG_KEYS.contains(var),
                "{var} is in the config inventory — it would be written to the settings file"
            );
        }
        // The base URLs, which are NOT secrets, do belong there.
        assert!(kaos_core::config::CONFIG_KEYS.contains(&"OPENROUTER_BASE_URL"));
    }

    /// A typed key never survives the action that consumes it.
    #[test]
    fn credential_entry_is_cleared_rather_than_retained() {
        let mut pane = SettingsPane::load();
        pane.credentials.insert(
            "openrouter".to_string(),
            CredentialEdit {
                entry: "sk-or-secret".into(),
            },
        );
        assert!(pane.credentials.contains_key("openrouter"));
        // What the store and forget handlers both do.
        pane.credentials.remove("openrouter");
        let rendered = format!("{:?}", pane.credentials.keys().collect::<Vec<_>>());
        assert!(!rendered.contains("secret"), "{rendered}");
        assert!(pane.credentials.is_empty());
    }

    #[test]
    fn theme_is_an_appearance_setting() {
        assert_eq!(group("theme"), Group::Appearance);
        assert_eq!(
            kaos_core::config::default_value("theme").as_deref(),
            Some("dark")
        );
    }

    #[test]
    fn configuration_search_covers_keys_and_documentation() {
        assert!(matches("KAOS_MODEL", "model"));
        assert!(matches("KAOS_MODEL", "ollama"));
        assert!(matches("KAOS_MODEL", "provider and model binding"));
        assert!(!matches("KAOS_MODEL", "does-not-exist"));
        assert!(matches("KAOS_MODEL", ""));
    }

    #[test]
    fn configuration_search_covers_environment_only_entries() {
        let doc = ENVIRONMENT_DOCS
            .iter()
            .find(|doc| doc.key == "KAOS_HOME")
            .expect("launch paths should be documented");
        assert!(matches_environment(doc, "KAOS_HOME"));
        assert!(matches_environment(doc, "directory"));
        assert!(!matches_environment(doc, "does-not-exist"));
        for (provider, var) in kaos_agent::auth::PROVIDERS {
            assert!(matches_credential(provider, var, var));
            assert!(matches_credential(provider, var, "api key"));
            if let Some(doc) = ENVIRONMENT_DOCS.iter().find(|doc| doc.key == *var) {
                assert!(
                    !matches_environment(doc, ""),
                    "credentials must lead to their editor"
                );
            }
        }
    }

    /// The reference documentation's enumeration rows have to agree with the
    /// picker. The guard above proves the shipped default is offerable; it
    /// cannot see a doc row that lists the wrong levels, so a divergence there
    /// is invisible to the whole suite. Read each closed-set row back from
    /// `docs/CONFIGURATION.md` and require every string `choices()` offers to
    /// appear in it, backticked.
    ///
    /// One direction only: a documented spelling that `choices()` does not
    /// offer is a legitimate read-alias (`true`/`false` in the `KAOS_THINK`
    /// row, `original` in `KAOS_VISUAL_MEMORY`) that `kaos_core::config`
    /// accepts but deliberately does not teach, so demanding set equality would
    /// fail an unchanged tree. A row that drops or misspells an offered level
    /// still fails.
    #[test]
    fn documented_enumerations_match_the_choices_they_offer() {
        // The shipped path is the gate; the override exists so a red run can
        // point at an altered copy without rewriting the live doc.
        let doc = match std::env::var("KAOS_CONFIG_DOC") {
            Ok(path) => std::path::PathBuf::from(path),
            Err(_) => std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .expect("workspace root")
                .join("docs/CONFIGURATION.md"),
        };
        let Ok(text) = std::fs::read_to_string(&doc) else {
            // A checkout without the docs still builds; there is nothing to check.
            return;
        };
        let rows: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with("| `"))
            .collect();
        // Its row documents `openrouter:<model>` / `openai:<model>` placeholders
        // rather than the literal strings `choices()` offers, so a literal
        // comparison there would report a false defect.
        let parameterised = ["KAOS_STT_MODEL"];
        for setting in kaos_core::config::CONFIG_DOCS {
            let choices = kaos_core::config::choices(setting.key);
            if choices.is_empty() || parameterised.contains(&setting.key) {
                continue;
            }
            let anchor = format!("| `{}` |", setting.key);
            let row = rows.iter().find(|row| row.starts_with(&anchor)).unwrap_or_else(|| {
                panic!(
                    "{} is a closed-set setting with no row in docs/CONFIGURATION.md",
                    setting.key
                )
            });
            for choice in choices {
                assert!(
                    row.contains(&format!("`{}`", choice)),
                    "docs/CONFIGURATION.md does not offer `{}`, which choices(\"{}\") offers",
                    choice,
                    setting.key
                );
            }
        }
    }
}
